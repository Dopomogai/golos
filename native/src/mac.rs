//! Core Graphics and Accessibility. No event record is ever persisted.
use crate::state::Result;
use objc2::{class, msg_send, runtime::AnyObject};
use objc2_foundation::NSString;
use serde_json::{json, Value};
use std::{
    ffi::c_void,
    ptr::null_mut,
    sync::atomic::{AtomicBool, AtomicU32, Ordering},
};
type Ptr = *mut c_void;
type Id = *mut AnyObject;
#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    fn AXUIElementPerformAction(obj: Ptr, action: *const NSString) -> i32;
    fn AXIsProcessTrusted() -> bool;
    fn AXIsProcessTrustedWithOptions(options: Id) -> bool;
    static kAXTrustedCheckOptionPrompt: Id;
    fn AXUIElementCreateApplication(pid: i32) -> Ptr;
    fn AXUIElementCopyAttributeValue(obj: Ptr, key: *const NSString, value: *mut Ptr) -> i32;
    fn AXUIElementSetMessagingTimeout(obj: Ptr, timeout: f32) -> i32;
    fn AXUIElementGetPid(obj: Ptr, pid: *mut i32) -> i32;
    fn AXValueGetValue(value: Ptr, kind: u32, out: *mut i64) -> bool;
    fn AXValueGetTypeID() -> usize;
    fn CGRequestScreenCaptureAccess() -> bool;
    fn CGPreflightScreenCaptureAccess() -> bool;
    fn CGEventTapCreate(
        pos: u32,
        placement: u32,
        opt: u32,
        mask: u64,
        cb: extern "C" fn(Ptr, u32, Ptr, Ptr) -> Ptr,
        user: Ptr,
    ) -> Ptr;
    fn CGEventTapEnable(tap: Ptr, enable: bool);
    fn CGEventTapIsEnabled(tap: Ptr) -> bool;
    fn CGEventGetIntegerValueField(e: Ptr, k: u32) -> i64;
    fn CGEventGetFlags(e: Ptr) -> u64;
    fn CGEventCreateKeyboardEvent(src: Ptr, key: u16, down: bool) -> Ptr;
    fn CGEventKeyboardSetUnicodeString(e: Ptr, n: usize, text: *const u16);
    fn CGEventSetFlags(e: Ptr, flags: u64);
    fn CGEventPost(at: u32, e: Ptr);
    fn CGWindowListCreate(options: u32, relative: u32) -> Ptr;
    fn CGWindowListCopyWindowInfo(options: u32, relative: u32) -> Ptr;
}
#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFRelease(x: Ptr);
    fn CFEqual(x: Ptr, y: Ptr) -> bool;
    static kCFBooleanTrue: Ptr;
    fn CFGetTypeID(x: Ptr) -> usize;
    fn CFStringGetTypeID() -> usize;
    fn CFArrayGetTypeID() -> usize;
    fn CFArrayGetCount(x: Ptr) -> isize;
    fn CFArrayGetValueAtIndex(x: Ptr, i: isize) -> Ptr;
    fn CFRunLoopGetMain() -> Ptr;
    fn CFMachPortInvalidate(port: Ptr);
    fn CFMachPortCreateRunLoopSource(alloc: Ptr, tap: Ptr, order: isize) -> Ptr;
    fn CFRunLoopAddSource(loop_: Ptr, source: Ptr, mode: Ptr);
    static kCFRunLoopCommonModes: Ptr;
}
struct CF(Ptr);
impl Drop for CF {
    fn drop(&mut self) {
        unsafe {
            if !self.0.is_null() {
                CFRelease(self.0)
            }
        }
    }
}
// Only query numeric IDs. No window titles, pixels or Screen Recording grant.
// CGWindowListCreate returns raw CGWindowIDs in pointer-sized slots.
pub fn panel_on_screen(number: isize) -> Option<bool> {
    let id = u32::try_from(number).ok().filter(|n| *n > 0)?;
    unsafe {
        let list = CF(CGWindowListCreate(1, 0)); // kCGWindowListOptionOnScreenOnly
        if list.0.is_null() {
            return None;
        }
        let count = CFArrayGetCount(list.0);
        (count > 0)
            .then(|| (0..count).any(|i| CFArrayGetValueAtIndex(list.0, i) as usize == id as usize))
    }
}
unsafe fn attr(obj: Ptr, name: &str) -> Option<CF> {
    if obj.is_null() {
        return None;
    }
    let mut v = null_mut();
    let k = NSString::from_str(name);
    (AXUIElementCopyAttributeValue(obj, &*k, &mut v) == 0 && !v.is_null()).then(|| CF(v))
}
unsafe fn text(obj: Ptr, name: &str) -> String {
    if let Some(v) = attr(obj, name) {
        if CFGetTypeID(v.0) == CFStringGetTypeID() {
            return (&*(v.0 as *const NSString)).to_string();
        }
    }
    String::new()
}
unsafe fn field(pid: i32) -> Option<CF> {
    if pid <= 0 {
        return None;
    }
    let app = CF(AXUIElementCreateApplication(pid));
    if app.0.is_null() {
        return None;
    }
    AXUIElementSetMessagingTimeout(app.0, 0.18);
    let f = attr(app.0, "AXFocusedUIElement").or_else(|| {
        // An application AX query can fail transiently. The system query
        // must still resolve to the original process and, later, the same field.
        let system = CF(AXUIElementCreateSystemWide());
        if system.0.is_null() {
            return None;
        }
        AXUIElementSetMessagingTimeout(system.0, 0.12);
        attr(system.0, "AXFocusedUIElement")
    })?;
    let mut actual = 0;
    if AXUIElementGetPid(f.0, &mut actual) != 0 || actual != pid {
        return None;
    }
    AXUIElementSetMessagingTimeout(f.0, 0.18);
    Some(f)
}
fn secure(f: &CF) -> bool {
    unsafe { text(f.0, "AXSubrole") == "AXSecureTextField" }
}
pub fn current() -> (i32, String) {
    unsafe {
        let ws: Id = msg_send![class!(NSWorkspace), sharedWorkspace];
        let app: Id = msg_send![ws, frontmostApplication];
        if app.is_null() {
            return (0, String::new());
        }
        let pid: i32 = msg_send![app, processIdentifier];
        let name: *const NSString = msg_send![app, localizedName];
        (
            pid,
            name.as_ref().map(|s| s.to_string()).unwrap_or_default(),
        )
    }
}
pub fn trusted() -> bool {
    unsafe { AXIsProcessTrusted() }
}
// AVCaptureDevice calls back on a background queue. Only the main thread
// may update the WebKit view or install an event tap.
static MIC_CHANGED: AtomicBool = AtomicBool::new(false);
pub fn mic_changed() -> bool {
    MIC_CHANGED.swap(false, Ordering::AcqRel)
}
pub fn request(kind: &str) -> bool {
    unsafe {
        match kind {
            "ax" if !trusted() => {
                // macOS associates the request with the running app. The result
                // is asynchronous and only the user can change the permission.
                let yes: Id = msg_send![class!(NSNumber), numberWithBool:objc2::runtime::Bool::YES];
                let options: Id = msg_send![class!(NSDictionary), dictionaryWithObject:yes, forKey:kAXTrustedCheckOptionPrompt];
                AXIsProcessTrustedWithOptions(options);
                return true;
            }
            "mic" => {
                let media = NSString::from_str("soun");
                let status: isize =
                    msg_send![class!(AVCaptureDevice),authorizationStatusForMediaType:&*media];
                if status == 0 {
                    let cb = block2::RcBlock::new(move |_granted: objc2::runtime::Bool| {
                        MIC_CHANGED.store(true, Ordering::Release);
                    });
                    let _: () = msg_send![class!(AVCaptureDevice),requestAccessForMediaType:&*media, completionHandler:&*cb];
                    return true;
                }
            }
            "screen" if !CGPreflightScreenCaptureAccess() => {
                CGRequestScreenCaptureAccess();
                return true;
            }
            _ => {}
        }
    }
    false
}
pub fn permissions() -> Value {
    unsafe {
        let media = NSString::from_str("soun");
        let status: isize =
            msg_send![class!(AVCaptureDevice),authorizationStatusForMediaType:&*media];
        json!({"mic":status==3,"ax":trusted(),"screen":CGPreflightScreenCaptureAccess()})
    }
}
pub struct Target {
    pub pid: i32,
    pub name: String,
    field: Option<CF>,
    pub title: String,
}
impl Target {
    pub fn fixture() -> Self {
        Self {
            pid: std::process::id() as i32,
            name: "Fixture".into(),
            field: None,
            title: String::new(),
        }
    }
    pub fn capture() -> Result<Self> {
        let (pid, name) = current();
        if !trusted() || pid == 0 {
            return Err("Потрібен дозвіл Доступність".into());
        }
        let f = unsafe { field(pid) };
        if f.as_ref().is_some_and(secure) {
            return Err("Захищене поле".into());
        }
        Ok(Self {
            pid,
            name,
            field: f,
            title: String::new(),
        })
    }
    pub fn bundle_id(&self) -> String {
        unsafe {
            let app: Id = msg_send![class!(NSRunningApplication),runningApplicationWithProcessIdentifier:self.pid];
            if app.is_null() {
                return String::new();
            }
            let id: *const NSString = msg_send![app, bundleIdentifier];
            id.as_ref().map(|s| s.to_string()).unwrap_or_default()
        }
    }
    pub fn supports_send(&self) -> bool {
        matches!(
            self.bundle_id().as_str(),
            "com.openai.codex"
                | "com.openai.chat"
                | "ru.keepcoder.Telegram"
                | "com.tdesktop.Telegram"
                | "com.apple.MobileSMS"
        )
    }
    pub fn load_title(&mut self) {
        self.title = unsafe {
            self.field
                .as_ref()
                .and_then(|x| attr(x.0, "AXWindow"))
                .map(|w| text(w.0, "AXTitle"))
                .unwrap_or_default()
        };
    }
    pub fn focus(&self) -> crate::insertion::Focus {
        use crate::insertion::Focus::*;
        if !trusted() || self.pid != current().0 {
            return Changed;
        }
        let Some(original) = &self.field else {
            return NoOriginal;
        };
        let Some(actual) = (unsafe { field(self.pid) }) else {
            return Missing;
        };
        if secure(&actual) || !unsafe { CFEqual(original.0, actual.0) } || self.pid != current().0 {
            return Changed;
        }
        Same
    }
    pub fn matches(&self) -> bool {
        self.focus() == crate::insertion::Focus::Same
    }
    pub fn occurrences(&self, inserted: &str) -> Option<usize> {
        if inserted.is_empty() {
            return None;
        }
        let value = self.composer_value()?;
        Some(value.matches(inserted).count())
    }
    pub fn value(&self) -> String {
        self.field
            .as_ref()
            .filter(|f| !secure(f))
            .map(|f| unsafe { text(f.0, "AXValue") })
            .unwrap_or_default()
    }
    // A missing AXValue is not proof that a composer is empty.
    fn composer_value(&self) -> Option<String> {
        let field = self.field.as_ref()?;
        if secure(field) {
            return None;
        }
        unsafe {
            let value = attr(field.0, "AXValue")?;
            (CFGetTypeID(value.0) == CFStringGetTypeID())
                .then(|| (&*(value.0 as *const NSString)).to_string())
        }
    }
    pub fn composer_empty(&self) -> bool {
        composer_matches(&self.bundle_id(), self.composer_value().as_deref(), "")
    }
    pub fn selection(&self) -> String {
        self.field
            .as_ref()
            .filter(|f| !secure(f))
            .map(|f| unsafe { text(f.0, "AXSelectedText") })
            .unwrap_or_default()
    }
    pub fn hints(&self) -> Value {
        unsafe {
            let Some(f) = &self.field else {
                return Value::Null;
            };
            if secure(f) {
                return Value::Null;
            }
            let draft = self.value();
            let mut cursor = String::new();
            if let Some(r) = attr(f.0, "AXSelectedTextRange") {
                let mut range = [0i64; 2];
                if CFGetTypeID(r.0) == AXValueGetTypeID()
                    && AXValueGetValue(r.0, 4, range.as_mut_ptr())
                    && range[0] >= 0
                {
                    let utf = draft
                        .encode_utf16()
                        .take(range[0] as usize)
                        .collect::<Vec<_>>();
                    cursor = String::from_utf16_lossy(&utf[utf.len().saturating_sub(500)..]);
                }
            }
            let mut visible = Vec::new();
            if let Some(w) = attr(f.0, "AXWindow") {
                let mut budget = 100;
                scan(
                    w.0,
                    f.0,
                    &mut visible,
                    &mut budget,
                    std::time::Instant::now() + std::time::Duration::from_millis(170),
                    0,
                )
            }
            visible.reverse();
            json!({"app":self.name,"window":self.title.chars().take(180).collect::<String>(),"before_cursor":cursor,"draft":tail(&draft,1500),"visible":tail(&visible.join("\n"),3000)})
        }
    }
    pub fn image(&self) -> Option<String> {
        unsafe {
            use base64::{engine::general_purpose::STANDARD, Engine};
            if !self.matches() || self.title.is_empty() || !CGPreflightScreenCaptureAccess() {
                return None;
            }
            let windows = CF(CGWindowListCopyWindowInfo(1, 0));
            if windows.0.is_null() {
                return None;
            }
            let mut ids = vec![];
            for i in 0..CFArrayGetCount(windows.0) {
                let w = CFArrayGetValueAtIndex(windows.0, i) as Id;
                let get = |key: &str| -> Id {
                    let key = NSString::from_str(key);
                    msg_send![w,objectForKey:&*key]
                };
                let p = get("kCGWindowOwnerPID");
                let title = get("kCGWindowName") as *const NSString;
                let num = get("kCGWindowNumber");
                let layer = get("kCGWindowLayer");
                if p.is_null() || title.is_null() || num.is_null() || layer.is_null() {
                    continue;
                }
                let pid: i32 = msg_send![p, intValue];
                let z: i32 = msg_send![layer, intValue];
                if pid == self.pid && z == 0 && (*title).to_string() == self.title {
                    let id: u32 = msg_send![num, unsignedIntValue];
                    ids.push(id)
                }
            }
            if ids.len() != 1 || ids[0] == 0 {
                return None;
            }
            let dir = tempfile::tempdir().ok()?;
            let path = dir.path().join("window.jpg");
            use std::process::Command;
            if !Command::new("/usr/sbin/screencapture")
                .args(["-x", "-o", "-t", "jpg", "-l", &ids[0].to_string()])
                .arg(&path)
                .output()
                .ok()?
                .status
                .success()
            {
                return None;
            }
            if !Command::new("/usr/bin/sips")
                .args(["-Z", "1280"])
                .arg(&path)
                .output()
                .ok()?
                .status
                .success()
            {
                return None;
            }
            let bytes = std::fs::read(path).ok()?;
            if bytes.len() > 600000 || !self.matches() {
                return None;
            }
            Some(STANDARD.encode(bytes))
        }
    }
}
fn tail(s: &str, n: usize) -> &str {
    let offset = s
        .char_indices()
        .rev()
        .nth(n.saturating_sub(1))
        .map_or(0, |p| p.0);
    &s[offset..]
}
unsafe fn scan(
    node: Ptr,
    focused: Ptr,
    lines: &mut Vec<String>,
    left: &mut usize,
    end: std::time::Instant,
    depth: usize,
) {
    if *left == 0
        || depth > 12
        || lines.len() >= 24
        || std::time::Instant::now() >= end
        || CFEqual(node, focused)
    {
        return;
    }
    *left -= 1;
    match text(node, "AXRole").as_str() {
        "AXStaticText" => {
            let s = text(node, "AXValue");
            if !s.is_empty() {
                lines.push(tail(&s, 1200).into())
            }
            return;
        }
        "AXWindow" | "AXGroup" | "AXWebArea" | "AXScrollArea" | "AXSplitGroup" | "AXList"
        | "AXRow" | "AXTable" | "AXCell" => {}
        _ => return,
    }
    let Some(children) = attr(node, "AXVisibleChildren").or_else(|| attr(node, "AXChildren"))
    else {
        return;
    };
    if CFGetTypeID(children.0) != CFArrayGetTypeID() {
        return;
    }
    for i in (0..CFArrayGetCount(children.0)).rev().take(*left) {
        scan(
            CFArrayGetValueAtIndex(children.0, i),
            focused,
            lines,
            left,
            end,
            depth + 1,
        )
    }
}
// Low 16 bits hold a physical keycode. Upper bits are the required modifiers.
static HOLD: AtomicU32 = AtomicU32::new(63);
static LOCK_KEY: AtomicU32 = AtomicU32::new(u32::MAX);
static DOWN: AtomicBool = AtomicBool::new(false);
static LOCK_DOWN: AtomicBool = AtomicBool::new(false);
static SPACE: AtomicBool = AtomicBool::new(false);
const MODS: u32 = 0x1e0000;
fn binding(key: &str) -> Option<u32> {
    match key {
        "fn" => Some(63),
        "option" => Some(61),
        "control" => Some(62),
        "command" => Some(54),
        "f5" => Some(96),
        "f13" => Some(105),
        "f14" => Some(107),
        "f15" => Some(113),
        _ => {
            let (prefix, letter) = key.split_once(':')?;
            let mods = match prefix {
                "ca" => 0xc0000,
                "cs" => 0x60000,
                _ => return None,
            };
            let [c] = letter.as_bytes() else { return None };
            if !c.is_ascii_lowercase() {
                return None;
            }
            let code = [
                0, 11, 8, 2, 14, 3, 5, 4, 34, 38, 40, 37, 46, 45, 31, 35, 12, 15, 1, 17, 32, 9, 13,
                7, 16, 6,
            ][(c - b'a') as usize];
            Some(mods | code)
        }
    }
}
fn modifier(code: u32) -> bool {
    matches!(code, 61 | 62 | 54 | 63)
}
pub fn valid_keys(key: &str, lock: &str) -> bool {
    binding(key).is_some()
        && (lock.is_empty() || lock != key && binding(lock).is_some_and(|c| !modifier(c)))
}
pub fn reset() {
    for f in [&DOWN, &SPACE, &LOCK_DOWN] {
        f.store(false, Ordering::Relaxed)
    }
}
pub fn configure(key: &str, lock: &str) {
    HOLD.store(binding(key).unwrap_or(63), Ordering::Relaxed);
    LOCK_KEY.store(binding(lock).unwrap_or(u32::MAX), Ordering::Relaxed);
    reset()
}
// Swallow the matching release even if a modifier was lifted first. Never
// swallow plain typing, unrelated shortcuts or autorepeats from another chord.
fn edge(key: u32, flags: u32, kind: u32, binding: u32, held: &AtomicBool) -> Option<bool> {
    if binding == u32::MAX || key != binding & 0xffff {
        return None;
    }
    if kind == 11 && held.swap(false, Ordering::Relaxed) {
        return Some(false);
    }
    if kind == 10 && ((flags & MODS) == (binding & MODS) || held.load(Ordering::Relaxed)) {
        return Some(true);
    }
    None
}
extern "C" fn keyboard(_: Ptr, kind: u32, event: Ptr, _: Ptr) -> Ptr {
    unsafe {
        use crate::app::{enqueue, Action};
        if kind >= 0xfffffffe {
            reset();
            enqueue(Action::Interrupted);
            return event;
        }
        if event.is_null() {
            return event;
        }
        let at = std::time::Instant::now();
        let key = CGEventGetIntegerValueField(event, 9) as u32;
        let hold = HOLD.load(Ordering::Relaxed);
        let flags = CGEventGetFlags(event) as u32;
        if modifier(hold) && key == hold {
            let mask = match hold {
                61 => 0x40,
                62 => 0x2000,
                54 => 0x10,
                _ => 1 << 23,
            };
            let pressed = flags & mask != 0;
            if pressed != DOWN.swap(pressed, Ordering::Relaxed) {
                enqueue(if pressed {
                    Action::Press(at)
                } else {
                    Action::Release
                })
            }
        } else if let Some(pressed) = edge(key, flags, kind, hold, &DOWN) {
            if !pressed {
                enqueue(Action::Release)
            } else if !DOWN.swap(true, Ordering::Relaxed) {
                enqueue(Action::Press(at))
            }
            return null_mut();
        } else if let Some(pressed) = edge(
            key,
            flags,
            kind,
            LOCK_KEY.load(Ordering::Relaxed),
            &LOCK_DOWN,
        ) {
            if pressed && !LOCK_DOWN.swap(true, Ordering::Relaxed) {
                enqueue(Action::Handsfree(at))
            }
            return null_mut();
        } else if key == 49 && (DOWN.load(Ordering::Relaxed) || SPACE.load(Ordering::Relaxed)) {
            if kind == 10 && !SPACE.swap(true, Ordering::Relaxed) {
                enqueue(Action::Toggle)
            }
            if kind == 11 {
                SPACE.store(false, Ordering::Relaxed)
            }
            return null_mut();
        } else if key == 53 && kind == 10 {
            enqueue(Action::Abort)
        }
        event
    }
}
pub fn tap() -> Ptr {
    unsafe {
        if !trusted() {
            return null_mut();
        }
        let t = CGEventTapCreate(
            1,
            0,
            0,
            (1 << 10) | (1 << 11) | (1 << 12),
            keyboard,
            null_mut(),
        );
        if !t.is_null() {
            let source = CF(CFMachPortCreateRunLoopSource(null_mut(), t, 0));
            if source.0.is_null() {
                CFRelease(t);
                return null_mut();
            }
            CFRunLoopAddSource(CFRunLoopGetMain(), source.0, kCFRunLoopCommonModes);
            CGEventTapEnable(t, true)
        }
        t
    }
}
// A revoked or invalidated port must not prevent registration after regrant.
pub fn refresh_tap(t: &mut Ptr, allowed: bool) -> bool {
    if allowed && check(*t) {
        return true;
    }
    if !t.is_null() {
        let old = std::mem::replace(t, null_mut());
        unsafe {
            CFMachPortInvalidate(old);
            CFRelease(old);
        }
        reset();
    }
    if allowed {
        *t = tap();
    }
    check(*t)
}
pub fn check(t: Ptr) -> bool {
    unsafe {
        if t.is_null() {
            return false;
        }
        if !CGEventTapIsEnabled(t) {
            CGEventTapEnable(t, true)
        }
        CGEventTapIsEnabled(t)
    }
}
unsafe fn emit(key: u16, flags: u64, utf: &[u16], mut send: impl FnMut(Ptr, bool)) -> bool {
    for down in [true, false] {
        let e = CF(CGEventCreateKeyboardEvent(null_mut(), key, down));
        if e.0.is_null() {
            return false;
        }
        CGEventSetFlags(e.0, flags);
        if !utf.is_empty() {
            CGEventKeyboardSetUnicodeString(e.0, utf.len(), utf.as_ptr())
        }
        send(e.0, down);
    }
    true
}
unsafe fn post(key: u16, flags: u64, utf: &[u16]) -> bool {
    emit(key, flags, utf, |e, _| CGEventPost(0, e))
}
unsafe fn board() -> Id {
    msg_send![class!(NSPasteboard), generalPasteboard]
}
pub fn copy(text: &str) -> bool {
    unsafe { copy_to(board(), text) }
}
unsafe fn copy_to(pb: Id, text: &str) -> bool {
    let _: isize = msg_send![pb, clearContents];
    let t = NSString::from_str("public.utf8-plain-text");
    let s = NSString::from_str(text);
    msg_send![pb,setString:&*s, forType:&*t]
}
pub struct Paste {
    pb: objc2::rc::Retained<AnyObject>,
    items: objc2::rc::Retained<AnyObject>,
    count: isize,
    pub at: u64,
    pub restore: bool,
}
impl Paste {
    pub fn finish(self) {
        unsafe {
            let pb = &*self.pb;
            let count: isize = msg_send![pb, changeCount];
            if count != self.count {
                return;
            }
            let _: isize = msg_send![pb, clearContents];
            let _: bool = msg_send![pb,writeObjects:&*self.items];
        }
    }
    fn unchanged(&self) -> bool {
        unsafe {
            let pb = &*self.pb;
            let n: isize = msg_send![pb, changeCount];
            n == self.count
        }
    }
    pub fn paste(&self) -> Result<()> {
        unsafe {
            if !self.unchanged() {
                return Err("Буфер обміну змінився. Текст не вставлено.".into());
            }
            if !post(9, 1 << 20, &[]) {
                return Err(crate::insertion::UNCERTAIN.into());
            }
            Ok(())
        }
    }
}
pub fn needs_paste(text: &str) -> bool {
    text.contains('\n') || text.encode_utf16().count() > 160
}
pub fn insert(text: &str, restore: bool, private: bool) -> Result<Option<Paste>> {
    unsafe {
        if !trusted() {
            return Err("Потрібен дозвіл Доступність".into());
        }
        if private {
            // Keep private dictation away from pasteboard history services.
            let line = text.replace('\n', " ");
            if type_chunks(&line, |utf| post(0, 0, utf)) {
                return Ok(None);
            }
            return Err("Приватну фразу не вставлено".into());
        }
        if !needs_paste(text) {
            if type_chunks(text, |utf| post(0, 0, utf)) {
                return Ok(None);
            }
            return Err("Не вдалося вставити".into());
        }
        prepare_paste(board(), text, restore)
    }
}
fn type_chunks(text: &str, mut send: impl FnMut(&[u16]) -> bool) -> bool {
    let mut chunk = Vec::new();
    for ch in text.chars() {
        if chunk.len() + ch.len_utf16() > 18 {
            if !send(&chunk) {
                return false;
            }
            chunk.clear()
        }
        chunk.extend_from_slice(ch.encode_utf16(&mut [0u16; 2]));
    }
    send(&chunk)
}
unsafe fn prepare_paste(pb: Id, text: &str, restore: bool) -> Result<Option<Paste>> {
    use objc2::rc::Retained;
    let items: Retained<AnyObject> = msg_send![class!(NSMutableArray), new];
    let before: isize = msg_send![pb, changeCount];
    if restore {
        let orig: Id = msg_send![pb, pasteboardItems];
        if !orig.is_null() {
            let n: usize = msg_send![orig, count];
            let mut total = 0;
            for i in 0..n {
                let item: Id = msg_send![orig,objectAtIndex:i];
                let types: Id = msg_send![item, types];
                let k: usize = msg_send![types, count];
                let dup: Retained<AnyObject> = msg_send![class!(NSPasteboardItem), new];
                for j in 0..k {
                    let typ: Id = msg_send![types,objectAtIndex:j];
                    let data: Id = msg_send![item,dataForType:typ];
                    if data.is_null() {
                        return Err("Буфер обміну недоступний".into());
                    }
                    let len: usize = msg_send![data, length];
                    total += len;
                    if total > 24 * 1024 * 1024 {
                        return Err("Буфер завеликий для відновлення".into());
                    }
                    let ok: bool = msg_send![&*dup,setData:data, forType:typ];
                    if !ok {
                        return Err("Не вдалося зберегти буфер".into());
                    }
                }
                let _: () = msg_send![&*items,addObject:&*dup];
            }
        }
    }
    let n: isize = msg_send![pb, changeCount];
    if n != before || !copy_to(pb, text) {
        return Err("Буфер змінено".into());
    }
    Ok(Some(Paste {
        pb: Retained::retain(pb).unwrap(),
        items,
        count: msg_send![pb, changeCount],
        at: crate::state::now() + 65,
        restore,
    }))
}

