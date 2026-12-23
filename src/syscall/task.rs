// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! Task syscalls: jobs, processes, threads. Signatures are in
//! docs/SYSCALL.md.

use super::object::{current_process, install, lookup, ret, take, R};
use super::{user, SyscallArgs, SyscallRet};
use crate::arch::types::RxStatus;
use crate::kobj::task::{self, Job, Process, Thread};
use crate::kobj::{KObject, Rights, Vmar};
use crate::process::{launch, run};
use alloc::sync::Arc;

fn typed<T>(h: u32, right: u32, pick: fn(KObject) -> Option<T>) -> R<T> {
    let (obj, rights) = lookup(h, 0)?;
    let t = pick(obj).ok_or(RxStatus::ERR_WRONG_TYPE)?;
    if !rights.has(right) {
        return Err(RxStatus::ERR_ACCESS_DENIED);
    }
    Ok(t)
}

fn process_of(h: u32, right: u32) -> R<Arc<Process>> {
    typed(h, right, |o| if let KObject::Process(p) = o { Some(p) } else { None })
}
fn thread_of(h: u32, right: u32) -> R<Arc<Thread>> {
    typed(h, right, |o| if let KObject::Thread(t) = o { Some(t) } else { None })
}
fn job_of(h: u32, right: u32) -> R<Arc<Job>> {
    typed(h, right, |o| if let KObject::Job(j) = o { Some(j) } else { None })
}

/// Object name from user memory (up to 32 bytes, invalid UTF-8 replaced)
fn read_name(ptr: usize, len: usize) -> R<alloc::string::String> {
    let bytes = user::read_bytes(ptr, len.min(32))?;
    Ok(alloc::string::String::from_utf8_lossy(&bytes).into_owned())
}

/// process_create(job, *name, name_len, options, *proc_out, *vmar_out)
pub fn sys_process_create(args: SyscallArgs) -> SyscallRet {
    let (jh, name, name_len, options) = (args.arg_u32(0), args.arg(1), args.arg(2), args.arg(3));
    let (out_p, out_v) = (args.arg(4), args.arg(5));
    ret((|| {
        let job = job_of(jh, Rights::MANAGE_PROCESS)?;
        if options != 0 {
            return Err(RxStatus::ERR_INVALID_ARGS);
        }
        let name = read_name(name, name_len)?;
        user::check(out_p, 4, true)?;
        user::check(out_v, 4, true)?;
        // The new process acts as its creator does (step 17)
        let creds = *current_process()?.creds.lock();
        let process = launch::new_process(&job, &name, creds)?;
        process.parent_koid.store(current_process()?.koid, core::sync::atomic::Ordering::Relaxed);
        let vmar = Vmar::root(process.aspace.clone());
        let hp = install(KObject::Process(process), Rights::PROCESS)?;
        let hv = match install(KObject::Vmar(vmar), Rights::VMAR) {
            Ok(h) => h,
            Err(e) => {
                let _ = take(hp);
                return Err(e);
            }
        };
        user::write_u32(out_p, hp)?;
        user::write_u32(out_v, hv)?;
        Ok(0)
    })())
}

/// process_start(process, thread, entry, stack, arg1_handle, arg2)
///
/// `arg1_handle` (0 for none) is moved into the new process; the thread
/// finds its new value in RDI and `arg2` in RSI.
pub fn sys_process_start(args: SyscallArgs) -> SyscallRet {
    let (ph, th, entry, stack) = (args.arg_u32(0), args.arg_u32(1), args.arg_u64(2), args.arg_u64(3));
    let (a1, a2) = (args.arg_u32(4), args.arg_u64(5));
    ret((|| {
        // Like Zircon, arg1 is consumed whether or not the call succeeds
        let moved = if a1 != 0 { Some(take(a1)?) } else { None };
        let process = process_of(ph, Rights::WRITE)?;
        let thread = thread_of(th, Rights::WRITE)?;
        if !Arc::ptr_eq(&thread.process, &process) {
            return Err(RxStatus::ERR_ACCESS_DENIED);
        }
        process.can_add_thread(true)?;
        let mut value = 0;
        if let Some((obj, rights)) = moved {
            if !rights.has(Rights::TRANSFER) {
                return Err(RxStatus::ERR_ACCESS_DENIED);
            }
            value = process.handles.lock().add(obj, rights).ok_or(RxStatus::ERR_NO_MEMORY)?;
        }
        if let Err(e) = launch::start_thread(&thread, true, entry, stack, value as u64, a2) {
            let gone = process.handles.lock().remove(value);
            drop(gone);
            return Err(e);
        }
        Ok(0)
    })())
}

/// What a forked child's `process_fork` returns (the parent gets 0)
pub const FORK_CHILD: i64 = 1;

