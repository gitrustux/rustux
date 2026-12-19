// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! servotest: Servo on Rustux (2026-12-07, W4). A page is loaded, styled,
//! laid out, scripted and drawn by WebRender on SWGL (software OpenGL),
//! with no window and no GPU; its picture is checked pixel by pixel and
//! saved as a PNG.
//!
//!   servotest                 the built-in checks
//!   servotest URL [OUT.png]   load URL and save what it looks like

// (the browser's: one copy; copy_frame is the browser's alone)
#[allow(dead_code)]
#[path = "../../browser/src/swgl_context.rs"]
mod swgl_context;
#[path = "../../browser/src/media.rs"]
mod media;

/// (the media backend's messages)
fn say(s: &str) {
    eprintln!("{s}");
}

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use dpi::PhysicalSize;
use servo::{
    EventLoopWaker, JSValue, LoadStatus, RenderingContext, RgbaImage, Servo, ServoBuilder, WebView, WebViewBuilder,
    WebViewDelegate,
};
use swgl_context::SwglRenderingContext;

static mut FAILED: u32 = 0;

fn check(ok: bool, what: &str) {
    println!("  {} {}", if ok { "ok  " } else { "FAIL" }, what);
    if !ok {
        unsafe { FAILED += 1 };
    }
}

#[derive(Clone)]
struct Waker(Arc<AtomicBool>);
impl EventLoopWaker for Waker {
    fn clone_box(&self) -> Box<dyn EventLoopWaker> {
        Box::new(self.clone())
    }
    fn wake(&self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

#[derive(Default)]
struct Delegate {
    frames: Cell<u32>,
    loaded: Cell<bool>,
    console: RefCell<Vec<String>>,
}

impl WebViewDelegate for Delegate {
    fn notify_new_frame_ready(&self, webview: WebView) {
        self.frames.set(self.frames.get() + 1);
        webview.paint();
    }
    fn notify_load_status_changed(&self, _webview: WebView, status: LoadStatus) {
        if matches!(status, LoadStatus::Complete | LoadStatus::Stopped) {
            self.loaded.set(true);
        }
    }
    fn show_console_message(&self, webview: WebView, _level: servo::ConsoleLogLevel, message: String) {
        // (Media Source Extensions, as in the browser)
        if let Some(reply) = media::mse_message(&message) {
            if !reply.is_empty() {
                webview.evaluate_javascript(reply, |_| {});
            }
            return;
        }
        self.console.borrow_mut().push(message);
    }
}

struct Test {
    servo: Servo,
    ctx: Rc<SwglRenderingContext>,
    /// What goes into every page (the browser's MSE)
    ucm: Rc<servo::UserContentManager>,
}

impl Test {
    fn spin_until(&self, limit: Duration, mut done: impl FnMut() -> bool) -> bool {
        let t = Instant::now();
        while !done() {
            if t.elapsed() > limit {
                return false;
            }
            self.servo.spin_event_loop();
            std::thread::sleep(Duration::from_millis(2));
        }
        true
    }

    fn load(&self, url: &str) -> (WebView, Rc<Delegate>, bool) {
        self.load_in(url, self.ctx.clone())
    }

    /// (in a rendering context of its own: what it draws is its own, as
    /// the browser's tabs)
    fn load_in(&self, url: &str, ctx: Rc<SwglRenderingContext>) -> (WebView, Rc<Delegate>, bool) {
        let delegate = Rc::new(Delegate::default());
        let webview = WebViewBuilder::new(&self.servo, ctx)
            .user_content_manager(self.ucm.clone())
            .delegate(delegate.clone())
            .url(url::Url::parse(url).expect("a URL"))
            .build();
        let d = delegate.clone();
        let ok = self.spin_until(Duration::from_secs(60), || d.loaded.get());
        (webview, delegate, ok)
    }

    fn eval(&self, webview: &WebView, script: &str) -> Option<JSValue> {
        let out = Rc::new(RefCell::new(None));
        let o = out.clone();
        webview.evaluate_javascript(script, move |r| *o.borrow_mut() = Some(r));
        self.spin_until(Duration::from_secs(20), || out.borrow().is_some());
        let r = out.borrow_mut().take();
        r.and_then(|r| r.ok())
    }

    fn screenshot(&self, webview: &WebView) -> Option<RgbaImage> {
        let out = Rc::new(RefCell::new(None));
        let o = out.clone();
        webview.take_screenshot(None, move |r| *o.borrow_mut() = Some(r));
        self.spin_until(Duration::from_secs(30), || out.borrow().is_some());
        let r = out.borrow_mut().take();
        r.and_then(|r| r.ok())
    }
}

const PAGE: &str = r#"<!DOCTYPE html>
<html><head><title>Rustica on Servo</title><style>
  html, body { margin: 0; background: #ffffff; font: 20px sans-serif; }
  #red { position: absolute; left: 20px; top: 20px; width: 100px; height: 60px; background: rgb(255, 0, 0); }
  .row { position: absolute; left: 20px; top: 120px; display: flex; gap: 10px; }
  .row div { width: 50px; height: 50px; }
  .a { background: rgb(0, 128, 0); } .b { background: rgb(0, 0, 255); } .c { background: rgb(255, 165, 0); border-radius: 25px; }
  #grad { position: absolute; left: 300px; top: 20px; width: 200px; height: 40px; background: linear-gradient(to right, #000, #fff); }
  #text { position: absolute; left: 20px; top: 200px; color: #000; }
  #js { position: absolute; left: 300px; top: 120px; width: 60px; height: 60px; background: rgb(0, 0, 0); }
  #hlist { position: absolute; left: 380px; top: 200px; width: 240px; margin: 0; padding: 0; font: 14px sans-serif; }
  #hlist li { display: inline; white-space: nowrap; }
  #hlist li:after { content: " · "; }
  #icon { position: absolute; left: 500px; top: 120px; width: 60px; height: 60px; background-color: rgb(0, 0, 0);
          mask-image: url("data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' width='20' height='20'%3E%3Crect x='8' y='8' width='4' height='4'/%3E%3C/svg%3E");
          mask-size: 60px 60px; mask-repeat: no-repeat; }
</style></head><body>
  <div id="red"></div>
  <div class="row"><div class="a"></div><div class="b"></div><div class="c"></div></div>
  <div id="grad"></div>
  <p id="text">Rustica runs Servo</p>
  <div id="js"></div>
  <div id="icon"></div>
  <ul id="hlist"><li><a>Asturianu</a></li> <li><a>Bosanski</a></li> <li><a>Frysk</a></li> <li><a>Gaeilge</a></li> <li><a>Galego</a></li> <li><a>Hrvatski</a></li></ul>
  <script>
    document.getElementById('js').style.background = 'rgb(128, 0, 128)';
    document.title = document.title + ' ok';
    console.log('script ran: ' + [1, 2, 3].map(x => x * 2).join());
  </script>
</body></html>"#;

fn pixel(img: &RgbaImage, x: u32, y: u32) -> (u8, u8, u8) {
    let p = img.get_pixel(x, y);
    (p[0], p[1], p[2])
}

fn near(a: (u8, u8, u8), b: (u8, u8, u8)) -> bool {
    (a.0 as i32 - b.0 as i32).abs() <= 8 && (a.1 as i32 - b.1 as i32).abs() <= 8 && (a.2 as i32 - b.2 as i32).abs() <= 8
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    println!("servotest: Servo {} on Rustux (WebRender on SWGL)", env!("CARGO_PKG_VERSION"));
    let t0 = Instant::now();
    let ctx = Rc::new(SwglRenderingContext::new(PhysicalSize::new(640, 400)));
    let _ = ctx.make_current();
    let mut prefs = servo::Preferences::default();
    prefs.network_http_proxy_uri = String::new();
    prefs.network_https_proxy_uri = String::new();
    // CSS masks parsed (drawn as backgrounds: ports/servo), as the browser
    stylo_static_prefs::set_pref!("layout.css.masking.enabled", true);
    // Video and audio: the browser's media backend
    media::install();
    let servo = ServoBuilder::default()
        .preferences(prefs)
        .event_loop_waker(Box::new(Waker(Arc::new(AtomicBool::new(false)))))
        .build();
    let ucm = Rc::new(servo::UserContentManager::new(&servo));
    ucm.add_script(Rc::new(servo::UserScript::new(media::MSE_SHIM.to_string(), None)));
    let test = Test { servo, ctx, ucm };
    println!("  (Servo started in {} ms)", t0.elapsed().as_millis());

    // A URL given: load it and save its picture
    if args.len() > 1 {
        let (webview, delegate, ok) = test.load(&args[1]);
        println!("  loaded: {} ({} frames)", ok, delegate.frames.get());
        let out = args.get(2).cloned().unwrap_or_else(|| "/tmp/servotest.png".into());
        match test.screenshot(&webview) {
            Some(img) => match img.save(&out) {
                Ok(()) => println!("  saved {out}"),
                Err(e) => println!("  could not save {out}: {e}"),
            },
            None => println!("  no picture"),
        }
        return;
    }

    // The built-in page, as a data: URL
    let url = format!("data:text/html;charset=utf-8,{}", url_escape(PAGE));
    let t = Instant::now();
    let (webview, delegate, ok) = test.load(&url);
    check(ok, &format!("a page loads ({} ms)", t.elapsed().as_millis()));
    let title = test.eval(&webview, "document.title");
    check(matches!(&title, Some(JSValue::String(s)) if s == "Rustica on Servo ok"), &format!("its script ran (title {:?})", title));
    let w = test.eval(&webview, "document.getElementById('red').getBoundingClientRect().width");
    check(matches!(w, Some(JSValue::Number(n)) if n == 100.0), "layout: a box is 100 px wide");
    let flex = test.eval(&webview, "document.querySelector('.b').getBoundingClientRect().left");
    check(matches!(flex, Some(JSValue::Number(n)) if n == 80.0), "layout: flexbox with a gap places the second box at 80 px");
    let sum = test.eval(&webview, "(async () => 21)().then(x => x * 2) && [...'abc'].length + 39");
    check(matches!(sum, Some(JSValue::Number(n)) if n == 42.0), "JavaScript through Servo's script thread");
    check(delegate.console.borrow().iter().any(|m| m.contains("script ran: 2,4,6")), "console.log reaches the embedder");
    // The JIT and WebAssembly (W6): a hot loop compiled; a module run, its
    // trap a RuntimeError (through the C library's signals)
    let t = Instant::now();
    let hot = test.eval(&webview, "(() => { let s = 0; for (let i = 0; i < 20000000; i++) { s = (s + i * 3) % 1000003; } return s; })()");
    let ms = t.elapsed().as_millis();
    check(matches!(hot, Some(JSValue::Number(_))) && ms < 10000, &format!("JavaScript's JIT: a hot loop of 20 million rounds ({ms} ms)"));
    let wasm = test.eval(&webview, "(() => { const add = new WebAssembly.Instance(new WebAssembly.Module(new Uint8Array([0,97,115,109,1,0,0,0,1,7,1,96,2,127,127,1,127,3,2,1,0,7,7,1,3,97,100,100,0,0,10,9,1,7,0,32,0,32,1,106,11]))).exports.add; \
        const trap = new WebAssembly.Instance(new WebAssembly.Module(new Uint8Array([0,97,115,109,1,0,0,0,1,4,1,96,0,0,3,2,1,0,7,8,1,4,116,114,97,112,0,0,10,5,1,3,0,0,11]))).exports.trap; \
        let e = null; try { trap(); } catch (x) { e = x; } return add(20, 22) + (e instanceof WebAssembly.RuntimeError ? 1000 : 0); })()");
    check(matches!(wasm, Some(JSValue::Number(n)) if n == 1042.0), &format!("WebAssembly: a module adds, its trap is a RuntimeError ({wasm:?})"));

    // (Wikipedia's lists of languages: items that do not wrap, the list
    // between them does)
    let h = test.eval(&webview, "document.getElementById('hlist').getBoundingClientRect().height");
    check(matches!(h, Some(JSValue::Number(n)) if n > 30.0), &format!("layout: a list of nowrap items wraps between them (height {h:?})"));

    let t = Instant::now();
    let img = test.screenshot(&webview);
    check(img.is_some(), &format!("WebRender draws on SWGL: a screenshot ({} ms)", t.elapsed().as_millis()));
    if let Some(img) = img {
        check(img.width() == 640 && img.height() == 400, &format!("the picture is 640x400 ({}x{})", img.width(), img.height()));
        check(near(pixel(&img, 600, 380), (255, 255, 255)), "the background is white");
        check(near(pixel(&img, 70, 50), (255, 0, 0)), &format!("the red box is red {:?}", pixel(&img, 70, 50)));
        check(near(pixel(&img, 45, 145), (0, 128, 0)), "flexbox: the first box green");
        check(near(pixel(&img, 105, 145), (0, 0, 255)), "flexbox: the second box blue");
        check(near(pixel(&img, 165, 145), (255, 165, 0)) && near(pixel(&img, 141, 121), (255, 255, 255)),
              "the third box orange, its rounded corner white");
        let (l, _, _) = pixel(&img, 310, 40);
        let (r, _, _) = pixel(&img, 490, 40);
        check(l < 40 && r > 215, &format!("a linear gradient, dark to light ({l} to {r})"));
        check(near(pixel(&img, 330, 150), (128, 0, 128)), "a box the script coloured is purple");
        // (a mask: the icon's picture drawn, not a black square)
        check(near(pixel(&img, 505, 125), (255, 255, 255)) && pixel(&img, 530, 150).0 < 100,
              &format!("a masked icon is its picture, not a black box ({:?} {:?})", pixel(&img, 505, 125), pixel(&img, 530, 150)));
        let dark = (200..235).flat_map(|y| (20..220).map(move |x| (x, y))).filter(|&(x, y)| pixel(&img, x, y).0 < 100).count();
        check(dark > 200, &format!("text is drawn ({dark} dark pixels where it is)"));
        let _ = img.save("/tmp/servotest.png");
        println!("  (the picture: /tmp/servotest.png)");
    }

    // Video (W5): each clip a second red, a second blue, with sound
    for (name, mime, clip) in [
        ("AV1 and Opus in WebM", "video/webm; codecs=\"av01.0.00M.08, opus\"", &include_bytes!("../media/av1-opus.webm")[..]),
        ("H.264 and AAC in MP4", "video/mp4; codecs=\"avc1.64000c, mp4a.40.2\"", &include_bytes!("../media/h264-aac.mp4")[..]),
    ] {
        video_checks(&test, name, mime, clip);
    }
    mse_checks(&test);
    mse_seek_checks(&test);
    let can = test.eval(&webview, "document.createElement('video').canPlayType('video/webm; codecs=\"vp8\"')");
    check(matches!(&can, Some(JSValue::String(s)) if s.is_empty()), &format!("canPlayType: VP8 not ({can:?})"));

    // Panics unwind (Servo catches a page's thread's panic and reports the
    // page crashed): a thread's panic caught, the program going on
    let hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(|_| {}));
    let caught = std::thread::spawn(|| std::panic::catch_unwind(|| panic!("a test panic")).is_err()).join();
    std::panic::set_hook(hook);
    check(matches!(caught, Ok(true)), "a panic unwinds and is caught (Servo's threads catch theirs)");

    let failed = unsafe { FAILED };
    println!("servotest: {}", if failed == 0 { "all checks passed" } else { "some checks FAILED" });
    std::process::exit(if failed == 0 { 0 } else { 1 });
}

/// A clip played in a <video>: its size and length known, its first
/// picture red; played (muted), time goes on and the picture turns blue
fn video_checks(test: &Test, name: &str, mime: &str, clip: &[u8]) {
    let src = format!("data:{};base64,{}", mime.split(';').next().unwrap_or(mime), base64(clip));
    let page = format!(
        "<!DOCTYPE html><html><body style=\"margin:0;background:#fff\"><video id=\"v\" width=\"160\" height=\"120\" preload=\"auto\" src=\"{src}\"></video></body></html>"
    );
    let ctx = Rc::new(SwglRenderingContext::new(PhysicalSize::new(320, 200)));
    let (webview, _d, ok) = test.load_in(&format!("data:text/html;charset=utf-8,{}", url_escape(&page)), ctx);
    let can = test.eval(&webview, &format!("document.getElementById('v').canPlayType('{}')", mime.replace('\'', "")));
    check(ok && matches!(&can, Some(JSValue::String(s)) if s == "probably"), &format!("{name}: canPlayType says probably ({can:?})"));
    playback_checks(test, &webview, name);
}

/// Media Source Extensions (W5b): the clip in DASH's pieces (an init
/// segment and 1 s segments, video and audio apart) appended by the page's
/// script, as YouTube does
fn mse_checks(test: &Test) {
    let name = "MSE (fragmented MP4, H.264 and AAC)";
    let seg = |b: &[u8]| format!("'{}'", base64(b));
    let video = [
        seg(include_bytes!("../media/dash/v-init.mp4")),
        seg(include_bytes!("../media/dash/v-1.m4s")),
        seg(include_bytes!("../media/dash/v-2.m4s")),
    ];
    let audio = [
        seg(include_bytes!("../media/dash/a-init.mp4")),
        seg(include_bytes!("../media/dash/a-1.m4s")),
        seg(include_bytes!("../media/dash/a-2.m4s")),
        seg(include_bytes!("../media/dash/a-3.m4s")),
    ];
    let page = format!(
        r#"<!DOCTYPE html><html><head><title>mse</title></head><body style="margin:0;background:#fff">
<video id="v" width="160" height="120"></video>
<script>
const V = [{}], A = [{}];
const bytes = b => Uint8Array.from(atob(b), c => c.charCodeAt(0));
const append = (sb, list) => new Promise(done => {{
  let i = 0;
  const next = () => {{ if (i == list.length) {{ sb.removeEventListener('updateend', next); done(); return; }} sb.appendBuffer(bytes(list[i++])); }};
  sb.addEventListener('updateend', next);
  next();
}});
const v = document.getElementById('v');
const ms = new MediaSource();
v.src = URL.createObjectURL(ms);
ms.addEventListener('sourceopen', async () => {{
  ms.duration = 2;
  const vb = ms.addSourceBuffer('video/mp4; codecs="avc1.64000c"');
  const ab = ms.addSourceBuffer('audio/mp4; codecs="mp4a.40.2"');
  await append(vb, V);
  await append(ab, A);
  ms.endOfStream();
  document.title = 'appended ' + vb.buffered.length + ' ' + vb.buffered.start(0).toFixed(1) + '-' + vb.buffered.end(0).toFixed(1);
}});
</script></body></html>"#,
        video.join(","),
        audio.join(",")
    );
    let ctx = Rc::new(SwglRenderingContext::new(PhysicalSize::new(320, 200)));
    let (webview, _d, _ok) = test.load_in(&format!("data:text/html;charset=utf-8,{}", url_escape(&page)), ctx);
    let types = test.eval(&webview, "[typeof MediaSource, MediaSource.isTypeSupported('video/mp4; codecs=\"avc1.4d401f\"'), MediaSource.isTypeSupported('video/webm; codecs=\"vp9\"')].join(' ')");
    check(matches!(&types, Some(JSValue::String(s)) if s == "function true false"), &format!("{name}: MediaSource is there, says yes to H.264 and no to VP9 ({types:?})"));
    let mut title = None;
    test.spin_until(Duration::from_secs(30), || {
        title = test.eval(&webview, "document.title");
        matches!(&title, Some(JSValue::String(s)) if s.starts_with("appended"))
    });
    check(matches!(&title, Some(JSValue::String(s)) if s == "appended 1 0.0-2.0"), &format!("{name}: the segments appended, the time held 0 to 2 s ({title:?})"));
    playback_checks(test, &webview, name);
}

/// Seeking with MSE as YouTube does (2026-12-09): 8 s (red, green, then
/// blue from 4 s; 1 s segments), the first 2 s appended; playing, a seek to
/// 4.4 s, whose segments the page appends at 'seeking': video from 4 s,
/// audio from 5 s (the time held in both starts after the place sought: a
/// gap stepped over). The time goes on past 6 s, blue drawn
fn mse_seek_checks(test: &Test) {
    let name = "MSE seek";
    let seg = |b: &[u8]| format!("'{}'", base64(b));
    let v0 = [seg(include_bytes!("../media/dash8/i-0.mp4")), seg(include_bytes!("../media/dash8/s-0-1.m4s")), seg(include_bytes!("../media/dash8/s-0-2.m4s"))];
    let a0 = [seg(include_bytes!("../media/dash8/i-1.mp4")), seg(include_bytes!("../media/dash8/s-1-1.m4s")), seg(include_bytes!("../media/dash8/s-1-2.m4s"))];
    let v1 = [seg(include_bytes!("../media/dash8/s-0-5.m4s")), seg(include_bytes!("../media/dash8/s-0-6.m4s")), seg(include_bytes!("../media/dash8/s-0-7.m4s"))];
    let a1 = [seg(include_bytes!("../media/dash8/s-1-6.m4s")), seg(include_bytes!("../media/dash8/s-1-7.m4s"))];
    let page = format!(
        r#"<!DOCTYPE html><html><head><title>mse</title></head><body style="margin:0;background:#fff">
<video id="v" width="160" height="120"></video>
<script>
const V0 = [{}], A0 = [{}], V1 = [{}], A1 = [{}];
const bytes = b => Uint8Array.from(atob(b), c => c.charCodeAt(0));
const append = (sb, list) => new Promise(done => {{
  let i = 0;
  const next = () => {{ if (i == list.length) {{ sb.removeEventListener('updateend', next); done(); return; }} sb.appendBuffer(bytes(list[i++])); }};
  sb.addEventListener('updateend', next);
  next();
}});
const v = document.getElementById('v');
const ms = new MediaSource();
let vb, ab, log = [];
v.src = URL.createObjectURL(ms);
v.addEventListener('seeking', async () => {{ log.push('seeking'); await append(vb, V1); await append(ab, A1); log.push('appended'); }});
v.addEventListener('seeked', () => log.push('seeked'));
ms.addEventListener('sourceopen', async () => {{
  ms.duration = 8;
  vb = ms.addSourceBuffer('video/mp4; codecs="avc1.64000c"');
  ab = ms.addSourceBuffer('audio/mp4; codecs="mp4a.40.2"');
  await append(vb, V0);
  await append(ab, A0);
  document.title = 'ready';
}});
</script></body></html>"#,
        v0.join(","),
        a0.join(","),
        v1.join(","),
        a1.join(",")
    );
    let ctx = Rc::new(SwglRenderingContext::new(PhysicalSize::new(320, 200)));
    let (webview, _d, _ok) = test.load_in(&format!("data:text/html;charset=utf-8,{}", url_escape(&page)), ctx);
    let ready = test.spin_until(Duration::from_secs(30), || matches!(test.eval(&webview, "document.title"), Some(JSValue::String(s)) if s == "ready"));
    check(ready, &format!("{name}: the first 2 s appended"));
    test.eval(&webview, "(v => { v.muted = true; v.play(); 1 })(document.getElementById('v'))");
    let played = test.spin_until(Duration::from_secs(20), || matches!(test.eval(&webview, "document.getElementById('v').currentTime"), Some(JSValue::Number(n)) if n > 0.5));
    check(played, &format!("{name}: it plays"));
    test.eval(&webview, "document.getElementById('v').currentTime = 4.4");
    let mut at = None;
    let on = test.spin_until(Duration::from_secs(20), || {
        at = test.eval(&webview, "document.getElementById('v').currentTime");
        matches!(at, Some(JSValue::Number(n)) if n > 6.0)
    });
    let log = test.eval(&webview, "log.join(' ') + ' / ' + document.getElementById('v').buffered.start(document.getElementById('v').buffered.length - 1).toFixed(1)");
    check(on, &format!("{name}: after the seek to 4.4 s the time goes on past 6 s ({at:?}; {log:?})"));
    check(matches!(&log, Some(JSValue::String(s)) if s.starts_with("seeking") && s.contains("seeked")), &format!("{name}: seeking and seeked fired ({log:?})"));
    let pic = test.screenshot(&webview).map(|i| pixel(&i, 80, 60));
    check(pic.is_some_and(|p| near(p, (0x10, 0x40, 0xE0)) || (p.2 > 150 && p.0 < 80 && p.1 < 80)), &format!("{name}: the picture after it drawn, blue ({pic:?})"));
}

/// A <video> with the test clip: its size and length known, its first
/// picture red; played (muted), time goes on and the picture turns blue
fn playback_checks(test: &Test, webview: &WebView, name: &str) {
    let webview = webview.clone();
    let mut meta = None;
    test.spin_until(Duration::from_secs(20), || {
        meta = test.eval(&webview, "(v => v.readyState >= 1 ? v.videoWidth + 'x' + v.videoHeight + ' ' + v.duration.toFixed(1) : '')(document.getElementById('v'))");
        matches!(&meta, Some(JSValue::String(s)) if !s.is_empty())
    });
    check(matches!(&meta, Some(JSValue::String(s)) if s == "160x120 2.0"), &format!("{name}: its size and length ({meta:?})"));
    let first = test.screenshot(&webview).map(|i| pixel(&i, 80, 60));
    check(first.is_some_and(|p| near(p, (0xE0, 0x30, 0x10))), &format!("{name}: its first picture drawn ({first:?})"));
    test.eval(&webview, "(v => { v.muted = true; v.play(); 1 })(document.getElementById('v'))");
    let mut at = None;
    let played = test.spin_until(Duration::from_secs(20), || {
        at = test.eval(&webview, "document.getElementById('v').currentTime");
        matches!(at, Some(JSValue::Number(n)) if n > 1.4)
    });
    let later = test.screenshot(&webview).map(|i| pixel(&i, 80, 60));
    check(played, &format!("{name}: it plays, the time goes on ({at:?})"));
    check(later.is_some_and(|p| near(p, (0x10, 0x40, 0xE0))), &format!("{name}: later pictures drawn ({later:?})"));
    let ended = test.spin_until(Duration::from_secs(10), || {
        matches!(test.eval(&webview, "document.getElementById('v').ended"), Some(JSValue::Boolean(true)))
    });
    check(ended, &format!("{name}: it ends"));
}

fn base64(data: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut o = String::new();
    for c in data.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            if i <= c.len() {
                o.push(A[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                o.push('=');
            }
        }
    }
    o
}

fn url_escape(s: &str) -> String {
    let mut o = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~ ".contains(&b) {
            o.push(if b == b' ' { ' ' } else { b as char });
        } else {
            o.push_str(&format!("%{b:02X}"));
        }
    }
    o.replace(' ', "%20")
}
