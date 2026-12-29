use crate::{link::Board, theme};
use eframe::egui::{Grid, Ui};

pub fn show(ui: &mut Ui, board: &Board, port: &str) {
    ui.heading("Setup");
    ui.horizontal_wrapped(|ui| {
        theme::card(ui, "Board", |ui| {
            rows(ui, &[("Name", &board.name), ("Firmware", &board.firmware)]);
        });
        theme::card(ui, "Connection", |ui| {
            let version = protocol::VERSION.to_string();
            rows(ui, &[("Port", port), ("Protocol", &version)]);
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