#[test]
fn hotkey_dispatch_without_global_events() {
    use crate::app::{take_test_event, Action};
    // Feed detached CGEvents to our callback. No tap installation or event posting.
    let key = |code, kind, flags| unsafe {
        let e = CF(CGEventCreateKeyboardEvent(null_mut(), code, kind != 11));
        assert!(!e.0.is_null());
        CGEventSetFlags(e.0, flags);
        keyboard(null_mut(), kind, e.0, null_mut()).is_null()
    };
    configure("fn", "");
    assert!(!key(63, 12, 1 << 23));
    assert!(matches!(take_test_event(), Some(Action::Press(_))));
    key(63, 12, 1 << 23);
    assert!(take_test_event().is_none());
    assert!(key(49, 10, 1 << 23));
    assert!(matches!(take_test_event(), Some(Action::Toggle)));
    key(63, 12, 0);
    assert!(matches!(take_test_event(), Some(Action::Release)));
    assert!(key(49, 11, 0));
    assert!(!key(53, 10, 0));
    assert!(matches!(take_test_event(), Some(Action::Abort)));
    for (name, code, mask) in [
        ("control", 62, 0x2000),
        ("option", 61, 64),
        ("command", 54, 16),
        ("f5", 96, 0),
    ] {
        configure(name, "");
        assert_eq!(key(code, if mask == 0 { 10 } else { 12 }, mask), mask == 0);
        assert!(matches!(take_test_event(), Some(Action::Press(_))));
        key(code, if mask == 0 { 11 } else { 12 }, 0);
        assert!(matches!(take_test_event(), Some(Action::Release)));
    }
    configure("ca:k", "cs:k");
    assert!(!key(40, 10, 0));
    assert!(!key(40, 11, 0));
    assert!(key(40, 10, 0xc0000));
    assert!(key(40, 10, 0xc0000));
    assert!(key(40, 11, 0));
    assert!(matches!(take_test_event(), Some(Action::Press(_))));
    assert!(matches!(take_test_event(), Some(Action::Release)));
    assert!(key(40, 10, 0x60000));
    assert!(key(40, 10, 0x60000));
    assert!(key(40, 11, 0));
    assert!(matches!(take_test_event(), Some(Action::Handsfree(_))));
    assert!(take_test_event().is_none());
    assert!(!valid_keys("ca:k", "ca:k"));
    assert!(!valid_keys("aaa", ""));
    assert!(!valid_keys("fn", "control"));
    configure("fn", "");
}