/// process_fork(options, *proc_out) — POSIX fork (2026-12-03, the server
/// stack's second step, docs/SYSCALL.md "process_fork"): a new process in
/// the caller's job, a copy of the caller: its memory (memory it can
/// write copied, the rest and FORK_SHARE mappings shared), its handles
/// at the same values (to the same objects, but the caller's own process,
/// root VMAR, calling thread and copied VMOs become the child's), its
/// credentials and name, and one thread: a copy of the calling thread,
/// which leaves this call with FORK_CHILD. The parent gets 0 and the
/// child's process handle in *proc_out. The caller's other threads are
/// not copied.
pub fn sys_process_fork(args: SyscallArgs) -> SyscallRet {
    let (options, out) = (args.arg_u32(0), args.arg(1));
    ret((|| {
        if options != 0 {
            return Err(RxStatus::ERR_INVALID_ARGS);
        }
        user::check(out, 4, true)?;
        let (tid, me) = run::current_thread().ok_or(RxStatus::ERR_BAD_STATE)?;
        let parent = me.process.clone();
        let parent_top = crate::process::table::with_process(tid, |e| e.kernel_stack).ok_or(RxStatus::ERR_BAD_STATE)?;
        let creds = *parent.creds.lock();
        let child = launch::new_process(&parent.job, &parent.name(), creds)?;
        // (its fault handler, as the memory it is in, the parent's: W6)
        child.exc_entry.store(parent.exc_entry.load(core::sync::atomic::Ordering::Relaxed), core::sync::atomic::Ordering::Relaxed);
        let kill = |c: &Arc<Process>| {
            let _ = c.begin_kill(task::RETCODE_KILLED);
            drop(c.finalize());
        };
        let copies = match parent.aspace.fork_into(&child.aspace) {
            Ok(c) => c,
            Err(e) => {
                kill(&child);
                return Err(e);
            }
        };
        let thread = match Thread::new(&child) {
            Ok(t) => t,
            Err(e) => {
                kill(&child);
                return Err(e);
            }
        };
        thread.fs_base.store(me.fs_base.load(core::sync::atomic::Ordering::Relaxed), core::sync::atomic::Ordering::Relaxed);
        // (its signal handlers and mask: the parent's; nothing pending)
        {
            use core::sync::atomic::Ordering::Relaxed;
            child.sig_handled.store(parent.sig_handled.load(Relaxed), Relaxed);
            child.sig_ignored.store(parent.sig_ignored.load(Relaxed), Relaxed);
            child.parent_koid.store(parent.koid, Relaxed);
            thread.sig_mask.store(me.sig_mask.load(Relaxed), Relaxed);
        }
        // The child's handles: the parent's, with its own objects swapped in
        let mut vmars: alloc::vec::Vec<(Arc<Vmar>, Arc<Vmar>)> = alloc::vec::Vec::new();
        let table = parent.handles.lock().fork_clone(|o| match o {
            KObject::Process(p) if Arc::ptr_eq(p, &parent) => KObject::Process(child.clone()),
            KObject::Thread(t) if Arc::ptr_eq(t, &me) => KObject::Thread(thread.clone()),
            KObject::Vmar(v) if Arc::ptr_eq(&v.aspace, &parent.aspace) => {
                let n = match vmars.iter().find(|(old, _)| Arc::ptr_eq(old, v)) {
                    Some((_, n)) => n.clone(),
                    None => {
                        let n = Arc::new(Vmar { signals: crate::kobj::SignalState::new(0), aspace: child.aspace.clone(), base: v.base, size: v.size });
                        vmars.push((v.clone(), n.clone()));
                        n
                    }
                };
                KObject::Vmar(n)
            }
            KObject::Vmo(v) => match copies.iter().find(|(old, _)| Arc::ptr_eq(old, v)) {
                Some((_, c)) => KObject::Vmo(c.clone()),
                None => o.clone(),
            },
            _ => o.clone(),
        });
        let Some(table) = table else {
            kill(&child);
            return Err(RxStatus::ERR_NO_MEMORY);
        };
        *child.handles.lock() = table;
        let hp = match install(KObject::Process(child.clone()), Rights::PROCESS) {
            Ok(h) => h,
            Err(e) => {
                kill(&child);
                return Err(e);
            }
        };
        if let Err(e) = user::write_u32(out, hp) {
            let _ = take(hp);
            kill(&child);
            return Err(e);
        }
        if let Err(e) = launch::start_forked(&thread, parent_top, FORK_CHILD as u64) {
            let _ = take(hp);
            kill(&child);
            return Err(e);
        }
        Ok(0)
    })())
}

/// thread_create(process, *name, name_len, options, *out)
pub fn sys_thread_create(args: SyscallArgs) -> SyscallRet {
    let (ph, name, name_len, options, out) = (args.arg_u32(0), args.arg(1), args.arg(2), args.arg(3), args.arg(4));
    ret((|| {
        let process = process_of(ph, Rights::MANAGE_THREAD)?;
        if options != 0 {
            return Err(RxStatus::ERR_INVALID_ARGS);
        }
        let _ = read_name(name, name_len)?;
        user::check(out, 4, true)?;
        let t = Thread::new(&process)?;
        let v = install(KObject::Thread(t), Rights::THREAD)?;
        user::write_u32(out, v)?;
        Ok(0)
    })())
}

/// thread_start(thread, entry, stack, arg1, arg2) — another thread in a
/// process that is already running
pub fn sys_thread_start(args: SyscallArgs) -> SyscallRet {
    let (th, entry, stack, a1, a2) = (args.arg_u32(0), args.arg_u64(1), args.arg_u64(2), args.arg_u64(3), args.arg_u64(4));
    ret((|| {
        let thread = thread_of(th, Rights::MANAGE_THREAD)?;
        launch::start_thread(&thread, false, entry, stack, a1, a2)?;
        Ok(0)
    })())
}

/// thread_exit() — never returns
pub fn sys_thread_exit(_args: SyscallArgs) -> SyscallRet {
    run::exit_thread()
}

/// process_exit(return_code) — never returns
pub fn sys_process_exit(args: SyscallArgs) -> SyscallRet {
    run::exit_current(args.arg_i64(0))
}

fn kill_thread(t: Arc<Thread>) {
    let mine = run::current_thread().map_or(false, |(_, me)| Arc::ptr_eq(&me, &t));
    if mine {
        drop(t);
        run::exit_thread();
    }
    match t.tid() {
        Some(tid) if t.state() != task::ThreadState::Dead => run::kill(tid),
        None => t.mark_dead(),
        _ => {}
    }
}

/// task_kill(handle) — a job, process or thread; needs DESTROY. Killing
/// the caller's own process (or a job containing it) does not return.
///
/// Every reference is moved into the call that may not return, so none is
/// left on this kernel stack.
// The credentials of a process (step 17). `process_get_creds(h, out)`:
// h 0 for the calling process, else a process handle (INSPECT); out gets
// a `Creds`. `process_set_creds(in)`: the calling process changes its own,
// as `Creds::may_become` allows (root anything; others only among their
// own ids, and the umask). `process_set_creds(in, h)` with a process handle
// (WRITE) sets those of a process not started yet: root only (how login,
// su and sudo start a program as another user).
pub fn sys_process_get_creds(args: SyscallArgs) -> SyscallRet {
    let (h, out) = (args.arg_u32(0), args.arg(1));
    ret((|| {
        let size = core::mem::size_of::<task::Creds>();
        user::check(out, size, true)?;
        let c = if h == 0 {
            *current_process()?.creds.lock()
        } else {
            match lookup(h, Rights::INSPECT)?.0 {
                KObject::Process(p) => *p.creds.lock(),
                _ => return Err(RxStatus::ERR_WRONG_TYPE),
            }
        };
        let bytes = unsafe { core::slice::from_raw_parts(&c as *const task::Creds as *const u8, size) };
        user::write_bytes(out, bytes)?;
        Ok(0)
    })())
}

