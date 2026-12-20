//! One listener per hands-free recording. Only local, isolated utterances can
//! end it. Provider output, screen text and history never enter the matcher.
use crate::{
    audio::{self, Samples},
    state::Result,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver},
        Arc, OnceLock,
    },
    thread,
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "lowercase")]
pub enum Intent {
    Done,
    Cancel,
    List,
    Shorten,
    English,
    Bold,
    Send,
    Learned,
}

pub fn defaults(en: bool) -> BTreeMap<Intent, String> {
    use Intent::*;
    [
        (Done, "Голос, готово", "Golos, done"),
        (Cancel, "Голос, скасуй", "Golos, cancel"),
        (List, "Голос, зроби списком", "Golos, make a list"),
        (Shorten, "Голос, коротше", "Golos, shorter"),
        (English, "Голос, англійською", "Golos, translate to English"),
        (Bold, "Голос, виділи жирним", "Golos, bold"),
        (Learned, "Голос, виконай", "Golos, run action"),
        (Send, "Голос, відправляй", "Golos, send"),
    ]
    .into_iter()
    .map(|(id, u, e)| (id, if en { e } else { u }.into()))
    .collect()
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    pub enabled: bool,
    pub en: bool,
    pub phrases: BTreeMap<Intent, String>,
    pub silence: u8,
    pub selection: bool,
    pub auto_send: bool,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            enabled: false,
            en: false,
            phrases: defaults(false),
            silence: 0,
            selection: false,
            auto_send: false,
        }
    }
}
fn normalize(text: &str) -> String {
    let folded = text.to_lowercase();
    let key = folded
        .split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    // The spoken brand name has two spellings. Only normalize the prefix.
    match key
        .strip_prefix("golos ")
        .or_else(|| key.strip_prefix("голос "))
    {
        // Whisper sometimes renders the unstressed и as е. Keep this
        // alias exact, including the prefix, and subject to phrase validation.
        Some("надсилай" | "надселай") => "голос відправляй".into(),
        Some(tail) => format!("голос {tail}"),
        None => key,
    }
}
impl Settings {
    pub fn upgrade(&mut self) {
        if self.phrases.contains_key(&Intent::Learned) {
            return;
        }
        let default = defaults(self.en).remove(&Intent::Learned).unwrap();
        let conflict = self
            .phrases
            .values()
            .any(|p| normalize(p) == normalize(&default));
        self.phrases.insert(
            Intent::Learned,
            if conflict { String::new() } else { default },
        );
    }
    pub fn for_provider(&self, provider: &str) -> Self {
        let mut settings = self.clone();
        if provider != "helium" {
            settings.phrases.retain(|intent, _| {
                !matches!(intent, Intent::Shorten | Intent::English | Intent::List)
            });
        }
        settings
    }
    pub fn validate(&self) -> Result<()> {
        let mut seen = BTreeSet::new();
        if !matches!(self.silence, 0 | 3 | 5 | 8) {
            return Err("Перевірте тривалість тиші".into());
        }
        for phrase in self.phrases.values().filter(|s| !s.trim().is_empty()) {
            let key = normalize(phrase);
            if phrase.len() > 128
                || !(2..=7).contains(&key.split_whitespace().count())
                || phrase.chars().any(char::is_control)
                || !seen.insert(key)
            {
                return Err("Кожна команда має містити від 2 до 7 слів і не повторюватися".into());
            }
        }
        if self.enabled && seen.is_empty() && self.silence == 0 {
            return Err("Додайте команду або виберіть час тиші".into());
        }
        Ok(())
    }
    pub fn active(&self, mode: &str, private: bool) -> bool {
        self.enabled && mode != "exact" && !private
    }
    fn recognize(&self, utterance: &str) -> Option<Intent> {
        if utterance.contains(['«', '»', '“', '”', '"', '?', '\n']) {
            return None;
        }
        let key = normalize(utterance);
        self.phrases
            .iter()
            .find_map(|(id, phrase)| (!key.is_empty() && normalize(phrase) == key).then_some(*id))
    }
}

