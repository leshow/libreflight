//! live setup view for boards that advertise imu telemetry

mod quad;

use super::sensors;
use crate::{
    link::{Board, Link},
    telemetry::Playback,
    text::text,
    theme,
};
use eframe::egui::{self, Grid, ScrollArea, Ui};
use nalgebra::{Quaternion, UnitQuaternion, Vector3};
use protocol::{ArmInputs, Imu, RX_TIMEOUT_MS, Topic};
use std::time::{Duration, Instant};

const POLL_INTERVAL: Duration = Duration::from_millis(40);
const PREVIEW_IDLE: Duration = Duration::from_millis(150);
const STALE: Duration = Duration::from_millis(250);

#[derive(Clone, Copy)]
struct Snapshot {
    at: Instant,
    imu: Imu,
    inputs: Option<ArmInputs>,
}

impl Snapshot {
    fn receiver(self, now: Instant) -> Option<(ArmInputs, u64)> {
        let inputs = self.inputs?;
        // add the time since usb delivered this reading
        let elapsed = now.saturating_duration_since(self.at);
        Some((
            inputs,
            u64::from(inputs.age_ms) + elapsed.as_millis() as u64,
        ))
    }
}

#[derive(Default)]
pub struct Orientation {
    playback: Playback,
    latest: Option<Snapshot>,
    yaw_origin: f32,
}

fn decode([w, x, y, z]: [i16; 4]) -> Option<UnitQuaternion<f32>> {
    // normalizing removes the scale used to fit each part into an i16
    let rotation = Quaternion::new(w as f32, x as f32, y as f32, z as f32);
    UnitQuaternion::try_new(rotation, 0.01)
}

fn relative(attitude: UnitQuaternion<f32>, yaw_origin: f32) -> UnitQuaternion<f32> {
    // undo heading around world up so roll and pitch stay put
    let undo_yaw = UnitQuaternion::from_axis_angle(&Vector3::z_axis(), -yaw_origin);
    undo_yaw * attitude
}

impl Orientation {
    pub fn sample(&mut self, at: Instant, imu: Imu, inputs: Option<ArmInputs>) {
        // the board starts a fresh estimate after a gap in polling
        let gap = self
            .latest
            .is_none_or(|last| at.saturating_duration_since(last.at) > PREVIEW_IDLE);
        if gap || !matches!(imu, Imu::Live(_)) {
            self.yaw_origin = 0.;
        }
        self.latest = Some(Snapshot { at, imu, inputs });
    }

    pub fn show(&mut self, ui: &mut Ui, link: &Link, board: &Board, port: &str) {
        let now = self.playback.request(ui, link, Topic::Imu, POLL_INTERVAL);
        // hide stale readings instead of showing a frozen quad
        let latest = self
            .latest
            .filter(|sample| now.saturating_duration_since(sample.at) < STALE);
        let imu = latest.map(|sample| sample.imu);
        let rx = latest.and_then(|sample| sample.receiver(now));

        ui.horizontal(|ui| {
            ui.heading(text().setup);
            ui.weak(text().setup_rate);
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
                    board_info(ui, board, imu, rx);
                    ui.add_space(5.);
                    theme::card(ui, text().arming_checks, |ui| checks(ui, rx));
                    ui.weak(format!(
                        "{} v{}   {port}",
                        text().protocol,
                        protocol::VERSION
                    ));
                });
            });
        });
    }

    fn preview(&mut self, ui: &mut Ui, imu: Option<Imu>) {
        let palette = theme::current(ui);
        let attitude = match imu {
            Some(Imu::Live(sample)) => decode(sample.attitude),
            _ => None,
        };
        ui.horizontal(|ui| {
            ui.label(theme::bold(text().orientation).color(palette.accent));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add_enabled(attitude.is_some(), egui::Button::new(text().zero_yaw))
                    .on_hover_text(text().zero_yaw_hint)
                    .clicked()
                    && let Some(q) = attitude
                {
                    // only the preview uses this heading
                    let (_, _, yaw) = q.euler_angles();
                    self.yaw_origin = yaw;
                }
            });
        });
        ui.separator();
        let Some(q) = attitude else {
            ui.add_space(35.);
            ui.vertical_centered(|ui| {
                ui.colored_label(palette.connecting, sensors::status(imu));
                ui.weak(text().motors_still_work);
            });
            ui.add_space(35.);
            return;
        };
        let display = relative(q, self.yaw_origin);
        quad::show(ui, display);
        let (roll, pitch, yaw) = display.euler_angles();
        ui.columns_const(|[left, middle, right]| {
            angle(left, text().roll, roll, palette.roll);
            angle(middle, text().pitch, pitch, palette.pitch);
            angle(right, text().relative_yaw, yaw, palette.yaw);
        });
    }
}