pub fn sys_process_set_creds(args: SyscallArgs) -> SyscallRet {
    let (inp, h) = (args.arg(0), args.arg_u32(1));
    ret((|| {
        let size = core::mem::size_of::<task::Creds>();
        let raw = user::read_bytes(inp, size)?;
        let mut new: task::Creds = unsafe { core::ptr::read_unaligned(raw.as_ptr() as *const task::Creds) };
        if new.ngroups as usize > task::MAX_GROUPS {
            return Err(RxStatus::ERR_INVALID_ARGS);
        }
        for g in new.ngroups as usize..task::MAX_GROUPS {
            new.groups[g] = 0;
        }
        new.umask &= 0o777;
        let me = current_process()?;
        if h != 0 {
            let p = match lookup(h, Rights::WRITE)?.0 {
                KObject::Process(p) => p,
                _ => return Err(RxStatus::ERR_WRONG_TYPE),
            };
            if !me.creds.lock().is_root() {
                return Err(RxStatus::ERR_ACCESS_DENIED);
            }
            if p.state() != task::ProcState::Initial {
                return Err(RxStatus::ERR_BAD_STATE);
            }
            *p.creds.lock() = new;
            return Ok(0);
        }
        let p = me;
        let mut c = p.creds.lock();
        if !c.may_become(&new) {
            return Err(RxStatus::ERR_ACCESS_DENIED);
        }
        *c = new;
        Ok(0)
    })())
}

/// May the caller act on (kill, manage) process p? root may; others only
/// on processes that act as the same user
fn may_manage(p: &Arc<Process>) -> bool {
    match current_process() {
        Ok(me) => {
            let mine = *me.creds.lock();
            mine.is_root() || Arc::ptr_eq(&me, p) || mine.euid == p.creds.lock().euid
        }
        Err(_) => true, // the kernel itself
    }
}

pub fn sys_task_kill(args: SyscallArgs) -> SyscallRet {
    let h = args.arg_u32(0);
    let (obj, rights) = match lookup(h, 0) {
        Ok(v) => v,
        Err(e) => return ret(Err(e)),
    };
    if !matches!(obj, KObject::Process(_) | KObject::Thread(_) | KObject::Job(_)) {
        return ret(Err(RxStatus::ERR_WRONG_TYPE));
    }
    if !rights.has(Rights::DESTROY) {
        return ret(Err(RxStatus::ERR_ACCESS_DENIED));
    }
    // Another user's processes: only root (step 17)
    let allowed = match &obj {
        KObject::Process(p) => may_manage(p),
        KObject::Thread(t) => may_manage(&t.process),
        KObject::Job(j) => j.processes_in_tree().iter().all(may_manage),
        _ => true,
    };
    if !allowed {
        return ret(Err(RxStatus::ERR_ACCESS_DENIED));
    }
    match obj {
        KObject::Process(p) => run::kill_process(p, task::RETCODE_KILLED),
        KObject::Thread(t) => kill_thread(t),
        KObject::Job(j) => {
            let me = run::current_thread().map(|(_, t)| t.process.clone());
            let mut mine = None;
            for p in j.kill_tree() {
                if me.as_ref().map_or(false, |m| Arc::ptr_eq(&p, m)) {
                    mine = Some(p);
                } else {
                    run::kill_process(p, task::RETCODE_KILLED);
                }
            }
            drop(me);
            drop(j);
            if let Some(p) = mine {
                run::kill_process(p, task::RETCODE_KILLED);
            }
        }
        _ => {}
    }
    ret(Ok(0))
}

/// object_get_info topics (Zircon values)
// object_get_info topics (Zircon values)
const INFO_HANDLE_BASIC: u32 = 2;
const INFO_PROCESS: u32 = 3;
const INFO_PROCESS_THREADS: u32 = 4;
const INFO_JOB_CHILDREN: u32 = 6;
const INFO_JOB_PROCESSES: u32 = 7;
const INFO_TASK_STATS: u32 = 11;
const INFO_TASK_RUNTIME: u32 = 25;
const INFO_SOCKET: u32 = 22;
/// Rustux topics
const INFO_INTERRUPT_MSI: u32 = 0x1000;
const INFO_BTI: u32 = 0x1001;
/// A process's parent's koid, u64 (SV2b: getppid)
const INFO_PROCESS_PARENT: u32 = 0x1002;
/// A process's threads, what each is doing (2026-12-10, DG1; `threads`):
/// records of 80 bytes { u64 koid, u32 tid, u32 state (0 running, 1
/// ready, 2 blocked, 3 other), u32 syscall + 1 (0 none), u32 type waited
/// on, u64 ns in the syscall, u64 ns to its deadline (u64::MAX none), u64
/// CPU ns, char name[32] }; as many as fit
const INFO_PROCESS_THREAD_STATES: u32 = 0x1003;
/// A driver's device counts (FoxLabs AI7, 2026-12-23: the Lab watchdog):
/// { u64 interrupt objects, u64 times they fired, u64 BTIs, u64 PMTs
/// pinned, u64 bytes pinned }, over the objects its handles name (each
/// once)
const INFO_PROCESS_DEVICE: u32 = 0x1004;

/// The thread objects of a process that are running
fn threads_of(p: &Process) -> alloc::vec::Vec<Arc<Thread>> {
    let tids = p.thread_ids();
    let table = crate::process::table::PROCESS_TABLE.lock();
    tids.iter().filter_map(|&t| table.get(t).map(|e| e.thread.clone())).collect()
}

/// Koid of a task object (0 for other objects, which have none yet)
fn koid_of(o: &KObject) -> (u64, u64) {
    match o {
        KObject::Job(j) => (j.koid, j.parent.as_ref().map_or(0, |p| p.koid)),
        KObject::Process(p) => (p.koid, p.job.koid),
        KObject::Thread(t) => (t.koid, t.process.koid),
        _ => (0, 0),
    }
}