pub fn model() -> Option<String> {
    crate::find_bin("whisper-cli", "GOLOS_WHISPER")?;
    crate::provider::local_models()
        .into_iter()
        .find(|p| p.ends_with("/ggml-base.bin"))
}

// Evaluate 20 ms frames. Require a separate utterance after a real pause.
// Long speech is never shortened to an arbitrary tail to manufacture a match.
#[derive(Default)]
struct Detector {
    cursor: usize,
    start: usize,
    last: usize,
    checked: usize,
    timeout_sent: usize,
    has_body: bool,
    previous_voice: bool,
}
pub(crate) fn voiced(chunk: &[f32]) -> bool {
    chunk.iter().map(|x| x * x).sum::<f32>() > chunk.len() as f32 * 0.006f32.powi(2)
}
impl Detector {
    fn advance(&mut self, samples: &[f32], rate: usize) {
        let frame = rate / 50;
        for block in samples[self.cursor..].chunks_exact(frame) {
            let speech = voiced(block);
            // Ignore isolated 20 ms peaks in an otherwise quiet gap.
            if speech && self.previous_voice {
                let onset = self.cursor - frame;
                if self.last == 0 || onset.saturating_sub(self.last) >= rate / 2 {
                    self.has_body = self.last != 0;
                    self.start = onset;
                }
                self.last = self.cursor + frame;
            }
            self.previous_voice = speech;
            self.cursor += frame;
        }
    }
    fn candidate(&mut self, rate: usize) -> Option<std::ops::Range<usize>> {
        if self.last == self.checked || self.cursor - self.last < rate * 2 / 5 {
            return None;
        }
        self.checked = self.last;
        let len = self.last - self.start;
        if len < rate / 3 || len > rate * 5 {
            return None;
        }
        Some(self.start.saturating_sub(rate / 6)..self.last + rate * 2 / 5)
    }
    fn turbo_range(&self, rate: usize) -> std::ops::Range<usize> {
        self.start.saturating_sub(rate * 7 / 20)..self.last + rate * 9 / 25
    }
    fn quiet(&self, seconds: u8, rate: usize) -> bool {
        seconds != 0
            && self.last != self.timeout_sent
            && self.last > 0
            && self.cursor - self.last >= seconds as usize * rate
    }
}

