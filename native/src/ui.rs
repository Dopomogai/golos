//! AppKit owns the run loop. WebKit displays only our embedded, offline settings.
use crate::{
    app::{enqueue, Action},
    state::now,
};
use objc2::{
    class, msg_send,
    rc::{Allocated, Retained},
    runtime::{AnyClass, AnyObject, Bool, ClassBuilder, Sel},
    sel,
};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};
use std::{
    cell::{Cell, RefCell},
    ptr::null_mut,
    time::{Duration, Instant},
};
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
extern "C-unwind" fn space(_: &AnyObject, _: Sel, _: Id) {
    enqueue(Action::Space)
}
extern "C-unwind" fn wake(_: &AnyObject, _: Sel, _: Id) {
    enqueue(Action::Wake)
}
extern "C-unwind" fn active(_: &AnyObject, _: Sel, _: Id) {
    enqueue(Action::Recheck)
}
// Raise the editor even if Finder considers the meter a visible window.
extern "C-unwind" fn reopen(_: &AnyObject, _: Sel, _: Id, _: Bool) -> Bool {
    enqueue(Action::Reopen);
    Bool::NO
}
// The hidden confirmation row must never overlap an ordinary menu item.
pub const CONFIRM_TAG: isize = -1;
pub const WAKE_TAG: isize = 11;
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
thread_local! {
    static VIS:RefCell<Wings>=RefCell::new(Wings::default());
    static PAINTED: Cell<bool> = const { Cell::new(false) };
}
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
            232. / 255.,
            207. / 255.,
            58. / 255.,
            (1. - 0.63 * t) * fade,
        ),
        3 if a < 0.18 => (
            (3. + (v.levels[i] * 29.).min(29.)) * (1. - (a / 0.18 + t - 1.).max(0.) * 4.).max(0.),
            232. / 255.,
            207. / 255.,
            58. / 255.,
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
    let p: Id = msg_send![class!(NSBezierPath),bezierPathWithRect:frame];
    let _: () = msg_send![p, fill];
}
extern "C-unwind" fn draw(_: &AnyObject, _: Sel, _: NSRect) {
    PAINTED.set(true);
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
// The pixel microphone as a monochrome 19 pt menu bar template.
// AppKit tints template images on both light and dark menu bars.
unsafe fn menu_mark() -> Retained<AnyObject> {
    let alloc: Allocated<AnyObject> = msg_send![class!(NSImage), alloc];
    let img: Retained<AnyObject> = msg_send![alloc,initWithSize:NSSize::new(19.,19.)];
    let _: () = msg_send![&*img, lockFocus];
    let ink: Id = msg_send![class!(NSColor), blackColor];
    let _: () = msg_send![ink, set];
    for (x, y, w, h) in [
        (7., 7., 5., 10.),
        (6., 8., 7., 8.),
        (3., 7., 2., 5.),
        (14., 7., 2., 5.),
        (4., 6., 2., 2.),
        (13., 6., 2., 2.),
        (5., 4., 9., 2.),
        (9., 2., 1., 3.),
        (6., 1., 7., 1.),
        (1., 9., 1., 4.),
        (17., 9., 1., 4.),
    ] {
        let _: () = msg_send![class!(NSBezierPath),fillRect:rect(x,y,w,h)];
    }
    let _: () = msg_send![&*img, unlockFocus];
    let _: () = msg_send![&*img,setTemplate:true];
    img
}
fn follow_screen<T: Copy + Eq + Default>(
    old: T,
    present: bool,
    main: T,
    previous: T,
    pointer: T,
    last_pointer: T,
) -> T {
    let none = T::default();
    if !present || old == none {
        return if pointer != none { pointer } else { main };
    }
    if main != previous && main != none {
        main
    } else if pointer != last_pointer && pointer != none {
        pointer
    } else {
        old
    }
}
fn wing_frame(frame: NSRect, left: NSRect, right: NSRect, corner: bool) -> NSRect {
    let edge = left.origin.x + left.size.width;
    let notch = !corner && left.size.width > 0. && right.size.width > 0. && right.origin.x > edge;
    let width = 368. + if notch { right.origin.x - edge } else { 16. };
    let x = if notch {
        edge - 184.
    } else if corner {
        frame.origin.x + frame.size.width - width - 16.
    } else {
        frame.origin.x + (frame.size.width - width) / 2.
    };
    let y = frame.origin.y + if corner { 65. } else { frame.size.height - 32. };
    rect(x, y, width, 32.)
}
unsafe fn make_panel(wing: &AnyClass, frame: NSRect) -> (Id, Id) {
    let view = new(wing);
    let panel = window(class!(NSPanel), frame, 128);
    let clear: Id = msg_send![class!(NSColor), clearColor];
    let _: () = msg_send![panel,setOpaque:false];
    let _: () = msg_send![panel,setBackgroundColor:clear];
    let _: () = msg_send![panel,setHasShadow:false];
    let _: () = msg_send![panel,setHidesOnDeactivate:false];
    let _: () = msg_send![panel,setCanHide:false];
    let _: () = msg_send![panel,setIgnoresMouseEvents:true];
    // All Spaces, stationary, full-screen auxiliary and (macOS 13+) all
    // applications, including other apps' Stage Manager sets.
    let _: () = msg_send![panel,setCollectionBehavior: (1usize|16|256|(1<<18))];
    let _: () = msg_send![panel,setLevel:101isize];
    let _: () = msg_send![panel,setContentView:view];
    (panel, view)
}

// AppKit sometimes reports an ordered, visible NSPanel even though its backing
// window disappeared. Check rendering and WindowServer independently.
#[derive(Default)]
struct Presentation {
    next: Option<Instant>,
    on_screen: Option<bool>,
    painted: Option<Instant>,
    seen_paint: bool,
}

impl Presentation {
    fn healthy(
        &mut self,
        at: Instant,
        painted: bool,
        probe: impl FnOnce() -> Option<bool>,
    ) -> bool {
        self.seen_paint |= painted;
        if painted || self.painted.is_none() {
            self.painted = Some(at);
        }
        if self.next.is_none_or(|due| at >= due) {
            self.on_screen = probe();
            self.next = Some(at + Duration::from_millis(225));
        }
        self.on_screen != Some(false)
            && self
                .painted
                .is_some_and(|last| at.duration_since(last) < Duration::from_millis(450))
    }
}

// WindowServer can finish a Space transition *after* its notification. A
// screen rectangle alone cannot tell us whether the panel is still on screen.
#[derive(Default)]
struct PanelWatch {
    settle: Option<Instant>,
    lost: Option<Instant>,
    rebuilt: bool,
    was_ordered: bool,
}

#[derive(Debug, PartialEq, Eq)]
enum PanelAction {
    Keep,
    Raise,
    Rebuild,
}

impl PanelWatch {
    fn check(
        &mut self,
        at: Instant,
        moved: bool,
        ordered: bool,
        on_space: bool,
        visible: bool,
    ) -> PanelAction {
        if moved {
            *self = Self {
                settle: Some(at + Duration::from_millis(450)),
                was_ordered: ordered,
                ..Self::default()
            };
            return PanelAction::Raise;
        }
        // A panel can be ordered out even while a system sheet obscures it.
        let dropped = self.was_ordered && !ordered;
        self.was_ordered = ordered;
        let settled = self.settle.is_some_and(|end| at >= end);
        if settled {
            self.settle = None;
        }
        if ordered && on_space && visible {
            self.lost = None;
            self.rebuilt = false;
            return if settled {
                PanelAction::Raise
            } else {
                PanelAction::Keep
            };
        }
        // Never repeatedly order out a window behind a temporary system overlay.
        let first = self.lost.is_none();
        let since = *self.lost.get_or_insert(at);
        if !self.rebuilt && at.duration_since(since) >= Duration::from_millis(375) {
            self.rebuilt = true;
            self.settle = None;
            PanelAction::Rebuild
        } else if settled || dropped || (first && (!ordered || !on_space)) {
            PanelAction::Raise
        } else {
            PanelAction::Keep
        }
    }
}

pub struct Ui {
    app: Id,
    win: Id,
    web: Id,
    panel: Id,
    view: Id,
    button: Id,
    confirm_item: Id,
    menu_titles: Vec<(Id, &'static str)>,
    english: bool,
    mark: Retained<AnyObject>,
    phase: u8,
    start: u64,
    gap: f64,
    pub smoke: bool,
    reduced: bool,
    // AppKit can round the requested frame to the display pixel grid.
    last_frame: Option<(NSRect, NSRect)>,
    next_screen_check: Option<Instant>,
    panel_watch: PanelWatch,
    presentation: Presentation,
    last_main: Id,
    last_pointer: Id,
    selected: Id,
}
impl Ui {
    pub unsafe fn init(smoke: bool) -> Self {
        let app: Id = msg_send![class!(NSApplication), sharedApplication];
        let _: bool = msg_send![app,setActivationPolicy:1isize];
        let mut cl = ClassBuilder::new(c"GolosEvents", class!(NSObject)).unwrap();
        cl.add_method(sel!(pulse:), pulse as extern "C-unwind" fn(_, _, _));
        cl.add_method(sel!(tick:), tick as extern "C-unwind" fn(_, _, _));
        cl.add_method(sel!(menu:), menu as extern "C-unwind" fn(_, _, _));
        cl.add_method(sel!(space:), space as extern "C-unwind" fn(_, _, _));
        cl.add_method(sel!(wake:), wake as extern "C-unwind" fn(_, _, _));
        cl.add_method(
            sel!(userContentController:didReceiveScriptMessage:),
            message as extern "C-unwind" fn(_, _, _, _),
        );
        cl.add_method(
            sel!(applicationShouldHandleReopen:hasVisibleWindows:),
            reopen as extern "C-unwind" fn(_, _, _, _) -> Bool,
        );
        cl.add_method(
            sel!(applicationDidBecomeActive:),
            active as extern "C-unwind" fn(_, _, _),
        );
        let delegate = new(cl.register());
        let _: () = msg_send![app, setDelegate:delegate];
        let mut wing = ClassBuilder::new(c"GolosWings", class!(NSView)).unwrap();
        wing.add_method(sel!(drawRect:), draw as extern "C-unwind" fn(_, _, _));
        let (panel, view) = make_panel(wing.register(), rect(0., 0., 552., 32.));
        let frame = rect(0., 0., 960., 660.);
        let win = window(class!(NSWindow), frame, 15);
        let _: () = msg_send![win,setTitle:&*string("Golos")];
        // MoveToActiveSpace | FullScreenAuxiliary.
        let _: () = msg_send![win, setCollectionBehavior: (2usize | 256)];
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
        let mut menu_titles = vec![(parent, "Редагувати")];
        for (title, selector, key) in [
            ("Скасувати", sel!(undo:), "z"),
            ("Вирізати", sel!(cut:), "x"),
            ("Копіювати", sel!(copy:), "c"),
            ("Вставити", sel!(paste:), "v"),
            ("Виділити все", sel!(selectAll:), "a"),
            ("Закрити", sel!(performClose:), "w"),
        ] {
            let it: Id = msg_send![edit,addItemWithTitle:&*string(title),action:selector,keyEquivalent:&*string(key)];
            menu_titles.push((it, title));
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
        let confirm_item: Id = msg_send![menu,addItemWithTitle:&*string(""),action:sel!(menu:),keyEquivalent:&*string("")];
        let _: () = msg_send![confirm_item,setTag:CONFIRM_TAG];
        let _: () = msg_send![confirm_item,setTarget:delegate];
        let _: () = msg_send![confirm_item,setHidden:true];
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
            "Голосовий запуск · 5 хв або вимкнути",
        ]
        .iter()
        .enumerate()
        {
            let it: Id = msg_send![menu,addItemWithTitle:&*string(title), action:sel!(menu:), keyEquivalent:&*string(if i==9{"q"}else{""})];
            menu_titles.push((it, *title));
            if *title == "Голосовий запуск · 5 хв або вимкнути" {
                debug_assert_eq!(i as isize, WAKE_TAG);
            }
            let _: () = msg_send![it,setTag:i as isize];
            let _: () = msg_send![it,setTarget:delegate];
        }
        if !smoke {
            let _: () = msg_send![item,setMenu:menu];
            let ws: Id = msg_send![class!(NSWorkspace), sharedWorkspace];
            let nc: Id = msg_send![ws, notificationCenter];
            let _: () = msg_send![nc,addObserver:delegate, selector:sel!(space:), name:&*string("NSWorkspaceActiveSpaceDidChangeNotification"), object:null_mut::<AnyObject>()];
            let center: Id = msg_send![class!(NSNotificationCenter), defaultCenter];
            let _: () = msg_send![center,addObserver:delegate, selector:sel!(space:), name:&*string("NSApplicationDidChangeScreenParametersNotification"), object:null_mut::<AnyObject>()];
            let dc: Id = msg_send![class!(NSDistributedNotificationCenter), defaultCenter];
            let _: () = msg_send![dc,addObserver:delegate,selector:sel!(wake:),name:&*string("com.apple.screenIsLocked"),object:null_mut::<AnyObject>()];
            for s in [
                "NSWorkspaceSessionDidResignActiveNotification",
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
            confirm_item,
            menu_titles,
            english: false,
            mark: menu_mark(),
            phase: 0,
            start: 0,
            gap: 0.,
            smoke,
            reduced: false,
            last_frame: None,
            next_screen_check: None,
            panel_watch: PanelWatch::default(),
            presentation: Presentation::default(),
            last_main: null_mut(),
            last_pointer: null_mut(),
            selected: null_mut(),
        };
        ui.label("◉", "Golos · налаштування диктування");
        ui
    }
    pub fn language(&mut self, english: bool) {
        if self.english == english {
            return;
        }
        self.english = english;
        for &(item, title) in &self.menu_titles {
            unsafe {
                let _: () =
                    msg_send![item,setTitle:&*string(crate::locale::message(title,english))];
            }
        }
        if !self.button.is_null() {
            unsafe {
                let _: () = msg_send![self.button,setToolTip:&*string(crate::locale::message("Golos · налаштування диктування",english))];
            }
        }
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
            let _: () = msg_send![self.button,setToolTip:&*string(&crate::locale::notice(tip,self.english))];
        }
    }
    pub fn show_send_prompt(&mut self) {
        let label = if self.english {
            "↗ Send?"
        } else {
            "↗ Надіслати?"
        };
        self.label(label, "Підтвердьте надсилання в меню Golos");
    }
    pub fn offer_send(&self, target: Option<&crate::mac::Target>) {
        unsafe {
            if let Some(t) = target {
                let action = if self.english {
                    "Send draft"
                } else {
                    "Надіслати чернетку"
                };
                let title = t.title.split_whitespace().collect::<Vec<_>>().join(" ");
                let label = format!(
                    "{action} · {} · {}",
                    t.name,
                    title.chars().take(70).collect::<String>()
                );
                let _: () = msg_send![self.confirm_item,setTitle:&*string(&label)];
            }
            let _: () = msg_send![self.confirm_item,setHidden:target.is_none()];
        }
    }
    pub fn offer_button(&self, b: &crate::mac::Button) {
        let verb = if self.english {
            "Click"
        } else {
            "Натиснути"
        };
        let label = format!("{verb} · {} · {}", b.app, b.label);
        unsafe {
            let _: () = msg_send![self.confirm_item,setTitle:&*string(&label)];
            let _: () = msg_send![self.confirm_item,setHidden:false];
        }
    }
    pub fn reveal(&self) {
        if self.smoke {
            return;
        }
        unsafe {
            let sender = null_mut::<AnyObject>();
            let _: () = msg_send![self.app, unhide:sender];
            let _: () = msg_send![self.app, activateIgnoringOtherApps:true];
            let minimized: bool = msg_send![self.win, isMiniaturized];
            if minimized {
                let _: () = msg_send![self.win, deminiaturize:sender];
            }
            let _: () = msg_send![self.win, makeKeyAndOrderFront:sender];
        }
    }
    pub fn open(&self, tab: &str) {
        self.reveal();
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
            if std::env::var_os("GOLOS_PANEL_PROBE").is_some() {
                // Simulate a lost ordering on the real, fully transparent NSPanel.
                // Never switch the user's desktop, steal focus or touch the mic.
                // Hidden content on a transparent window lets us verify its ID.
                let _: () = msg_send![self.view, setHidden:true];
                let at = Instant::now();
                self.maintain_panel(at, true);
                for i in 1..=20 {
                    let _: () = msg_send![self.panel,orderOut:null_mut::<AnyObject>()];
                    let hidden: bool = msg_send![self.panel, isVisible];
                    assert!(!hidden);
                    self.maintain_panel(at + Duration::from_millis(i * 150), false);
                    let restored: bool = msg_send![self.panel, isVisible];
                    let key: bool = msg_send![self.panel, isKeyWindow];
                    assert!(restored && !key);
                    self.maintain_panel(at + Duration::from_millis(i * 150 + 75), false);
                }
                let _: () = msg_send![self.panel,orderOut:null_mut::<AnyObject>()];
                println!("AppKit restored the non-key indicator 20 times without a frame change");
                for _ in 0..20 {
                    let old: isize = msg_send![self.panel, windowNumber];
                    self.animate(0, 0., false);
                    self.animate(1, 0., false);
                    let fresh: isize = msg_send![self.panel, windowNumber];
                    assert_ne!(old, fresh);
                    self.maintain_panel(at, true);
                    let _: () = msg_send![class!(CATransaction), flush];
                    assert_eq!(crate::mac::panel_on_screen(fresh), Some(true));
                    assert_eq!(crate::mac::panel_on_screen(old), Some(false));
                    // Simulate a view with no paints, without changing its frame.
                    for i in 1..=15 {
                        self.maintain_panel(at + Duration::from_millis(i * 75), false);
                    }
                    let healed: isize = msg_send![self.panel, windowNumber];
                    assert_ne!(healed, fresh);
                    let _: () = msg_send![class!(CATransaction), flush];
                    assert_eq!(crate::mac::panel_on_screen(healed), Some(true));
                    assert_eq!(crate::mac::panel_on_screen(fresh), Some(false));
                    // A perpetually covered view must not cause a rebuild loop.
                    for i in 16..=40 {
                        self.maintain_panel(at + Duration::from_millis(i * 75), false);
                    }
                    let stable: isize = msg_send![self.panel, windowNumber];
                    assert_eq!(stable, healed);
                    let key: bool = msg_send![self.panel, isKeyWindow];
                    assert!(!key);
                    self.animate(0, 0., false);
                    let _: () = msg_send![class!(CATransaction), flush];
                    assert_eq!(crate::mac::panel_on_screen(healed), Some(false));
                }
                println!("20 capture cycles with fresh IDs, stalled drawing recovery and no duplicate panels");
            }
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
    // Observe displays only while the indicator is visible. A Space switch may
    // leave the screen unchanged, so re-order the nonactivating panel as well.
    pub fn space_changed(&mut self) {
        self.last_frame = None;
        self.next_screen_check = None;
    }
    unsafe fn place(&mut self, corner: bool, at: Instant) {
        let main: Id = msg_send![class!(NSScreen), mainScreen];
        let point: NSPoint = msg_send![class!(NSEvent), mouseLocation];
        let screens: Id = msg_send![class!(NSScreen), screens];
        let n: usize = msg_send![screens, count];
        let mut pointer: Id = null_mut();
        let mut present = false;
        for index in 0..n {
            let item: Id = msg_send![screens,objectAtIndex:index];
            let f: NSRect = msg_send![item, frame];
            if point.x >= f.origin.x
                && point.x < f.origin.x + f.size.width
                && point.y >= f.origin.y
                && point.y < f.origin.y + f.size.height
            {
                pointer = item;
            }
            present |= item == self.selected;
        }
        // The cached pointers are identity tokens only. Never message a stale display.
        let screen = follow_screen(
            self.selected,
            present,
            main,
            self.last_main,
            pointer,
            self.last_pointer,
        );
        self.last_main = main;
        self.last_pointer = pointer;
        if screen.is_null() {
            return;
        }
        self.selected = screen;
        let frame: NSRect = msg_send![screen, frame];
        let left: NSRect = msg_send![screen, auxiliaryTopLeftArea];
        let right: NSRect = msg_send![screen, auxiliaryTopRightArea];
        let next = wing_frame(frame, left, right, corner);
        let actual: NSRect = msg_send![self.panel, frame];
        let moved = self.last_frame != Some((next, actual));
        if moved {
            self.gap = next.size.width - 368.;
            let _: () = msg_send![self.panel,setFrame:next, display:true];
            self.last_frame = Some((next, msg_send![self.panel, frame]));
        }
        if !self.smoke {
            self.maintain_panel(at, moved);
        }
    }
    // The panel and view were created with +1 ownership by window() and new().
    // Build before closing so the replacement gets a distinct WindowServer ID.
    unsafe fn renew_panel(&mut self) {
        let frame: NSRect = msg_send![self.panel, frame];
        let (panel, view) = make_panel((*self.view).class(), frame);
        let old_panel = std::mem::replace(&mut self.panel, panel);
        let old_view = std::mem::replace(&mut self.view, view);
        let _: () = msg_send![old_panel,orderOut:null_mut::<AnyObject>()];
        let _: () = msg_send![old_panel, close];
        // setReleasedWhenClosed:false leaves the original retains to us.
        drop(Retained::from_raw(old_view));
        drop(Retained::from_raw(old_panel));
        self.presentation = Presentation::default();
        PAINTED.set(false);
        let _: () = msg_send![view,setNeedsDisplay:true];
    }
    unsafe fn maintain_panel(&mut self, at: Instant, moved: bool) {
        let ordered: bool = msg_send![self.panel, isVisible];
        let on_space: bool = msg_send![self.panel, isOnActiveSpace];
        let occlusion: usize = msg_send![self.panel, occlusionState];
        const VISIBLE: usize = 1 << 1;
        if moved {
            self.presentation = Presentation::default();
        }
        let healthy = !moved
            && self.presentation.healthy(at, PAINTED.replace(false), || {
                crate::mac::panel_on_screen(msg_send![self.panel, windowNumber])
            });
        match self.panel_watch.check(
            at,
            moved,
            ordered,
            on_space,
            healthy
                && occlusion & VISIBLE != 0
                && (!self.panel_watch.rebuilt || self.presentation.seen_paint),
        ) {
            PanelAction::Keep => return,
            PanelAction::Raise => (),
            PanelAction::Rebuild => {
                if !self.smoke {
                    let status = serde_json::json!({
                        "version":env!("CARGO_PKG_VERSION"), "at":now(), "phase":self.phase,
                        "ordered":ordered, "active_space":on_space, "occluded":occlusion & VISIBLE == 0,
                        "on_screen":self.presentation.on_screen,
                        "last_paint_ms":self.presentation.painted.map(|t|at.duration_since(t).as_millis())
                    });
                    // A single local snapshot, no speech, window title or user input.
                    let _ = std::thread::Builder::new()
                        .name("panel-status".into())
                        .spawn(move || {
                            let _ = crate::state::save(
                                &crate::state::root().join("panel-recovery.json"),
                                &status,
                            );
                        });
                }
                self.renew_panel();
            }
        }
        if self.smoke {
            let _: () = msg_send![self.view, setHidden:true];
        }
        let _: () = msg_send![self.panel, orderFrontRegardless];
    }
    pub fn animate(&mut self, phase: u8, level: f64, corner: bool) {
        unsafe {
            if phase != self.phase {
                self.start = now();
                let ws: Id = msg_send![class!(NSWorkspace), sharedWorkspace];
                self.reduced = msg_send![ws, accessibilityDisplayShouldReduceMotion];
                // Start each capture with a fresh surface after the mic is running.
                // A long idle or display sleep can invalidate even an ordered panel.
                let starting = matches!(phase, 1 | 2) && !matches!(self.phase, 1 | 2);
                if starting {
                    self.renew_panel();
                }
                if starting || (self.phase == 0 && phase != 0) {
                    self.selected = null_mut();
                    self.space_changed();
                    VIS.with_borrow_mut(|v| v.levels.fill(0.));
                }
                self.phase = phase;
                if phase == 0 {
                    let _: () = msg_send![self.panel,orderOut:null_mut::<AnyObject>()];
                }
            }
            if phase > 0 {
                let at = Instant::now();
                if self.next_screen_check.is_none_or(|next| at >= next) {
                    self.place(corner, at);
                    self.next_screen_check = Some(at + Duration::from_millis(75));
                }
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
        let _: () = msg_send![alert,setMessageText:&*string("Golos")];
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
        if std::env::var_os("GOLOS_DEMO_EN").is_some() {
            "../dist/preview-en/frames.json"
        } else {
            "../dist/preview/frames.json"
        },
        serde_json::to_vec(&frames).unwrap(),
    )
    .unwrap();
}

#[test]
fn moves_between_spaces_and_displays() {
    let empty = rect(0., 0., 0., 0.);
    let external = rect(-1920., -200., 1920., 1080.);
    assert_eq!(
        wing_frame(external, empty, empty, false),
        rect(-1152., 848., 384., 32.)
    );
    assert_eq!(
        wing_frame(external, empty, empty, true),
        rect(-400., -135., 384., 32.)
    );
    assert_eq!(
        wing_frame(
            rect(0., 0., 1536., 960.),
            rect(0., 928., 675., 32.),
            rect(861., 928., 675., 32.),
            false
        ),
        rect(491., 928., 554., 32.)
    );
    assert_eq!(follow_screen(0, false, 1, 0, 2, 0), 2);
    assert_eq!(follow_screen(2, true, 3, 1, 2, 2), 3);
    assert_eq!(follow_screen(3, true, 3, 3, 2, 2), 3);
    assert_eq!(follow_screen(3, true, 3, 3, 1, 2), 1);
    assert_eq!(follow_screen(1, false, 2, 2, 0, 1), 2);
}

#[test]
fn panel_returns_after_late_space_change() {
    use PanelAction::*;
    let mut watch = PanelWatch::default();
    let start = Instant::now();
    let tick = |ms| start + Duration::from_millis(ms);
    for i in 0..20 {
        let t = i * 1000;
        // Notification arrives while the old Space is still visible.
        assert_eq!(watch.check(tick(t), true, true, true, true), Raise);
        assert_eq!(watch.check(tick(t + 75), false, true, true, true), Keep);
        assert_eq!(watch.check(tick(t + 150), false, true, false, false), Raise);
        assert_eq!(
            watch.check(tick(t + 525), false, true, false, false),
            Rebuild
        );
        assert_eq!(watch.check(tick(t + 600), false, true, true, true), Keep);
    }
}

#[test]
fn panel_recovers_even_without_notification() {
    use PanelAction::*;
    let mut watch = PanelWatch::default();
    let start = Instant::now();
    let tick = |ms| start + Duration::from_millis(ms);
    assert_eq!(watch.check(start, true, false, false, false), Raise);
    assert_eq!(watch.check(tick(450), false, true, true, true), Raise);
    assert_eq!(watch.check(tick(525), false, true, true, true), Keep);
    assert_eq!(watch.check(tick(600), false, false, true, false), Raise);
    assert_eq!(watch.check(tick(675), false, true, true, true), Keep);
    // A short occlusion should never flash the panel. Persistent losses get
    // one rebuild per incident, even for a long-running recording.
    for t in [750, 30750] {
        for i in 0..300 {
            assert_eq!(
                watch.check(tick(t + 75 * i), false, true, true, false),
                if i == 5 { Rebuild } else { Keep }
            );
        }
        assert_eq!(watch.check(tick(t + 25000), false, true, true, true), Keep);
    }
}

#[test]
fn panel_quick_swipes_only_settle_once() {
    use PanelAction::*;
    let mut watch = PanelWatch::default();
    let start = Instant::now();
    let tick = |ms| start + Duration::from_millis(ms);
    for ms in [0, 150, 300] {
        assert_eq!(watch.check(tick(ms), true, true, true, true), Raise);
    }
    for ms in [450, 600, 675, 750, 825, 900] {
        assert_eq!(
            watch.check(tick(ms), false, true, true, true),
            if ms == 750 { Raise } else { Keep }
        );
    }
}

#[test]
fn presentation_needs_recent_draws() {
    let mut p = Presentation::default();
    let start = Instant::now();
    let tick = |ms| start + Duration::from_millis(ms);
    assert!(p.healthy(start, true, || Some(true)));
    assert!(p.healthy(tick(375), false, || Some(true)));
    assert!(!p.healthy(tick(450), false, || Some(true)));
    assert!(!p.healthy(tick(7 * 3600 * 1000), false, || Some(true)));
    assert!(p.healthy(tick(7 * 3600 * 1000 + 75), true, || Some(true)));
}

#[test]
fn presentation_checks_window_server() {
    let mut p = Presentation::default();
    let start = Instant::now();
    let tick = |ms| start + Duration::from_millis(ms);
    assert!(p.healthy(start, true, || None));
    assert!(p.healthy(tick(75), true, || panic!("polled too early")));
    assert!(!p.healthy(tick(225), true, || Some(false)));
    assert!(!p.healthy(tick(300), true, || panic!("lost negative probe")));
    assert!(p.healthy(tick(450), true, || Some(true)));
}