/// object_get_info(handle, topic, *buf, size, *actual, *avail). Topics:
/// HANDLE_BASIC (2), PROCESS (3), PROCESS_THREADS (4), JOB_CHILDREN (6),
/// JOB_PROCESSES (7), TASK_STATS (11), TASK_RUNTIME (25), INTERRUPT_MSI
/// (0x1000), BTI (0x1001). For the lists,
/// `actual` is how many koids were written and `avail` how many exist.
pub fn sys_object_get_info(args: SyscallArgs) -> SyscallRet {
    let (h, topic, buf, size) = (args.arg_u32(0), args.arg_u32(1), args.arg(2), args.arg(3));
    let (actual, avail) = (args.arg(4), args.arg(5));
    ret((|| {
        let mut out: alloc::vec::Vec<u8> = alloc::vec::Vec::new();
        let (mut n_actual, mut n_avail) = (1u64, 1u64);
        let push = |out: &mut alloc::vec::Vec<u8>, v: u64| out.extend_from_slice(&v.to_le_bytes());
        // A list of koids: as many as fit
        let list = |out: &mut alloc::vec::Vec<u8>, koids: &[u64], na: &mut u64, nv: &mut u64| {
            let fit = (size / 8).min(koids.len());
            for k in &koids[..fit] {
                out.extend_from_slice(&k.to_le_bytes());
            }
            *na = fit as u64;
            *nv = koids.len() as u64;
        };
        match topic {
            INFO_HANDLE_BASIC => {
                let (obj, rights) = lookup(h, 0)?;
                let (koid, related) = koid_of(&obj);
                push(&mut out, koid);
                out.extend_from_slice(&rights.0.to_le_bytes());
                out.extend_from_slice(&(obj.obj_type() as u32).to_le_bytes());
                push(&mut out, related);
            }
            INFO_PROCESS => {
                let p = process_of(h, Rights::INSPECT)?;
                let info = p.info();
                let n = core::mem::size_of::<task::InfoProcess>();
                out.extend_from_slice(unsafe { core::slice::from_raw_parts(&info as *const _ as *const u8, n) });
            }
            INFO_PROCESS_THREADS => {
                let p = process_of(h, Rights::ENUMERATE)?;
                let koids: alloc::vec::Vec<u64> = threads_of(&p).iter().map(|t| t.koid).collect();
                list(&mut out, &koids, &mut n_actual, &mut n_avail);
            }
            INFO_JOB_CHILDREN | INFO_JOB_PROCESSES => {
                let j = job_of(h, Rights::ENUMERATE)?;
                let (jobs, procs) = j.children();
                let koids: alloc::vec::Vec<u64> = if topic == INFO_JOB_CHILDREN {
                    jobs.iter().map(|c| c.koid).collect()
                } else {
                    procs.iter().filter(|p| p.state() != task::ProcState::Dead).map(|p| p.koid).collect()
                };
                list(&mut out, &koids, &mut n_actual, &mut n_avail);
            }
            INFO_TASK_STATS => {
                // { mapped, private, shared, scaled shared (not computed: 0) } bytes
                let p = process_of(h, Rights::INSPECT)?;
                let (mapped, private, shared) = p.aspace.stats();
                for v in [mapped, private, shared, 0] {
                    push(&mut out, v);
                }
            }
            INFO_TASK_RUNTIME => {
                // { cpu_time, queue_time, page_fault_time, lock_contention_time } ns
                let (obj, rights) = lookup(h, 0)?;
                if !rights.has(Rights::INSPECT) {
                    return Err(RxStatus::ERR_ACCESS_DENIED);
                }
                let cpu = match obj {
                    KObject::Process(p) => p.runtime_ns.load(core::sync::atomic::Ordering::Relaxed),
                    KObject::Thread(t) => t.runtime_ns.load(core::sync::atomic::Ordering::Relaxed),
                    _ => return Err(RxStatus::ERR_WRONG_TYPE),
                };
                for v in [cpu, 0, 0, 0] {
                    push(&mut out, v);
                }
            }
            INFO_SOCKET => {
                // Zircon's zx_info_socket_t: { u32 options, u32 pad, rx_buf_max,
                // rx_buf_size, rx_buf_available, tx_buf_max, tx_buf_size }
                // (FIONREAD, 2026-12-04)
                let (obj, rights) = lookup(h, 0)?;
                if !rights.has(Rights::INSPECT) && !rights.has(Rights::READ) {
                    return Err(RxStatus::ERR_ACCESS_DENIED);
                }
                let KObject::Socket(sk) = obj else { return Err(RxStatus::ERR_WRONG_TYPE) };
                let (rx, tx) = sk.queued();
                out.extend_from_slice(&0u32.to_le_bytes());
                out.extend_from_slice(&0u32.to_le_bytes());
                let cap = crate::kobj::socket::CAPACITY as u64;
                for v in [cap, rx as u64, rx as u64, cap, tx as u64] {
                    push(&mut out, v);
                }
            }
            INFO_INTERRUPT_MSI => {
                // { u64 address; u32 data; u32 vector } to program into the device
                let (obj, rights) = lookup(h, Rights::INSPECT)?;
                let _ = rights;
                let KObject::Interrupt(i) = obj else { return Err(RxStatus::ERR_WRONG_TYPE) };
                let m = i.msi_info().ok_or(RxStatus::ERR_BAD_STATE)?;
                push(&mut out, m.address);
                out.extend_from_slice(&m.data.to_le_bytes());
                out.extend_from_slice(&m.vector.to_le_bytes());
            }
            INFO_PROCESS_THREAD_STATES => {
                let p = process_of(h, Rights::INSPECT)?;
                let ts = threads_of(&p);
                let fit = (size / 80).min(ts.len());
                let now = crate::kobj::now_ns();
                for t in &ts[..fit] {
                    let tid = t.tid().unwrap_or(0);
                    let st = crate::process::table::PROCESS_TABLE.lock().get(tid).map(|e| e.state);
                    let (on_cpu, sysno, ns, wty, dl) = run::thread_report(tid);
                    let state: u32 = match st {
                        _ if on_cpu => 0,
                        Some(crate::process::table::ProcessState::Running) | Some(crate::process::table::ProcessState::Ready) => 1,
                        Some(crate::process::table::ProcessState::Blocked) => 2,
                        _ => 3,
                    };
                    push(&mut out, t.koid);
                    out.extend_from_slice(&tid.to_le_bytes());
                    out.extend_from_slice(&state.to_le_bytes());
                    out.extend_from_slice(&sysno.to_le_bytes());
                    out.extend_from_slice(&wty.to_le_bytes());
                    push(&mut out, ns);
                    push(&mut out, if dl == u64::MAX { u64::MAX } else { dl.saturating_sub(now) });
                    push(&mut out, t.runtime_ns.load(core::sync::atomic::Ordering::Relaxed));
                    out.extend_from_slice(&*t.name.lock());
                }
                n_actual = fit as u64;
                n_avail = ts.len() as u64;
            }
            INFO_PROCESS_PARENT => {
                let (obj, _) = lookup(h, Rights::INSPECT)?;
                let KObject::Process(p) = obj else { return Err(RxStatus::ERR_WRONG_TYPE) };
                push(&mut out, p.parent_koid.load(core::sync::atomic::Ordering::Relaxed));
            }
            INFO_PROCESS_DEVICE => {
                let p = process_of(h, Rights::INSPECT)?;
                let objs = p.handles.lock().objects();
                let (mut seen, mut c) = (alloc::vec::Vec::<usize>::new(), [0u64; 5]);
                for o in &objs {
                    let key = match o {
                        KObject::Interrupt(i) => Arc::as_ptr(i) as usize,
                        KObject::Bti(b) => Arc::as_ptr(b) as usize,
                        _ => continue,
                    };
                    if seen.contains(&key) {
                        continue;
                    }
                    seen.push(key);
                    match o {
                        KObject::Interrupt(i) => {
                            c[0] += 1;
                            c[1] += i.fired.load(core::sync::atomic::Ordering::Relaxed);
                        }
                        KObject::Bti(b) => {
                            c[2] += 1;
                            c[3] += b.pinned.load(core::sync::atomic::Ordering::Acquire) as u64;
                            c[4] += b.pinned_bytes.load(core::sync::atomic::Ordering::Acquire);
                        }
                        _ => {}
                    }
                }
                drop(objs);
                for v in c {
                    push(&mut out, v);
                }
            }
            INFO_BTI => {
                // { minimum_contiguity, aspace_size, pmo_count, quarantine_count }
                let (obj, _) = lookup(h, Rights::INSPECT)?;
                let KObject::Bti(b) = obj else { return Err(RxStatus::ERR_WRONG_TYPE) };
                let pinned = b.pinned.load(core::sync::atomic::Ordering::Acquire) as u64;
                for v in [4096, u64::MAX, pinned, 0] {
                    push(&mut out, v);
                }
            }
            _ => return Err(RxStatus::ERR_NOT_SUPPORTED),
        }
        let is_list = matches!(topic, INFO_PROCESS_THREADS | INFO_JOB_CHILDREN | INFO_JOB_PROCESSES | INFO_PROCESS_THREAD_STATES);
        if !is_list && size < out.len() {
            return Err(RxStatus::ERR_BUFFER_TOO_SMALL);
        }
        if !out.is_empty() {
            user::write_bytes(buf, &out)?;
        }
        if actual != 0 {
            user::write_u64(actual, n_actual)?;
        }
        if avail != 0 {
            user::write_u64(avail, n_avail)?;
        }
        Ok(0)
    })())
}