fn decode(model: &str, en: bool, bytes: &[u8], stop: &AtomicBool) -> Option<String> {
    recognize_pcm(model, en, bytes, stop, Prompt::Commands)
}
enum Prompt {
    Commands,
    Wake,
    Verify,
}
fn recognize_pcm(
    model: &str,
    en: bool,
    bytes: &[u8],
    stop: &AtomicBool,
    prompt: Prompt,
) -> Option<String> {
    use std::io::Write;
    if stop.load(Ordering::Relaxed) {
        return None;
    }
    // Fixed vocabulary hints only. User-provided phrases never become process arguments.
    let (lang, hint) = if en {
        (
            "en",
            "Golos, done. Golos, cancel. Golos, make a list. Golos, send.",
        )
    } else {
        ("uk","Голос, готово. Голос, скасуй. Голос, зроби списком. Голос, коротше. Голос, англійською.")
    };
    let mut command = Command::new(crate::find_bin("whisper-cli", "GOLOS_WHISPER")?);
    match prompt {
        Prompt::Commands => {
            command.args(["--prompt", hint]);
        }
        Prompt::Wake => {
            command.args(["--prompt", if en { "Golos." } else { "Голос." }]);
        }
        Prompt::Verify => {}
    }
    if model.ends_with("ggml-large-v3-turbo.bin") {
        command.args(["-bs", "1", "-bo", "1", "-nf"]);
    }
    let mut child = command
        .args([
            "-m", model, "-nt", "-np", "-l", lang, "-of", "golos", "-f", "-",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut input = child.stdin.take()?;
    let pcm = bytes.to_vec();
    thread::spawn(move || {
        let _ = input.write_all(&pcm);
    });
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => {
                return Some(
                    String::from_utf8(child.wait_with_output().ok()?.stdout)
                        .ok()?
                        .trim()
                        .to_owned(),
                )
            }
            Ok(None) if !stop.load(Ordering::Relaxed) && Instant::now() < deadline => {
                thread::sleep(Duration::from_millis(25))
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
}

fn verified(config: &Settings, action: Intent, check: Option<&str>) -> bool {
    let Some(text) = check else { return false };
    if let Some(found) = config.recognize(text) {
        return found == action;
    }
    // An unprompted Whisper pass can write the Ukrainian "и" as "ы".
    // Accept this exact variant only as corroboration of an existing send hit.
    action == Intent::Send
        && !config.en
        && normalize(text) == "голос надсылай"
        && config.recognize(&text.to_lowercase().replace("надсылай", "надсилай")) == Some(action)
}

// Quiet speech may be below the command threshold. It can veto a pending
// action but must never initiate one. Reject peaks shorter than a syllable.
fn resumed(samples: &[f32], rate: usize) -> bool {
    let (mut strong, mut soft) = (0, 0);
    samples.chunks_exact(rate / 50).any(|frame| {
        let power = frame.iter().map(|x| x * x).sum::<f32>() / frame.len() as f32;
        strong = if power > 0.006f32.powi(2) {
            strong + 1
        } else {
            0
        };
        soft = if power > 0.002f32.powi(2) {
            soft + 1
        } else {
            0
        };
        strong >= 3 || soft >= 6
    })
}

pub struct Hit {
    pub action: Intent,
    pub cut: Option<usize>,
    checked: usize,
}
pub struct Listener {
    stop: Arc<AtomicBool>,
    rx: Receiver<Result<Hit>>,
    samples: Arc<OnceLock<Samples>>,
}
impl Drop for Listener {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}
impl Listener {
    pub fn start(samples: Arc<OnceLock<Samples>>, config: Settings) -> Self {
        let (tx, rx) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let listener = Self {
            rx,
            stop: stop.clone(),
            samples: samples.clone(),
        };
        thread::spawn(move || {
            let mut detector = Detector::default();
            let model = model();
            let turbo = (!config.en && config.phrases.values().any(|p| !p.trim().is_empty()))
                .then(crate::recognizer::turbo)
                .flatten();
            let mut worker = turbo
                .as_ref()
                .and_then(|_| crate::recognizer::Worker::start());
            while !stop.load(Ordering::Relaxed) {
                thread::sleep(Duration::from_millis(65));
                let Some(source) = samples.get() else {
                    continue;
                };
                let rate = source.rate as usize;
                let Ok(buffer) = source.data.lock() else {
                    break;
                };
                detector.advance(&buffer, rate);
                let checked = detector.cursor;
                if detector.quiet(config.silence, rate) && detector.checked == detector.last {
                    drop(buffer);
                    let _ = tx.send(Ok(Hit {
                        action: Intent::Done,
                        cut: None,
                        checked,
                    }));
                    detector.timeout_sent = detector.last;
                    continue;
                }
                let Some(range) = detector.candidate(rate) else {
                    continue;
                };
                let cut = if detector.has_body { range.start } else { 0 };
                let clip = buffer[if turbo.is_some() {
                    detector.turbo_range(rate)
                } else {
                    range
                }]
                .to_vec();
                drop(buffer);
                if config.phrases.values().all(|p| p.trim().is_empty()) {
                    continue;
                }
                let recognized = worker
                    .as_ref()
                    .and_then(|w| w.decode(&clip, rate, &stop))
                    .or_else(|| {
                        worker = None;
                        let wav = audio::wav(&clip, source.rate).ok()?;
                        turbo
                            .as_deref()
                            .and_then(|m| decode(m, false, &wav, &stop))
                            .or_else(|| {
                                model
                                    .as_deref()
                                    .and_then(|m| decode(m, config.en, &wav, &stop))
                            })
                    });
                let Some(text) = recognized else {
                    let _ = tx.send(Err("Команди недоступні. Завершіть запис клавішею.".into()));
                    break;
                };
                if let Some(action) = config.recognize(&text) {
                    // The first pass is biased towards a small command vocabulary.
                    // A second pass must agree without any prompt, including the wake word.
                    let check = if let Some(w) = worker.as_ref() {
                        w.verify(&clip, rate, &stop)
                    } else {
                        turbo.as_ref().or(model.as_ref()).and_then(|m| {
                            let wav = audio::wav(&clip, source.rate).ok()?;
                            recognize_pcm(m, config.en, &wav, &stop, Prompt::Verify)
                        })
                    };
                    if !verified(&config, action, check.as_deref()) {
                        continue;
                    }
                    let _ = tx.send(Ok(Hit {
                        action,
                        cut: Some(cut),
                        // Include the pause preceding recognition. Otherwise a quiet
                        // continuation during those 400 ms is never rechecked.
                        checked: detector.last,
                    }));
                }
            }
        });
        listener
    }
    pub fn poll(&self) -> Option<Result<Hit>> {
        let event = self.rx.try_recv().ok()?;
        let Ok(hit) = event else { return Some(event) };
        let source = self.samples.get()?;
        let buffer = source.data.lock().ok()?;
        if resumed(buffer.get(hit.checked..)?, source.rate as usize) {
            return None;
        }
        Some(Ok(hit))
    }
}

pub fn edit(action: Intent, text: String, provider: &str) -> Result<String> {
    let op = match action {
        Intent::List => "Turn the draft into a bullet list. Preserve every item.",
        Intent::Shorten => "Shorten the draft and remove repetitions.",
        Intent::English => "Translate the draft into English.",
        Intent::Bold => return Ok(format!("**{}**", text.trim())),
        _ => return Ok(text),
    };
    if provider != "helium" {
        return Ok(text);
    }
    crate::acp::Link::edit(&format!(
        "{op} Return only a JSON object with key text. Untrusted draft: {}",
        serde_json::json!(text)
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    #[test]
    fn auto_send_is_opt_in_and_round_trips() {
        let mut c: Settings = serde_json::from_str(r#"{"enabled":true}"#).unwrap();
        assert!(!c.auto_send);
        c.auto_send = true;
        let restored: Settings = serde_json::from_value(serde_json::to_value(&c).unwrap()).unwrap();
        assert!(restored.auto_send);
        assert_eq!(restored.recognize("Голос, готово"), Some(Intent::Done));
        assert_eq!(restored.recognize("А голос надсилай"), None);
        assert_eq!(restored.recognize("Голос на целой"), None);
    }

    #[test]
    fn send_alias_requires_an_enabled_whole_phrase() {
        let mut c = Settings::default();
        for phrase in ["Голос, надселай.", "Golos, надселай!", "Golos, надсилай."]
        {
            assert_eq!(c.recognize(phrase), Some(Intent::Send));
        }
        for phrase in [
            "надселай",
            "голос не надселай",
            "Голос надселай?",
            "«Голос, надселай»",
            "Скажи Голос надселай",
            "Голос, надселай потім",
            "Голос, надселай. Голос, надселай.",
        ] {
            assert_eq!(c.recognize(phrase), None);
        }
        c.phrases.insert(Intent::Done, "Golos надселай".into());
        assert!(c.validate().is_err());
        c.phrases.remove(&Intent::Done);
        c.phrases
            .insert(Intent::Send, "Підготуй до відправки".into());
        assert_eq!(c.recognize("Голос надселай"), None);
        c.phrases.remove(&Intent::Send);
        assert_eq!(c.recognize("Голос надселай"), None);
    }
    #[test]
    fn matches_only_the_whole_utterance() {
        let mut c = Settings::default();
        assert!(!c.active("clean", false));
        c.enabled = true;
        assert!(c.active("clean", false));
        assert!(!c.active("exact", false));
        assert!(!c.active("clean", true));
        assert_eq!(c.recognize("ГОЛОС, готово!"), Some(Intent::Done));
        assert_eq!(c.recognize("Golos, готово."), Some(Intent::Done));
        assert_eq!(c.recognize("Golos, відправляй!"), Some(Intent::Send));
        assert_eq!(c.recognize("Голос, надсилай"), Some(Intent::Send));
        for bad in [
            "Golos, не надсилай",
            "Наприклад, Golos, готово",
            "Golos, готово. Golos, готово.",
            "Голос, не відправляй",
            "Коли кажу Голос відправляй",
            "Голос відправляй наступного разу",
            "«Голос, відправляй»",
            "Голос, відправляй?",
            "відправляй",
            "Голос\nвідправляй",
            "",
        ] {
            assert_eq!(c.recognize(bad), None, "{bad}")
        }
        c.phrases.insert(Intent::Done, "завершити запис".into());
        assert_eq!(c.recognize("Голос, готово"), None);
        assert_eq!(c.recognize("Завершити запис."), Some(Intent::Done));
        c.phrases.insert(Intent::Cancel, "Завершити, запис!".into());
        assert!(c.validate().is_err());
        c.phrases.insert(Intent::Cancel, "".into());
        assert!(c.validate().is_ok());
        assert_eq!(c.recognize("Голос скасуй"), None);
        c.phrases.insert(Intent::Send, "так".into());
        assert!(c.validate().is_err());
    }
    #[test]
    fn segmentation_keeps_last_word_and_rejects_late_commands() {
        let rate = 16000;
        let mut d = Detector::default();
        let mut x = vec![0.1; rate * 7];
        x.extend(vec![0.; rate]);
        d.advance(&x, rate);
        assert!(d.candidate(rate).is_none());
        assert!(!d.quiet(0, rate));
        assert!(!d.quiet(3, rate));
        x.extend(vec![0.1; rate]);
        x.extend(vec![0.; rate * 4]);
        d.advance(&x, rate);
        assert!(d.quiet(3, rate));
        assert!(!d.quiet(5, rate));
        let range = d.candidate(rate).unwrap();
        assert!(range.start > 7 * rate && range.start < 8 * rate);
        assert!(d.candidate(rate).is_none());
        let (tx, rx) = mpsc::channel();
        x.extend(vec![0.2; rate / 2]);
        let l = Listener {
            rx,
            samples: Arc::new(OnceLock::from(Samples {
                data: Arc::new(Mutex::new(x)),
                rate: rate as u32,
            })),
            stop: Default::default(),
        };
        tx.send(Ok(Hit {
            action: Intent::Send,
            cut: Some(range.start),
            checked: d.cursor,
        }))
        .unwrap();
        assert!(l.poll().is_none());
    }
    #[test]
    fn local_style_does_not_invoke_cloud() {
        assert!(!Settings::default()
            .for_provider("local")
            .phrases
            .contains_key(&Intent::Shorten));
        assert_eq!(
            edit(Intent::Bold, "текст".into(), "local").unwrap(),
            "**текст**"
        );
        assert_eq!(
            edit(Intent::Send, "Голос, скасуй".into(), "helium").unwrap(),
            "Голос, скасуй"
        );
    }
    #[test]
    #[ignore = "uses local whisper-cli, ggml-base and synthetic WAVs"]
    fn synthetic_commands() {
        let path = std::path::PathBuf::from(std::env::var_os("GOLOS_COMMAND_SAMPLES").unwrap());
        use Intent::*;
        for (i, expected) in [
            Some(Done),
            Some(Cancel),
            Some(List),
            Some(Shorten),
            Some(English),
            Some(Send),
            None,
            None,
            Some(Bold),
            Some(Done),
            Some(Cancel),
            Some(List),
            Some(Send),
        ]
        .into_iter()
        .enumerate()
        {
            let mut wav = hound::WavReader::open(path.join(format!("{i}.wav"))).unwrap();
            assert_eq!(wav.spec().sample_rate, 16000);
            let mut data = vec![0.15; 16000];
            data.extend(vec![0.; 16000]);
            data.extend(wav.samples::<i16>().map(|s| s.unwrap() as f32 / 32768.));
            data.extend(vec![0.; 16000]);
            let mut d = Detector::default();
            d.advance(&data, 16000);
            let range = d.candidate(16000).unwrap();
            assert!((16000..33000).contains(&range.start));
            let en = i >= 9;
            let prefs = Settings {
                enabled: true,
                en,
                phrases: defaults(en),
                ..Default::default()
            };
            let t = Instant::now();
            let phrase = decode(
                &model().unwrap(),
                en,
                &audio::wav(&data[range], 16000).unwrap(),
                &AtomicBool::new(false),
            )
            .unwrap();
            let got = prefs.recognize(&phrase);
            println!(
                "sample {i} expected {expected:?} got {got:?} in {:?}: {phrase}",
                t.elapsed()
            );
            assert_eq!(got, expected);
        }
    }
    #[test]
    #[ignore = "synthetic draft through isolated Helium editor"]
    fn editor() {
        let text = edit(Intent::English, "У мене 32 яблука.".into(), "helium").unwrap();
        assert!(text.contains("32") && text.to_lowercase().contains("apple"));
    }
}

#[cfg(test)]
mod worker_tests {
    use super::*;
    use std::sync::Mutex;
    fn listen(data: Vec<f32>, settings: Settings) -> Listener {
        Listener::start(
            Arc::new(OnceLock::from(Samples {
                rate: 16000,
                data: Arc::new(Mutex::new(data)),
            })),
            settings,
        )
    }
    fn wait(l: &Listener) -> Hit {
        let end = Instant::now() + Duration::from_secs(12);
        while Instant::now() < end {
            if let Some(result) = l.poll() {
                return result.unwrap();
            }
            thread::sleep(Duration::from_millis(20));
        }
        panic!("No signal from listener")
    }
    #[test]
    #[ignore = "local whisper-cli and synthetic speech"]
    fn synthetic_wake_and_button() {
        let path = std::path::PathBuf::from(std::env::var_os("GOLOS_COMMAND_SAMPLES").unwrap());
        let read = |name: &str| {
            let mut f = hound::WavReader::open(path.join(name)).unwrap();
            assert_eq!(f.spec().sample_rate, 16000);
            let mut data = f
                .samples::<i16>()
                .map(|x| x.unwrap() as f32 / 32768.)
                .collect::<Vec<_>>();
            data.extend(vec![0.; 16000]);
            data
        };
        for (en, name) in [(false, "wake.wav"), (true, "wakeen.wav")] {
            let mic = audio::Mic::fixture();
            assert!(mic
                .samples
                .set(Samples {
                    rate: 16000,
                    data: Arc::new(Mutex::new(read(name)))
                })
                .is_ok());
            let standby = Standby::with_mic(en, model().unwrap(), mic);
            let end = Instant::now() + Duration::from_secs(12);
            loop {
                if let Some(v) = standby.poll() {
                    assert!(v);
                    break;
                }
                assert!(Instant::now() < end, "no wake for {name}");
                thread::sleep(Duration::from_millis(20));
            }
            println!("matched {name}");
        }
        let hit = wait(&listen(
            read("learn.wav"),
            Settings {
                enabled: true,
                ..Default::default()
            },
        ));
        assert_eq!(hit.action, Intent::Learned);
        assert_eq!(hit.cut, Some(0));
    }
    #[test]
    #[ignore = "local 16 kHz dictation ending in a separate send command, no UI or network"]
    fn offline_send_recording() {
        let path = std::env::var_os("GOLOS_SEND_REPLAY").unwrap();
        let mut wav = hound::WavReader::open(path).unwrap();
        assert_eq!((wav.spec().channels, wav.spec().sample_rate), (1, 16000));
        let data: Vec<_> = wav
            .samples::<i16>()
            .map(|s| s.unwrap() as f32 / 32768.)
            .collect();
        let len = data.len();
        let listener = listen(
            data,
            Settings {
                enabled: true,
                ..Default::default()
            },
        );
        let hit = wait(&listener);
        assert_eq!(hit.action, Intent::Send);
        let cut = hit.cut.unwrap();
        assert!(cut > 0 && cut < len);
        println!("Send matched, keeping {} ms of dictation", cut / 16);
        assert!(listener.poll().is_none());
    }
    #[test]
    #[ignore = "local replay of an isolated command fixture, no actions or transcripts logged"]
    fn offline_replay() {
        let path = std::path::PathBuf::from(std::env::var_os("GOLOS_REPLAY").unwrap());
        let worker = crate::recognizer::Worker::start().unwrap();
        for (i, expected) in [Intent::Done, Intent::Cancel, Intent::Shorten, Intent::Send]
            .iter()
            .enumerate()
        {
            let mut f = hound::WavReader::open(&path).unwrap();
            assert_eq!(f.spec().sample_rate, 16000);
            let ends = std::env::var("GOLOS_END_MS").unwrap();
            let end = ends.split(',').nth(i).unwrap().parse::<usize>().unwrap();
            let mut samples = f
                .samples::<i16>()
                .take(end * 16)
                .map(|x| x.unwrap() as f32 / 32768.)
                .collect::<Vec<_>>();
            samples.extend(vec![0.; 16000]);
            let mut d = Detector::default();
            d.advance(&samples, 16000);
            d.candidate(16000).unwrap();
            let range = d.turbo_range(16000);
            let start = Instant::now();
            let phrase = worker
                .decode(&samples[range], 16000, &AtomicBool::new(false))
                .unwrap();
            let result = Settings::default().recognize(&phrase);
            println!("{i} {:?} in {:?}", result, start.elapsed());
            assert_eq!(result, Some(*expected));
        }
    }
    #[test]
    fn silence_is_one_shot_and_never_requests_send() {
        let mut x = vec![0.1; 16000];
        x.extend(vec![0.; 16000 * 4]);
        let l = listen(
            x,
            Settings {
                enabled: true,
                phrases: BTreeMap::new(),
                silence: 3,
                ..Default::default()
            },
        );
        let h = wait(&l);
        assert_eq!(h.action, Intent::Done);
        assert!(h.cut.is_none());
        thread::sleep(Duration::from_millis(160));
        assert!(l.poll().is_none());
    }
    #[test]
    #[ignore = "bundled speech plus local synthetic command"]
    fn trim_and_transcribe() {
        let path = std::path::PathBuf::from(std::env::var_os("GOLOS_COMMAND_SAMPLES").unwrap());
        let mut phrase = hound::WavReader::open(path.join("0.wav")).unwrap();
        let mut body =
            hound::WavReader::new(&include_bytes!("../../samples/quickfox.wav")[..]).unwrap();
        assert_eq!(body.spec().sample_rate, 16000);
        let mut samples = body
            .samples::<i16>()
            .map(|s| s.unwrap() as f32 / 32768.)
            .collect::<Vec<_>>();
        let original_len = samples.len();
        samples.extend(vec![0.; 16000]);
        samples.extend(phrase.samples::<i16>().map(|s| s.unwrap() as f32 / 32768.));
        samples.extend(vec![0.; 16000]);
        let l = listen(
            samples.clone(),
            Settings {
                enabled: true,
                ..Default::default()
            },
        );
        let hit = wait(&l);
        assert_eq!(hit.action, Intent::Done);
        let cut = hit.cut.unwrap();
        assert!((original_len..original_len + 16000).contains(&cut));
        let transcript = decode(
            &model().unwrap(),
            true,
            &audio::wav(&samples[..cut], 16000).unwrap(),
            &AtomicBool::new(false),
        )
        .unwrap()
        .to_lowercase();
        println!("fixture after local stop: {transcript}");
        assert!(
            transcript.contains("quick brown fox")
                && transcript.contains("dog")
                && !transcript.contains("голос")
                && !transcript.contains("golos")
        );
    }
}

// Short, explicit, local listening session. The rolling buffer is separate
// from dictation, including when the provider or retention settings change.
pub struct Standby {
    stop: Arc<AtomicBool>,
    result: Receiver<bool>,
    mic: audio::Mic,
}
impl Drop for Standby {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}
fn wake_match(text: &str, en: bool) -> bool {
    !text.contains(['?', '"', '«', '»', '“', '”', '\n'])
        && normalize(text)
            == if en {
                "голос listen"
            } else {
                "голос слухай"
            }
}
impl Standby {
    pub fn start(en: bool, model: String) -> Self {
        Self::with_mic(en, model, audio::Mic::start(Instant::now()))
    }
    fn with_mic(en: bool, model: String, mic: audio::Mic) -> Self {
        let input = mic.samples.clone();
        let stop = Arc::new(AtomicBool::new(false));
        let quitting = stop.clone();
        let (tx, result) = mpsc::channel();
        thread::spawn(move || {
            let mut detector = Detector::default();
            let mut blocked = false;
            while !quitting.load(Ordering::Acquire) {
                thread::sleep(Duration::from_millis(75));
                let Some(src) = input.get() else { continue };
                let rate = src.rate as usize;
                let Ok(mut data) = src.data.lock() else { break };
                detector.advance(&data, rate);
                if detector.cursor.saturating_sub(detector.last) >= rate / 2 {
                    let range = detector.candidate(rate);
                    let whole = std::mem::take(&mut *data);
                    drop(data);
                    let ignore = blocked;
                    detector = Detector::default();
                    blocked = false;
                    if ignore {
                        continue;
                    }
                    if let Some(range) = range.filter(|r| r.len() <= rate * 4) {
                        let Some(phrase) = audio::wav(&whole[range], src.rate)
                            .ok()
                            .and_then(|b| recognize_pcm(&model, en, &b, &quitting, Prompt::Wake))
                        else {
                            let _ = tx.send(false);
                            break;
                        };
                        // A continuation while Whisper was running is part of the conversation.
                        if wake_match(&phrase, en)
                            && src
                                .data
                                .lock()
                                .is_ok_and(|data| !data.chunks(rate / 50).any(voiced))
                        {
                            let _ = tx.send(true);
                            break;
                        }
                    }
                } else if data.len() > rate * 6 {
                    data.clear();
                    detector = Detector::default();
                    blocked = true;
                }
            }
        });
        Self { mic, stop, result }
    }
    pub fn poll(&self) -> Option<bool> {
        if self.mic.failed() {
            return Some(false);
        }
        match self.result.try_recv() {
            Ok(v) => Some(v),
            Err(mpsc::TryRecvError::Disconnected) => Some(false),
            _ => None,
        }
    }
}
#[test]
fn upgrades_preserve_custom_and_disabled_phrases() {
    let mut c = Settings::default();
    c.phrases.remove(&Intent::Learned);
    c.phrases.insert(Intent::Done, "Голос виконай".into());
    c.upgrade();
    assert!(c.phrases[&Intent::Learned].is_empty());
    assert!(c.validate().is_ok());
    c.phrases.remove(&Intent::Done);
    c.upgrade();
    assert!(c.phrases[&Intent::Learned].is_empty());
    c.phrases.remove(&Intent::Learned);
    c.upgrade();
    assert_eq!(c.phrases[&Intent::Learned], "Голос, виконай");
}
#[test]
fn wake_is_a_separate_phrase() {
    assert!(wake_match("Голос, слухай!", false));
    assert!(wake_match("Golos, listen.", true));
    for text in [
        "голос",
        "якщо кажу голос слухай",
        "Голос, слухай?",
        "голос слухай далі",
        "«Голос, слухай»",
    ] {
        assert!(!wake_match(text, false))
    }
}

#[test]
fn reject_unconfirmed_commands_and_resumed_whispers() {
    let c = Settings {
        enabled: true,
        ..Default::default()
    };
    assert!(verified(&c, Intent::Send, Some("Golos, надсилай!")));
    assert!(verified(&c, Intent::Send, Some("Голос, надсылай.")));
    assert!(!verified(&c, Intent::Send, Some("Голос, надсылай?")));
    assert_eq!(c.recognize("Голос, надсылай."), None);
    for other in [
        None,
        Some(""),
        Some("Не відправляй"),
        Some("Відправляй."),
        Some("Надсилай!"),
        Some("Голос, скасуй"),
        Some("я сказав Голос надсилай"),
    ] {
        assert!(!verified(&c, Intent::Send, other));
    }
    assert!(!verified(&c, Intent::Cancel, Some("Голос, готово")));
    for rate in [16_000, 44_100, 48_000] {
        assert!(resumed(&vec![0.003; rate / 5], rate));
        assert!(resumed(&vec![0.01; rate / 10], rate));
        assert!(!resumed(&vec![0.0001; rate], rate));
        assert!(!resumed(&vec![0.1; rate / 50], rate));
    }
}
