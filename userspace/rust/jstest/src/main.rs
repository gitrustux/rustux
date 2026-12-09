// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! jstest: SpiderMonkey, Servo's JavaScript engine, on Rustux through the
//! mozjs crate (2026-12-07, W4d). SpiderMonkey 153 with its JIT (W6,
//! 2026-12-08: code written into memory made executable). Each script
//! returns true when the engine got it right; then a little speed and
//! garbage-collector work, WebAssembly (its traps through the C library's
//! signals), and an error reported as an error.

use std::ptr;
use std::time::Instant;

use mozjs::jsapi::OnNewGlobalHookOption;
use mozjs::jsval::UndefinedValue;
use mozjs::rooted;
use mozjs::rust::evaluate_script;
use mozjs::rust::wrappers2::*;
use mozjs::rust::CompileOptionsWrapper;
use mozjs::rust::SIMPLE_GLOBAL_CLASS;
use mozjs::rust::{JSEngine, RealmOptions, Runtime};

static mut FAILED: u32 = 0;

fn check(ok: bool, what: &str) {
    println!("  {} {}", if ok { "ok  " } else { "FAIL" }, what);
    if !ok {
        unsafe { FAILED += 1 };
    }
}

const SCRIPTS: &[(&str, &str)] = &[
    ("arithmetic and numbers", "40 + 2 === 42 && 0.1 + 0.2 !== 0.3 && Math.round(Math.PI * 100) === 314 && (2 ** 53) + 1 === 2 ** 53"),
    ("strings and template literals", "let n = 'Rustica'; `${n} on ${'Rustux'.toUpperCase()}` === 'Rustica on RUSTUX' && n.padStart(9, '*') === '**Rustica' && 'a,b,c'.split(',').length === 3"),
    ("Unicode strings", "'été'.length === 3 && '\u{1F98A}'.length === 2 && [...'\u{1F98A}x'].length === 2 && 'Straße'.toUpperCase() === 'STRASSE'"),
    ("JSON", "let o = JSON.parse('{\"a\":[1,2,{\"b\":null}],\"c\":\"d\"}'); o.a[2].b === null && JSON.stringify(o) === '{\"a\":[1,2,{\"b\":null}],\"c\":\"d\"}'"),
    ("regular expressions", "/(\\d+)-(\\d+)/.exec('call 555-1234')[2] === '1234' && 'a1b22c333'.replace(/\\d+/g, m => m.length) === 'a1b2c3' && /(?<y>\\d{4})/.exec('in 2026').groups.y === '2026'"),
    ("closures and arrow functions", "const mk = () => { let c = 0; return () => ++c; }; const f = mk(); f(); f(); f() === 3"),
    ("classes, getters, private fields", "class A { #x = 1; get x() { return this.#x; } static s() { return 'S'; } } class B extends A { constructor() { super(); this.y = 2; } } const b = new B(); b.x + b.y === 3 && B.s() === 'S' && b instanceof A"),
    ("destructuring, spread, optional chaining", "const {a, ...rest} = {a: 1, b: 2, c: 3}; const [x, , z] = [1, 2, 3]; a + Object.keys(rest).length + x + z === 7 && ({}).q?.r === undefined && (null ?? 'd') === 'd'"),
    ("Map, Set, WeakMap, Symbol", "const m = new Map([[1, 'a']]); const s = new Set([1, 1, 2]); const w = new WeakMap(); const k = {}; w.set(k, 5); const sym = Symbol('t'); m.get(1) === 'a' && s.size === 2 && w.get(k) === 5 && sym.description === 't'"),
    ("generators and iterators", "function* g() { yield 1; yield 2; yield 3; } [...g()].reduce((p, c) => p + c, 0) === 6"),
    ("ArrayBuffer and Uint8Array", "const b = new ArrayBuffer(8); const u = new Uint8Array(b); u[0] = 255; u.length === 8 && u[0] === 255 && b.byteLength === 8"),
    ("DataView with float64", "const v = new DataView(new ArrayBuffer(8)); v.setFloat64(0, 1.5); v.getFloat64(0) === 1.5"),
    ("Float32Array.map", "new Float32Array([1, 2]).map(x => x * 2)[1] === 4"),
    ("BigInt", "2n ** 64n === 18446744073709551616n && (10n ** 20n).toString() === '100000000000000000000'"),
    ("Date and Intl-less dates", "const d = new Date(Date.UTC(2026, 11, 7, 12, 0, 0)); d.getUTCFullYear() === 2026 && d.toISOString() === '2026-12-07T12:00:00.000Z'"),
    ("Array.prototype.at, findLast", "const a = [3, 1, 2]; a.at(-1) === 2 && a.findLast(x => x > 1) === 2"),
    ("Array.prototype.flat", "[[1, [2]], 3].flat(2).length === 3"),
    ("Array.prototype.toSorted (ES2023)", "const a = [3, 1, 2]; a.toSorted().join() === '1,2,3' && a.join() === '3,1,2'"),
    ("exceptions", "let r = 0; try { null.x; } catch (e) { r = e instanceof TypeError ? 1 : 2; } finally { r += 10; } r === 11"),
    ("Proxy and Reflect", "const p = new Proxy({}, { get: (t, k) => k === 'answer' ? 42 : undefined }); p.answer === 42 && Reflect.ownKeys({a: 1, [Symbol.iterator]: 2}).length === 2"),
    ("eval and Function", "eval('1 + 2') === 3 && new Function('a', 'b', 'return a * b')(6, 7) === 42"),
    ("Math, sorting numbers", "[10, 9, 1, 100].sort((a, b) => a - b).join() === '1,9,10,100' && Math.hypot(3, 4) === 5 && Math.cbrt(27) === 3 && Number.isInteger(5.0)"),
];

