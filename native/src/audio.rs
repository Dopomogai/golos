use crate::state::Result;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::{
    io::Cursor,
    sync::{
        atomic::{AtomicBool, AtomicU32, Ordering},
        Arc, Mutex,
    },
};
// CPAL streams on macOS are !Send. Open and close on the same worker.
pub struct Mic {
    stop: std::sync::mpsc::Sender<()>,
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
            worker,
            stop,
            peak: Arc::new(AtomicU32::new(0.06f32.to_bits())),
        }
    }

    pub fn start() -> Result<Self> {
        let (stop, rx) = std::sync::mpsc::channel();
        let (init, ready) = std::sync::mpsc::channel();
        let worker = std::thread::spawn(move || {
            let capture = match Capture::start() {
                Ok(c) => c,
                Err(e) => {
                    let _ = init.send(Err(e.clone()));
                    return Err(e);
                }
            };
            init.send(Ok(capture.peak.clone()))
                .map_err(|_| "Скасовано")?;
            rx.recv_timeout(std::time::Duration::from_secs(305))
                .map_err(|_| "Скасовано")?;
            capture.finish()
        });
        let peak = ready
            .recv_timeout(std::time::Duration::from_secs(2))
            .map_err(|_| "Мікрофон ще не готовий")??;
        Ok(Self { worker, stop, peak })
    }
    pub fn finish(self) -> Result<Vec<u8>> {
        let _ = self.stop.send(());
        self.worker.join().map_err(|_| "Помилка аудіопотоку")?
    }
}
struct Capture {
    stream: cpal::Stream,
    data: Arc<Mutex<Vec<f32>>>,
    rate: u32,
    pub peak: Arc<AtomicU32>,
    pub broken: Arc<AtomicBool>,
}
impl Capture {
    fn start() -> Result<Self> {
        let device = cpal::default_host()
            .default_input_device()
            .ok_or("Мікрофон недоступний")?;
        let config = device
            .default_input_config()
            .map_err(|_| "Немає доступу до мікрофона")?;
        let channels = usize::from(config.channels());
        let rate = config.sample_rate().0;
        let data = Arc::new(Mutex::new(Vec::new()));
        let peak = Arc::new(AtomicU32::new(0));
        let broken = Arc::new(AtomicBool::new(false));
        let (samples, level, bad) = (data.clone(), peak.clone(), broken.clone());
        let stream = device
            .build_input_stream(
                &config.into(),
                move |buf: &[f32], _| {
                    let mut power = 0.;
                    if let Ok(mut v) = samples.lock() {
                        for frame in buf.chunks_exact(channels) {
                            if v.len() >= rate as usize * 300 {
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
            peak,
            broken,
        })
    }
    pub fn finish(self) -> Result<Vec<u8>> {
        drop(self.stream);
        if self.broken.load(Ordering::Relaxed) {
            return Err("Зв’язок із мікрофоном втрачено".into());
        }
        let samples = self.data.lock().map_err(|_| "Помилка запису")?;
        wav(&samples, self.rate)
    }
}
fn wav(samples: &[f32], rate: u32) -> Result<Vec<u8>> {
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
    for i in 0..n {
        let a = i * rate as usize / 16000;
        let b = ((i + 1) * rate as usize / 16000).max(a + 1);
        let x = samples[a..b].iter().sum::<f32>() / (b - a) as f32;
        out.write_sample((x.clamp(-1., 1.) * 32767.) as i16)
            .map_err(|_| "PCM")?
    }
    out.finalize().map_err(|_| "WAV")?;
    Ok(dst.into_inner())
}
#[test]
fn rates() {
    for r in [8000, 16000, 44100, 48000, 96000] {
        let data = wav(&vec![0.3; r], r as u32).unwrap();
        assert_eq!(data.len(), 32044);
        assert!(wav(&[0.; 40], r as u32).is_err())
    }
}