/// object_get_child(handle, koid, rights, *out) — a job's child job or
/// process, or a process's thread, by koid
pub fn sys_object_get_child(args: SyscallArgs) -> SyscallRet {
    let (h, koid, rights, out) = (args.arg_u32(0), args.arg(1) as u64, args.arg_u32(2), args.arg(3));
    ret((|| {
        user::check(out, 4, true)?;
        let (obj, have) = lookup(h, 0)?;
        if !have.has(Rights::ENUMERATE) {
            return Err(RxStatus::ERR_ACCESS_DENIED);
        }
        let (child, base) = match obj {
            KObject::Job(j) => {
                let (jobs, procs) = j.children();
                if let Some(c) = jobs.into_iter().find(|c| c.koid == koid) {
                    (KObject::Job(c), Rights::JOB)
                } else if let Some(p) = procs.into_iter().find(|p| p.koid == koid) {
                    (KObject::Process(p), Rights::PROCESS)
                } else {
                    return Err(RxStatus::ERR_NOT_FOUND);
                }
            }
            KObject::Process(p) => {
                let t = threads_of(&p).into_iter().find(|t| t.koid == koid).ok_or(RxStatus::ERR_NOT_FOUND)?;
                (KObject::Thread(t), Rights::THREAD)
            }
            _ => return Err(RxStatus::ERR_WRONG_TYPE),
        };
        // No more rights than the parent handle has (as Zircon: a job
        // handle without DESTROY gives children that cannot be killed),
        // within the child type's own (2026-12-22; it was the type's only)
        let cap = base & have.0;
        let mut want = if rights & Rights::SAME_RIGHTS != 0 { cap } else { rights };
        if want & !base != 0 {
            return Err(RxStatus::ERR_INVALID_ARGS);
        }
        if want & !cap != 0 {
            return Err(RxStatus::ERR_ACCESS_DENIED);
        }
        // Another user's process or thread: to look at and wait for only
        let foreign = match &child {
            KObject::Process(p) => !may_manage(p),
            KObject::Thread(t) => !may_manage(&t.process),
            _ => false,
        };
        if foreign {
            want &= Rights::BASIC | Rights::ENUMERATE | Rights::GET_PROPERTY;
        }
        let v = install(child, want)?;
        user::write_u32(out, v)?;
        Ok(0)
    })())
}

/// Property TTY_SIZE (5) of a channel: a terminal's size, u16 columns
/// then u16 rows, the same on both ends (set with WRITE, read with READ)
const PROP_TTY_SIZE: u32 = 5;

