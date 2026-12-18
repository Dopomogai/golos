// Hidden integration exercise. Only the bundled WAV, an in-memory state and
// the built-in WebKit practice field participate. Never installs a system tap.
use crate::{mac, state::State};
#[derive(Default)]
pub(super) struct Probe {
    releasing: u64,
    observed: usize,
    started: bool,
    interrupted: bool,
}
impl Probe {
    pub(super) fn observe(&mut self, s: &State, field: &str) {
        if self.started && s.rows.len() == self.observed {
            return;
        }
        self.started = true;
        self.observed = s.rows.len();
        let rows = s
            .rows
            .iter()
            .filter(|r| r.status != "compact")
            .collect::<Vec<_>>();
        let cloud = s.config.provider == "helium";
        if let Some(last) = rows.last() {
            assert_eq!(last.status, "inserted", "{}", last.error);
            assert_eq!(last.text, field);
            assert!(field.to_lowercase().contains("quick brown fox"));
            if cloud || rows.len() % 10 == 0 {
                println!("{} verified insertions · {} ms", rows.len(), last.ms)
            }
            if cloud && rows.len() == 3 && s.session.turns != 0 {
                return;
            }
            if rows.len() == if cloud { 4 } else { 100 } {
                if cloud {
                    assert!(self.interrupted);
                    assert!(rows[..3].iter().all(|r| r.session == rows[0].session));
                    assert_ne!(last.session, rows[0].session);
                    assert_eq!(s.rows.len(), 5)
                }
                let mut times: Vec<_> = rows.iter().map(|r| r.ms).collect();
                times.sort();
                println!(
                    "PASS · {} fn → WAV → practice field, p50 {} ms, p95 {} ms (provider worker)",
                    times.len(),
                    times[(times.len() - 1) / 2],
                    times[(times.len() * 95).div_ceil(100) - 1]
                );
                std::process::exit(0)
            }
            if cloud && rows.len() == 2 {
                return;
            }
        }
        mac::fixture_fn(true);
    }
    pub(super) fn step(&mut self, t: u64, recording: bool, s: &State, preparing: bool) {
        if preparing && !self.interrupted && s.session.turns == 2 {
            self.interrupted = true;
            println!("fn during preparation");
            mac::fixture_fn(true);
        }
        if recording && self.releasing == 0 {
            self.releasing = t + 75
        }
        if self.releasing != 0 && t >= self.releasing {
            mac::fixture_fn(false);
            self.releasing = 0;
        }
    }
}
