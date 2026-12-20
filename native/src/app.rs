use crate::{
    acp::Link,
    archive,
    audio::Mic,
    commands::{self, Intent, Listener},
    mac::{self, Paste, Target},
    provider::{self, Job},
    state::*,
    ui::{self, Ui},
};
use serde_json::{json, Value};
use std::{
    cell::RefCell,
    collections::VecDeque,
    fs,
    sync::{
        atomic::Ordering,
        mpsc::{channel, Receiver, Sender},
    },
    thread,
    time::Instant,
};
pub enum Action {
    Press(Instant),
    Release,
    Abort,
    Interrupted,
    Toggle,
    Handsfree(Instant),
    Wake,
    Space,
    Web(Value),
    Reopen,
    Recheck,
    Menu(isize),
}
enum Work {
    Warm(Session),
    Adopt(Box<Link>),
    Reset,
    Run(Box<Job>, Box<Row>),
    Models,
}
enum Event {
    Edited(Result<String>),
    Update(Result<String>, bool),
    Captured(Result<crate::audio::Captured>),
    Done(Box<Row>, Session),
    Models(Result<Vec<String>>),
}
thread_local! {
 static BENCH:RefCell<Option<Vec<u128>>>=const{RefCell::new(None)};
 static IMMEDIATE:std::cell::Cell<bool>=const{std::cell::Cell::new(false)};
 static ACTIONS:RefCell<VecDeque<Action>>=const{RefCell::new(VecDeque::new())};
 static APP:RefCell<Option<App>>=const{RefCell::new(None)};
}
pub fn enqueue(a: Action) {
    let key = matches!(
        a,
        Action::Press(_) | Action::Release | Action::Toggle | Action::Abort | Action::Handsfree(_)
    );
    ACTIONS.with_borrow_mut(|q| q.push_back(a));
    if key && IMMEDIATE.get() {
        ui::wake_input()
    }
}
pub fn benchmarking() -> bool {
    BENCH.with_borrow(|b| b.is_some())
}
pub fn benchmark(timer: bool) {
    BENCH.with_borrow_mut(|b| *b = Some(vec![]));
    IMMEDIATE.set(!timer);
    start(State::default(), true)
}
fn measure(us: u128) {
    BENCH.with_borrow_mut(|b| {
        let Some(v) = b else { return };
        v.push(us);
        if v.len() == 110 {
            let a = &mut v[10..];
            a.sort_unstable();
            println!(
                "callback to handler, immediate={}, n=100 p50={} us p95={} us max={} us",
                IMMEDIATE.get(),
                a[49],
                a[94],
                a[99]
            );
            std::process::exit(0)
        }
    })
}
fn worker(work: Receiver<Work>, send: Sender<Event>) {
    let mut link: Option<Link> = None;
    while let Ok(op) = work.recv() {
        match op {
            Work::Warm(prior) => {
                if link.is_none() {
                    link = Link::open(prior).ok()
                }
            }
            Work::Reset => link = None,
            Work::Adopt(next) => {
                if let Some(old) = link.replace(*next) {
                    thread::spawn(move || drop(old));
                }
            }
            Work::Models => {
                let reply = send.clone();
                thread::spawn(move || {
                    let _ = reply.send(Event::Models(provider::models()));
                });
            }
            Work::Run(job, mut row) => {
                let test = matches!(row.status.as_str(), "test" | "private" | "retry");
                let mut isolated = None;
                let slot = if test { &mut isolated } else { &mut link };
                let start = Instant::now();
                let r = job.perform(slot).and_then(|text| {
                    if let Some(action) = row.command {
                        return commands::edit(action, text.clone(), &job.config.provider)
                            .inspect_err(|_| row.text = text);
                    }
                    Ok(text)
                });
                row.ms = start.elapsed().as_millis() as u64;
                let session = slot
                    .as_ref()
                    .map(|l| l.session.clone())
                    .unwrap_or_else(|| job.prior.clone());
                row.session = session.id.clone();
                match r {
                    Ok(text) => row.text = text,
                    Err(e) => {
                        row.error = e;
                        *slot = None;
                    }
                }
                if !job.config.continuous {
                    *slot = None;
                }
                if send.send(Event::Done(row, session)).is_err() {
                    break;
                }
            }
        }
    }
}
#[path = "probe.rs"]
mod probe;
use probe::Probe;
fn private_settings(model: String, language: String) -> Config {
    Config {
        provider: "local".into(),
        model,
        language,
        learn: "off".into(),
        terms: vec![],
        continuous: false,
        history: false,
        restore: true,
        ..Config::default()
    }
}
fn private_config(current: &Config) -> Result<Config> {
    let models = provider::local_models();
    let msg="Потрібні whisper-cli і локальна модель. Хмарне диктування призупинено до вимкнення приватного режиму.";
    crate::find_bin("whisper-cli", "GOLOS_WHISPER").ok_or(msg)?;
    let model = models
        .iter()
        .find(|m| **m == current.model)
        .or_else(|| models.iter().find(|m| m.ends_with("ggml-base.bin")))
        .or_else(|| models.first())
        .ok_or(msg)?;
    Ok(private_settings(model.clone(), current.language.clone()))
}
#[test]
fn privacy_never_inherits_cloud_settings() {
    let c = private_settings("missing.bin".into(), "uk".into());
    assert_eq!(c.provider, "local");
    assert!(!c.retain && !c.history && !c.context && !c.screen && !c.continuous);
    assert!(c.terms.is_empty() && c.skills.is_empty() && c.pairs.is_empty());
    assert_eq!(c.learn, "off");
}
struct Watch {
    id: u64,
    original: String,
    before: String,
    after: String,
    previous: String,
    until: u64,
    anchored: bool,
    target: Target,
}
#[path = "voice.rs"]
mod voice;
struct App {
    voice: voice::Voice,
    updates: crate::updates::Cache,
    backup: Option<crate::recovery::Backup>,
    interrupted: bool,
    released: Option<Instant>,
    processing_seconds: u64,
    had_commands: bool,
    ui: Ui,
    state: State,
    work: Sender<Work>,
    events: Receiver<Event>,
    capture_tx: Sender<Event>,
    tap: *mut std::ffi::c_void,
    mic: Option<Mic>,
    listener: Option<Listener>,
    command: Option<Intent>,
    draft: Option<mac::Draft>,
    command_window: Option<(String, bool)>,
    target: Option<Target>,
    locked: bool,
    busy: bool,
    cancelled: bool,
    phase: u8,
    hide: u64,
    last_check: u64,
    was_listening: bool,
    permissions: Value,
    last_active: u64,
    started: u64,
    watch: Option<Watch>,
    pending: Option<(crate::insertion::Check, Option<Paste>, Row)>,
    restore: Option<Paste>,
    last_notice: String,
    models: Vec<String>,
    ready: bool,
    practice: bool,
    trigger_us: Option<u64>,
    first_sample: Option<std::sync::Arc<std::sync::OnceLock<u64>>>,
    private_next: bool,
    private_model: Option<String>,
    rotation: Option<Receiver<Result<Link>>>,
    retry_after: u64,
    reviewer: crate::review::Reviewer,
    probe: Option<Probe>,
}
pub fn start(state: State, smoke: bool) {
    let (tx, rx) = channel();
    let (send, events) = channel();
    let capture_tx = send.clone();
    thread::spawn(move || worker(rx, send));
    if !benchmarking() {
        IMMEDIATE.set(true)
    }
    let mut ui = unsafe { Ui::init(smoke) };
    ui.language(state.english);
    let probe = (smoke && state.ready).then(Probe::default);
    mac::configure(&state.config.key, &state.config.handsfree);
    let tap = if smoke {
        std::ptr::null_mut()
    } else {
        mac::tap()
    };
    APP.with_borrow_mut(|v| {
        *v = Some(App {
            voice: Default::default(),
            updates: if smoke {
                Default::default()
            } else {
                crate::updates::Cache::load()
            },
            backup: None,
            interrupted: false,
            released: None,
            processing_seconds: 0,
            had_commands: false,
            ui,
            state,
            work: tx,
            events,
            capture_tx,
            tap,
            mic: None,
            listener: None,
            command: None,
            draft: None,
            command_window: None,
            target: None,
            locked: false,
            busy: false,
            cancelled: false,
            phase: 0,
            hide: 0,
            last_check: 0,
            was_listening: false,
            permissions: mac::permissions(),
            last_active: now(),
            started: now(),
            watch: None,
            pending: None,
            restore: None,
            last_notice: String::new(),
            models: vec![],
            ready: false,
            practice: false,
            trigger_us: None,
            first_sample: None,
            private_next: false,
            private_model: None,
            rotation: None,
            retry_after: 0,
            reviewer: Default::default(),
            probe,
        })
    });
    ui::run()
}
pub fn tick() {
    APP.with(|v| {
        if let Ok(mut v) = v.try_borrow_mut() {
            if let Some(a) = v.as_mut() {
                a.frame()
            }
        }
    })
}
fn open(path: &str) {
    let _ = std::process::Command::new("/usr/bin/open")
        .arg(path)
        .spawn();
}
impl App {
    fn recheck_access(&mut self, force: bool) {
        if self.ui.smoke || self.mic.is_some() || self.busy {
            return;
        }
        let permissions = mac::permissions();
        let listening = mac::refresh_tap(&mut self.tap, permissions["ax"] == true);
        if force || self.permissions != permissions || listening != self.was_listening {
            self.was_listening = listening;
            self.permissions = permissions;
            self.sync();
        }
    }
    fn sync(&self) {
        if !self.ready {
            return;
        }
        let mut data = serde_json::to_value(&self.state).unwrap();
        data["permissions"] = self.permissions.clone();
        if let Ok(exe) = std::env::current_exe() {
            if let Some(app) = exe
                .ancestors()
                .nth(3)
                .filter(|p| p.extension().is_some_and(|e| e == "app"))
            {
                data["appPath"] = json!(app);
            }
        }
        data["updateAvailable"] = json!(self.updates.available());
        data["wakeArmed"] = json!(self.voice.armed_until > 0);
        data["candidateButton"] = json!(self.voice.candidate);
        data["teaching"] = json!(self.voice.teaching != 0);
        data["parked"] = Value::Null;
        data["listening"] = json!(mac::check(self.tap));
        if !self.ui.smoke {
            let path = root().join("startup-status.json");
            let flags = json!({"pid":std::process::id(),"version":env!("CARGO_PKG_VERSION"),"permissions":data["permissions"],"commands":self.state.config.commands.enabled,"auto_send":self.state.config.commands.auto_send,"archive":self.state.config.archive,"wake":self.voice.armed_until!=0,"configured":self.state.ready,"listening":data["listening"]});
            if !path.is_symlink() && fs::read(&path).ok() != serde_json::to_vec(&flags).ok() {
                let _ = save(&path, &flags);
            }
        }
        data["local"] = json!(provider::local_models());
        data["commandReady"] = json!(commands::model().is_some());
        data["presets"] = json!([commands::defaults(false), commands::defaults(true)]);
        data["models"] = json!(self.models);
        data["agy"] = json!(crate::find_bin("agy", "GOLOS_AGY").is_some());
        data["whisper"] = json!(crate::find_bin("whisper-cli", "GOLOS_WHISPER").is_some());
        data["notice"] = json!(crate::locale::notice(&self.last_notice, self.state.english));
        if self.state.english {
            for row in data["rows"].as_array_mut().unwrap() {
                if let Some(note) = row["delivery"].as_str() {
                    row["delivery"] = json!(crate::locale::notice(note, true));
                }
                if let Some(e) = row["error"].as_str().filter(|e| !e.is_empty()) {
                    row["error"] = json!(crate::locale::notice(e, true));
                }
            }
        }
        data["busy"] = json!(self.busy);
        self.ui.js(&format!("receive({data})"))
    }
    fn persist(&mut self) {
        if self.ui.smoke {
            self.sync();
            return;
        }
        if let Err(e) = self.state.persist() {
            self.last_notice = e;
            self.ui.label("!", "Помилка збереження");
        }
        self.sync()
    }
    fn show(&mut self, msg: &str, failed: bool) {
        self.last_notice = msg.to_string();
        if failed {
            self.phase = 5;
            self.hide = now() + 1800;
            self.ui.label("!", msg)
        }
        self.sync()
    }
    fn record_delivery(&mut self, row_id: u64, notice: &str) {
        self.last_notice = notice.into();
        if let Some(row) = self
            .state
            .rows
            .iter_mut()
            .find(|row| row.id == row_id && row.command == Some(Intent::Send))
        {
            row.delivery = notice.into();
            self.persist();
        } else {
            self.sync();
        }
    }
    fn clear_draft(&mut self) {
        if self.voice.pending.take().is_some() {
            self.ui.offer_send(None);
            self.ui.label("◉", "Golos");
        }
        if let Some(draft) = self.draft.take() {
            self.record_delivery(
                draft.row_id,
                "Надсилання скасовано або час підтвердження минув.",
            );
            self.ui.offer_send(None);
            self.ui.label("◉", "Golos");
        }
    }
    fn poll_delivery(&mut self, t: u64) {
        use mac::Delivery::*;
        let Some(draft) = self.draft.as_mut() else {
            return;
        };
        let row_id = draft.row_id;
        let (label, notice) = match draft.poll_auto(t) {
            Wait => return,
            Pressed => ("↗ ✓", "Натиснуто кнопку надсилання. Перевірте чат."),
            Manual => (
                if self.state.english {
                    "Manual send"
                } else {
                    "Вручну"
                },
                draft.reason,
            ),
            Uncertain => ("↗ !", "Надсилання не підтверджено. Перевірте чат."),
        };
        self.draft = None;
        self.phase = 4;
        self.hide = t + 4000;
        self.ui.label(label, notice);
        self.record_delivery(row_id, notice);
    }
    fn finish(&mut self, mut row: Row, ok: bool) {
        self.busy = false;
        self.last_active = now();
        let private = row.status == "private";
        if private {
            self.private_model = None;
            self.private_next = false;
        }
        if ok {
            row.status = "inserted".into();
            self.phase = 4;
            self.hide = now() + 1100;
            self.ui.label("✓", "Вставлено");
            if row.command == Some(Intent::Send) {
                self.last_notice = if self.target.as_ref().is_some_and(Target::supports_send) {
                    "Поле не було порожнім або його не вдалося перевірити."
                } else {
                    "У цій програмі надішліть повідомлення вручну."
                }
                .into();
                if self.practice {
                    self.last_notice = "Вправа завершена. Надсилання імітовано.".into();
                } else if let (Some(t), Some((initial, automatic))) =
                    (self.target.as_mut(), self.command_window.take())
                {
                    self.last_notice = "Надсилання зупинено. Перевірте вікно й поле.".into();
                    t.load_title();
                    if !initial.is_empty() && t.title == initial && t.matches() && t.supports_send()
                    {
                        let at = now();
                        if automatic {
                            self.ui.label("↗ …", "Перевіряю чернетку");
                            self.last_notice = "Перевіряю чернетку".into();
                        } else {
                            self.ui.offer_send(Some(t));
                            self.ui.show_send_prompt();
                            self.last_notice = "Підтвердьте надсилання в меню Golos".into();
                        }
                        self.draft = Some(mac::Draft {
                            row_id: row.id,
                            reason: "Вставлення не підтверджено. Перевірте текст.",
                            target: self.target.take().unwrap(),
                            text: row.text.clone(),
                            expires: at + if automatic { 2000 } else { 15000 },
                            automatic: automatic.then(|| mac::AutoSend::new(at)),
                        });
                    }
                }
                row.delivery = self.last_notice.clone();
                if !self.practice && self.draft.is_none() {
                    self.hide = now() + 4500;
                    let label = if self.state.english {
                        "Manual send"
                    } else {
                        "Вручну"
                    };
                    self.ui.label(label, &self.last_notice);
                }
            } else if !private
                && !self.practice
                && !matches!(
                    row.command,
                    Some(Intent::Shorten | Intent::English | Intent::List | Intent::Bold)
                )
                && self.state.config.learn != "off"
                && self.state.config.history
            {
                if let Some(target) = self.target.take() {
                    // Posted key and paste events arrive asynchronously in the target.
                    // Only learn after we actually observe this insertion, never an unrelated field.
                    self.watch = Some(Watch {
                        id: row.id,
                        original: row.text.clone(),
                        before: String::new(),
                        after: String::new(),
                        previous: String::new(),
                        until: now() + 180000,
                        anchored: false,
                        target,
                    });
                }
            }
        } else if self.cancelled && self.interrupted && row.audio {
            row.status = "recovered".into();
            self.phase = 0;
            self.ui.label("◉", "Golos");
            self.last_notice = "Запис перервано. Відкрийте Тред і натисніть «Повторити».".into();
        } else if self.cancelled {
            row.status = "cancelled".into();
            row.text.clear();
            if row.audio {
                let p = audio_path(row.id);
                if !p.is_symlink() && fs::remove_file(p).is_ok() {
                    row.audio = false;
                } else {
                    self.last_notice = "Не вдалося видалити скасований запис.".into();
                }
            }
            self.phase = 0;
            self.ui.label("◉", "Скасовано");
        } else if row.status == "retry" && row.error.is_empty() {
            self.phase = 4;
            self.hide = now() + 900;
            self.ui.label("✓", "Відновлено в треді")
        } else {
            row.status = "error".into();
            if row.error.is_empty() {
                row.error = if private || !self.state.config.history {
                    "Фокус змінився. Текст не вставлено.".into()
                } else {
                    "Фокус змінився. Скопіюйте текст із треду.".into()
                }
            }
            self.show(&row.error, true);
            self.hide = now() + 4500;
        }
        self.target = None;
        if private {
            self.last_notice = if ok {
                "Приватну фразу оброблено локально без запису в історію.".into()
            } else {
                "Приватну фразу скасовано або не вдалося вставити. Текст не збережено.".into()
            };
            self.sync()
        } else {
            if !self.ui.smoke && archive::transcript(&self.state.config, &row).is_err() {
                self.last_notice = archive::WARNING.into();
                self.ui.label("!", archive::WARNING);
            }
            if row.handsfree.is_some() {
                row.total_ms = self.released.take().map(|t| t.elapsed().as_millis() as u64);
            }
            if let Some(existing) = self
                .state
                .rows
                .iter_mut()
                .find(|r| r.id == row.id && r.status == "pending")
            {
                *existing = row;
            } else {
                self.state.push(row);
            }
            self.persist()
        }
    }
    fn done(&mut self, row: Row, session: Session) {
        if row.status == "test" {
            self.busy = false;
            self.phase = 0;
            self.ui.label("◉", "Golos");
            if row.error.is_empty() {
                self.show(&format!("Тест · {} мс · {}", row.ms, row.text), false)
            } else {
                self.show(&row.error, true);
                self.hide = now() + 4500;
            }
            return;
        }
        if row.provider == "helium" && row.status != "retry" && self.cancelled {
            self.reset("reset", false);
        } else if row.provider == "helium" && row.status != "retry" && self.state.config.continuous
        {
            self.state.session = session;
            if row.ms >= 15000 {
                self.state.session.slow = 3;
            }
            if row.error.is_empty() {
                self.state.recent.clear();
            }
            self.state.last_turn = now()
        }
        if !row.error.is_empty() || self.cancelled || row.status == "retry" {
            self.finish(row, false);
            return;
        }
        // A change while transcription is in flight must never arm an automatic send.
        if row.command == Some(Intent::Send)
            && self.command_window.as_ref().is_some_and(|(_, auto)| *auto)
            && (!self.state.config.commands.auto_send
                || !self.state.config.commands.enabled
                || !self
                    .target
                    .as_ref()
                    .is_some_and(|t| t.matches() && t.composer_empty()))
        {
            self.command_window = None;
        }
        if self.practice && row.status == "private" {
            self.finish(row, false);
            return;
        }
        if self.practice {
            self.ui.js(&format!("practiceResult({})", json!(row.text)));
            self.finish(row, true);
            return;
        }
        self.pending = Some((crate::insertion::Check::new(now()), None, row));
    }
    fn poll_insertion(&mut self, t: u64) {
        use crate::insertion::{Focus, Step};
        if !self
            .pending
            .as_ref()
            .is_some_and(|(check, _, _)| t >= check.next || self.cancelled)
        {
            return;
        }
        let (mut check, paste, mut row) = self.pending.take().unwrap();
        if !check.posted() {
            if let Some(prev) = self.restore.take() {
                prev.finish()
            }
        }
        let target = self.target.as_ref();
        let private = row.status == "private";
        let step = if self.cancelled {
            Step::Failed(crate::insertion::UNCERTAIN)
        } else {
            let focus = target.map_or(Focus::NoOriginal, Target::focus);
            check.poll(now(), focus, || {
                target.and_then(|v| v.occurrences(&row.text))
            })
        };
        match step {
            Step::Wait => self.pending = Some((check, paste, row)),
            Step::Failed(reason) => {
                if let Some(p) = paste.filter(|p| p.restore) {
                    p.finish();
                }
                // An abort after dispatch must not delete the only recoverable
                // copy or arm Send. No event can be recalled once posted.
                if check.posted() {
                    self.cancelled = false;
                }
                row.error = reason.into();
                self.finish(row, false)
            }
            Step::Confirmed => self.finish(row, true),
            Step::Dispatch => {
                let before = if private || (paste.is_none() && mac::needs_paste(&row.text)) {
                    None
                } else {
                    let count = target.and_then(|v| v.occurrences(&row.text));
                    // Reading AXValue can take time. Recheck immediately
                    // before issuing a key event, including Cmd+V.
                    let focus = target.map_or(Focus::NoOriginal, Target::focus);
                    match check.poll(now(), focus, || None) {
                        Step::Wait => {
                            self.pending = Some((check, paste, row));
                            return;
                        }
                        Step::Failed(reason) => {
                            if let Some(p) = paste.filter(|p| p.restore) {
                                p.finish();
                            }
                            row.error = reason.into();
                            self.finish(row, false);
                            return;
                        }
                        Step::Dispatch => count,
                        Step::Confirmed => unreachable!(),
                    }
                };
                let result = if let Some(mut p) = paste {
                    let result = p.paste();
                    if p.restore {
                        if result.is_ok() {
                            p.at = now() + 1500;
                            self.restore = Some(p);
                        } else {
                            p.finish();
                        }
                    }
                    result.map(|_| None)
                } else {
                    mac::insert(&row.text, self.state.config.restore, private)
                };
                match result {
                    Ok(Some(p)) => {
                        // The 65 ms pasteboard settling interval starts after the
                        // clipboard snapshot. No key event has been posted yet.
                        let mut ready = crate::insertion::Check::new(now());
                        ready.next = p.at;
                        self.pending = Some((ready, Some(p), row));
                    }
                    Ok(None) if private => self.finish(row, true),
                    Ok(None) => {
                        check.dispatched(now(), before);
                        self.pending = Some((check, None, row));
                    }
                    Err(e) => {
                        row.error = e;
                        self.finish(row, false)
                    }
                }
            }
        }
    }
    fn frame(&mut self) {
        let t = now();
        if self.ui.smoke
            && t.saturating_sub(self.started) > if self.probe.is_some() { 90_000 } else { 12_000 }
        {
            eprintln!("UI timeout");
            std::process::exit(3)
        }
        while let Some(a) = ACTIONS.with_borrow_mut(|q| q.pop_front()) {
            if let Err(e) = self.handle(a) {
                self.show(&e, true)
            }
        }
        self.voice_tick(t);
        if self.busy && self.phase == 3 {
            if let Some(start) = self.released {
                let secs = start.elapsed().as_secs();
                if secs >= 3 && secs != self.processing_seconds {
                    self.processing_seconds = secs;
                    self.ui.label(&format!("••• {secs}s"), "Обробка");
                }
            }
        }
        if self.backup.as_ref().is_some_and(|b| b.failed())
            && self.mic.is_some()
            && self.last_notice != "Не вдалося зберегти WAV на цьому Mac."
        {
            self.last_notice = "Не вдалося зберегти WAV на цьому Mac.".into();
            self.ui.label("● !", &self.last_notice);
        }
        if let Some(result) = self.listener.as_ref().and_then(Listener::poll) {
            self.listener = None;
            match result {
                Err(msg) => {
                    if self.voice.by_voice {
                        let _ = self.handle(Action::Interrupted);
                    }
                    self.show(&msg, false);
                    self.ui
                        .label("!", "Команди недоступні. Завершіть запис клавішею.")
                }
                Ok(hit) if hit.cut == Some(0) && hit.action != Intent::Cancel => {
                    if let Err(msg) = self.standalone(hit.action) {
                        self.show(&msg, true)
                    }
                }
                Ok(hit) if hit.action == Intent::Cancel => {
                    let _ = self.handle(Action::Abort);
                }
                Ok(hit) => {
                    self.locked = false;
                    self.command = hit.cut.map(|_| hit.action);
                    self.complete(hit.cut);
                }
            }
        }
        while let Ok(ev) = self.events.try_recv() {
            match ev {
                Event::Update(result, manual) => {
                    if let Ok(tag) = &result {
                        self.updates.tag = tag.clone();
                        self.updates.store();
                        if self.updates.available()
                            && self.mic.is_none()
                            && !self.busy
                            && self.phase == 0
                            && self.voice.armed_until == 0
                        {
                            self.ui.label("◉ ↑", "Перевірити оновлення");
                        }
                        self.sync();
                    }
                    if !manual {
                        continue;
                    }
                    let (text, newer) = result
                        .and_then(|tag| crate::updates::describe(&tag))
                        .unwrap_or_else(|msg| (msg, false));
                    self.ui.js(&format!(
                        "releaseInfo({},{newer})",
                        json!(crate::locale::notice(&text, self.state.english))
                    ));
                }
                Event::Edited(result) => self.edited(result),
                Event::Captured(result) => self.captured(result),
                Event::Done(r, s) => self.done(*r, s),
                Event::Models(r) => match r {
                    Ok(m) => {
                        self.models = m;
                        self.show("Каталог оновлено", false)
                    }
                    Err(e) => self.show(&e, true),
                },
            }
        }
        self.poll_insertion(t);
        if self.restore.as_ref().is_some_and(|p| t >= p.at) {
            self.restore.take().unwrap().finish()
        }
        self.poll_delivery(t);
        if self.draft.as_ref().is_some_and(|d| t >= d.expires) {
            self.clear_draft();
            self.show("Чернетка залишилась у полі. Надішліть її вручну.", false);
        }
        if self.phase >= 4 && t >= self.hide {
            self.phase = 0;
            if let Some(draft) = &self.draft {
                if draft.automatic.is_none() {
                    self.ui.show_send_prompt();
                }
            } else if self.private_next {
                self.ui.label("◇", "Приватна фраза · лише локально")
            } else {
                self.ui.label("◉", "Golos")
            }
        }
        if self.mic.as_ref().is_some_and(|m| m.failed())
            || (self.mic.is_some()
                && t.saturating_sub(self.started) >= crate::audio::MAX_SECONDS * 1000)
        {
            self.locked = false;
            self.release()
        }
        let level = self.mic.as_ref().map_or(0., |m| {
            f32::from_bits(m.peak.load(Ordering::Relaxed)) * 16. * self.state.config.sensitivity
        });
        self.ui
            .animate(self.phase, level as f64, self.state.config.corner);
        if let Some(probe) = self.probe.as_mut() {
            probe.step(t, self.mic.is_some(), &self.state, self.rotation.is_some());
        }
        if mac::mic_changed() {
            self.recheck_access(true);
        }
        if (!self.ui.smoke || self.probe.is_some()) && t.saturating_sub(self.last_check) >= 1000 {
            self.last_check = t;
            self.recheck_access(false);
            if self.mic.is_none() && !self.busy && self.state.ready {
                if !self.ui.smoke
                    && !self.private_next
                    && self.voice.armed_until == 0
                    && self.state.config.check_updates
                    && t.saturating_sub(self.last_active) >= 15000
                    && self.updates.due(t)
                {
                    self.check_update(false)
                }
                self.observe();
                if t.saturating_sub(self.last_active) >= 5000
                    && !self.private_next
                    && !self.ui.smoke
                    && (self.reviewer.idle(&mut self.state) || self.state.daily_review(t))
                {
                    self.persist()
                }
                if !self.private_next
                    && self.state.session.idle_due(
                        &self.state.config,
                        t.saturating_sub(self.last_active),
                        self.watch.as_ref().is_some_and(|w| !w.previous.is_empty()),
                    )
                {
                    self.rotate_idle(t);
                }
            }
        }
    }
    // Prepare a second, empty session off the dictation queue. The first one
    // remains usable until a second idle check accepts this exact candidate.
    fn rotate_idle(&mut self, t: u64) {
        if t < self.retry_after {
            return;
        }
        let Some(rx) = &self.rotation else {
            let (tx, rx) = channel();
            self.rotation = Some(rx);
            thread::spawn(move || {
                let _ = tx.send(Link::open(Session::default()));
            });
            return;
        };
        let result = rx.try_recv();
        if matches!(result, Err(std::sync::mpsc::TryRecvError::Empty)) {
            return;
        }
        self.rotation = None;
        if let Ok(Ok(link)) = result {
            if self.work.send(Work::Adopt(Box::new(link))).is_ok() {
                self.state.rotate("compact", true);
                self.persist();
                return;
            }
        }
        self.retry_after = t + 60_000;
        self.show(
            "Не вдалося підготувати нову сесію. Попередня залишається активною.",
            false,
        );
    }
    fn invalidate_candidate(&mut self) {
        if let Some(rx) = self.rotation.take() {
            thread::spawn(move || drop(rx));
        }
    }
    fn reset(&mut self, reason: &str, keep: bool) {
        self.invalidate_candidate();
        self.retry_after = 0;
        let _ = self.work.send(Work::Reset);
        self.state.rotate(reason, keep)
    }
    fn observe(&mut self) {
        let Some(mut w) = self.watch.take() else {
            return;
        };
        if now() > w.until || !w.target.matches() {
            return;
        }
        let text = w.target.value();
        if !w.anchored {
            if text.len() > 100000 || text.matches(&w.original).count() != 1 {
                return;
            }
            if let Some((before, after)) = text.split_once(&w.original) {
                w.before = before.into();
                w.after = after.into();
                w.anchored = true;
                self.watch = Some(w);
            }
            return;
        }
        let Some(fragment) = text
            .strip_prefix(&w.before)
            .and_then(|v| v.strip_suffix(&w.after))
        else {
            return;
        };
        if fragment == w.original || fragment.is_empty() {
            w.previous.clear();
            self.watch = Some(w);
            return;
        }
        if w.previous != fragment {
            w.previous = fragment.into();
            self.watch = Some(w);
            return;
        }
        if let Some(pair) = correction(&w.original, fragment) {
            if let Some(row) = self.state.rows.iter_mut().find(|r| r.id == w.id) {
                row.edit = fragment.into();
                row.edit_source = "field".into();
                let session = row.session.clone();
                self.state.observe(w.id, &session, pair);
                self.last_active = now();
                self.ui.label("◉⁺", "Нова правка у словнику");
                self.persist()
            }
        }
    }
    fn press(&mut self, down: Instant) -> Result<()> {
        let us = down.elapsed().as_micros();
        if benchmarking() {
            measure(us);
            return Ok(());
        }
        if self.locked {
            self.locked = false;
            self.release();
            return Ok(());
        }
        if self
            .pending
            .as_ref()
            .is_some_and(|(check, _, _)| check.posted())
        {
            // Never drop a new hotkey while awaiting readback of a previous paste.
            self.poll_insertion(now());
            if let Some((_, _, mut row)) = self.pending.take() {
                row.error = crate::insertion::UNCERTAIN.into();
                self.finish(row, false)
            }
        }
        if self.busy || self.mic.is_some() {
            return Ok(());
        }
        self.clear_draft();
        self.voice.standby = None;
        self.voice.teaching = 0;
        self.voice.selection = None;
        self.command_window = None;
        self.command = None;
        self.listener = None;
        self.trigger_us = Some(us as u64);
        self.watch = None;
        self.last_active = now();
        self.cancelled = false;
        self.last_notice.clear();
        self.invalidate_candidate();
        let target = if self.probe.is_some() {
            Target::fixture()
        } else {
            mac::Target::capture()?
        };
        if self.voice.by_voice && !target.editable() {
            return Err("Виберіть поле для диктування".into());
        }
        if !self.state.ready {
            self.ui.open("providers");
            return Err("Виберіть підключення і натисніть «Зберегти»".into());
        }
        self.private_model = if self.private_next {
            if target.pid == std::process::id() as i32 {
                return Err("Виберіть поле в іншій програмі для приватної фрази".into());
            }
            Some(private_config(&self.state.config)?.model)
        } else {
            None
        };
        let mic = if self.probe.is_some() {
            Mic::fixture()
        } else {
            Mic::start(down)
        };
        if !self.private_next && self.state.config.provider == "helium" {
            if self.state.config.per_app && self.state.switch_app(&target.bundle_id()) {
                let _ = self.work.send(Work::Reset);
                self.retry_after = 0;
            }
            let _ = self.work.send(Work::Warm(self.state.session.clone()));
        }
        self.practice = target.pid == std::process::id() as i32;
        if self.practice {
            self.ui.open("setup");
            if self.probe.is_some() {
                self.ui.js("practiceResult('')");
            }
        }
        self.started = now();
        self.interrupted = false;
        self.had_commands = false;
        self.released = None;
        self.processing_seconds = 0;
        let c = &self.state.config;
        self.backup = if !self.ui.smoke && !self.private_next && c.history && c.retain {
            crate::recovery::Backup::start(&root(), self.started, &c.provider, mic.samples.clone())
                .map_err(|_| {
                    self.last_notice = "Не вдалося зберегти WAV на цьому Mac.".into();
                })
                .ok()
        } else {
            None
        };
        self.first_sample = Some(mic.first.clone());
        self.mic = Some(mic);
        self.target = Some(target);
        self.phase = 1;
        if self.private_next {
            self.ui.label("● ◇", "Приватно · Whisper")
        } else {
            self.ui.label("●", "Запис")
        };
        Ok(())
    }
    fn retire_capture(&mut self, discard: bool) {
        if let Some(backup) = self.backup.take() {
            backup.close(discard);
            if !discard {
                match crate::recovery::recover(&root(), &mut self.state) {
                    Ok(n) if n > 0 => {
                        self.last_notice =
                            "Запис перервано. Відкрийте Тред і натисніть «Повторити».".into()
                    }
                    _ => self.last_notice = "Не вдалося зберегти WAV на цьому Mac.".into(),
                }
                self.sync();
            }
        }
    }
    fn release(&mut self) {
        if self.locked {
            return;
        }
        self.complete(None);
    }
    fn complete(&mut self, cut: Option<usize>) {
        self.voice.selection = None;
        self.voice.by_voice = false;
        self.listener = None;
        let Some(mic) = self.mic.take() else { return };
        self.phase = 3;
        self.busy = true;
        self.released = Some(Instant::now());
        self.ui.label("•••", "Обробка");
        let tx = self.capture_tx.clone();
        let c = &self.state.config;
        let keep_original =
            !self.ui.smoke && self.private_model.is_none() && c.history && c.retain && c.archive;
        thread::spawn(move || {
            let _ = tx.send(Event::Captured(mic.finish(cut, keep_original)));
        });
    }
    fn captured(&mut self, result: Result<crate::audio::Captured>) {
        if self.cancelled {
            self.retire_capture(!self.interrupted);
            self.busy = false;
            self.target = None;
            self.phase = 0;
            self.ui.label("◉", "Скасовано");
            return;
        }
        let crate::audio::Captured { wav, original } = match result {
            Ok(v) => v,
            Err(e) => {
                self.retire_capture(e == "Коротке натискання");
                self.busy = false;
                self.target = None;
                if e == "Коротке натискання" {
                    self.phase = 0;
                    self.ui.label("◉", "Golos")
                } else {
                    self.show(&e, true)
                }
                return;
            }
        };
        let target = self.target.as_mut().unwrap();
        let c = &self.state.config;
        let mut row = Row {
            id: self.backup.as_ref().map_or_else(now, |b| b.id),
            app: target.name.clone(),
            handsfree: Some(self.had_commands),
            status: "voice".into(),
            command: self.command.take(),
            trigger_us: self.trigger_us,
            first_us: self.first_sample.take().and_then(|s| s.get().copied()),
            ..Default::default()
        };
        if self.private_model.is_some() {
            row.status = "private".into();
            self.dispatch(row, wav, Value::Null, None);
            return;
        }
        let mut ctx = Value::Null;
        let mut image = None;
        if !self.practice
            && c.context
            && !matches!(c.provider.as_str(), "local" | "deepgram")
            && target.matches()
        {
            target.load_title();
            ctx = target.hints();
            if c.screen && c.provider == "helium" && ctx["visible"].as_str() == Some("") {
                image = target.image()
            }
        }
        row.context = !ctx.is_null();
        row.screen = image.is_some();
        if c.retain && c.history {
            if !self.ui.smoke {
                let full = archive::original(c, &row, original.as_deref());
                let body = archive::audio(c, &row, &wav);
                if full.is_err() || body.is_err() {
                    self.last_notice = archive::WARNING.into();
                }
            }
            row.audio = store_audio(&audio_path(row.id), &wav).is_ok();
            if row.audio && !self.ui.smoke {
                let mut pending = row.clone();
                pending.provider = c.provider.clone();
                pending.mode = c.mode.clone();
                pending.status = "pending".into();
                self.state.push(pending);
                if self.state.persist().is_ok() {
                    self.retire_capture(true);
                } else {
                    self.retire_capture(false);
                }
            } else if !row.audio {
                self.retire_capture(false);
                self.last_notice = "Не вдалося зберегти WAV на цьому Mac.".into()
            }
        }
        self.dispatch(row, wav, ctx, image)
    }
    fn dispatch(&mut self, mut row: Row, wav: Vec<u8>, ctx: Value, image: Option<String>) {
        self.busy = true;
        self.phase = 3;
        self.cancelled = false;
        self.ui.label("•••", "Обробка");
        let test = matches!(row.status.as_str(), "test" | "private" | "retry");
        let mut c = self.state.config.clone();
        if test {
            c.terms.clear();
            c.pairs.clear();
            c.skills.clear();
            c.continuous = false;
            c.context = false
        }
        if row.status == "private" {
            c = private_settings(self.private_model.clone().unwrap_or_default(), c.language);
        }
        row.provider = c.provider.clone();
        row.mode = c.mode.clone();
        let job = Job {
            config: c,
            prior: if test {
                Session::default()
            } else {
                self.state.session.clone()
            },
            recent: if test {
                vec![]
            } else {
                self.state.recent.clone()
            },
            ctx,
            image,
            wav,
        };
        if self
            .work
            .send(Work::Run(Box::new(job), Box::new(row)))
            .is_err()
        {
            self.busy = false;
            self.show("Перезапустіть Golos", true)
        }
        self.sync()
    }
    fn handle(&mut self, a: Action) -> Result<()> {
        match a {
            Action::Press(down) => {
                self.voice.by_voice = false;
                self.press(down)?
            }
            Action::Handsfree(down) => {
                if self.mic.is_some() {
                    self.locked = false;
                    self.release()
                } else if !self.busy {
                    self.press(down)?;
                    self.handle(Action::Toggle)?
                }
            }
            Action::Release => self.release(),
            Action::Toggle => {
                if let Some(mic) = &self.mic {
                    let c = &self.state.config;
                    if !self.locked
                        && self.probe.is_none()
                        && c.commands.active(&c.mode, self.private_next)
                    {
                        let mut settings = c.commands.for_provider(&c.provider);
                        if self.voice.by_voice {
                            if settings.silence == 0 {
                                settings.silence = 5
                            }
                            settings.phrases.remove(&Intent::Learned);
                            settings.phrases.remove(&Intent::Send);
                        } else {
                            if !self.practice && settings.selection {
                                self.voice.selection =
                                    self.target.as_ref().and_then(Target::selected)
                            }
                            if self.practice
                                || !self.target.as_ref().is_some_and(|t| {
                                    self.state.buttons.iter().any(|b| b.bundle == t.bundle_id())
                                })
                            {
                                settings.phrases.remove(&Intent::Learned);
                            }
                        }
                        self.had_commands = settings.phrases.values().any(|v| !v.trim().is_empty());
                        self.listener = Some(Listener::start(mic.samples.clone(), settings));
                        if !self.practice
                            && c.commands
                                .phrases
                                .get(&Intent::Send)
                                .is_some_and(|p| !p.is_empty())
                        {
                            if let Some(t) = self.target.as_mut().filter(|t| t.supports_send()) {
                                t.load_title();
                                let automatic = c.commands.auto_send;
                                if !self.voice.by_voice
                                    && (!automatic || (t.editable() && t.composer_empty()))
                                {
                                    self.command_window = Some((t.title.clone(), automatic));
                                }
                            }
                        }
                    }
                    self.locked = true;
                    self.phase = 2;
                    self.ui.label(
                        if self.had_commands {
                            "● CMD"
                        } else {
                            "●  ⌁"
                        },
                        "Вільні руки",
                    )
                }
            }
            Action::Space => self.ui.space_changed(),
            Action::Abort | Action::Wake | Action::Interrupted => {
                let explicit = matches!(a, Action::Abort);
                if !explicit {
                    self.interrupted = true;
                }
                let update = self.voice.armed_until != 0 || self.voice.teaching != 0;
                self.clear_draft();
                self.disarm();
                self.voice.teaching = 0;
                self.voice.selection = None;
                if matches!(a, Action::Wake) {
                    self.invalidate_candidate();
                    mac::reset();
                    self.watch = None
                }
                if self.busy {
                    self.cancelled = true
                }
                self.listener = None;
                self.command = None;
                if let Some(mic) = self.mic.take() {
                    drop(mic);
                    self.retire_capture(explicit);
                    self.target = None;
                    self.locked = false;
                    self.phase = 0;
                    self.ui.label("◉", "Скасовано")
                }
                if update {
                    self.sync()
                }
            }
            Action::Recheck => self.recheck_access(false),
            Action::Reopen => {
                self.recheck_access(false);
                self.ui.reveal();
            }
            Action::Menu(i) => match i {
                0..=5 => {
                    self.sync();
                    self.ui.open(
                        [
                            "thread",
                            "providers",
                            "dictionary",
                            "skills",
                            "settings",
                            "setup",
                        ][i as usize],
                    );
                }
                6 => {
                    let t = Target::capture()?.selection();
                    if self.state.config.terms.len() < 2000
                        && !t.trim().is_empty()
                        && t.len() <= 180
                        && !self.state.config.terms.contains(&t)
                    {
                        self.state.config.terms.push(t);
                        self.persist()
                    }
                }
                ui::WAKE_TAG => self.arm()?,
                ui::CONFIRM_TAG => {
                    if let Some(p) = self.voice.pending.take() {
                        self.ui.offer_send(None);
                        self.ui.label("◉", "Golos");
                        let ok = p.confirm();
                        self.show(
                            if ok {
                                "Кнопку натиснуто"
                            } else {
                                "Дію не виконано. Перевірте вікно"
                            },
                            !ok,
                        );
                        return Ok(());
                    }
                    if let Some(draft) = self.draft.take() {
                        self.ui.offer_send(None);
                        let row_id = draft.row_id;
                        let ok = draft.confirm();
                        self.ui.label("◉", "Golos");
                        let notice = if ok {
                            "Натиснуто кнопку надсилання. Перевірте чат."
                        } else {
                            "Надсилання не підтверджено. Перевірте чат."
                        };
                        self.record_delivery(row_id, notice);
                        if !ok {
                            self.show(notice, true);
                        }
                    }
                }
                7 => {
                    self.ui.open("settings");
                    self.check_update(true)
                }
                8 => self.diagnostics()?,
                10 if !self.busy && self.mic.is_none() => {
                    self.disarm();
                    self.clear_draft();
                    self.private_next = !self.private_next;
                    self.private_model = None;
                    self.watch = None;
                    self.invalidate_candidate();
                    self.phase = 0;
                    if self.private_next {
                        self.ui.label("◇", "Приватна фраза · лише локально");
                        private_config(&self.state.config)?;
                        self.show(
                            "Наступна фраза через Whisper. Без історії, контексту та навчання.",
                            false,
                        );
                    } else {
                        self.ui.label("◉", "Golos");
                        self.show("Приватне диктування вимкнено.", false);
                    }
                }
                9 => {
                    self.retire_capture(false);
                    if let Some(p) = self.restore.take() {
                        p.finish()
                    }
                    if let Some((_, Some(p), _)) = self.pending.take() {
                        if p.restore {
                            p.finish()
                        }
                    }
                    let _ = self.work.send(Work::Reset);
                    ui::quit()
                }
                _ => {}
            },
            Action::Web(v) => self.web(v)?,
        }
        Ok(())
    }
    fn check_update(&mut self, manual: bool) {
        if self.ui.smoke {
            return;
        }
        self.updates.checked = now();
        self.updates.store();
        let tx = self.capture_tx.clone();
        thread::spawn(move || {
            let _ = tx.send(Event::Update(crate::updates::fetch(), manual));
        });
    }
    fn diagnostics(&self) -> Result<()> {
        let p = root().join("diagnostics.json");
        let rows = self
            .state
            .rows
            .iter()
            .rev()
            .take(40)
            .map(|r| json!({"provider":r.provider,"ms":r.ms,"total_ms":r.total_ms,"commands":r.handsfree,"trigger_us":r.trigger_us,"first_us":r.first_us,"status":r.status,"audio":r.audio}))
            .collect::<Vec<_>>();
        save(
            &p,
            &json!({"version":env!("CARGO_PKG_VERSION"),"permissions":mac::permissions(),"turns":rows}),
        )?;
        open(p.to_str().unwrap());
        Ok(())
    }
    fn test_provider(&mut self) {
        self.dispatch(
            Row {
                id: now(),
                status: "test".into(),
                ..Default::default()
            },
            include_bytes!("../../samples/quickfox.wav").to_vec(),
            Value::Null,
            None,
        )
    }
    fn web(&mut self, v: Value) -> Result<()> {
        let action = v["action"].as_str().unwrap_or("");
        let id = v["id"].as_u64().unwrap_or_default();
        if action == "ready" {
            self.ready = true;
            if self.ui.smoke {
                mac::check_insertion();
                self.ui.animate(1, 0.7, false);
                self.ui.render_probe();
                self.ui.animate(3, 0., false)
            }
            self.sync();
            if !self.state.ready
                || self.probe.is_some()
                || (!self.ui.smoke && (!mac::check(self.tap) || self.permissions["mic"] != true))
            {
                self.ui.open("setup")
            } else if !self.ui.smoke {
                self.ui.open("thread")
            }
            return Ok(());
        }
        if benchmarking() {
            return Ok(());
        }
        if let Some(probe) = self.probe.as_mut() {
            if action == "rendered" && !self.busy && self.mic.is_none() {
                self.ui
                    .js("send('probe',{value:document.getElementById('practice')?.value||''})");
            } else if action == "probe" {
                probe.observe(&self.state, v["value"].as_str().unwrap_or(""));
            }
            return Ok(());
        }
        if self.ui.smoke {
            if self.state.config.provider == "local" {
                if action == "rendered" && !self.busy {
                    if self.last_notice.is_empty() {
                        self.ui
                            .js("go('providers');document.querySelector('[data-a=test]').click()");
                    } else if self.last_notice.to_lowercase().contains("quick brown fox") {
                        println!("WebKit → Rust → local WAV → WebKit passed");
                        std::process::exit(0)
                    } else {
                        eprintln!("Local WebKit flow failed");
                        std::process::exit(1)
                    }
                } else if action == "test" && !self.busy {
                    self.test_provider()
                }
                return Ok(());
            }
            if action == "rendered" {
                println!("AppKit + WebKit ready");
                std::process::exit(0)
            }
            return Ok(());
        }
        if action == "rendered" {
            return Ok(());
        }
        if action == "language" {
            self.state.english = v["english"].as_bool().ok_or("Invalid language")?;
            self.ui.language(self.state.english);
            self.persist();
            return Ok(());
        }
        if self.busy || self.mic.is_some() {
            return Err("Дочекайтеся завершення диктування".into());
        }
        self.last_notice.clear();
        self.invalidate_candidate();
        match action {
            "wake" => {
                self.arm()?;
                return Ok(());
            }
            "teach" => {
                self.clear_draft();
                self.disarm();
                self.voice.candidate = None;
                self.voice.teaching = now() + 6000;
                self.show("Наведіть курсор на кнопку", false);
                return Ok(());
            }
            "endTeaching" => {
                self.voice.teaching = 0;
                self.voice.candidate = None;
                self.ui.label("◉", "Golos");
            }
            "keepButton" => {
                let rule = self
                    .voice
                    .candidate
                    .take()
                    .ok_or("Кнопку не вдалося однозначно визначити")?;
                self.state.buttons.retain(|b| b.bundle != rule.bundle);
                self.state.buttons.push(rule);
                self.last_notice = "Дію збережено".into()
            }
            "forgetButton" => {
                self.clear_draft();
                self.state
                    .buttons
                    .retain(|b| Some(b.bundle.as_str()) != v["bundle"].as_str());
            }
            "save" => {
                self.disarm();
                self.clear_draft();
                let config: Config = serde_json::from_value(v["config"].clone())
                    .map_err(|_| "Некоректні налаштування")?;
                config.validate()?;
                if config.archive {
                    archive::path().map_err(|_| archive::WARNING)?;
                }
                if config.commands.enabled
                    && config
                        .commands
                        .phrases
                        .values()
                        .any(|p| !p.trim().is_empty())
                    && commands::model().is_none()
                    && self.state.config.commands != config.commands
                {
                    return Err("Потрібні whisper-cli та ggml-base.bin".into());
                }
                if self.state.config != config {
                    self.watch = None;
                    let old = &self.state.config;
                    if old.learn != config.learn
                        || old.history != config.history
                        || old.provider != config.provider
                    {
                        self.reviewer.reset(&mut self.state);
                        self.state.review.clear();
                    }
                    let old = &self.state.config;
                    if old.provider != config.provider
                        || old.continuous != config.continuous
                        || old.per_app != config.per_app
                        || old.context != config.context
                        || old.screen != config.screen
                        || old.history != config.history
                        || old.handover != config.handover
                        || old.mode != config.mode
                        || old.pairs != config.pairs
                        || old.terms != config.terms
                        || old.skills != config.skills
                    {
                        self.state.forget_apps();
                        self.reset("reset", false);
                    }
                    mac::configure(&config.key, &config.handsfree);
                    self.command_window = None;
                    self.state.config = config;
                }
                self.state.ready = true;
                self.last_notice = "Збережено".into();
            }
            "updates" => {
                self.check_update(true);
                return Ok(());
            }
            "release" => {
                open("https://github.com/Dopomogai/golos/releases/latest");
                return Ok(());
            }
            "models" => {
                let _ = self.work.send(Work::Models);
                self.last_notice = "Оновлюю каталог…".into()
            }
            "credential" => {
                let provider = v["provider"].as_str().unwrap_or("");
                let key = v["key"].as_str().ok_or("Порожній ключ")?;
                provider::key_change(provider, key.trim())?;
                self.last_notice = "Keychain оновлено".into();
            }
            "test" => self.test_provider(),
            "copy" | "retry" | "audio" | "removeAudio" | "fix" => {
                let r = self
                    .state
                    .rows
                    .iter_mut()
                    .find(|r| r.id == id)
                    .ok_or("Репліку не знайдено")?;
                if action == "copy" {
                    if !mac::copy(if r.edit.is_empty() { &r.text } else { &r.edit }) {
                        return Err("Не вдалося скопіювати".into());
                    }
                    self.last_notice = "Скопійовано".into()
                } else if action == "fix" {
                    let s = v["text"]
                        .as_str()
                        .filter(|s| s.len() <= 100000 && !s.is_empty())
                        .ok_or("Порожня правка")?;
                    r.edit = s.into();
                    r.edit_source = "thread".into();
                    let pair = correction(&r.text, s);
                    let sid = r.session.clone();
                    if let Some(p) = pair {
                        self.state.observe(id, &sid, p)
                    }
                } else {
                    let path = audio_path(id);
                    if !r.audio || !path.is_file() || path.is_symlink() {
                        return Err("Запис відсутній".into());
                    }
                    if action == "removeAudio" {
                        fs::remove_file(path).map_err(|_| "Не вдалося видалити WAV")?;
                        r.audio = false;
                        self.last_notice = "Аудіо видалено. Текст залишився у треді.".into();
                    } else if action == "audio" {
                        open(path.to_str().unwrap())
                    } else {
                        if r.provider != self.state.config.provider {
                            return Err("Поверніть початковий сервіс для повтору".into());
                        }
                        let row = Row {
                            id: now(),
                            status: "retry".into(),
                            app: r.app.clone(),
                            audio: false,
                            ..Default::default()
                        };
                        self.dispatch(
                            row,
                            fs::read(path).map_err(|_| "Запис недоступний")?,
                            Value::Null,
                            None,
                        )
                    }
                }
            }
            "reset" => self.reset("reset", false),
            "compact" => self.reset("compact", true),
            "refresh" => {
                self.recheck_access(true);
                return Ok(());
            }
            "openArchive" => {
                let dir = archive::path().map_err(|_| archive::WARNING)?;
                open(dir.to_str().ok_or(archive::WARNING)?);
                return Ok(());
            }
            "revealApp" => {
                if let Ok(exe) = std::env::current_exe() {
                    if let Some(app) = exe
                        .ancestors()
                        .nth(3)
                        .filter(|a| a.extension().is_some_and(|e| e == "app"))
                    {
                        let _ = std::process::Command::new("/usr/bin/open")
                            .arg("-R")
                            .arg(app)
                            .spawn();
                    }
                }
            }
            "permission" | "privacy" => {
                if action == "permission" && mac::request(v["kind"].as_str().unwrap_or("")) {
                    return Ok(());
                }
                let section = match v["kind"].as_str() {
                    Some("ax") => "Accessibility",
                    Some("mic") => "Microphone",
                    Some("screen") => "ScreenCapture",
                    _ => return Err("Invalid permission".into()),
                };
                open(&format!(
                    "x-apple.systempreferences:com.apple.preference.security?Privacy_{section}"
                ));
            }
            "docs" => open("https://antigravity.google/docs/getting-started/"),
            "whisper" => open("https://github.com/ggml-org/whisper.cpp"),
            "folder" => {
                let p = root().join("Models");
                private_dir(&p)?;
                open(p.to_str().unwrap())
            }
            "diagnostics" => self.diagnostics()?,
            "import" => {
                let legacy =
                    PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".golos");
                let read = |n: &str| fs::read_to_string(legacy.join(n)).unwrap_or_default();
                let terms = read("dictionary.txt")
                    .lines()
                    .map(str::trim)
                    .filter(|s| !s.is_empty() && !s.starts_with('#'))
                    .take(1000)
                    .map(str::to_string)
                    .collect::<Vec<_>>();
                let pairs = read("corrections.tsv")
                    .lines()
                    .filter(|s| !s.starts_with('#'))
                    .filter_map(|s| s.split_once('\t'))
                    .take(500)
                    .collect::<Vec<_>>()
                    .into_iter()
                    .map(|(a, b)| [a.to_owned(), b.to_owned()])
                    .collect::<Vec<_>>();
                self.ui
                    .js(&format!("legacy({},{})", json!(terms), json!(pairs)));
                return Ok(());
            }
            "approve" | "dismiss" | "undo" => {
                let s = self
                    .state
                    .suggestions
                    .get_mut(id as usize)
                    .ok_or("Правку не знайдено")?;
                if action == "approve" {
                    if !self.state.config.pairs.contains(&s.pair) {
                        if self.state.config.pairs.len() >= 2000 {
                            return Err("Словник заповнений".into());
                        }
                        self.state.config.pairs.push(s.pair.clone())
                    }
                    s.applied = true
                } else {
                    if s.applied {
                        self.state.config.pairs.retain(|p| *p != s.pair)
                    }
                    s.applied = false;
                    s.dismissed = true
                }
                self.reset("reset", false);
            }
            "clear" => {
                self.reviewer.reset(&mut self.state);
                self.state.forget_apps();
                self.watch = None;
                self.reset("reset", false);
                for r in &self.state.rows {
                    if r.audio {
                        let p = audio_path(r.id);
                        if !p.is_symlink() {
                            let _ = fs::remove_file(p);
                        }
                    }
                }
                self.state.rows.clear();
                self.state.suggestions.clear();
                self.state.review.clear();
                self.state.reviewed_at = 0;
            }
            _ => return Err("Дія недоступна".into()),
        }
        self.persist();
        Ok(())
    }
}
use std::path::PathBuf;