/// object_set_property(handle, property, *buf, len) — REGISTER_FS (4) of
/// a thread: its FS base, a u64 user address (thread-local storage);
/// TTY_SIZE (5) of a channel
pub fn sys_object_set_property(args: SyscallArgs) -> SyscallRet {
    let (h, prop, buf, len) = (args.arg_u32(0), args.arg_u32(1), args.arg(2), args.arg(3));
    ret((|| {
        const PROP_REGISTER_FS: u32 = 4;
        if prop == PROP_TTY_SIZE {
            let (obj, rights) = lookup(h, 0)?;
            let KObject::Channel(c) = obj else { return Err(RxStatus::ERR_WRONG_TYPE) };
            if !rights.has(Rights::WRITE) {
                return Err(RxStatus::ERR_ACCESS_DENIED);
            }
            if len != 4 {
                return Err(RxStatus::ERR_INVALID_ARGS);
            }
            let b = user::read_bytes(buf, 4)?;
            let (cols, rows) = (u16::from_le_bytes([b[0], b[1]]) as u32, u16::from_le_bytes([b[2], b[3]]) as u32);
            c.set_tty_size(cols << 16 | rows);
            return Ok(0);
        }
        let t = thread_of(h, Rights::SET_PROPERTY)?;
        // NAME (3) of a thread: up to 31 bytes (2026-12-10, DG1)
        if prop == 3 {
            let b = user::read_bytes(buf, len.min(31))?;
            let mut n = [0u8; 32];
            let end = b.iter().position(|&c| c == 0).unwrap_or(b.len());
            n[..end].copy_from_slice(&b[..end]);
            *t.name.lock() = n;
            return Ok(0);
        }
        if prop != PROP_REGISTER_FS {
            return Err(RxStatus::ERR_NOT_SUPPORTED);
        }
        if len != 8 {
            return Err(RxStatus::ERR_INVALID_ARGS);
        }
        let b = user::read_bytes(buf, 8)?;
        let v = u64::from_le_bytes(b[..8].try_into().unwrap());
        // A canonical user address (or 0)
        if v >= crate::kobj::vmar::ROOT_END {
            return Err(RxStatus::ERR_INVALID_ARGS);
        }
        t.fs_base.store(v, core::sync::atomic::Ordering::Relaxed);
        // Our own thread: load it now (others load it when they next run)
        if let Some((_, cur)) = run::current_thread() {
            if Arc::ptr_eq(&cur, &t) {
                run::set_fs_base(v);
            }
        }
        Ok(0)
    })())
}

/// object_get_property(handle, property, *buf, len) — NAME (3) of a
/// process (a thread's name is its process's); TTY_SIZE (5) of a channel
pub fn sys_object_get_property(args: SyscallArgs) -> SyscallRet {
    let (h, prop, buf, len) = (args.arg_u32(0), args.arg_u32(1), args.arg(2), args.arg(3));
    ret((|| {
        const PROP_NAME: u32 = 3;
        let (obj, rights) = lookup(h, 0)?;
        if prop == PROP_TTY_SIZE {
            let KObject::Channel(c) = &obj else { return Err(RxStatus::ERR_WRONG_TYPE) };
            if !rights.has(Rights::READ) {
                return Err(RxStatus::ERR_ACCESS_DENIED);
            }
            if len < 4 {
                return Err(RxStatus::ERR_BUFFER_TOO_SMALL);
            }
            let v = c.tty_size();
            let (cols, rows) = ((v >> 16) as u16, v as u16);
            let mut b = [0u8; 4];
            b[..2].copy_from_slice(&cols.to_le_bytes());
            b[2..].copy_from_slice(&rows.to_le_bytes());
            user::write_bytes(buf, &b)?;
            return Ok(0);
        }
        if !rights.has(Rights::GET_PROPERTY) {
            return Err(RxStatus::ERR_ACCESS_DENIED);
        }
        if prop != PROP_NAME {
            return Err(RxStatus::ERR_NOT_SUPPORTED);
        }
        let name = match &obj {
            KObject::Process(p) => p.name(),
            KObject::Thread(t) => {
                let n = *t.name.lock();
                let len = n.iter().position(|&b| b == 0).unwrap_or(32);
                if len > 0 { alloc::string::String::from_utf8_lossy(&n[..len]).into_owned() } else { t.process.name() }
            }
            _ => alloc::string::String::new(),
        };
        // NUL-terminated, cut to fit (Zircon names are at most 31 bytes)
        let mut bytes: alloc::vec::Vec<u8> = name.into_bytes();
        bytes.truncate(len.saturating_sub(1).min(31));
        bytes.push(0);
        if len == 0 {
            return Err(RxStatus::ERR_BUFFER_TOO_SMALL);
        }
        user::write_bytes(buf, &bytes)?;
        Ok(0)
    })())
}

/// job_create(parent_job, options, *out)
pub fn sys_job_create(args: SyscallArgs) -> SyscallRet {
    let (ph, options, out) = (args.arg_u32(0), args.arg(1), args.arg(2));
    ret((|| {
        let parent = job_of(ph, Rights::MANAGE_JOB)?;
        if options != 0 {
            return Err(RxStatus::ERR_INVALID_ARGS);
        }
        user::check(out, 4, true)?;
        let v = install(KObject::Job(parent.new_child()?), Rights::JOB)?;
        user::write_u32(out, v)?;
        Ok(0)
    })())
}

/// job_set_policy(job, bits) — add policy bits to a job (FoxDen step
/// FD2: POLICY_SANDBOX); bits are never removed
pub fn sys_job_set_policy(args: SyscallArgs) -> SyscallRet {
    let (h, bits) = (args.arg_u32(0), args.arg_u32(1));
    ret((|| {
        let job = job_of(h, Rights::MANAGE_JOB)?;
        if bits & !crate::kobj::task::POLICY_SANDBOX != 0 {
            return Err(RxStatus::ERR_INVALID_ARGS);
        }
        job.add_policy(bits);
        Ok(0)
    })())
}

