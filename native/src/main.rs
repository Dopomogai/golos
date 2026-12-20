mod acp;
mod app;
mod archive;
mod audio;
mod commands;
mod insertion;
mod locale;
mod mac;
mod provider;
mod recognizer;
mod recovery;
mod review;
mod state;
mod ui;
mod updates;
use state::*;
use std::path::PathBuf;
fn find_bin(name: &str, key: &str) -> Option<PathBuf> {
    let home = PathBuf::from(std::env::var_os("HOME")?);
    std::env::var_os(key)
        .map(PathBuf::from)
        .into_iter()
        .chain([
            root().join("Tools").join(name),
            home.join(".local/bin").join(name),
            PathBuf::from("/opt/homebrew/bin").join(name),
            PathBuf::from("/usr/local/bin").join(name),
        ])
        .find(|p| p.is_absolute() && p.is_file())
}
fn sample(name: String) -> Result<()> {
    let mut c = Config {
        provider: name,
        ..Default::default()
    };
    if c.provider == "local" {
        c.model = provider::local_models()
            .into_iter()
            .find(|v| v.ends_with("ggml-base.bin"))
            .ok_or("Виберіть модель")?
    }
    let mut link = None;
    let job = provider::Job {
        config: c,
        prior: Session::default(),
        recent: vec![],
        ctx: serde_json::Value::Null,
        image: None,
        wav: include_bytes!("../../samples/quickfox.wav").to_vec(),
    };
    let text = job.perform(&mut link)?;
    println!("{text}");
    if !text.to_lowercase().contains("quick brown fox") {
        return Err("Sample mismatch".into());
    }
    Ok(())
}
fn main() {
    if let Some(name) = std::env::args()
        .nth(1)
        .filter(|n| !n.starts_with("-psn") && n != "--startup-status")
    {
        if name == "--command-worker" {
            std::process::exit(recognizer::serve())
        }
        if name == "--check-update" {
            match updates::check() {
                Ok((msg, _)) => println!("{msg}"),
                Err(e) => {
                    eprintln!("{e}");
                    std::process::exit(2)
                }
            }
            return;
        }
        if name == "--exercise-helium" {
            let mut s = State {
                ready: true,
                ..Default::default()
            };
            s.config.turns = 2;
            s.config.idle = 5;
            app::start(s, true);
            return;
        }
        if name == "--smoke-local" || name == "--exercise-local" {
            let mut s = State {
                ready: name == "--exercise-local",
                ..Default::default()
            };
            s.config.provider = "local".into();
            s.config.model = provider::local_models()
                .into_iter()
                .find(|p| p.ends_with("ggml-base.bin"))
                .expect("ggml-base.bin");
            app::start(s, true);
            return;
        }
        if name == "--bench-trigger" || name == "--bench-timer" {
            app::benchmark(name == "--bench-timer");
            return;
        }
        if name == "--smoke" || name == "--smoke-en" {
            app::start(
                State {
                    english: name == "--smoke-en",
                    ..State::default()
                },
                true,
            );
            return;
        }
        if name == "models" {
            println!("{:?}", provider::models().map(|m| m.len()));
            return;
        }
        if let Err(e) = sample(name) {
            eprintln!("{e}");
            std::process::exit(1)
        }
        return;
    }
    if let Err(e) = launch() {
        ui::launch_error(&e);
        eprintln!("{e}");
        std::process::exit(1)
    }
}
fn launch() -> Result<()> {
    private_dir(&root())?;
    let path = PathBuf::from(std::env::var_os("HOME").ok_or("HOME")?).join(".golos");
    if !path.exists() {
        private_dir(&path)?
    }
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .open(path.join("dictate.lock"))
        .map_err(|_| "Lock unavailable")?;
    lock.try_lock()
        .map_err(|_| "Golos уже працює. Завершіть іншу версію з меню.")?;
    let mut state = State::load()?;
    if crate::recovery::recover(&root(), &mut state).is_err() {
        eprintln!("Audio recovery pending");
    }
    app::start(state, false);
    Ok(())
}

#[test]
#[ignore = "sends the repository sample to an authenticated Helium account"]
fn live_thread() -> Result<()> {
    let mut state = State::default();
    state.config.turns = 2;
    let mut link: Option<acp::Link> = None;
    let mut id = String::new();
    for turn in 0..4 {
        if turn == 2 {
            drop(link.take());
        }
        if turn == 3 {
            assert!(!state.session.idle_due(&state.config, 89_999, false));
            assert!(!state.session.idle_due(&state.config, 90_000, true));
            assert!(state.session.idle_due(&state.config, 90_000, false));
            state.rotate("compact", true);
            drop(link.take());
            assert_eq!(state.rows.last().unwrap().status, "compact");
        }
        let job = provider::Job {
            config: state.config.clone(),
            prior: state.session.clone(),
            recent: state.recent.clone(),
            ctx: serde_json::Value::Null,
            image: None,
            wav: include_bytes!("../../samples/quickfox.wav").to_vec(),
        };
        let text = job.perform(&mut link)?;
        assert!(text.to_lowercase().contains("quick brown fox"), "{text}");
        state.session = link.as_ref().unwrap().session.clone();
        if turn == 0 {
            id.clone_from(&state.session.id)
        }
        assert_eq!(id == state.session.id, turn < 3);
        println!(
            "turn {turn}, context turns {}, tokens {:?}",
            state.session.turns, state.session.used
        );
    }
    Ok(())
}

#[test]
#[ignore = "sends the generated public example WAV to Helium"]
fn live_demo_phrase() -> Result<()> {
    let en = std::env::var_os("GOLOS_DEMO_EN").is_some();
    let job = provider::Job {
        config: Config::default(),
        prior: Session::default(),
        recent: vec![],
        ctx: serde_json::Value::Null,
        image: None,
        wav: std::fs::read(if en {
            "../dist/eleven-en/phrase.wav"
        } else {
            "../dist/eleven/phrase.wav"
        })
        .map_err(|_| "Generate the demo first")?,
    };
    let phrase = job.perform(&mut None)?;
    if en {
        assert!(phrase.contains("team meeting") && phrase.contains("Friday"));
    } else {
        assert!(phrase.contains("зустріч") && phrase.contains("команди"));
    }
    println!("Demo result: {phrase}");
    Ok(())
}