/// Feed only this process's callback. No tap installation and no CGEventPost.
pub fn fixture_fn(down: bool) {
    unsafe {
        let e = CF(CGEventCreateKeyboardEvent(null_mut(), 63, down));
        assert!(!e.0.is_null());
        CGEventSetFlags(e.0, if down { 1 << 23 } else { 0 });
        keyboard(null_mut(), 12, e.0, null_mut());
    }
}

/// Verify actual Quartz Unicode event payloads and an isolated, uniquely named
/// pasteboard. Does not post events, read the general pasteboard or need AX.
pub fn check_insertion() {
    unsafe {
        extern "C" {
            fn CGEventKeyboardGetUnicodeString(
                event: Ptr,
                len: usize,
                count: *mut usize,
                buf: *mut u16,
            );
        }
        let src = "Київ · Golos для 🎙️ Mac, тримай fn";
        let mut out = String::new();
        assert!(type_chunks(src, |u| emit(0, 0, u, |e, down| {
            if down {
                let mut buffer = [0u16; 32];
                let mut n = 0;
                CGEventKeyboardGetUnicodeString(e, buffer.len(), &mut n, buffer.as_mut_ptr());
                out.push_str(&String::from_utf16(&buffer[..n]).unwrap());
            }
        })));
        assert_eq!(out, src);
        let pb: Id = msg_send![class!(NSPasteboard), pasteboardWithUniqueName];
        let read = || {
            let v: *const NSString =
                msg_send![pb,stringForType:&*NSString::from_str("public.utf8-plain-text")];
            v.as_ref().unwrap().to_string()
        };
        assert!(copy_to(pb, "original"));
        for changed in [false, true] {
            let p = prepare_paste(pb, "привіт\nGolos", true).unwrap().unwrap();
            assert_eq!(read(), "привіт\nGolos");
            if changed {
                assert!(copy_to(pb, "new"));
                assert!(!p.unchanged());
            }
            p.finish();
            assert_eq!(read(), if changed { "new" } else { "original" });
        }
        let _: () = msg_send![pb, releaseGlobally];
        println!("Quartz Unicode + private pasteboard restore and interference checks passed");
    }
}

