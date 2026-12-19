use crate::state::Result;
pub const MAX_SECONDS: u64 = 30 * 60;
pub const MAX_BYTES: u64 = 44 + MAX_SECONDS * 32_000;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::{
    io::Cursor,
    sync::{
        atomic::{AtomicBool, AtomicU32, Ordering},
        Arc, Mutex,
    },
};
use std::{sync::OnceLock, time::Instant};
// CPAL streams on macOS are !Send. Open and close on the same worker.
pub struct Samples {
    pub rate: u32,
    pub data: Arc<Mutex<Vec<f32>>>,
}
pub struct Mic {
    pub samples: Arc<OnceLock<Samples>>,
    pub first: Arc<OnceLock<u64>>,
    stop: std::sync::mpsc::Sender<Option<usize>>,
    worker: std::thread::JoinHandle<Result<Vec<u8>>>,
    pub peak: Arc<AtomicU32>,
}
impl Mic {
    pub fn fixture() -> Self {
        let (stop, rx) = std::sync::mpsc::channel();
        let worker = std::thread::spawn(move || {
            rx.recv().map_err(|_| "Скасовано")?;
            let mut data =
                hound::WavReader::new(&include_bytes!("../../samples/quickfox.wav")[..]).unwrap();
            assert_eq!(data.spec().channels, 1);
            let pcm = data
                .samples::<i16>()
                .map(|x| x.unwrap() as f32 / 32768.)
                .collect::<Vec<_>>();
            wav(&pcm, data.spec().sample_rate)
        });
        Self {
            samples: Default::default(),
            worker,
            first: Arc::new(OnceLock::new()),
            stop,
            peak: Arc::new(AtomicU32::new(0.06f32.to_bits())),
        }
    }

    pub fn start(down: Instant) -> Self {
        let (stop, rx) = std::sync::mpsc::channel();
        let first = Arc::new(OnceLock::new());
        let peak = Arc::new(AtomicU32::new(0));
        let samples = Arc::new(OnceLock::new());
        let live = samples.clone();
        let stamp = first.clone();
        let level = peak.clone();
        let worker = std::thread::spawn(move || {
            let capture = Capture::start(down, stamp, level)?;
            let _ = live.set(Samples {
                data: capture.data.clone(),
                rate: capture.rate,
            });
            let cut = rx
                .recv_timeout(std::time::Duration::from_secs(MAX_SECONDS + 5))
                .map_err(|_| "Скасовано")?;
            capture.finish(cut)
        });
        Self {
            samples,
            stop,
            worker,
            first,
            peak,
        }
    }
    pub fn has_speech(&self) -> bool {
        self.samples.get().is_some_and(|s| {
            s.data.lock().is_ok_and(|d| {
                d.chunks((s.rate / 50) as usize)
                    .filter(|b| crate::commands::voiced(b))
                    .take(8)
                    .count()
                    == 8
            })
        })
    }
    pub fn failed(&self) -> bool {
        self.worker.is_finished()
    }
    pub fn finish(self, cut: Option<usize>) -> Result<Vec<u8>> {
        let _ = self.stop.send(cut);
        self.worker.join().map_err(|_| "Помилка аудіопотоку")?
    }
}
struct Capture {
    stream: cpal::Stream,
    data: Arc<Mutex<Vec<f32>>>,
    rate: u32,
    pub broken: Arc<AtomicBool>,
}
impl Capture {
    fn start(down: Instant, first: Arc<OnceLock<u64>>, level: Arc<AtomicU32>) -> Result<Self> {
        let device = cpal::default_host()
            .default_input_device()
            .ok_or("Мікрофон недоступний")?;
        let config = device
            .default_input_config()
            .map_err(|_| "Немає доступу до мікрофона")?;
        let channels = usize::from(config.channels());
        let rate = config.sample_rate().0;
        let data = Arc::new(Mutex::new(Vec::new()));

        let broken = Arc::new(AtomicBool::new(false));
        let (samples, bad) = (data.clone(), broken.clone());
        let stream = device
            .build_input_stream(
                &config.into(),
                move |buf: &[f32], _| {
                    if !buf.is_empty() && first.get().is_none() {
                        let _ = first.set(down.elapsed().as_micros() as u64);
                    }
                    let mut power = 0.;
                    if let Ok(mut v) = samples.lock() {
                        for frame in buf.chunks_exact(channels) {
                            if v.len() >= rate as usize * MAX_SECONDS as usize {
                                break;
                            }
                            let x = frame.iter().sum::<f32>() / channels as f32;
                            power += x * x;
                            v.push(x);
                        }
                    }
                    level.store(
                        (power / (buf.len() / channels).max(1) as f32)
                            .sqrt()
                            .to_bits(),
                        Ordering::Relaxed,
                    )
                },
                move |_| bad.store(true, Ordering::Relaxed),
                None,
            )
            .map_err(|_| "Перевірте доступ до мікрофона")?;
        stream.play().map_err(|_| "Не вдалося почати запис")?;
        Ok(Self {
            stream,
            data,
            rate,
            broken,
        })
    }
    pub fn finish(self, cut: Option<usize>) -> Result<Vec<u8>> {
        drop(self.stream);
        if self.broken.load(Ordering::Relaxed) {
            return Err("Зв’язок із мікрофоном втрачено".into());
        }
        let samples = self.data.lock().map_err(|_| "Помилка запису")?;
        wav(
            &samples[..cut.unwrap_or(samples.len()).min(samples.len())],
            self.rate,
        )
    }
}
pub(crate) fn wav(samples: &[f32], rate: u32) -> Result<Vec<u8>> {
    let n = samples.len() * 16000 / rate as usize;
    if n < 4800 {
        return Err("Коротке натискання".into());
    }
    let mut dst = Cursor::new(Vec::new());
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 16000,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut out = hound::WavWriter::new(&mut dst, spec).map_err(|_| "WAV")?;
    for x in pcm(samples, rate as usize) {
        out.write_sample(x).map_err(|_| "PCM")?;
    }
    out.finalize().map_err(|_| "WAV")?;
    Ok(dst.into_inner())
}
pub(crate) fn pcm(samples: &[f32], rate: usize) -> impl Iterator<Item = i16> + '_ {
    (0..samples.len() * 16000 / rate).map(move |i| {
        let a = i * rate / 16000;
        let b = ((i + 1) * rate / 16000).max(a + 1);
        let x = samples[a..b].iter().sum::<f32>() / (b - a) as f32;
        (x.clamp(-1., 1.) * 32767.) as i16
    })
}
#[test]
fn rates() {
    for r in [8000, 16000, 44100, 48000, 96000] {
        let data = wav(&vec![0.3; r], r as u32).unwrap();
        assert_eq!(data.len(), 32044);
        assert!(wav(&[0.; 40], r as u32).is_err())
    }
}
