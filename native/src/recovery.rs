// With WAV retention enabled, commit complete seconds independently of the
// microphone callback. A crash leaves a playable WAV with the last flushed header.
use crate::{
    audio::Samples,
    state::{self, Row, State},
};
use std::{
    fs,
    io::{self, BufWriter},
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    sync::{mpsc, Arc, OnceLock},
    thread,
    time::Duration,
};

pub struct Backup {
    pub id: u64,
    path: PathBuf,
    stop: mpsc::Sender<()>,
    worker: thread::JoinHandle<io::Result<()>>,
}

impl Backup {
    pub fn start(
        dir: &Path,
        id: u64,
        provider: &str,
        input: Arc<OnceLock<Samples>>,
    ) -> io::Result<Self> {
        let path = dir.join(format!("capture-{id}-{provider}.wav"));
        let file = fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .mode(0o600)
            .open(&path)?;
        let (stop, rx) = mpsc::channel();
        let worker = thread::spawn(move || {
            let mut writer = hound::WavWriter::new(
                BufWriter::new(&file),
                hound::WavSpec {
                    channels: 1,
                    sample_rate: 16000,
                    bits_per_sample: 16,
                    sample_format: hound::SampleFormat::Int,
                },
            )
            .map_err(io::Error::other)?;
            let mut offset = 0;
            loop {
                let end = !matches!(
                    rx.recv_timeout(Duration::from_secs(1)),
                    Err(mpsc::RecvTimeoutError::Timeout)
                );
                if let Some(src) = input.get() {
                    let rate = src.rate as usize;
                    let chunk = {
                        let buf = src.data.lock().map_err(|_| io::Error::other("capture"))?;
                        let limit = if end {
                            buf.len()
                        } else {
                            buf.len() / rate * rate
                        };
                        let data = buf[offset..limit].to_vec();
                        offset = limit;
                        data
                    };
                    if !chunk.is_empty() {
                        for sample in crate::audio::pcm(&chunk, rate) {
                            writer.write_sample(sample).map_err(io::Error::other)?;
                        }
                        writer.flush().map_err(io::Error::other)?;
                        file.sync_data()?;
                    }
                }
                if end {
                    return writer.finalize().map_err(io::Error::other);
                }
            }
        });
        Ok(Self {
            id,
            path,
            stop,
            worker,
        })
    }
    pub fn failed(&self) -> bool {
        self.worker.is_finished()
    }
    pub fn close(self, discard: bool) {
        let _ = self.stop.send(());
        let _ = self.worker.join();
        if discard && !self.path.is_symlink() {
            let _ = fs::remove_file(self.path);
        }
    }
}

