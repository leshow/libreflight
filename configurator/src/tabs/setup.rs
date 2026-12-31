use crate::{
    link::{Board, Link},
    text, theme,
};
use eframe::egui::{self, Grid, Ui};
use protocol::{Edit, Outcome};

pub fn show(ui: &mut Ui, board: &Board, port: &str) {
    let t = text::text();
    ui.horizontal_wrapped(|ui| {
        theme::card(ui, t.board, |ui| {
            rows(ui, &[(t.name, &board.name), (t.firmware, &board.firmware)]);
        });
        theme::card(ui, t.connection, |ui| {
            let version = protocol::VERSION.to_string();
            rows(ui, &[(t.port, port), (t.protocol, &version)]);
        });
    });
}

fn rows(ui: &mut Ui, rows: &[(&str, &str)]) {
    Grid::new("rows").num_columns(2).show(ui, |ui| {
        for (name, value) in rows {
            ui.weak(*name);
            ui.label(*value);
            ui.end_row();
        }
    });
}

#[derive(Default, Debug, PartialEq, Eq)]
pub enum Erase {
    #[default]
    Idle,
    Confirm,
    Pending(u32),
    Rejected,
    Failed,
    Erased,
}

impl Erase {
    pub fn edited(&mut self, id: u32, outcome: Outcome) {
        if *self != Self::Pending(id) {
            return;
        }
        *self = match outcome {
            Outcome::SettingsErased => Self::Erased,
            Outcome::Rejected => Self::Rejected,
            _ => Self::Failed,
        };
    }

    pub fn show(&mut self, ui: &mut Ui, link: &Link, board: &Board) {
        let t = text::text();
        if ui
            .add_enabled(board.can_save, egui::Button::new(t.erase_settings))
            .on_disabled_hover_text(t.settings_read_only)
            .clicked()
        {
            *self = Self::Confirm;
        }
        match self {
            Self::Rejected => {
                ui.colored_label(theme::current(ui).error, t.erase_rejected);
            }
            Self::Failed => {
                ui.colored_label(theme::current(ui).error, t.erase_failed);
            }
            Self::Confirm | Self::Pending(_) => {
                let modal =
                    egui::Modal::new(egui::Id::unique("erase_settings")).show(ui.ctx(), |ui| {
                        ui.set_max_width(350.);
                        ui.heading(t.erase_settings);
                        if matches!(self, Self::Pending(_)) {
                            ui.label(t.erasing);
                            ui.spinner();
                            return;
                        }
                        ui.label(t.erase_warning);
                        ui.label(t.erase_effect);
                        ui.horizontal(|ui| {
                            if ui.button(t.cancel).clicked() {
                                ui.close();
                            }
                            let palette = theme::current(ui);
                            let erase = egui::Button::new(
                                theme::bold(t.erase_confirm).color(palette.button_text),
                            )
                            .fill(palette.disconnect_button);
                            if ui.add_enabled(board.can_save, erase).clicked() {
                                *self = Self::Pending(link.submit(Edit::EraseSettings));
                            }
                        });
                    });
                if modal.should_close() && *self == Self::Confirm {
                    *self = Self::Idle;
                }
            }
            Self::Idle | Self::Erased => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn erase_needs_its_own_verified_reply() {
        let mut erase = Erase::Confirm;
        erase.edited(1, Outcome::SettingsErased);
        assert_eq!(erase, Erase::Confirm);
        erase = Erase::Pending(2);
        erase.edited(1, Outcome::SettingsErased);
        assert_eq!(erase, Erase::Pending(2));
        for (reply, expected) in [
            (Outcome::StorageError, Erase::Failed),
            (Outcome::Rejected, Erase::Rejected),
            (Outcome::LayoutSaved, Erase::Failed),
            (Outcome::SettingsErased, Erase::Erased),
        ] {
            erase = Erase::Pending(2);
            erase.edited(2, reply);
            assert_eq!(erase, expected);
        }
    }
}