// Both delivery modes require a fresh check of the destination.
// Never synthesize Return or search other windows for a substitute button.
// Codex exposes a paragraph terminator even in an empty AXTextArea.
// Permit exactly one trailing LF there, keeping user whitespace significant.
fn composer_matches(bundle: &str, value: Option<&str>, expected: &str) -> bool {
    value.is_some_and(|actual| {
        actual == expected
            || (bundle == "com.openai.codex" && actual.strip_suffix('\n') == Some(expected))
    })
}

#[test]
fn codex_composer_preserves_everything_but_one_ax_terminator() {
    let app = "com.openai.codex";
    for empty in ["", "\n"] {
        assert!(composer_matches(app, Some(empty), ""));
    }
    for v in [
        None,
        Some(" "),
        Some("\n\n"),
        Some("old\n"),
        Some("\u{200b}"),
    ] {
        assert!(!composer_matches(app, v, ""));
    }
    let sent = "Привіт!\nДругий абзац.";
    assert!(composer_matches(app, Some(sent), sent));
    let with_lf = format!("{sent}\n");
    assert!(composer_matches(app, Some(&with_lf), sent));
    assert!(!composer_matches("com.openai.chat", Some(&with_lf), sent));
    for v in [
        format!("{sent} \n"),
        format!("x{sent}\n"),
        format!("{sent}\n\n"),
    ] {
        assert!(!composer_matches(app, Some(&v), sent));
    }
}