fn angle(ui: &mut Ui, label: &str, radians: f32, color: egui::Color32) {
    let degrees = radians.to_degrees();
    ui.vertical_centered(|ui| {
        ui.weak(label);
        ui.label(
            theme::bold(&format!("{degrees:+.1} deg"))
                .size(16.)
                .color(color),
        );
    });
}

fn board_info(ui: &mut Ui, board: &Board, imu: Option<Imu>, rx: Option<(ArmInputs, u64)>) {
    theme::card(ui, text().board, |ui| {
        let receiver = match rx {
            Some((_, age)) if age < RX_TIMEOUT_MS => "CRSF",
            Some(_) => text().signal_lost,
            None => text().no_frames,
        };
        Grid::new("board").spacing([14., 10.]).show(ui, |ui| {
            for (k, v) in [
                (text().target, board.name.as_str()),
                (text().firmware, board.firmware.as_str()),
                (text().imu, sensors::status(imu)),
                (text().receiver, receiver),
                (text().motor_output, "DShot300"),
            ] {
                ui.weak(k);
                ui.label(v);
                ui.end_row();
            }
        });
    });
}

fn checks(ui: &mut Ui, rx: Option<(ArmInputs, u64)>) {
    let live = rx
        .filter(|(_, age)| *age < RX_TIMEOUT_MS)
        .map(|(frame, _)| frame);
    Grid::new("checks").spacing([14., 10.]).show(ui, |ui| {
        ui.weak(text().usb_config);
        ui.colored_label(theme::current(ui).connecting, text().arming_locked);
        ui.end_row();
        for (label, value) in [
            (
                text().arm_switch,
                live.map(|f| if f.arm_switch { text().on } else { text().off }),
            ),
            (
                text().throttle,
                live.map(|f| {
                    if f.low_throttle {
                        text().low
                    } else {
                        text().high
                    }
                }),
            ),
        ] {
            ui.weak(label);
            ui.label(value.unwrap_or("--"));
            ui.end_row();
        }
        ui.weak(text().last_rc_frame);
        ui.label(rx.map_or_else(|| "--".into(), |(_, age)| format!("{age} ms")));
        ui.end_row();
    });
}

#[cfg(test)]
mod tests {
    use super::{Imu, Instant, Orientation, POLL_INTERVAL, PREVIEW_IDLE, UnitQuaternion};
    use protocol::ImuSample;

    #[test]
    fn zero_yaw_only_lasts_for_one_stream() {
        let mut preview = Orientation::default();
        let now = Instant::now();
        let live = Imu::Live(ImuSample {
            attitude: [32767, 0, 0, 0],
            gyro_decidps: [0; 3],
            accel_mg: [0, 0, 1000],
            bias_mdps: [0; 3],
        });
        preview.sample(now, live, None);
        preview.yaw_origin = 1.;
        preview.sample(now + POLL_INTERVAL, live, None);
        assert_eq!(preview.yaw_origin, 1.);
        preview.sample(now + PREVIEW_IDLE + 2 * POLL_INTERVAL, live, None);
        assert_eq!(preview.yaw_origin, 0.);
    }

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