fn main() {
    println!("jstest: SpiderMonkey (mozjs) on Rustux");
    let t0 = Instant::now();
    let engine = JSEngine::init();
    check(engine.is_ok(), "the engine starts (JS_Init)");
    let Ok(engine) = engine else { return };
    let mut rt = Runtime::new(engine.handle());
    println!("  (started in {} ms)", t0.elapsed().as_millis());
    let options = RealmOptions::default();
    rooted!(&in(rt.cx()) let global = unsafe {
        JS_NewGlobalObject(rt.cx(), &SIMPLE_GLOBAL_CLASS, ptr::null_mut(),
                           OnNewGlobalHookOption::FireOnNewGlobalHook, &*options)
    });
    check(!global.get().is_null(), "a global object");

    let mut eval = |rt: &mut Runtime, src: &str| -> Option<mozjs::jsapi::Value> {
        rooted!(&in(rt.cx()) let mut rval = UndefinedValue());
        let options = CompileOptionsWrapper::new(rt.cx_no_gc(), c"jstest.js".to_owned(), 1);
        evaluate_script(rt.cx(), global.handle(), src, rval.handle_mut(), options).ok().map(|_| rval.get())
    };

    for (name, src) in SCRIPTS {
        // (each in a block of its own: the scripts share one global, where
        // two top-level `const a` would be a redeclaration)
        let v = eval(&mut rt, &format!("{{ {src} }}"));
        check(matches!(v, Some(v) if v.is_boolean() && v.to_boolean()), name);
    }

    // A little work
    let t = Instant::now();
    let v = eval(&mut rt, "function fib(n) { return n < 2 ? n : fib(n - 1) + fib(n - 2); } fib(25)");
    let ms = t.elapsed().as_millis();
    check(matches!(v, Some(v) if v.is_int32() && v.to_int32() == 75025), &format!("fib(25) = 75025 ({ms} ms)"));

    // The JIT: a hot loop compiled (the interpreter alone took seconds)
    let t = Instant::now();
    let v = eval(&mut rt, "let s = 0; for (let i = 0; i < 20000000; i++) { s = (s + i * 3) % 1000003; } s");
    let ms = t.elapsed().as_millis();
    check(matches!(v, Some(v) if v.is_int32()) && ms < 4000, &format!("a hot loop of 20 million rounds, compiled ({ms} ms)"));

    // WebAssembly: compiled and run; its traps (an unreachable, a load
    // past its memory) are signals SpiderMonkey's handler turns into errors
    let wasm = [
        ("WebAssembly is there", "typeof WebAssembly === 'object'"),
        ("a WebAssembly module adds (compiled, instantiated, called)",
         "const m = new WebAssembly.Module(new Uint8Array([0,97,115,109,1,0,0,0,1,7,1,96,2,127,127,1,127,3,2,1,0,7,7,1,3,97,100,100,0,0,10,9,1,7,0,32,0,32,1,106,11])); new WebAssembly.Instance(m).exports.add(20, 22) === 42"),
        ("a WebAssembly trap (unreachable) is a RuntimeError",
         "const m = new WebAssembly.Module(new Uint8Array([0,97,115,109,1,0,0,0,1,4,1,96,0,0,3,2,1,0,7,8,1,4,116,114,97,112,0,0,10,5,1,3,0,0,11])); let e = null; try { new WebAssembly.Instance(m).exports.trap(); } catch (x) { e = x; } e instanceof WebAssembly.RuntimeError"),
        ("a load past a WebAssembly memory is a RuntimeError; inside it reads",
         "const m = new WebAssembly.Module(new Uint8Array([0,97,115,109,1,0,0,0,1,6,1,96,1,127,1,127,3,2,1,0,5,3,1,0,1,7,8,1,4,108,111,97,100,0,0,10,9,1,7,0,32,0,40,2,0,11])); const f = new WebAssembly.Instance(m).exports.load; let e = null; try { f(65536); } catch (x) { e = x; } f(0) === 0 && e instanceof WebAssembly.RuntimeError"),
    ];
    for (name, src) in wasm {
        let v = eval(&mut rt, &format!("{{ {src} }}"));
        unsafe { JS_ClearPendingException(rt.cx()) };
        check(matches!(v, Some(v) if v.is_boolean() && v.to_boolean()), name);
    }

    // The garbage collector: a million short-lived objects, then a big one kept
    let t = Instant::now();
    let v = eval(&mut rt, "let keep = []; for (let i = 0; i < 1000000; i++) { const o = {i, s: 'x' + i}; if (i % 1000 === 0) keep.push(o); } keep.length === 1000 && keep[999].s === 'x999000'");
    let ms = t.elapsed().as_millis();
    check(matches!(v, Some(v) if v.is_boolean() && v.to_boolean()), &format!("a million objects allocated and collected ({ms} ms)"));

    // Errors are errors, and the engine goes on after one
    check(eval(&mut rt, "throw new Error('expected')").is_none(), "a thrown error is reported as a failure");
    check(eval(&mut rt, "this is not javascript").is_none(), "a syntax error is reported as a failure");
    unsafe { JS_ClearPendingException(rt.cx()) };
    let v = eval(&mut rt, "6 * 7");
    check(matches!(v, Some(v) if v.is_int32() && v.to_int32() == 42), "the engine goes on after errors");

    let failed = unsafe { FAILED };
    println!("jstest: {}", if failed == 0 { "all checks passed" } else { "some checks FAILED" });
    std::process::exit(if failed == 0 { 0 } else { 1 });
}