pub struct Draft {
    pub row_id: u64,
    pub reason: &'static str,
    pub target: Target,
    pub text: String,
    pub expires: u64,
    pub automatic: Option<AutoSend>,
}

// Wait for asynchronous paste and composer updates. Only absence of the
// inserted text or an enabled button can be retried, never a button press.
pub struct AutoSend {
    next: u64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Delivery {
    Wait,
    Manual,
    Pressed,
    Uncertain,
}
impl AutoSend {
    pub fn new(now: u64) -> Self {
        Self { next: now + 160 }
    }
    fn poll(&mut self, now: u64, expires: u64, try_once: impl FnOnce() -> Delivery) -> Delivery {
        if now >= expires {
            return Delivery::Manual;
        }
        if now < self.next {
            return Delivery::Wait;
        }
        self.next = now + 120;
        let result = try_once();
        if result != Delivery::Wait {
            self.next = u64::MAX;
        }
        result
    }
}
fn send_label(label: &str) -> bool {
    matches!(
        label.trim().to_lowercase().as_str(),
        "send" | "send message" | "надіслати" | "надіслати повідомлення" | "відправити"
    )
}
impl Draft {
    pub fn poll_auto(&mut self, now: u64) -> Delivery {
        let Some(mut schedule) = self.automatic.take() else {
            return Delivery::Wait;
        };
        let result = schedule.poll(now, self.expires, || self.attempt());
        if result == Delivery::Wait {
            self.automatic = Some(schedule);
        }
        result
    }
    pub fn confirm(mut self) -> bool {
        self.automatic.is_none() && self.attempt() == Delivery::Pressed
    }
    fn attempt(&mut self) -> Delivery {
        use Delivery::*;
        let t = &mut self.target;
        self.reason = "Надсилання зупинено. Перевірте вікно й поле.";
        if self.expires <= crate::state::now() || !t.matches() || self.text.trim().is_empty() {
            return Manual;
        }
        let bundle = t.bundle_id();
        let current = t.composer_value();
        if composer_matches(&bundle, current.as_deref(), "") {
            self.reason = "Вставлення не підтверджено. Перевірте текст.";
            return Wait;
        }
        if !composer_matches(&bundle, current.as_deref(), &self.text) {
            self.reason = "Текст поля не збігається з диктуванням.";
            return Manual;
        }
        let title = t.title.clone();
        t.load_title();
        if title.trim().is_empty() || title != t.title || !t.supports_send() {
            return Manual;
        }
        unsafe {
            let Some(field) = t.field.as_ref() else {
                return Manual;
            };
            let Some(parent) = attr(field.0, "AXParent") else {
                return Manual;
            };
            let Some(children) = attr(parent.0, "AXChildren") else {
                return Manual;
            };
            if CFGetTypeID(children.0) != CFArrayGetTypeID() || CFArrayGetCount(children.0) > 24 {
                return Manual;
            }
            self.reason = "Не вдалося визначити єдину кнопку надсилання.";
            let mut button = None;
            let mut has_field = false;
            for i in 0..CFArrayGetCount(children.0) {
                let node = CFArrayGetValueAtIndex(children.0, i);
                if CFEqual(node, field.0) {
                    has_field = true;
                    continue;
                }
                if text(node, "AXRole") != "AXButton" {
                    continue;
                }
                if send_label(&text(node, "AXTitle")) || send_label(&text(node, "AXDescription")) {
                    if button.is_some() {
                        return Manual;
                    }
                    button = Some(node);
                }
            }
            if !has_field {
                return Manual;
            }
            let Some(node) = button else { return Wait };
            self.reason = "Кнопка надсилання неактивна.";
            if !attr(node, "AXEnabled").is_some_and(|v| CFEqual(v.0, kCFBooleanTrue)) {
                return Wait;
            }
            self.reason = "Під час надсилання змінилося поле або текст.";
            let mut pid = 0;
            if AXUIElementGetPid(node, &mut pid) != 0
                || pid != t.pid
                || !t.matches()
                || !composer_matches(&bundle, t.composer_value().as_deref(), &self.text)
            {
                return Manual;
            }
            t.load_title();
            if title != t.title || self.expires <= crate::state::now() {
                return Manual;
            }
            if AXUIElementPerformAction(node, &*NSString::from_str("AXPress")) == 0 {
                Pressed
            } else {
                // A timeout can also mean that the click has already happened.
                Uncertain
            }
        }
    }
}

#[test]
fn local_send_exercise_presses_once_even_after_an_ambiguous_result() {
    use Delivery::*;
    for outcome in [Pressed, Uncertain, Manual] {
        let mut s = AutoSend::new(0);
        let mut presses = 0;
        for time in [0, 170, 190, 310, 500, 1800] {
            let result = s.poll(time, 1500, || {
                if time < 300 {
                    return Wait;
                }
                presses += 1;
                outcome
            });
            if time == 310 {
                assert_eq!(result, outcome);
            }
            if time == 1800 {
                assert_eq!(result, Manual);
            }
        }
        assert_eq!(presses, 1);
    }
    let mut draft = Draft {
        row_id: 1,
        reason: "",
        target: Target::fixture(),
        text: "demo".into(),
        expires: 500,
        automatic: Some(AutoSend::new(0)),
    };
    assert_eq!(draft.poll_auto(100), Wait);
    assert_eq!(draft.poll_auto(501), Manual);
    assert!(draft.automatic.is_none());
}

#[test]
fn only_explicit_send_buttons() {
    assert!(send_label("Надіслати повідомлення"));
    assert!(!send_label("Resend"));
    assert!(!send_label("Start voice chat"));
    assert!(!send_label("Stop"));
    assert!(!send_label("Dictate"));
    assert!(!send_label("Send money"));
    assert!(!Draft {
        row_id: 1,
        reason: "",
        target: Target::fixture(),
        text: "demo".into(),
        expires: 0,
        automatic: None
    }
    .confirm());
}

#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    fn AXUIElementCreateSystemWide() -> Ptr;
    fn AXUIElementCopyElementAtPosition(root: Ptr, x: f32, y: f32, out: *mut Ptr) -> i32;
    fn AXUIElementSetAttributeValue(
        element: Ptr,
        key: *const NSString,
        value: *const NSString,
    ) -> i32;
    fn CGEventCreate(source: Ptr) -> Ptr;
    fn CGEventGetLocation(event: Ptr) -> objc2_foundation::NSPoint;
}
#[derive(PartialEq, Debug)]
pub struct Selection {
    pub text: String,
    range: [i64; 2],
    title: String,
}
impl Target {
    pub fn editable(&self) -> bool {
        self.matches()
            && self.field.as_ref().is_some_and(|f| unsafe {
                matches!(
                    text(f.0, "AXRole").as_str(),
                    "AXTextField" | "AXTextArea" | "AXComboBox"
                ) || attr(f.0, "AXSelectedTextRange").is_some()
            })
    }
    pub fn selected(&self) -> Option<Selection> {
        if !self.editable() {
            return None;
        }
        let field = self.field.as_ref()?.0;
        unsafe {
            let v = attr(field, "AXSelectedTextRange")?;
            let mut range = [0i64; 2];
            if CFGetTypeID(v.0) != AXValueGetTypeID()
                || !AXValueGetValue(v.0, 4, range.as_mut_ptr())
                || range[0] < 0
                || !(1..=8192).contains(&range[1])
            {
                return None;
            }
            let value = self.selection();
            if value.trim().is_empty() || value.encode_utf16().count() != range[1] as usize {
                return None;
            }
            let title = text(attr(field, "AXWindow")?.0, "AXTitle");
            Some(Selection {
                text: value,
                range,
                title,
            })
        }
    }
    pub fn replace(&self, selection: &Selection, replacement: &str) -> bool {
        if self.selected().as_ref() != Some(selection) || replacement.trim().is_empty() {
            return false;
        }
        let Some(f) = &self.field else { return false };
        unsafe {
            AXUIElementSetAttributeValue(
                f.0,
                &*NSString::from_str("AXSelectedText"),
                &*NSString::from_str(replacement),
            ) == 0
        }
    }
    fn window(&self) -> Option<CF> {
        if current().0 != self.pid || !trusted() {
            return None;
        }
        let app = CF(unsafe { AXUIElementCreateApplication(self.pid) });
        unsafe { attr(app.0, "AXFocusedWindow") }
    }
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Button {
    pub app: String,
    pub bundle: String,
    pub label: String,
    pub identifier: String,
}
unsafe fn button_name(node: Ptr) -> String {
    let mut label = text(node, "AXTitle");
    if label.trim().is_empty() {
        label = text(node, "AXDescription")
    }
    label.split_whitespace().collect::<Vec<_>>().join(" ")
}
impl Button {
    pub fn pointed() -> Option<Self> {
        let target = Target::capture().ok()?;
        if target.pid == std::process::id() as i32 {
            return None;
        }
        let bundle = target.bundle_id();
        if bundle.is_empty() {
            return None;
        }
        unsafe {
            let event = CF(CGEventCreate(null_mut()));
            let system = CF(AXUIElementCreateSystemWide());
            if event.0.is_null() || system.0.is_null() {
                return None;
            }
            let p = CGEventGetLocation(event.0);
            let mut hit = null_mut();
            if AXUIElementCopyElementAtPosition(system.0, p.x as f32, p.y as f32, &mut hit) != 0
                || hit.is_null()
            {
                return None;
            }
            let mut el = CF(hit);
            for _ in 0..5 {
                let mut pid = 0;
                if AXUIElementGetPid(el.0, &mut pid) != 0 || pid != target.pid || secure(&el) {
                    return None;
                }
                if text(el.0, "AXRole") == "AXButton" {
                    let label = button_name(el.0);
                    let identifier = text(el.0, "AXIdentifier");
                    if label.is_empty() || label.chars().count() > 64 || identifier.len() > 256 {
                        return None;
                    }
                    let rule = Self {
                        app: target.name.clone(),
                        bundle,
                        label,
                        identifier,
                    };
                    let window = target.window()?;
                    let found = rule.find(window.0)?;
                    return CFEqual(found.0, el.0).then_some(rule);
                }
                el = attr(el.0, "AXParent")?;
            }
            None
        }
    }
    unsafe fn find(&self, root: Ptr) -> Option<CF> {
        // Refuse a partial or ambiguous search. Only visible window controls.
        let mut queue = vec![CF(CFRetain(root))];
        let mut found = None;
        let start = std::time::Instant::now();
        let mut budget = 300;
        while let Some(el) = queue.pop() {
            if start.elapsed().as_millis() > 350 || budget == 0 {
                return None;
            }
            budget -= 1;
            match text(el.0, "AXRole").as_str() {
                "AXButton" => {
                    if button_name(el.0) == self.label
                        && text(el.0, "AXIdentifier") == self.identifier
                    {
                        if found.is_some() {
                            return None;
                        }
                        found = Some(el);
                    }
                    continue;
                }
                "AXTextField" | "AXTextArea" | "AXStaticText" | "AXImage" | "AXSecureTextField" => {
                    continue
                }
                _ => {}
            }
            let Some(children) =
                attr(el.0, "AXVisibleChildren").or_else(|| attr(el.0, "AXChildren"))
            else {
                continue;
            };
            if CFGetTypeID(children.0) != CFArrayGetTypeID() {
                return None;
            }
            let n = CFArrayGetCount(children.0);
            if n < 0 || n as usize + queue.len() > budget {
                return None;
            }
            for i in 0..n {
                queue.push(CF(CFRetain(CFArrayGetValueAtIndex(children.0, i))))
            }
        }
        found
    }
}
extern "C" {
    fn CFRetain(p: Ptr) -> Ptr;
}
pub struct PendingButton {
    window: CF,
    button: CF,
    pid: i32,
    title: String,
    pub rule: Button,
    pub until: u64,
}
impl PendingButton {
    pub fn prepare(t: &Target, rule: &Button) -> Option<Self> {
        if t.bundle_id() != rule.bundle {
            return None;
        }
        let window = t.window()?;
        let title = unsafe { text(window.0, "AXTitle") };
        let button = unsafe { rule.find(window.0) }?;
        Some(Self {
            window,
            button,
            pid: t.pid,
            title,
            rule: rule.clone(),
            until: crate::state::now() + 15000,
        })
    }
    pub fn confirm(self) -> bool {
        let Ok(t) = Target::capture() else {
            return false;
        };
        if self.until <= crate::state::now() || self.pid != t.pid {
            return false;
        }
        let Some(fresh) = Self::prepare(&t, &self.rule) else {
            return false;
        };
        unsafe {
            let mut pid = 0;
            fresh.title == self.title
                && CFEqual(fresh.window.0, self.window.0)
                && CFEqual(fresh.button.0, self.button.0)
                && AXUIElementGetPid(fresh.button.0, &mut pid) == 0
                && pid == t.pid
                && current().0 == pid
                && crate::state::now() < self.until
                && AXUIElementPerformAction(fresh.button.0, &*NSString::from_str("AXPress")) == 0
        }
    }
}