/// handle_replace(handle, rights, *out) — a new handle (same object, the
/// given rights or SAME_RIGHTS) replaces the old one, which is closed even
/// on failure
pub fn sys_handle_replace(args: SyscallArgs) -> SyscallRet {
    let (h, want, out) = (args.arg_u32(0), args.arg_u32(1), args.arg(2));
    ret((|| {
        user::check(out, 4, true)?;
        let (obj, rights) = take(h)?;
        let new = if want == Rights::SAME_RIGHTS {
            rights.0
        } else if want & !rights.0 != 0 {
            return Err(RxStatus::ERR_INVALID_ARGS);
        } else {
            want
        };
        let v = install(obj, new)?;
        user::write_u32(out, v)?;
        Ok(0)
    })())
}


/// exception_entry(entry): where this process's faults go from now on
/// (0: they end it). The C library sets it up for sigaction (W6,
/// 2026-12-08; docs/SYSCALL.md "Exceptions")
pub fn sys_exception_entry(args: SyscallArgs) -> SyscallRet {
    let entry = args.arg(0) as u64;
    ret((|| {
        if entry >= crate::arch::mmu::USER_TOP {
            return Err(RxStatus::ERR_INVALID_ARGS);
        }
        current_process()?.exc_entry.store(entry, core::sync::atomic::Ordering::Relaxed);
        Ok(0)
    })())
}


// ---------------------------------------------------------------------
// POSIX signals (SV2b, 2026-12-08; docs/SYSCALL.md "Signals")
//
// The kernel keeps, per process, the signals with a handler and those
// ignored (the C library tells it: signal_config), and the signals sent
// and not taken; per thread, the ones it blocks. A signal sent
// (process_signal) that nobody handles takes its default action here:
// ignored (SIGCHLD, SIGCONT, SIGURG, SIGWINCH) or the process ends with
// RETCODE_SIGNAL - N, unless every thread blocks it (then it waits:
// sigwait). SIGSTOP stops the process, and so do SIGTSTP, SIGTTIN and
// SIGTTOU unless handled or ignored; SIGCONT lets it go on (and is then
// handled or ignored as any other). Job control, 2026-12-23: the shell's
// Ctrl+Z, fg and bg. One with a handler waits in the process and raises
// SIGNAL_PENDING on every thread that does not block it; the C library
// waits on its thread's handle beside what it waits for (poll, epoll,
// sigsuspend, sleeps...) and the first thread to take it (signal_take)
// runs the handler.
// ---------------------------------------------------------------------

/// Return code of a process ended by signal N: RETCODE_SIGNAL - N
pub const RETCODE_SIGNAL: i64 = -2048;
const SIGKILL: u32 = 9;
const SIGCONT: u32 = 18;
const SIGSTOP: u32 = 19;
/// SIGTSTP, SIGTTIN, SIGTTOU: stop unless handled or ignored
const DEFAULT_STOP: u64 = sbit(20) | sbit(21) | sbit(22);
const fn sbit(n: u32) -> u64 {
    1u64 << (n - 1)
}
/// SIGCHLD, SIGCONT, SIGURG, SIGWINCH: ignored unless handled
const DEFAULT_IGNORE: u64 = sbit(17) | sbit(18) | sbit(23) | sbit(28);

/// SIGNAL_PENDING on the process and its threads, as what waits says
fn sig_refresh(p: &Arc<Process>) {
    use core::sync::atomic::Ordering::Acquire;
    use crate::kobj::signals::SIGNAL_PENDING;
    let pend = p.sig_pending.load(Acquire);
    for t in threads_of(p) {
        let mine = (pend | t.sig_pending.load(Acquire)) & !t.sig_mask.load(Acquire);
        if mine != 0 {
            t.signals.update(0, SIGNAL_PENDING);
        } else {
            t.signals.update(SIGNAL_PENDING, 0);
        }
    }
    if pend != 0 {
        p.signals.update(0, SIGNAL_PENDING);
    } else {
        p.signals.update(SIGNAL_PENDING, 0);
    }
}

/// Send signal `n` (1..=64) to a process, or to one thread of it
pub fn send_signal(p: &Arc<Process>, thread: Option<&Arc<Thread>>, n: u32) {
    use core::sync::atomic::Ordering::{AcqRel, Acquire};
    let bit = sbit(n);
    if n == SIGKILL {
        run::kill_process(p.clone(), RETCODE_SIGNAL - n as i64);
        return;
    }
    if n == SIGSTOP {
        run::stop_process(p);
        return;
    }
    if n == SIGCONT {
        run::continue_process(p);
    }
    if p.sig_ignored.load(Acquire) & bit != 0 {
        return;
    }
    if p.sig_handled.load(Acquire) & bit == 0 {
        if DEFAULT_IGNORE & bit != 0 {
            return;
        }
        if DEFAULT_STOP & bit != 0 {
            run::stop_process(p);
            return;
        }
        let threads = threads_of(p);
        let blocked_by_all = !threads.is_empty() && match thread {
            Some(t) => t.sig_mask.load(Acquire) & bit != 0,
            None => threads.iter().all(|t| t.sig_mask.load(Acquire) & bit != 0),
        };
        if !blocked_by_all {
            run::kill_process(p.clone(), RETCODE_SIGNAL - n as i64);
            return;
        }
    }
    match thread {
        Some(t) => t.sig_pending.fetch_or(bit, AcqRel),
        None => p.sig_pending.fetch_or(bit, AcqRel),
    };
    sig_refresh(p);
}

/// signal_config(handled, ignored): the signals this process handles and
/// ignores (the C library's sigaction)
pub fn sys_signal_config(args: SyscallArgs) -> SyscallRet {
    use core::sync::atomic::Ordering::Release;
    let (handled, ignored) = (args.arg(0) as u64, args.arg(1) as u64);
    ret((|| {
        let p = current_process()?;
        p.sig_handled.store(handled & !ignored, Release);
        p.sig_ignored.store(ignored, Release);
        Ok(0)
    })())
}

