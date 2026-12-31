//! drafts stay local until the board confirms the matching save

use crate::{
    link::{Board, Link},
    text, theme,
};
use eframe::egui::{self, Ui};
use protocol::{Edit, Outcome, Rates, Tuning};

pub trait Settings: Copy + Default + Eq {
    const SAVED: Outcome;
    fn edit(self) -> Edit;
    fn valid(self) -> bool;
}

impl Settings for Tuning {
    const SAVED: Outcome = Outcome::TuningSaved;
    fn edit(self) -> Edit {
        Edit::SaveTuning(self)
    }
    fn valid(self) -> bool {
        Tuning::valid(self)
    }
}

impl Settings for Rates {
    const SAVED: Outcome = Outcome::RatesSaved;
    fn edit(self) -> Edit {
        Edit::SaveRates(self)
    }
    fn valid(self) -> bool {
        Rates::valid(self)
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Status {
    Idle,
    Saving(u32),
    Saved,
    Rejected,
    Failed,
    Unexpected,
}

pub struct Form<T> {
    saved: T,
    draft: T,
    status: Status,
}

impl<T: Settings> Form<T> {
    pub fn from_saved(saved: T) -> Self {
        Self {
            saved,
            draft: saved,
            status: Status::Idle,
        }
    }

    fn ready(&self, board: &Board) -> bool {
        board.can_save
            && self.draft != self.saved
            && self.draft.valid()
            && !matches!(self.status, Status::Saving(_))
    }

    pub fn edited(&mut self, id: u32, outcome: Outcome) {
        if self.status != Status::Saving(id) {
            return;
        }
        self.status = match outcome {
            outcome if outcome == T::SAVED => {
                // the editor is locked until this reply arrives
                self.saved = self.draft;
                Status::Saved
            }
            Outcome::Rejected => Status::Rejected,
            Outcome::StorageError => Status::Failed,
            _ => Status::Unexpected,
        };
    }

    pub fn render<F: FnOnce(&mut Ui, &mut T)>(
        &mut self,
        ui: &mut Ui,
        link: &Link,
        board: &Board,
        fields: F,
    ) {
        let t = text::text();
        egui::ScrollArea::vertical().show(ui, |ui| {
            let before = self.draft;
            let unlocked = !matches!(self.status, Status::Saving(_));
            ui.add_enabled_ui(unlocked, |ui| fields(ui, &mut self.draft));
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(unlocked, egui::Button::new(t.defaults))
                    .clicked()
                {
                    self.draft = T::default();
                }
                if ui
                    .add_enabled(
                        unlocked && self.draft != self.saved,
                        egui::Button::new(t.revert),
                    )
                    .clicked()
                {
                    self.draft = self.saved;
                }
                if before != self.draft {
                    self.status = Status::Idle;
                }
                if ui
                    .add_enabled(self.ready(board), egui::Button::new(t.save_settings))
                    .clicked()
                {
                    self.status = Status::Saving(link.submit(self.draft.edit()));
                }
                let palette = theme::current(ui);
                let (color, msg) = match self.status {
                    Status::Saving(_) => (palette.accent, t.sending),
                    Status::Saved => (palette.connected, t.settings_saved),
                    Status::Rejected => (palette.error, t.settings_rejected),
                    Status::Failed => (palette.error, t.settings_write_failed),
                    Status::Unexpected => (palette.error, t.unexpected_reply),
                    Status::Idle if !board.can_save => (palette.connecting, t.settings_read_only),
                    Status::Idle if self.draft != self.saved => {
                        (palette.connecting, t.settings_unsaved)
                    }
                    Status::Idle => (ui.visuals().weak_text_color(), t.settings_clean),
                };
                ui.colored_label(color, msg);
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn confirm_only_the_matching_pid_save() {
        let saved = Tuning::default();
        let board = Board {
            can_save: true,
            ..Board::preview()
        };
        let mut editor = Form::from_saved(saved);
        assert!(!editor.ready(&board));
        editor.draft.tilt_deg = 20;
        assert!(editor.ready(&board));
        editor.status = Status::Saving(3);
        editor.edited(2, Outcome::TuningSaved);
        assert_eq!(editor.status, Status::Saving(3));
        assert!(!editor.ready(&board));
        for outcome in [
            Outcome::LayoutSaved,
            Outcome::StorageError,
            Outcome::Rejected,
        ] {
            editor.status = Status::Saving(3);
            editor.edited(3, outcome);
            assert_eq!(editor.saved, saved);
            assert_eq!(editor.draft.tilt_deg, 20);
            assert!(editor.ready(&board));
        }
        editor.status = Status::Saving(4);
        editor.edited(4, Outcome::TuningSaved);
        assert_eq!(editor.saved, editor.draft);
        assert!(!editor.ready(&board));
    }

    #[test]
    fn no_write_for_preview_or_invalid_values() {
        let mut board = Board::preview();
        let mut editor = Form::from_saved(Tuning::default());
        editor.draft.roll.kp_milli = 90;
        assert!(!editor.ready(&board));
        board.can_save = true;
        editor.draft.roll.kp_milli = 0;
        assert!(!editor.ready(&board));
    }

    #[test]
    fn rates_need_storage_valid_values_and_their_own_confirmation() {
        let saved = Rates::default();
        let mut board = Board::preview();
        let mut form = Form::from_saved(saved);
        form.draft.throttle_pct = 60;
        assert!(!form.ready(&board));
        board.can_save = true;
        form.draft.roll.expo_pct = 101;
        assert!(!form.ready(&board));
        form.draft.roll.expo_pct = 40;
        assert!(form.ready(&board));
        assert_eq!(form.draft.edit(), Edit::SaveRates(form.draft));
        form.status = Status::Saving(8);
        form.edited(8, Outcome::TuningSaved);
        assert_eq!(form.saved, saved);
        form.status = Status::Saving(9);
        form.edited(9, Outcome::RatesSaved);
        assert_eq!(form.saved, form.draft);
        assert!(!form.ready(&board));
    }
}
