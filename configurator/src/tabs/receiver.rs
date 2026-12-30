//! read-only view of the controls consumed by flight

use crate::{graph::Graph, link::Link, telemetry::Playback, text::text, theme};
use eframe::egui::{self, Align2, Color32, FontId, Rect, Sense, Stroke, Ui};
use protocol::{RX_TIMEOUT_MS, ReceiverSample, Switch, Topic};
use std::time::{Duration, Instant};

fn axes(ui: &Ui) -> [(&'static str, Color32); 4] {
    let palette = theme::current(ui);
    [
        (text().roll, palette.roll),
        (text().pitch, palette.pitch),
        (text().throttle, palette.throttle),
        (text().yaw, palette.yaw),
    ]
}

#[derive(Default)]
pub struct Receiver {
    playback: Playback,
    latest: Option<(Instant, Option<ReceiverSample>)>,
    history: Graph<4>,
}

#[derive(Debug, PartialEq)]
enum Signal {
    Waiting,
    NoFrames,
    Lost,
    Live(ReceiverSample, u64),
}

fn percent(sample: ReceiverSample) -> [f32; 4] {
    [
        f32::from(sample.roll),
        f32::from(sample.pitch),
        f32::from(sample.throttle),
        f32::from(sample.yaw),
    ]
    .map(|v| v / 10.)
}

impl Receiver {
    pub fn sample(&mut self, at: Instant, sample: Option<ReceiverSample>) {
        if self.playback.paused() {
            return;
        }
        self.latest = Some((at, sample));
        if let Some(frame) = sample
            && u64::from(frame.age_ms) < RX_TIMEOUT_MS
            && let Some(received) = at.checked_sub(Duration::from_millis(u64::from(frame.age_ms)))
        {
            self.history.push(received, percent(frame));
        }
    }

    fn signal(&self, now: Instant) -> Signal {
        let Some((at, sample)) = self.latest else {
            return Signal::Waiting;
        };
        let elapsed = now.saturating_duration_since(at);
        if elapsed >= Duration::from_millis(RX_TIMEOUT_MS) {
            return Signal::Waiting;
        }
        let Some(frame) = sample else {
            return Signal::NoFrames;
        };
        let age = u64::from(frame.age_ms) + elapsed.as_millis() as u64;
        if age >= RX_TIMEOUT_MS {
            Signal::Lost
        } else {
            Signal::Live(frame, age)
        }
    }

    pub fn show(&mut self, ui: &mut Ui, link: &Link) {
        let palette = theme::current(ui);
        let now = ui
            .horizontal(|ui| {
                ui.heading(text().receiver);
                ui.weak("CRSF / 25 Hz");
                let now = self.playback.poll(ui, link, Topic::Receiver);
                if self.playback.paused() {
                    ui.colored_label(palette.connecting, text().paused);
                }
                now
            })
            .inner;
        ui.add_space(6.);
        egui::ScrollArea::vertical().show(ui, |ui| {
            match self.signal(now) {
                Signal::Waiting => {
                    ui.weak(text().waiting_telemetry);
                }
                Signal::NoFrames => {
                    ui.colored_label(palette.connecting, text().waiting_crsf);
                }
                Signal::Lost => {
                    ui.colored_label(palette.error, text().receiver_lost);
                }
                Signal::Live(frame, age) => {
                    ui.horizontal_wrapped(|ui| {
                        ui.colored_label(
                            palette.connected,
                            text().last_frame.replace("{age}", &age.to_string()),
                        );
                        ui.weak(text().config_mode);
                    });
                    ui.add_space(6.);
                    if ui.available_width() >= 500. {
                        ui.columns_const(|[left, right]| {
                            channels(left, frame);
                            sticks(right, frame);
                        });
                    } else {
                        channels(ui, frame);
                        sticks(ui, frame);
                    }
                }
            }
            ui.add_space(8.);
            ui.group(|ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(theme::bold(text().input_history).color(theme::current(ui).accent));
                    self.history.window(ui);
                });
                self.history.show(ui, now, axes(ui), 100.);
            });
        });
    }
}

fn channels(ui: &mut Ui, frame: ReceiverSample) {
    ui.group(|ui| {
        ui.label(theme::bold(text().channels).color(theme::current(ui).accent));
        ui.separator();
        for (((name, color), value), minimum) in axes(ui)
            .into_iter()
            .zip(percent(frame))
            .zip([-100., -100., 0., -100.])
        {
            let fraction = (value - minimum) / (100. - minimum);
            bar(ui, name, fraction, &format!("{value:.1}"), color);
        }
        let toggle = |on| if on { Switch::High } else { Switch::Low };
        for (name, position) in [
            ("AUX1 / SA", toggle(frame.arm_switch)),
            ("AUX2 / SB", frame.sb),
            ("AUX3 / SC", frame.sc),
            ("AUX4 / SD", toggle(frame.sd)),
        ] {
            let (fraction, label) = match position {
                Switch::Low => (0., text().low),
                Switch::Mid => (0.5, text().mid),
                Switch::High => (1., text().high),
            };
            bar(ui, name, fraction, label, ui.visuals().weak_text_color());
        }
    });
}

