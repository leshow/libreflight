//! live setup view for boards that advertise imu telemetry

mod quad;

use super::sensors;
use crate::{
    link::{Board, Link},
    telemetry::Playback,
    theme,
};
use eframe::egui::{self, Grid, ScrollArea, Ui};
use nalgebra::{Quaternion, UnitQuaternion};
use protocol::{ArmInputs, Imu, RX_TIMEOUT_MS, Topic};
use std::time::{Duration, Instant};

#[derive(Default)]
pub struct Orientation {
    playback: Playback,
    latest: Option<(Instant, Imu, Option<ArmInputs>)>,
    zero: f32,
}

fn decode([w, x, y, z]: [i16; 4]) -> Option<UnitQuaternion<f32>> {
    let q = Quaternion::new(w as f32, x as f32, y as f32, z as f32);
    UnitQuaternion::try_new(q, 0.01)
}

fn relative(q: UnitQuaternion<f32>, zero: f32) -> UnitQuaternion<f32> {
    UnitQuaternion::from_axis_angle(&nalgebra::Vector3::z_axis(), -zero) * q
}

impl Orientation {
    pub fn sample(&mut self, at: Instant, imu: Imu, inputs: Option<ArmInputs>) {
        if !matches!(imu, Imu::Live(_))
            || self.latest.is_none_or(|(last, _, _)| {
                at.saturating_duration_since(last) > Duration::from_millis(150)
            })
        {
            self.zero = 0.;
        }
        self.latest = Some((at, imu, inputs));
    }

    pub fn show(&mut self, ui: &mut Ui, link: &Link, board: &Board, port: &str) {
        let now = self
            .playback
            .request(ui, link, Topic::Imu, Duration::from_millis(40));
        let latest = self
            .latest
            .filter(|(at, _, _)| now.saturating_duration_since(*at) < Duration::from_millis(250));
        let imu = latest.map(|(_, imu, _)| imu);
        let rx = latest.and_then(|(at, _, inputs)| {
            inputs.map(|frame| {
                let age =
                    u64::from(frame.age_ms) + now.saturating_duration_since(at).as_millis() as u64;
                (frame, age)
            })
        });
        ui.horizontal(|ui| {
            ui.heading("Setup");
            ui.weak("USB config / 25 Hz");
        });
        ui.add_space(6.);
        ScrollArea::vertical().show(ui, |ui| {
            let width = ui.available_width();
            ui.horizontal_top(|ui| {
                ui.vertical(|ui| {
                    ui.set_width((width - 265.).max(220.));
                    ui.group(|ui| self.preview(ui, imu));
                });
                ui.vertical(|ui| {
                    theme::card(ui, "Board", |ui| {
                        let receiver = match rx {
                            Some((_, age)) if age < RX_TIMEOUT_MS => "CRSF",
                            Some(_) => "Signal lost",
                            None => "No frames",
                        };
                        Grid::new("board").spacing([14., 10.]).show(ui, |ui| {
                            for (k, v) in [
                                ("Target", board.name.as_str()),
                                ("Firmware", board.firmware.as_str()),
                                ("IMU", sensors::status(imu)),
                                ("Receiver", receiver),
                                ("Motor output", "DShot300"),
                            ] {
                                ui.weak(k);
                                ui.label(v);
                                ui.end_row();
                            }
                        });
                    });
                    ui.add_space(5.);
                    theme::card(ui, "Arming checks", |ui| checks(ui, rx));
                    ui.weak(format!("Protocol v{}   {port}", protocol::VERSION));
                });
            });
        });
    }

    fn preview(&mut self, ui: &mut Ui, imu: Option<Imu>) {
        let attitude = match imu {
            Some(Imu::Live(sample)) => decode(sample.attitude),
            _ => None,
        };
        ui.horizontal(|ui| {
            ui.label(theme::bold("Orientation").color(theme::ACCENT));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add_enabled(attitude.is_some(), egui::Button::new("Zero yaw"))
                    .on_hover_text("Set the preview heading only")
                    .clicked()
                    && let Some(q) = attitude
                {
                    self.zero = q.euler_angles().2;
                }
            });
        });
        ui.separator();
        let Some(q) = attitude else {
            ui.add_space(35.);
            ui.vertical_centered(|ui| {
                ui.colored_label(theme::CONNECTING, sensors::status(imu));
                ui.weak("Motor setup is still available");
            });
            ui.add_space(35.);
            return;
        };
        let display = relative(q, self.zero);
        quad::show(ui, display);
        let (r, p, y) = display.euler_angles();
        ui.columns_const(|columns: &mut [Ui; 3]| {
            for ((col, (label, value)), (_, color)) in columns
                .iter_mut()
                .zip([("Roll", r), ("Pitch", p), ("Relative yaw", y)])
                .zip(sensors::AXES)
            {
                col.vertical_centered(|ui| {
                    ui.weak(label);
                    ui.label(
                        theme::bold(&format!("{:+.1} deg", value.to_degrees()))
                            .size(16.)
                            .color(color),
                    );
                });
            }
        });
    }
}

fn checks(ui: &mut Ui, rx: Option<(ArmInputs, u64)>) {
    let live = rx
        .filter(|(_, age)| *age < RX_TIMEOUT_MS)
        .map(|(frame, _)| frame);
    Grid::new("checks").spacing([14., 10.]).show(ui, |ui| {
        ui.weak("USB config");
        ui.colored_label(theme::CONNECTING, "Arming locked");
        ui.end_row();
        for (label, value) in [
            (
                "Arm switch",
                live.map(|f| if f.arm_switch { "On" } else { "Off" }),
            ),
            (
                "Throttle",
                live.map(|f| if f.low_throttle { "Low" } else { "High" }),
            ),
        ] {
            ui.weak(label);
            ui.label(value.unwrap_or("--"));
            ui.end_row();
        }
        ui.weak("Last RC frame");
        ui.label(rx.map_or_else(|| "--".into(), |(_, age)| format!("{age} ms")));
        ui.end_row();
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn yaw_reset_preserves_tilt_and_rejects_invalid_rotations() {
        let q = UnitQuaternion::from_euler_angles(0.4, -0.2, 2.9);
        let raw = [q.w, q.i, q.j, q.k].map(|v| (v * 32767.) as i16);
        let q = super::decode(raw).unwrap();
        let (r, p, y) = super::relative(q, q.euler_angles().2).euler_angles();
        assert!((r - 0.4).abs() < 0.001 && (p + 0.2).abs() < 0.001 && y.abs() < 0.001);
        assert!(super::decode([0; 4]).is_none());
    }
}
