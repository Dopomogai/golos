// One short-lived, local process per hands-free session. Only audio goes down
// the pipe. The worker has no GUI, history, keyboard hook or network client.
use std::{
    io::{BufRead, BufReader, Write},
    process::{Child, Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

pub fn serve() -> i32 {
    #[cfg(resident_whisper)]
    if let Some(path) = turbo() {
        extern "C" {
            fn golos_recognize(model: *const std::ffi::c_char) -> i32;
        }
        if let Ok(path) = std::ffi::CString::new(path) {
            return unsafe { golos_recognize(path.as_ptr()) };
        }
    }
    2
}

pub fn turbo() -> Option<String> {
    crate::provider::local_models()
        .into_iter()
        .find(|p| p.ends_with("/ggml-large-v3-turbo.bin"))
}

pub struct Worker {
    child: Child,
    tx: mpsc::Sender<Vec<u8>>,
    rx: mpsc::Receiver<String>,
}

impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
impl Worker {
    pub fn start() -> Option<Self> {
        if !cfg!(resident_whisper) {
            return None;
        }
        let exe = if cfg!(test) {
            std::env::var_os("GOLOS_TEST_BIN")?.into()
        } else {
            std::env::current_exe().ok()?
        };
        let mut child = Command::new(exe)
            .arg("--command-worker")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let mut input = child.stdin.take()?;
        let mut output = BufReader::new(child.stdout.take()?);
        let (tx, jobs) = mpsc::channel::<Vec<u8>>();
        let (reply, rx) = mpsc::channel();
        std::thread::spawn(move || {
            for bytes in jobs {
                let mut line = String::new();
                if input.write_all(&bytes).is_err()
                    || !matches!(output.read_line(&mut line), Ok(1..))
                    || reply.send(line.trim().into()).is_err()
                {
                    break;
                }
            }
        });
        Some(Self { child, tx, rx })
    }
    pub fn decode(&self, clip: &[f32], rate: usize, stop: &AtomicBool) -> Option<String> {
        self.run(clip, rate, stop, false)
    }
    pub fn verify(&self, clip: &[f32], rate: usize, stop: &AtomicBool) -> Option<String> {
        self.run(clip, rate, stop, true)
    }
    fn run(&self, clip: &[f32], rate: usize, stop: &AtomicBool, verify: bool) -> Option<String> {
        let n = clip.len() * 16000 / rate;
        if !(4800..=96000).contains(&n) {
            return None;
        }
        let mut bytes = Vec::with_capacity(n * 4 + 4);
        let header = if verify { -(n as i32) } else { n as i32 };
        bytes.extend(header.to_ne_bytes());
        for i in 0..n {
            let a = i * rate / 16000;
            let b = ((i + 1) * rate / 16000).max(a + 1);
            let x = clip[a..b].iter().sum::<f32>() / (b - a) as f32;
            bytes.extend(x.to_ne_bytes());
        }
        self.tx.send(bytes).ok()?;
        let start = Instant::now();
        while !stop.load(Ordering::Acquire) && start.elapsed() < Duration::from_secs(15) {
            match self.rx.recv_timeout(Duration::from_millis(40)) {
                Ok(s) => return Some(s),
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(_) => break,
            }
        }
        None
    }
}