fn bar(ui: &mut Ui, name: &str, fraction: f32, text: &str, color: Color32) {
    let (row, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 19.), Sense::hover());
    let painter = ui.painter();
    let font = FontId::proportional(12.);
    let mid = row.center().y;
    let track = Rect::from_min_max(
        egui::pos2(row.left() + 73., mid - 4.),
        egui::pos2(row.right() - 47., mid + 4.),
    );
    painter.text(
        row.left_center(),
        Align2::LEFT_CENTER,
        name,
        font.clone(),
        ui.visuals().text_color(),
    );
    painter.rect_filled(track, 3., ui.visuals().extreme_bg_color);
    let fill = Rect::from_min_size(
        track.min,
        egui::vec2(track.width() * fraction.clamp(0., 1.), track.height()),
    );
    painter.rect_filled(fill, 3., color);
    painter.text(
        row.right_center(),
        Align2::RIGHT_CENTER,
        text,
        font,
        ui.visuals().text_color(),
    );
}

fn sticks(ui: &mut Ui, frame: ReceiverSample) {
    let [roll, pitch, throttle, yaw] = percent(frame);
    ui.group(|ui| {
        ui.label(theme::bold(text().sticks).color(theme::current(ui).accent));
        ui.separator();
        ui.columns_const(|[left, right]| {
            stick(left, text().yaw_throttle, yaw, throttle * 2. - 100.);
            stick(right, text().roll_pitch, roll, pitch);
        });
        ui.separator();
        ui.label(if frame.arm_switch {
            text().arm_switch_on
        } else {
            text().arm_switch_off
        });
    });
}

fn stick(ui: &mut Ui, label: &str, x: f32, y: f32) {
    ui.vertical_centered(|ui| {
        let side = ui.available_width().min(125.);
        let (rect, _) = ui.allocate_exact_size(egui::vec2(side, side), Sense::hover());
        let painter = ui.painter();
        let grid = Stroke::new(1., ui.visuals().widgets.noninteractive.bg_stroke.color);
        painter.rect_filled(rect, 10., ui.visuals().extreme_bg_color);
        painter.hline(rect.x_range(), rect.center().y, grid);
        painter.vline(rect.center().x, rect.y_range(), grid);
        painter.circle_stroke(rect.center(), side * 0.35, grid);
        let offset =
            egui::vec2(x.clamp(-100., 100.), -y.clamp(-100., 100.)) * (side * 0.5 - 8.) / 100.;
        painter.circle_filled(rect.center() + offset, 6., theme::current(ui).accent);
        ui.small(label);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    const FRAME: ReceiverSample = ReceiverSample {
        age_ms: 30,
        roll: -1000,
        pitch: 1000,
        throttle: 500,
        yaw: 0,
        arm_switch: false,
        sb: Switch::Mid,
        sc: Switch::Low,
        sd: true,
    };

    #[test]
    fn stale_telemetry_and_lost_radio_are_distinct() {
        let mut rx = Receiver::default();
        let now = Instant::now();
        assert_eq!(rx.signal(now), Signal::Waiting);
        rx.sample(now, None);
        assert_eq!(rx.signal(now), Signal::NoFrames);
        rx.sample(now, Some(FRAME));
        assert_eq!(percent(FRAME), [-100., 100., 50., 0.]);
        assert_eq!(
            rx.signal(now + Duration::from_millis(469)),
            Signal::Live(FRAME, 499)
        );
        assert_eq!(rx.signal(now + Duration::from_millis(470)), Signal::Lost);
        assert_eq!(rx.signal(now + Duration::from_millis(500)), Signal::Waiting);
        rx.sample(
            now,
            Some(ReceiverSample {
                age_ms: u32::MAX,
                ..FRAME
            }),
        );
        assert_eq!(rx.signal(now), Signal::Lost);
    }

    #[test]
    fn live_controls_fit_wide_and_narrow_views() {
        let mut rx = Receiver::default();
        let link = crate::link::run("/dev/not-a-port".into(), || {});
        let ctx = egui::Context::default();
        for width in [415., 620.] {
            rx.sample(Instant::now(), Some(FRAME));
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(width, 900.),
                )),
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| rx.show(ui, &link));
            output.textures_delta.clear();
            let labels = output
                .shapes
                .iter()
                .filter_map(|s| match &s.shape {
                    egui::Shape::Text(t) => {
                        assert!(
                            t.visual_bounding_rect().right() <= width + 1.,
                            "{}",
                            t.galley.text()
                        );
                        Some(t.galley.text())
                    }
                    _ => None,
                })
                .collect::<Vec<_>>();
            for label in [
                text().channels,
                text().arm_switch_off,
                text().input_history,
                "-100.0",
                "50.0",
            ] {
                assert!(labels.contains(&label), "{label} missing");
            }
        }
    }

    #[test]
    fn paused_view_ignores_in_flight_replies() {
        let now = Instant::now();
        let mut rx = Receiver::default();
        rx.sample(now, Some(FRAME));
        rx.playback = Playback::Paused(now);
        rx.sample(now, None);
        assert_eq!(rx.signal(now), Signal::Live(FRAME, 30));
    }
}
