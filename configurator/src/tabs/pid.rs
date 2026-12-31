//! edits stay on the desktop until the board confirms the save

use super::editor::Form;
use crate::{
    graph::Graph,
    link::{Board, Link},
    text, theme,
};
use eframe::egui::{self, DragValue, Ui};
use flight_core::flight::{
    filters,
    pid::{Integral, Level, Pid},
};
use protocol::{Gains, Outcome, Tuning};
use std::{ops::RangeInclusive, time::Duration};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Axis {
    Roll,
    Pitch,
    Yaw,
}

pub struct Editor {
    form: Form<Tuning>,
    preview: Preview,
}

impl Editor {
    pub fn from_saved(saved: Tuning) -> Self {
        Self {
            form: Form::from_saved(saved),
            preview: Preview {
                axis: Axis::Roll,
                graph: Graph::default(),
            },
        }
    }

    pub fn edited(&mut self, id: u32, outcome: Outcome) {
        self.form.edited(id, outcome);
    }

    pub fn render(&mut self, ui: &mut Ui, link: &Link, board: &Board) {
        let t = text::text();
        ui.horizontal_wrapped(|ui| {
            ui.heading(t.pid_tuning);
            ui.weak(t.pid_units);
        });
        self.form.render(ui, link, board, |ui, draft| {
            ui.group(|ui| editor(ui, draft));
            ui.group(|ui| self.preview.show(ui, *draft));
        });
    }
}

struct Preview {
    axis: Axis,
    graph: Graph<3>,
}

impl Preview {
    fn show(&mut self, ui: &mut Ui, draft: Tuning) {
        let t = text::text();
        let colors = theme::current(ui);
        ui.horizontal_wrapped(|ui| {
            ui.label(theme::bold(t.pid_simulated));
            ui.selectable_value(&mut self.axis, Axis::Roll, t.roll);
            ui.selectable_value(&mut self.axis, Axis::Pitch, t.pitch);
            ui.selectable_value(&mut self.axis, Axis::Yaw, t.yaw);
        });
        // ask for ten degrees from level, capped by the tilt setting
        let tilt = f32::from(draft.tilt_deg);
        let rate = Level::from(draft).rate(tilt.min(10.) / tilt, 0.);
        let (gains, target) = match self.axis {
            Axis::Roll => (draft.roll, rate),
            Axis::Pitch => (draft.pitch, rate),
            Axis::Yaw => (draft.yaw, 30_f32.to_radians()),
        };
        self.graph.preview(
            ui,
            trace(gains, target),
            STEP,
            [
                (t.pid_p, colors.roll),
                (t.pid_i, colors.pitch),
                (t.pid_d, colors.yaw),
            ],
        );
        ui.horizontal_wrapped(|ui| {
            ui.weak(
                t.pid_step
                    .replace("{rate}", &format!("{:.1}", target.to_degrees())),
            );
            ui.weak(t.pid_trace);
        });
    }
}

fn editor(ui: &mut Ui, draft: &mut Tuning) {
    let t = text::text();
    let palette = theme::current(ui);
    let width = (ui.available_width() / 5. - 12.).clamp(72., 120.);
    ui.spacing_mut().interact_size.x = width;
    egui::Grid::new("pid_gains").striped(true).show(ui, |ui| {
        for label in [t.axis, t.kp, t.ki, t.kd, t.i_limit] {
            ui.weak(label);
        }
        ui.end_row();
        for (name, color, gains) in [
            (t.roll, palette.roll, &mut draft.roll),
            (t.pitch, palette.pitch, &mut draft.pitch),
            (t.yaw, palette.yaw, &mut draft.yaw),
        ] {
            ui.colored_label(color, theme::bold(name));
            decimal(ui, &mut gains.kp_milli, Gains::KP, 3);
            decimal(ui, &mut gains.ki_milli, Gains::KI, 3);
            decimal(ui, &mut gains.kd_micro, Gains::KD, 6);
            decimal(ui, &mut gains.limit_milli, Gains::LIMIT, 3);
            ui.end_row();
        }
    });
    ui.separator();
    ui.horizontal_wrapped(|ui| {
        ui.label(t.level_gain);
        decimal(ui, &mut draft.level_centi, Tuning::LEVEL, 2);
        ui.label(t.max_tilt);
        ui.add(
            DragValue::new(&mut draft.tilt_deg)
                .range(Tuning::TILT)
                .update_while_editing(false),
        );
    });
}

// drag one stored unit per point or type the gain directly
fn decimal(ui: &mut Ui, raw: &mut u16, bounds: RangeInclusive<u16>, places: u8) {
    let scale = 10_f64.powi(i32::from(places));
    let mut value = f64::from(*raw) / scale;
    let range = f64::from(*bounds.start()) / scale..=f64::from(*bounds.end()) / scale;
    let field = DragValue::new(&mut value)
        .speed(1. / scale)
        .range(range.clone())
        .fixed_decimals(usize::from(places))
        .update_while_editing(false)
        .custom_parser(|s| s.trim().parse().ok().filter(|v| range.contains(v)));
    if ui.add(field).changed() && range.contains(&value) {
        *raw = (value * scale).round() as u16;
    }
}

const STEP: Duration = Duration::from_millis(1);

// a fixed gyro response makes it easy to compare gains on the same input
fn trace(gains: Gains, target: f32) -> impl Iterator<Item = [f32; 3]> {
    let mut pid = Pid::from(gains);
    let dt = STEP.as_secs_f32();
    let alpha = filters::lpf_alpha(filters::GYRO_LPF_HZ, dt);
    let mut gyro = 0.;
    // model a little overshoot after a 15 ms delay
    let response = |ms: f32| {
        let elapsed = (ms - 15.).max(0.);
        1. - (-elapsed / 63.).exp() * (elapsed / 75.).cos()
    };
    (0..=500).map(move |ms| {
        let setpoint = if (50..290).contains(&ms) { target } else { 0. };
        let raw = target * (response(ms as f32 - 50.) - response(ms as f32 - 290.));
        gyro += alpha * (raw - gyro);
        let terms = pid.terms(setpoint, gyro, dt, Integral::Accumulate);
        [terms.p, terms.i, terms.d].map(|v| 100. * v)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_khz_pulse_has_no_derivative_kick() {
        let mut samples = trace(Tuning::default().roll, 1.);
        assert_eq!(
            samples.by_ref().take(50).collect::<Vec<_>>(),
            vec![[0.; 3]; 50]
        );
        let [p, i, d] = samples.next().unwrap();
        assert!((p - 8.).abs() < 0.001 && i > 0. && d == 0.);
        assert_eq!(samples.count(), 450);
    }
}
