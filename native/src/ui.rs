//! AppKit owns the run loop. WebKit displays only our embedded, offline settings.
use crate::{
    app::{enqueue, Action},
    state::now,
};
use objc2::{
    class, msg_send,
    rc::{Allocated, Retained},
    runtime::{AnyClass, AnyObject, ClassBuilder, Sel},
    sel,
};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};
use std::{cell::RefCell, ptr::null_mut};
type Id = *mut AnyObject;
#[link(name = "AppKit", kind = "framework")]
extern "C" {}
#[link(name = "WebKit", kind = "framework")]
extern "C" {}
#[link(name = "AVFoundation", kind = "framework")]
extern "C" {}
const HTML: &str = include_str!(concat!(env!("OUT_DIR"), "/index.html"));
fn rect(x: f64, y: f64, w: f64, h: f64) -> NSRect {
    NSRect::new(NSPoint::new(x, y), NSSize::new(w, h))
}
fn string(s: &str) -> Retained<NSString> {
    NSString::from_str(s)
}
unsafe fn new(cls: &AnyClass) -> Id {
    let v: Retained<AnyObject> = msg_send![cls, new];
    Retained::into_raw(v)
}
unsafe fn window(cls: &AnyClass, frame: NSRect, style: usize) -> Id {
    let o: Allocated<AnyObject> = msg_send![cls, alloc];
    let w: Retained<AnyObject> =
        msg_send![o,initWithContentRect:frame, styleMask:style, backing:2usize, defer:false];
    let w = Retained::into_raw(w);
    let _: () = msg_send![w,setReleasedWhenClosed:false];
    w
}
pub fn wake_input() {
    // Queue work outside CGEventTap's callback. The timer remains a fallback.
    unsafe {
        let loop_: Id = msg_send![class!(NSRunLoop), mainRunLoop];
        let cb = block2::RcBlock::new(crate::app::tick);
        let _: () = msg_send![loop_,performBlock:&*cb];
    }
}
extern "C-unwind" fn pulse(_: &AnyObject, _: Sel, _: Id) {
    crate::mac::fixture_fn(true);
    crate::mac::fixture_fn(false);
}
extern "C-unwind" fn tick(_: &AnyObject, _: Sel, _: Id) {
    crate::app::tick()
}
extern "C-unwind" fn wake(_: &AnyObject, _: Sel, _: Id) {
    enqueue(Action::Wake)
}
extern "C-unwind" fn menu(_: &AnyObject, _: Sel, item: Id) {
    unsafe {
        let tag: isize = msg_send![item, tag];
        enqueue(Action::Menu(tag))
    }
}
extern "C-unwind" fn message(_: &AnyObject, _: Sel, _: Id, msg: Id) {
    unsafe {
        let frame: Id = msg_send![msg, frameInfo];
        let main: bool = msg_send![frame, isMainFrame];
        if !main {
            return;
        }
        let req: Id = msg_send![frame, request];
        let url: Id = msg_send![req, URL];
        if !url.is_null() {
            let abs: *const NSString = msg_send![url, absoluteString];
            if abs.as_ref().is_none_or(|s| s.to_string() != "about:blank") {
                return;
            }
        }
        let body: Id = msg_send![msg, body];
        let is_str: bool = msg_send![body,isKindOfClass:class!(NSString)];
        if is_str {
            let raw = (&*(body as *const NSString)).to_string();
            if raw.len() < 1024 * 1024 {
                if let Ok(v) = serde_json::from_str(&raw) {
                    enqueue(Action::Web(v))
                }
            }
        }
    }
}
#[derive(Default)]
struct Wings {
    phase: u8,
    levels: [f64; 26],
    age: f64,
    gap: f64,
}
thread_local! {static VIS:RefCell<Wings>=RefCell::new(Wings::default());}
fn meter(level: f64) -> f64 {
    // Soft knee keeps louder speech visibly dynamic on the built-in mic.
    let x = (level - 0.022).max(0.);
    x / (1. + x)
}
fn bar(v: &Wings, i: usize) -> (f64, f64, f64, f64, f64) {
    let t = i as f64 / 25.;
    let fade = ((26 - i) as f64 / 7.).min(1.);
    let a = v.age;
    match v.phase {
        1 | 2 => (
            3. + (v.levels[i] * 29.).min(29.),
            1.,
            0.24 + t * 0.4,
            0.17,
            (1. - 0.63 * t) * fade,
        ),
        3 if a < 0.18 => (
            (3. + (v.levels[i] * 29.).min(29.)) * (1. - (a / 0.18 + t - 1.).max(0.) * 4.).max(0.),
            1.,
            0.36,
            0.17,
            fade,
        ),
        3 => (
            3. + 20. * (a * 5. - t * 4.).sin().powi(6) * (1. - t * 0.6),
            0.12,
            0.58 + 0.29 * t,
            1.,
            fade,
        ),
        4 => (
            3. + 25. * (1. - t * t) * (1. - a).max(0.),
            0.12,
            0.84,
            0.53,
            fade * (1. - a).max(0.),
        ),
        _ => (
            4. + 14. * (a * 4. + t * 4.).sin().abs(),
            1.,
            0.57,
            0.08,
            fade,
        ),
    }
}
unsafe fn fill(frame: NSRect, r: f64, g: f64, b: f64, a: f64) {
    let c: Id = msg_send![class!(NSColor),colorWithSRGBRed:r, green:g, blue:b, alpha:a];
    let _: () = msg_send![c, setFill];
    let p: Id = msg_send![class!(NSBezierPath),bezierPathWithRoundedRect:frame, xRadius:2.0f64, yRadius:2.0f64];
    let _: () = msg_send![p, fill];
}
extern "C-unwind" fn draw(_: &AnyObject, _: Sel, _: NSRect) {
    VIS.with_borrow(|v| unsafe {
        for i in 0..26 {
            let (h, r, g, b, a) = bar(v, i);
            if h < 0.5 {
                continue;
            }
            for x in [178. - 7. * i as f64, 186. + v.gap + 7. * i as f64] {
                fill(
                    rect(x - 1., (32. - h) / 2. - 1., 6., h + 2.),
                    0.,
                    0.,
                    0.,
                    a * 0.35,
                );
                fill(rect(x, (32. - h) / 2., 4., h), r, g, b, a)
            }
        }
    })
}
// A monochrome companion to the 16 rays in the application icon.
// AppKit tints template images on both light and dark menu bars.
unsafe fn menu_mark() -> Retained<AnyObject> {
    let alloc: Allocated<AnyObject> = msg_send![class!(NSImage), alloc];
    let img: Retained<AnyObject> = msg_send![alloc,initWithSize:NSSize::new(19.,19.)];
    let _: () = msg_send![&*img, lockFocus];
    let ink: Id = msg_send![class!(NSColor), blackColor];
    let _: () = msg_send![ink, set];
    let center: Id = msg_send![class!(NSBezierPath),bezierPathWithOvalInRect:rect(6.8,6.8,5.4,5.4)];
    let _: () = msg_send![center, fill];
    let rays: Id = msg_send![class!(NSBezierPath), bezierPath];
    let _: () = msg_send![rays,setLineWidth:1.45f64];
    let _: () = msg_send![rays,setLineCapStyle:1isize];
    for i in 0..16 {
        let (y, x) = (std::f64::consts::TAU * i as f64 / 16.).sin_cos();
        let point = |r: f64| NSPoint::new(9.5 + x * r, 9.5 + y * r);
        let _: () = msg_send![rays,moveToPoint:point(4.8)];
        let _: () = msg_send![rays,lineToPoint:point(if i%2==0 {8.} else {6.3})];
    }
    let _: () = msg_send![rays, stroke];
    let _: () = msg_send![&*img, unlockFocus];
    let _: () = msg_send![&*img,setTemplate:true];
    img
}
pub struct Ui {
    app: Id,
    win: Id,
    web: Id,
    panel: Id,
    view: Id,
    button: Id,
    mark: Retained<AnyObject>,
    phase: u8,
    start: u64,
    gap: f64,
    pub smoke: bool,
    reduced: bool,
}
impl Ui {
    pub unsafe fn init(smoke: bool) -> Self {
        let app: Id = msg_send![class!(NSApplication), sharedApplication];
        let _: bool = msg_send![app,setActivationPolicy:1isize];
        let mut cl = ClassBuilder::new(c"GolosEvents", class!(NSObject)).unwrap();
        cl.add_method(sel!(pulse:), pulse as extern "C-unwind" fn(_, _, _));
        cl.add_method(sel!(tick:), tick as extern "C-unwind" fn(_, _, _));
        cl.add_method(sel!(menu:), menu as extern "C-unwind" fn(_, _, _));
        cl.add_method(sel!(wake:), wake as extern "C-unwind" fn(_, _, _));
        cl.add_method(
            sel!(userContentController:didReceiveScriptMessage:),
            message as extern "C-unwind" fn(_, _, _, _),
        );
        let delegate = new(cl.register());
        let mut wing = ClassBuilder::new(c"GolosWings", class!(NSView)).unwrap();
        wing.add_method(sel!(drawRect:), draw as extern "C-unwind" fn(_, _, _));
        let view = new(wing.register());
        let panel = window(class!(NSPanel), rect(0., 0., 552., 32.), 128);
        let clear: Id = msg_send![class!(NSColor), clearColor];
        let _: () = msg_send![panel,setOpaque:false];
        let _: () = msg_send![panel,setBackgroundColor:clear];
        let _: () = msg_send![panel,setHasShadow:false];
        let _: () = msg_send![panel,setHidesOnDeactivate:false];
        let _: () = msg_send![panel,setIgnoresMouseEvents:true];
        let _: () = msg_send![panel,setCollectionBehavior: (1usize|16|256)];
        let _: () = msg_send![panel,setLevel:101isize];
        let _: () = msg_send![panel,setContentView:view];
        let frame = rect(0., 0., 960., 660.);
        let win = window(class!(NSWindow), frame, 15);
        let _: () = msg_send![win,setTitle:&*string("Golos")];
        let _: () = msg_send![win, center];
        let _: () = msg_send![win,setContentMinSize:NSSize::new(790.,550.)];
        let cfg = new(class!(WKWebViewConfiguration));
        let uc: Id = msg_send![cfg, userContentController];
        let _: () = msg_send![uc,addScriptMessageHandler:delegate, name:&*string("golos")];
        let web: Allocated<AnyObject> = msg_send![class!(WKWebView), alloc];
        let web: Retained<AnyObject> = msg_send![web,initWithFrame:frame, configuration:cfg];
        let web = Retained::into_raw(web);
        let _: () = msg_send![win,setContentView:web];
        let _: Id = msg_send![web,loadHTMLString:&*string(HTML), baseURL:null_mut::<AnyObject>()];
        let menus = new(class!(NSMenu));
        let edit = new(class!(NSMenu));
        let _: Id = msg_send![menus,addItemWithTitle:&*string("Golos"),action:sel!(noop:),keyEquivalent:&*string("")];
        let parent: Id = msg_send![menus,addItemWithTitle:&*string("Редагувати"),action:sel!(noop:),keyEquivalent:&*string("")];
        let _: () = msg_send![parent,setSubmenu:edit];
        for (title, selector, key) in [
            ("Скасувати", sel!(undo:), "z"),
            ("Вирізати", sel!(cut:), "x"),
            ("Копіювати", sel!(copy:), "c"),
            ("Вставити", sel!(paste:), "v"),
            ("Виділити все", sel!(selectAll:), "a"),
            ("Закрити", sel!(performClose:), "w"),
        ] {
            let _: Id = msg_send![edit,addItemWithTitle:&*string(title),action:selector,keyEquivalent:&*string(key)];
        }
        let _: () = msg_send![app,setMainMenu:menus];
        let mut button = null_mut();
        let mut item: Id = null_mut();
        if !smoke {
            let bar: Id = msg_send![class!(NSStatusBar), systemStatusBar];
            item = msg_send![bar,statusItemWithLength:-1.0f64];
            let _ = Retained::retain(item).map(Retained::into_raw);
            button = msg_send![item, button];
        }
        let menu = new(class!(NSMenu));
        for (i, title) in [
            "Відкрити тред",
            "Підключення",
            "Словник",
            "Навички",
            "Налаштування",
            "Як почати",
            "Додати виділене слово",
            "Перевірити оновлення",
            "Зберегти діагностику",
            "Завершити Golos",
            "Приватна фраза · увімкнути або скасувати",
        ]
        .iter()
        .enumerate()
        {
            let it: Id = msg_send![menu,addItemWithTitle:&*string(title), action:sel!(menu:), keyEquivalent:&*string(if i==9{"q"}else{""})];
            let _: () = msg_send![it,setTag:i as isize];
            let _: () = msg_send![it,setTarget:delegate];
        }
        if !smoke {
            let _: () = msg_send![item,setMenu:menu];
            let ws: Id = msg_send![class!(NSWorkspace), sharedWorkspace];
            let nc: Id = msg_send![ws, notificationCenter];
            for s in [
                "NSWorkspaceDidWakeNotification",
                "NSWorkspaceWillSleepNotification",
                "NSWorkspaceScreensDidWakeNotification",
            ] {
                let _: () = msg_send![nc,addObserver:delegate, selector:sel!(wake:), name:&*string(s), object:null_mut::<AnyObject>()];
            }
        }
        let _: Id = msg_send![class!(NSTimer),scheduledTimerWithTimeInterval:0.025f64, target:delegate, selector:sel!(tick:), userInfo:null_mut::<AnyObject>(), repeats:true];
        if smoke && crate::app::benchmarking() {
            let _: Id = msg_send![class!(NSTimer),scheduledTimerWithTimeInterval:0.011f64,target:delegate,selector:sel!(pulse:),userInfo:null_mut::<AnyObject>(),repeats:true];
        }
        let _: () = msg_send![app, finishLaunching];
        let mut ui = Self {
            app,
            win,
            web,
            panel,
            view,
            button,
            mark: menu_mark(),
            phase: 0,
            start: 0,
            gap: 0.,
            smoke,
            reduced: false,
        };
        ui.label("◉", "Golos · налаштування диктування");
        ui
    }
    pub fn label(&mut self, title: &str, tip: &str) {
        if self.button.is_null() {
            return;
        }
        unsafe {
            let image: Id = if title.starts_with('◉') {
                Retained::as_ptr(&self.mark).cast_mut()
            } else {
                null_mut()
            };
            let _: () = msg_send![self.button,setImage:image];
            let _: () = msg_send![self.button,setTitle:&*string(title.trim_start_matches('◉'))];
            let _: () = msg_send![self.button,setToolTip:&*string(tip)];
        }
    }
    pub fn open(&self, tab: &str) {
        if !self.smoke {
            unsafe {
                let _: () = msg_send![self.app,activateIgnoringOtherApps:true];
                let _: () = msg_send![self.win,makeKeyAndOrderFront:null_mut::<AnyObject>()];
            }
        }
        self.js(&format!("go({})", serde_json::json!(tab)));
    }
    pub fn js(&self, script: &str) {
        unsafe {
            let _: () = msg_send![self.web,evaluateJavaScript:&*string(script), completionHandler:None::<&block2::Block<dyn Fn(Id,Id)>>];
        }
    }
    /// Exercise the native AppKit drawing path without displaying any panel.
    pub fn render_probe(&mut self) {
        assert!(self.smoke);
        unsafe {
            for i in 0..26 {
                self.animate(1, ((i as f64) * 0.69).sin().abs() * 1.7, false)
            }
            let frame = rect(0., 0., 368. + self.gap, 32.);
            let alloc: Allocated<AnyObject> = msg_send![class!(NSImage), alloc];
            let image: Retained<AnyObject> = msg_send![alloc,initWithSize:frame.size];
            let _: () = msg_send![&*image, lockFocus];
            draw(&*self.view, sel!(drawRect:), frame);
            let _: () = msg_send![&*image, unlockFocus];
            let data: Id = msg_send![&*image, TIFFRepresentation];
            let len: usize = msg_send![data, length];
            assert!(len > 1024);
            println!("AppKit rendered {} pt camera gap, {} bytes", self.gap, len);
            if let Some(path) = std::env::var_os("GOLOS_WING_PROBE") {
                let rep: Id = msg_send![class!(NSBitmapImageRep),imageRepWithData:data];
                let dict: Id = msg_send![class!(NSDictionary), dictionary];
                let png: Id = msg_send![rep,representationUsingType:4usize,properties:dict];
                let bytes: *const std::ffi::c_void = msg_send![png, bytes];
                let n: usize = msg_send![png, length];
                assert!(n > 100 && !bytes.is_null());
                use std::io::Write;
                std::fs::File::create_new(path)
                    .unwrap()
                    .write_all(std::slice::from_raw_parts(bytes.cast::<u8>(), n))
                    .unwrap();
            }
        }
    }
    pub fn animate(&mut self, phase: u8, level: f64, corner: bool) {
        unsafe {
            if phase != self.phase {
                self.start = now();
                let ws: Id = msg_send![class!(NSWorkspace), sharedWorkspace];
                self.reduced = msg_send![ws, accessibilityDisplayShouldReduceMotion];
                if self.phase == 0 && phase != 0 {
                    let screen: Id = msg_send![class!(NSScreen), mainScreen];
                    if screen.is_null() {
                        return;
                    }
                    let frame: NSRect = msg_send![screen, frame];
                    let l: NSRect = msg_send![screen, auxiliaryTopLeftArea];
                    let r: NSRect = msg_send![screen, auxiliaryTopRightArea];
                    let has = l.size.width > 0. && r.size.width > 0. && !corner;
                    self.gap = if has {
                        r.origin.x - l.origin.x - l.size.width
                    } else {
                        16.
                    };
                    let x = if has {
                        l.origin.x + l.size.width - 184.
                    } else if corner {
                        frame.origin.x + frame.size.width - 400.
                    } else {
                        frame.origin.x + (frame.size.width - 368. - self.gap) / 2.
                    };
                    let y = if corner {
                        frame.origin.y + 65.
                    } else {
                        frame.origin.y + frame.size.height - 32.
                    };
                    let _: () =
                        msg_send![self.panel,setFrame:rect(x,y,368.+self.gap,32.), display:true];
                    if !self.smoke {
                        let _: () = msg_send![self.panel, orderFrontRegardless];
                    }
                    VIS.with_borrow_mut(|v| v.levels.fill(0.));
                }
                self.phase = phase;
                if phase == 0 {
                    let _: () = msg_send![self.panel,orderOut:null_mut::<AnyObject>()];
                }
            }
            if phase > 0 {
                VIS.with_borrow_mut(|v| {
                    v.phase = phase;
                    v.age = now().saturating_sub(self.start) as f64 / 1000.;
                    v.gap = self.gap;
                    if self.reduced {
                        v.age = 0.4;
                        for (i, h) in v.levels.iter_mut().enumerate() {
                            *h = 0.55 * (1. - i as f64 / 28.)
                        }
                    } else if phase <= 2 {
                        v.levels.rotate_right(1);
                        v.levels[0] = 0.35 * v.levels[1] + 0.65 * meter(level);
                    }
                });
                let _: () = msg_send![self.view,setNeedsDisplay:true];
            }
        }
    }
}
pub fn run() {
    unsafe {
        let app: Id = msg_send![class!(NSApplication), sharedApplication];
        let _: () = msg_send![app, run];
    }
}
pub fn quit() {
    unsafe {
        let app: Id = msg_send![class!(NSApplication), sharedApplication];
        let _: () = msg_send![app,terminate:null_mut::<AnyObject>()];
    }
}
#[test]
fn fades() {
    let mut v = Wings {
        phase: 1,
        ..Default::default()
    };
    v.levels.fill(1.);
    assert!(bar(&v, 0).4 > bar(&v, 25).4);
    v.phase = 4;
    v.age = 1.1;
    assert_eq!(bar(&v, 0).4, 0.);
}

