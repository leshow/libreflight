//! stick response preview uses the flight controller's curves

use super::editor::Form;
use crate::{
    link::{Board, Link},
    text, theme,
};
use eframe::egui::{self, Align2, DragValue, FontId, Rect, Sense, Shape, Stroke, Ui};
use flight_core::flight::rates::Curve;
use protocol::{ActualRates, Outcome, Rates};

pub struct Editor {
    form: Form<Rates>,
}

impl Editor {
    pub fn from_saved(saved: Rates) -> Self {
        Self {
            form: Form::from_saved(saved),
        }
    }

    pub fn edited(&mut self, id: u32, outcome: Outcome) {
        self.form.edited(id, outcome);
    }

    pub fn render(&mut self, ui: &mut Ui, link: &Link, board: &Board) {
        let t = text::text();
        ui.heading(t.rates);
        self.form.render(ui, link, board, |ui, draft| {
            ui.group(|ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(theme::bold(t.throttle_limit));
                    ui.add(egui::Slider::new(&mut draft.throttle_pct, 0..=100).suffix("%"));
                    if board.throttle_cap < 100 {
                        ui.colored_label(
                            theme::current(ui).connecting,
                            t.firmware_cap
                                .replace("{cap}", &board.throttle_cap.to_string())
                                .replace(
                                    "{limit}",
                                    &draft.throttle_limit(board.throttle_cap).to_string(),
                                ),
                        );
                    }
                });
                ui.weak(t.throttle_hint);
            });
            ui.group(|ui| {
                ui.label(theme::bold(t.actual_rates));
                axes(ui, draft);
                ui.weak(t.rates_hint);
                ui.separator();
                ui.label(t.rates_response);
                preview(ui, *draft);
            });
        });
    }
}

fn axes(ui: &mut Ui, draft: &mut Rates) {
    let t = text::text();
    let colors = theme::current(ui);
    egui::Grid::new("acro_rates").striped(true).show(ui, |ui| {
        for label in [t.axis, t.center_rate, t.max_rate, t.expo, t.half_stick] {
            ui.weak(label);
        }
        ui.end_row();
        for (name, color, axis) in [
            (t.roll, colors.roll, &mut draft.roll),
            (t.pitch, colors.pitch, &mut draft.pitch),
        ] {
            ui.colored_label(color, theme::bold(name));
            // keep the center slope at or below the requested full stick rate
            ui.add(
                DragValue::new(&mut axis.center_dps)
                    .range(0..=axis.max_dps)
                    .update_while_editing(false),
            );
            let min = axis.center_dps.max(*ActualRates::MAX.start());
            ui.add(
                DragValue::new(&mut axis.max_dps)
                    .range(min..=*ActualRates::MAX.end())
                    .update_while_editing(false),
            );
            ui.add(
                DragValue::new(&mut axis.expo_pct)
                    .range(0..=100)
                    .update_while_editing(false),
            );
            let half = Curve::from(*axis).rate(0.5).to_degrees();
            ui.colored_label(color, format!("{half:.1} deg/s"));
            ui.end_row();
        }
    });
}

fn preview(ui: &mut Ui, rates: Rates) {
    // the negative half mirrors this curve
    let peak = f32::from(rates.roll.max_dps.max(rates.pitch.max_dps));
    let (outer, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 145.), Sense::hover());
    let area = Rect::from_min_max(
        outer.min + egui::vec2(38., 10.),
        outer.max - egui::vec2(18., 21.),
    );
    let painter = ui.painter();
    let font = FontId::proportional(11.);
    let dim = ui.visuals().weak_text_color();
    let grid = ui.visuals().widgets.noninteractive.bg_stroke;
    let x = |stick| egui::lerp(area.x_range(), stick);
    let y = |dps: f32| egui::lerp(area.y_range(), 1. - dps / peak);
    for pct in [0, 25, 50, 75, 100] {
        let pos = x(pct as f32 / 100.);
        painter.vline(pos, area.y_range(), grid);
        painter.text(
            egui::pos2(pos, area.bottom() + 4.),
            Align2::CENTER_TOP,
            format!("{pct}%"),
            font.clone(),
            dim,
        );
    }
    for dps in [0., peak / 2., peak] {
        painter.hline(area.x_range(), y(dps), grid);
        painter.text(
            egui::pos2(area.left() - 5., y(dps)),
            Align2::RIGHT_CENTER,
            dps.to_string(),
            font.clone(),
            dim,
        );
    }
    let points = |axis: ActualRates| {
        let curve = Curve::from(axis);
        (0..=100)
            .map(|pct| {
                let stick = pct as f32 / 100.;
                egui::pos2(x(stick), y(curve.rate(stick).to_degrees()))
            })
            .collect::<Vec<_>>()
    };
    let colors = theme::current(ui);
    painter.add(Shape::line(
        points(rates.roll),
        Stroke::new(2., colors.roll),
    ));
    // leave both colors visible when roll and pitch match
    painter.extend(Shape::dashed_line(
        &points(rates.pitch),
        Stroke::new(2., colors.pitch),
        7.,
        5.,
    ));
}
