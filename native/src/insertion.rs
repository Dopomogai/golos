//! Recheck a temporarily unavailable AX target before dispatch. Once an event
//! has been posted, polling is read-only, even if focus or the clipboard changes.
#[derive(Debug, PartialEq)]
pub enum Focus {
    Same,
    Missing,
    NoOriginal,
    Changed,
}

#[derive(Debug, PartialEq)]
pub enum Step {
    Wait,
    Dispatch,
    Confirmed,
    Failed(&'static str),
}

pub const UNCERTAIN: &str = "Вставлення не підтверджено. Перевірте поле перед копіюванням.";

pub struct Check {
    pub next: u64,
    until: u64,
    posted: bool,
    // Only counts are retained between ticks. No field content is logged.
    occurrences: Option<usize>,
}

impl Check {
    pub fn new(now: u64) -> Self {
        Self {
            next: now,
            until: now + 550,
            posted: false,
            occurrences: None,
        }
    }
    pub fn posted(&self) -> bool {
        self.posted
    }
    pub fn dispatched(&mut self, now: u64, occurrences: Option<usize>) {
        self.posted = true;
        self.occurrences = occurrences;
        self.until = now + 950;
        self.next = now + 45;
    }
    pub fn poll(&mut self, now: u64, focus: Focus, after: impl FnOnce() -> Option<usize>) -> Step {
        self.next = now + 65;
        if self.posted {
            if focus == Focus::Same
                && self
                    .occurrences
                    .is_some_and(|a| after().is_some_and(|b| b > a))
            {
                return Step::Confirmed;
            }
            return if now < self.until && matches!(focus, Focus::Same | Focus::Missing) {
                Step::Wait
            } else {
                Step::Failed(UNCERTAIN)
            };
        }
        match focus {
            Focus::Same if now <= self.until => Step::Dispatch,
            Focus::Missing if now < self.until => Step::Wait,
            Focus::Missing | Focus::Same => {
                Step::Failed("Поле вводу не відповідає. Текст не вставлено.")
            }
            Focus::NoOriginal => {
                Step::Failed("На початку запису Golos не бачив поля вводу. Текст не вставлено.")
            }
            Focus::Changed => Step::Failed("Застосунок або поле змінилося. Текст не вставлено."),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn transient_ax_loss_recovers_before_dispatch_only() {
        let mut c = Check::new(0);
        assert_eq!(c.poll(1, Focus::Missing, || unreachable!()), Step::Wait);
        assert_eq!(c.poll(75, Focus::Same, || unreachable!()), Step::Dispatch);
        c.dispatched(80, Some(1));
        assert_eq!(c.poll(150, Focus::Missing, || unreachable!()), Step::Wait);
        assert_eq!(c.poll(230, Focus::Same, || Some(1)), Step::Wait);
        assert_eq!(c.poll(300, Focus::Same, || Some(2)), Step::Confirmed);
    }
    #[test]
    fn inaccessible_initial_value_never_reads_or_confirms_a_later_value() {
        let mut c = Check::new(0);
        c.dispatched(20, None);
        assert_eq!(
            c.poll(1000, Focus::Same, || unreachable!()),
            Step::Failed(UNCERTAIN)
        );
    }
    #[test]
    fn no_redirect_or_late_dispatch() {
        for (t, f) in [
            (5, Focus::Changed),
            (5, Focus::NoOriginal),
            (600, Focus::Missing),
            (650, Focus::Same),
        ] {
            assert!(matches!(
                Check::new(0).poll(t, f, || unreachable!()),
                Step::Failed(_)
            ));
        }
    }
    #[test]
    fn no_repost_on_unknown_unchanged_or_closed_field() {
        for (before, after) in [
            (None, Some(1)),
            (Some(0), None),
            (Some(1), Some(1)),
            (Some(0), Some(0)),
        ] {
            let mut c = Check::new(0);
            c.dispatched(70, before);
            assert_eq!(c.poll(150, Focus::Same, || after), Step::Wait);
            assert_eq!(c.poll(1030, Focus::Same, || after), Step::Failed(UNCERTAIN));
        }
        let mut c = Check::new(0);
        c.dispatched(5, Some(0));
        assert_eq!(
            c.poll(75, Focus::Changed, || unreachable!()),
            Step::Failed(UNCERTAIN)
        );
    }
}