pub fn launch_error(error: &str) {
    unsafe {
        let _: Id = msg_send![class!(NSApplication), sharedApplication];
        let alert = new(class!(NSAlert));
        let _: () = msg_send![alert,setMessageText:&*string("Golos Rust")];
        let _: () = msg_send![alert,setInformativeText:&*string(error)];
        let _: isize = msg_send![alert, runModal];
    }
}

/// Export the actual meter geometry for the opt-in demo renderer.
#[test]
#[ignore = "requires GOLOS_DEMO_WAV (synthetic mono PCM16)"]
fn demo_frames() {
    let wav = hound::WavReader::open(std::env::var("GOLOS_DEMO_WAV").unwrap()).unwrap();
    assert_eq!(wav.spec().channels, 1);
    let rate = wav.spec().sample_rate as usize;
    let pcm = wav
        .into_samples::<i16>()
        .map(|s| s.unwrap() as f64 / 32768.)
        .collect::<Vec<_>>();
    let mut v = Wings::default();
    let mut frames = vec![];
    for i in 0..400 {
        let n = i * rate / 40;
        let age = i as f64 / 40. - pcm.len() as f64 / rate as f64;
        if n < pcm.len() {
            let chunk = &pcm[n..(n + rate / 40).min(pcm.len())];
            let level =
                (chunk.iter().map(|x| x * x).sum::<f64>() / chunk.len() as f64).sqrt() * 16.;
            v.phase = 1;
            v.levels.rotate_right(1);
            v.levels[0] = 0.35 * v.levels[1] + 0.65 * meter(level);
        } else if age < 2.04 {
            v.phase = 3;
            v.age = age
        } else {
            v.phase = 4;
            v.age = age - 2.04
        }
        if i % 2 == 0 {
            frames.push((v.phase, (0..26).map(|j| bar(&v, j)).collect::<Vec<_>>()))
        }
    }
    std::fs::write(
        "../dist/preview/frames.json",
        serde_json::to_vec(&frames).unwrap(),
    )
    .unwrap();
}
