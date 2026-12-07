// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! iotest: tokio on Rustux (2026-12-07, W4c). tokio's I/O driver is mio,
//! which is epoll and an eventfd waker on Linux's interface: the C
//! library's epoll.c. Servo's networking (hyper on tokio) needs exactly
//! this. Checks: a current-thread and a multi-thread runtime, timers,
//! an echo server with 64 clients at once, a task woken from another
//! thread, channels, a time-out, and a connection refused.

use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

static mut FAILED: u32 = 0;

fn check(ok: bool, what: &str) {
    println!("  {} {}", if ok { "ok  " } else { "FAIL" }, what);
    if !ok {
        unsafe { FAILED += 1 };
    }
}

async fn echo_server(l: TcpListener) {
    loop {
        let Ok((mut s, _)) = l.accept().await else { return };
        tokio::spawn(async move {
            let mut buf = vec![0u8; 4096];
            loop {
                match s.read(&mut buf).await {
                    Ok(0) | Err(_) => return,
                    Ok(n) => {
                        if s.write_all(&buf[..n]).await.is_err() {
                            return;
                        }
                    }
                }
            }
        });
    }
}

async fn client(port: u16, i: usize) -> bool {
    let Ok(mut s) = TcpStream::connect(("127.0.0.1", port)).await else { return false };
    let msg: Vec<u8> = (0..20000).map(|k| ((k + i) % 251) as u8).collect();
    let (mut r, mut w) = s.split();
    let send = async { w.write_all(&msg).await.is_ok() };
    let recv = async {
        let mut got = vec![0u8; msg.len()];
        r.read_exact(&mut got).await.is_ok() && got == msg
    };
    let (a, b) = tokio::join!(send, recv);
    a && b
}

fn main() {
    println!("iotest: tokio (mio, epoll, eventfd)");

    // 1. a current-thread runtime: timers
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build();
    check(rt.is_ok(), "a current-thread runtime starts (epoll_create1, eventfd)");
    if let Ok(rt) = rt {
        let t0 = Instant::now();
        rt.block_on(async { tokio::time::sleep(Duration::from_millis(200)).await });
        let e = t0.elapsed();
        check(e >= Duration::from_millis(190) && e < Duration::from_millis(1500), "tokio::time::sleep(200 ms) sleeps about 200 ms");
        let r = rt.block_on(async { tokio::time::timeout(Duration::from_millis(100), std::future::pending::<()>()).await });
        check(r.is_err(), "a time-out ends a future that never finishes");
    }

    // 2. a multi-thread runtime: sockets
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(4).enable_all().build().expect("runtime");
    rt.block_on(async {
        let l = TcpListener::bind(("127.0.0.1", 0)).await;
        check(l.is_ok(), "a TCP listener on 127.0.0.1");
        let Ok(l) = l else { return };
        let port = l.local_addr().map(|a| a.port()).unwrap_or(0);
        tokio::spawn(echo_server(l));
        check(client(port, 0).await, "one client: 20 000 bytes echoed back intact");
        let t0 = Instant::now();
        let mut tasks = Vec::new();
        for i in 0..64 {
            tasks.push(tokio::spawn(client(port, i)));
        }
        let mut ok = 0;
        for t in tasks {
            if t.await.unwrap_or(false) {
                ok += 1;
            }
        }
        check(ok == 64, &format!("64 clients at once on 4 worker threads: {ok} of 64 echoed intact ({} ms)", t0.elapsed().as_millis()));

        // a task woken from a plain thread (mio's waker: the eventfd)
        let (tx, rx) = tokio::sync::oneshot::channel::<u32>();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            let _ = tx.send(42);
        });
        check(matches!(tokio::time::timeout(Duration::from_secs(5), rx).await, Ok(Ok(42))), "a task woken by another thread's send");

        // an mpsc channel between tasks
        let (tx, mut rx) = tokio::sync::mpsc::channel::<u32>(8);
        tokio::spawn(async move {
            for i in 0..100 {
                if tx.send(i).await.is_err() {
                    return;
                }
            }
        });
        let mut sum = 0;
        while let Some(v) = rx.recv().await {
            sum += v;
        }
        check(sum == 4950, "an mpsc channel carries 100 values between tasks");

        // nothing listening
        let r = tokio::time::timeout(Duration::from_secs(5), TcpStream::connect(("127.0.0.1", 9))).await;
        check(matches!(r, Ok(Err(_))), "a connection to a closed port is refused (not left hanging)");
    });

    let failed = unsafe { FAILED };
    println!("iotest: {}", if failed == 0 { "all checks passed" } else { "some checks FAILED" });
    std::process::exit(if failed == 0 { 0 } else { 1 });
}
