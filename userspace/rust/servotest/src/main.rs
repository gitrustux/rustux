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

// (the browser's: one copy)
#[path = "../../browser/src/swgl_context.rs"]
mod swgl_context;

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
    fn show_console_message(&self, _webview: WebView, _level: servo::ConsoleLogLevel, message: String) {
        self.console.borrow_mut().push(message);
    }
}

struct Test {
    servo: Servo,
    ctx: Rc<SwglRenderingContext>,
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
        let delegate = Rc::new(Delegate::default());
        let webview = WebViewBuilder::new(&self.servo, self.ctx.clone())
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
    let servo = ServoBuilder::default()
        .preferences(prefs)
        .event_loop_waker(Box::new(Waker(Arc::new(AtomicBool::new(false)))))
        .build();
    let test = Test { servo, ctx };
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