/// signal_mask(mask, *old, thread): the signals the calling thread (or
/// `thread`, a thread of this process not started yet: pthread_create
/// gives it its creator's) blocks from now on (SIGKILL and SIGSTOP never);
/// the previous set in *old (if not 0)
pub fn sys_signal_mask(args: SyscallArgs) -> SyscallRet {
    use core::sync::atomic::Ordering::AcqRel;
    let (mask, old, th) = (args.arg(0) as u64, args.arg(1), args.arg_u32(2));
    ret((|| {
        if old != 0 {
            user::check(old, 8, true)?;
        }
        let t = if th == 0 {
            run::current_thread().ok_or(RxStatus::ERR_BAD_STATE)?.1
        } else {
            match lookup(th, 0)?.0 {
                KObject::Thread(t) if Arc::ptr_eq(&t.process, &current_process()?) => t,
                KObject::Thread(_) => return Err(RxStatus::ERR_ACCESS_DENIED),
                _ => return Err(RxStatus::ERR_WRONG_TYPE),
            }
        };
        let was = t.sig_mask.swap(mask & !(sbit(SIGKILL) | sbit(SIGSTOP)), AcqRel);
        if old != 0 {
            user::write_u64(old, was)?;
        }
        sig_refresh(&t.process);
        Ok(0)
    })())
}

/// process_signal(handle, n): send signal n (1..=64) to a process (or a
/// thread: to it alone). Rights and users as task_kill. SIGSTOP and
/// SIGCONT act on the whole process even when sent to a thread
pub fn sys_process_signal(args: SyscallArgs) -> SyscallRet {
    let (h, n) = (args.arg_u32(0), args.arg_u32(1));
    ret((|| {
        if n == 0 || n > 64 {
            return Err(RxStatus::ERR_INVALID_ARGS);
        }
        let (obj, rights) = lookup(h, 0)?;
        let (p, t) = match obj {
            KObject::Process(p) => (p, None),
            KObject::Thread(t) => (t.process.clone(), Some(t)),
            _ => return Err(RxStatus::ERR_WRONG_TYPE),
        };
        if !rights.has(Rights::DESTROY) || !may_manage(&p) {
            return Err(RxStatus::ERR_ACCESS_DENIED);
        }
        if p.state() == task::ProcState::Dead {
            return Err(RxStatus::ERR_BAD_STATE);
        }
        send_signal(&p, t.as_ref(), n);
        Ok(0)
    })())
}

/// signal_take(mask, flags, *out): take the waiting signals in `mask`
/// that the calling thread does not block (flags & 1: blocked ones too,
/// for sigwait; flags & 2: only the lowest of them), sent to it or to its
/// process; written to *out
pub fn sys_signal_take(args: SyscallArgs) -> SyscallRet {
    use core::sync::atomic::Ordering::{AcqRel, Acquire};
    let (mask, flags, out) = (args.arg(0) as u64, args.arg_u32(1), args.arg(2));
    ret((|| {
        if flags & !3 != 0 {
            return Err(RxStatus::ERR_INVALID_ARGS);
        }
        user::check(out, 8, true)?;
        let (_, t) = run::current_thread().ok_or(RxStatus::ERR_BAD_STATE)?;
        let p = t.process.clone();
        let mut want = mask & if flags & 1 != 0 { !0 } else { !t.sig_mask.load(Acquire) };
        if flags & 2 != 0 {
            let have = (t.sig_pending.load(Acquire) | p.sig_pending.load(Acquire)) & want;
            want = have & have.wrapping_neg();
        }
        let a = t.sig_pending.fetch_and(!want, AcqRel) & want;
        let b = p.sig_pending.fetch_and(!want, AcqRel) & want;
        sig_refresh(&p);
        user::write_u64(out, a | b)?;
        Ok(0)
    })())
}

/// process_exec(other, boot) and its new registers: exec in place (SV2b,
/// 2026-12-08; docs/SYSCALL.md "process_exec"). `other` is a process made
/// with process_create and never started, the new program loaded into its
/// address space (the C library's loader, as for spawn); `boot` a channel
/// end with its processargs message. The calling process's other threads
/// end; its address space and `other`'s are exchanged (so it keeps its id,
/// its parent, its job, credentials and signal mask), `other` ends with
/// the old program's memory; every handle of this process is closed but
/// `boot`, which keeps a new value, returned; the fault handler and the
/// signal handlers go (ignored signals stay), the thread pointer is 0,
/// the name becomes `other`'s. The int 0x80 entry then starts the thread
/// at the entry point.
pub fn exec_into(other_h: u32, boot_h: u32) -> Result<u32, RxStatus> {
    use core::sync::atomic::Ordering::Relaxed;
    let (_, me) = run::current_thread().ok_or(RxStatus::ERR_BAD_STATE)?;
    let p = me.process.clone();
    let (obj, rights) = lookup(other_h, 0)?;
    let KObject::Process(o) = obj else { return Err(RxStatus::ERR_WRONG_TYPE) };
    if !rights.has(Rights::DESTROY) || Arc::ptr_eq(&o, &p) || !may_manage(&o) {
        return Err(RxStatus::ERR_ACCESS_DENIED);
    }
    if o.state() != task::ProcState::Initial {
        return Err(RxStatus::ERR_BAD_STATE);
    }
    match lookup(boot_h, 0)?.0 {
        KObject::Channel(_) => {}
        _ => return Err(RxStatus::ERR_WRONG_TYPE),
    }
    // The other threads end first (POSIX); 5 s at most
    for t in threads_of(&p) {
        if !Arc::ptr_eq(&t, &me) {
            kill_thread(t);
        }
    }
    let until = crate::kobj::now_ns() + 5_000_000_000;
    while p.thread_ids().len() > 1 {
        if crate::kobj::now_ns() > until {
            return Err(RxStatus::ERR_TIMED_OUT);
        }
        run::block_current(crate::kobj::now_ns() + 1_000_000);
    }
    p.aspace.swap_with(&o.aspace)?;
    p.exc_entry.store(0, Relaxed);
    p.sig_handled.store(0, Relaxed);
    me.fs_base.store(0, Relaxed);
    run::set_fs_base(0);
    p.set_name(&o.name());
    // Every handle but boot's
    let (boot, brights) = take(boot_h)?;
    let old = p.handles.lock().take_all();
    let v = install(boot, brights.0);
    drop(old);
    // The old program's memory goes with `other`
    let _ = o.begin_kill(task::RETCODE_KILLED);
    drop(o.finalize());
    v
}