pub fn recover(dir: &Path, s: &mut State) -> io::Result<usize> {
    let mut count = 0;
    for row in &mut s.rows {
        if row.status == "pending" {
            row.status = "recovered".into();
            count += 1;
        }
    }
    if !s.config.retain || !s.config.history {
        return Ok(count);
    }
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        if !entry.file_type()?.is_file() {
            continue;
        }
        let name = entry.file_name();
        let Some((stamp, provider)) = name
            .to_str()
            .and_then(|v| v.strip_prefix("capture-"))
            .and_then(|v| v.strip_suffix(".wav"))
            .and_then(|v| v.split_once('-'))
        else {
            continue;
        };
        let Ok(id) = stamp.parse::<u64>() else {
            continue;
        };
        if stamp.len() != 13
            || !matches!(
                provider,
                "openai" | "helium" | "local" | "gemini" | "deepgram" | "openrouter"
            )
        {
            continue;
        }
        let path = entry.path();
        let target = dir.join(format!("{id}.wav"));
        if !s.rows.iter().any(|r| r.id == id) {
            if target.is_symlink() {
                continue;
            }
            let src = if target.exists() { &target } else { &path };
            if !src.is_file() || src.metadata()?.len() > crate::audio::MAX_BYTES {
                continue;
            }
            let Ok(w) = hound::WavReader::open(src) else {
                continue;
            };
            if w.spec().channels != 1
                || w.spec().sample_rate != 16000
                || w.spec().bits_per_sample != 16
                || w.duration() < 4800
            {
                continue;
            }
            let n = 44 + w.duration() as usize * 2;
            drop(w);
            if !target.exists() {
                let bytes = fs::read(&path)?;
                let Some(wav) = bytes.get(..n) else { continue };
                state::store_audio(&target, wav)?;
            }
            s.push(Row {
                id,
                provider: provider.into(),
                app: "Golos".into(),
                mode: s.config.mode.clone(),
                audio: true,
                status: "recovered".into(),
                ..Default::default()
            });
            count += 1;
        }
        if s.config.archive {
            if let Some(row) = s.rows.iter().find(|r| r.id == id && r.audio) {
                if target.is_symlink() || target.metadata()?.len() > crate::audio::MAX_BYTES {
                    return Err(io::ErrorKind::InvalidData.into());
                }
                crate::archive::audio(&s.config, row, &fs::read(&target)?)?;
            }
        }
        // Do not retire the only recovery marker before history is durable.
        state::save(&dir.join("state.json"), s).map_err(io::Error::other)?;
        fs::remove_file(path)?;
    }
    if count > 0 {
        state::save(&dir.join("state.json"), s).map_err(io::Error::other)?;
    }
    Ok(count)
}

#[test]
fn interrupted_recording_and_cancel() {
    use std::os::unix::fs::PermissionsExt;
    use std::sync::Mutex;
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let mut state = State::default();
    state.config.retain = true;
    let make = |id| {
        Backup::start(
            dir,
            id,
            "helium",
            Arc::new(OnceLock::from(Samples {
                rate: 48000,
                data: Arc::new(Mutex::new(vec![0.1; 96000])),
            })),
        )
        .unwrap()
    };
    let backup = make(1700000000001);
    assert_eq!(
        backup.path.metadata().unwrap().permissions().mode() & 0o777,
        0o600
    );
    backup.close(false);
    make(1700000000002).close(true);
    assert_eq!(recover(dir, &mut state).unwrap(), 1);
    assert_eq!(recover(dir, &mut state).unwrap(), 0);
    assert_eq!(
        hound::WavReader::open(dir.join("1700000000001.wav"))
            .unwrap()
            .duration(),
        32000
    );
    assert_eq!(state.rows.len(), 1);
    assert_eq!(state.rows[0].status, "recovered");
    assert!(!dir.join("1700000000002.wav").exists());
}

#[test]
fn crash_before_stop_leaves_playable_audio() {
    let live = tempfile::tempdir().unwrap();
    let restart = tempfile::tempdir().unwrap();
    let data = Arc::new(std::sync::Mutex::new(vec![0.05; 64000]));
    let b = Backup::start(
        live.path(),
        1700000000003,
        "helium",
        Arc::new(OnceLock::from(Samples { rate: 16000, data })),
    )
    .unwrap();
    let until = std::time::Instant::now() + Duration::from_secs(5);
    while b.path.metadata().unwrap().len() < 128044 {
        assert!(std::time::Instant::now() < until);
        thread::sleep(Duration::from_millis(50));
    }
    // Only what has already reached disk. No close/finalize before this copy.
    fs::copy(&b.path, restart.path().join(b.path.file_name().unwrap())).unwrap();
    let mut state = State::default();
    state.config.retain = true;
    assert_eq!(recover(restart.path(), &mut state).unwrap(), 1);
    let file = restart.path().join("1700000000003.wav");
    assert_eq!(hound::WavReader::open(file).unwrap().duration(), 64000);
    b.close(true);
    state.rows[0].status = "pending".into();
    assert_eq!(recover(restart.path(), &mut state).unwrap(), 1);
    assert_eq!(state.rows.len(), 1);
    assert_eq!(state.rows[0].status, "recovered");
}
