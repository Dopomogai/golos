//! Hands-free session controls, explicit selection edits and guided button learning.
use super::*;
#[derive(Default)]
pub(super) struct Voice {
    pub standby: Option<commands::Standby>,
    pub armed_until: u64,
    pub by_voice: bool,
    pub selection: Option<mac::Selection>,
    pub teaching: u64,
    pub candidate: Option<mac::Button>,
    pub pending: Option<mac::PendingButton>,
}
impl App {
    pub(super) fn disarm(&mut self) {
        self.voice.standby = None;
        self.voice.armed_until = 0;
        self.voice.by_voice = false;
        if self.mic.is_none() && !self.busy {
            self.ui.label("◉", "Golos")
        }
    }
    pub(super) fn arm(&mut self) -> Result<()> {
        if self.voice.armed_until != 0 {
            if self.voice.by_voice {
                let _ = self.handle(Action::Interrupted);
            } else {
                self.disarm();
            }
            self.show("Голосовий запуск вимкнено", false);
            return Ok(());
        }
        if self.busy
            || self.mic.is_some()
            || self.private_next
            || self.ui.smoke
            || !self.state.ready
            || self.permissions["mic"] != true
            || !mac::trusted()
            || !self
                .state
                .config
                .commands
                .active(&self.state.config.mode, false)
            || commands::model().is_none()
        {
            return Err("Увімкніть команди, перевірте дозволи та локальну модель".into());
        }
        self.clear_draft();
        self.voice.teaching = 0;
        self.voice.armed_until = now() + 300_000;
        self.show(
            "Мікрофон очікує фразу запуску. Esc вимикає очікування.",
            false,
        );
        Ok(())
    }
    pub(super) fn voice_tick(&mut self, t: u64) {
        if self.voice.teaching != 0 {
            if t < self.voice.teaching {
                let secs = (self.voice.teaching - t).div_ceil(1000);
                self.ui
                    .label(&format!("◎ {secs}"), "Наведіть курсор на кнопку");
            } else {
                self.voice.teaching = 0;
                self.voice.candidate = mac::Button::pointed();
                self.ui.label("◉", "Golos");
                self.show(
                    if self.voice.candidate.is_some() {
                        "Перевірте кнопку та збережіть дію"
                    } else {
                        "Кнопку не вдалося однозначно визначити"
                    },
                    false,
                );
                self.ui.open("skills");
                self.ui
                    .js("document.querySelector('.training')?.scrollIntoView()");
            }
        }
        if self.voice.pending.as_ref().is_some_and(|a| a.until <= t) {
            self.clear_draft();
            self.show("Час підтвердження минув", false)
        }
        if self.voice.by_voice && self.mic.is_some() {
            let age = t.saturating_sub(self.started);
            if age >= 60_000 || (age >= 8000 && self.mic.as_ref().is_some_and(|m| !m.has_speech()))
            {
                let _ = self.handle(if age >= 60_000 {
                    Action::Interrupted
                } else {
                    Action::Abort
                });
                return;
            }
        }
        if self.voice.armed_until == 0 {
            return;
        }
        if t >= self.voice.armed_until
            || self.permissions["mic"] != true
            || self.permissions["ax"] != true
        {
            if self.voice.by_voice {
                let _ = self.handle(Action::Interrupted);
            } else {
                self.disarm();
            }
            self.show("Голосовий запуск вимкнено", false);
            return;
        }
        if self.busy
            || self.mic.is_some()
            || self.draft.is_some()
            || self.voice.pending.is_some()
            || self.phase != 0
            || self.private_next
        {
            return;
        }
        if self.voice.standby.is_none() {
            if let Some(model) = commands::model() {
                self.voice.standby = Some(commands::Standby::start(
                    self.state.config.commands.en,
                    model,
                ));
                self.ui.label(
                    "◌ MIC",
                    "Мікрофон очікує фразу запуску. Esc вимикає очікування.",
                );
            } else {
                self.disarm();
                self.show("Потрібні whisper-cli та ggml-base.bin", true)
            }
            return;
        }
        if let Some(matched) = self
            .voice
            .standby
            .as_ref()
            .and_then(commands::Standby::poll)
        {
            self.voice.standby = None;
            if !matched {
                self.disarm();
                self.show("Команди недоступні. Завершіть запис клавішею.", true);
                return;
            }
            if !Target::capture().is_ok_and(|t| t.editable() && t.pid != std::process::id() as i32)
            {
                self.show("Виберіть поле для диктування", true);
                return;
            }
            self.voice.by_voice = true;
            if let Err(msg) = self.handle(Action::Handsfree(Instant::now())) {
                self.disarm();
                self.show(&msg, true);
            }
        }
    }
    pub(super) fn standalone(&mut self, action: Intent) -> Result<()> {
        self.retire_capture(true);
        self.voice.by_voice = false;
        self.locked = false;
        self.phase = 0;
        self.mic = None;
        self.ui.label("◉", "Golos");
        let target = self.target.take().ok_or("Виберіть поле для диктування")?;
        let selection = self.voice.selection.take();
        if action == Intent::Learned {
            let rule = self
                .state
                .buttons
                .iter()
                .find(|b| b.bundle == target.bundle_id())
                .ok_or("Спочатку покажіть кнопку в цій програмі")?;
            let pending = mac::PendingButton::prepare(&target, rule)
                .ok_or("Кнопку не вдалося однозначно визначити")?;
            self.ui.offer_button(&pending.rule);
            self.ui.label("↗ ?", "Підтвердьте дію в меню Golos");
            self.voice.pending = Some(pending);
            return Ok(());
        }
        if !matches!(
            action,
            Intent::Shorten | Intent::English | Intent::List | Intent::Bold
        ) {
            return Ok(());
        }
        let snapshot = selection
            .filter(|s| target.selected().as_ref() == Some(s))
            .ok_or("Перевірте виділення й дозвіл на редагування в Навичках")?;
        let text = snapshot.text.clone();
        self.target = Some(target);
        self.voice.selection = Some(snapshot);
        self.phase = 3;
        self.busy = true;
        self.ui.label("•••", "Обробка");
        let tx = self.capture_tx.clone();
        let provider = self.state.config.provider.clone();
        thread::spawn(move || {
            let result = commands::edit(action, text, &provider);
            let _ = tx.send(Event::Edited(result));
        });
        Ok(())
    }
    pub(super) fn edited(&mut self, result: Result<String>) {
        self.busy = false;
        let target = self.target.take();
        let selection = self.voice.selection.take();
        if self.cancelled {
            self.phase = 0;
            self.ui.label("◉", "Скасовано");
            return;
        }
        match result {
            Ok(text)
                if target
                    .zip(selection)
                    .is_some_and(|(t, s)| t.replace(&s, &text)) =>
            {
                self.phase = 4;
                self.hide = now() + 1100;
                self.ui.label("✓", "Виділення оновлено");
                self.show("Виділення оновлено", false)
            }
            Ok(_) => self.show("Виділення змінилося або програма не підтримує заміну", true),
            Err(e) => self.show(&e, true),
        }
    }
}
