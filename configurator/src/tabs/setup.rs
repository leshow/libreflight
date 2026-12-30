use crate::{link::Board, text::text, theme};
use eframe::egui::{Grid, Ui};

pub fn show(ui: &mut Ui, board: &Board, port: &str) {
    ui.heading(text().setup);
    ui.horizontal_wrapped(|ui| {
        theme::card(ui, text().board, |ui| {
            rows(
                ui,
                &[
                    (text().name, &board.name),
                    (text().firmware, &board.firmware),
                ],
            );
        });
        theme::card(ui, text().connection, |ui| {
            let version = protocol::VERSION.to_string();
            rows(ui, &[(text().port, port), (text().protocol, &version)]);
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