#[cfg(test)]
pub fn take_test_event() -> Option<Action> {
    ACTIONS.with_borrow_mut(|q| q.pop_front())
}

#[test]
#[ignore = "sends synthetic Ukrainian speech through the real ACP worker"]
fn live_idle_memory() {
    use std::{process::Command, time::Duration};
    let temp = tempfile::tempdir().unwrap();
    let wav = |phrase: &str| {
        let aiff = temp.path().join("sample.aiff");
        let path = temp.path().join("sample.wav");
        assert!(Command::new("/usr/bin/say")
            .args(["-v", "Lesya", "-o"])
            .arg(&aiff)
            .arg(phrase)
            .status()
            .unwrap()
            .success());
        assert!(Command::new("/usr/bin/afconvert")
            .args(["-f", "WAVE", "-d", "LEI16@16000", "-c", "1"])
            .arg(aiff)
            .arg(&path)
            .status()
            .unwrap()
            .success());
        fs::read(path).unwrap()
    };
    let name = wav("Що там із Тауер сіт?");
    let common = wav("Мені подобається цей голос.");
    let mut s = State::default();
    s.config.turns = 2;
    s.config.idle = 5;
    let (tx, rx) = channel();
    let (send, events) = channel();
    let worker = thread::spawn(move || worker(rx, send));
    let dictate = |state: &mut State, sample: &[u8]| {
        let job = Job {
            config: state.config.clone(),
            ctx: Value::Null,
            image: None,
            wav: sample.into(),
            prior: state.session.clone(),
            recent: state.recent.clone(),
        };
        tx.send(Work::Run(
            Box::new(job),
            Box::new(Row {
                provider: "helium".into(),
                status: "voice".into(),
                ..Default::default()
            }),
        ))
        .unwrap();
        let Event::Done(row, session) = events.recv_timeout(Duration::from_secs(85)).unwrap()
        else {
            panic!("expected transcription")
        };
        assert!(row.error.is_empty(), "{}", row.error);
        println!("{} ms · {:?} tokens · {}", row.ms, session.used, row.text);
        state.session = session;
        let text = row.text.clone();
        state.push(*row);
        text
    };
    dictate(&mut s, &name);
    let first = s.session.id.clone();
    dictate(&mut s, &common);
    assert_eq!(first, s.session.id);
    s.config
        .pairs
        .push(["Тауер сіт".into(), "Tower seat".into()]);
    let end = Instant::now();
    while !s
        .session
        .idle_due(&s.config, end.elapsed().as_millis() as u64, false)
    {
        assert!(end.elapsed() < Duration::from_secs(7));
        thread::sleep(Duration::from_millis(100));
    }
    println!("idle {} ms", end.elapsed().as_millis());
    tx.send(Work::Reset).unwrap();
    s.rotate("compact", true);
    tx.send(Work::Warm(Session::default())).unwrap();
    thread::sleep(Duration::from_millis(1200));
    let corrected = dictate(&mut s, &name);
    assert_ne!(s.session.id, first);
    let neutral = dictate(&mut s, &common);
    drop(tx);
    worker.join().unwrap();
    assert!(corrected.contains("Tower seat"));
    assert!(neutral.contains("цей голос"));
}
