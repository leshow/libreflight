//! desktop history of bias-corrected rates and unfiltered acceleration

use crate::{graph::Graph, link::Link, telemetry::Playback, text::text, theme};
use eframe::egui::{ScrollArea, Ui};
use protocol::{Imu, ImuSample, Topic};
use std::time::{Duration, Instant};

pub fn status(imu: Option<Imu>) -> &'static str {
    match imu {
        None => text().waiting_telemetry,
        Some(Imu::Starting) => text().imu_starting,
        Some(Imu::Missing) => text().imu_missing,
        Some(Imu::Calibrating) => text().imu_calibrating,
        Some(Imu::Fault) => text().imu_fault,
        Some(Imu::Live(_)) => "ICM-42688-P",
    }
}

#[derive(Default)]
pub struct Sensors {
    playback: Playback,
    latest: Option<(Instant, Imu)>,
    gyro: Graph<3>,
    accel: Graph<3>,
}

fn gyro(data: ImuSample) -> [f32; 3] {
    data.gyro_decidps.map(|v| f32::from(v) / 10.)
}

fn accel(data: ImuSample) -> [f32; 3] {
    data.accel_mg.map(|v| f32::from(v) / 1000.)
}

impl Sensors {
    pub fn sample(&mut self, at: Instant, imu: Imu) {
        // ignore replies already in flight when pause was clicked
        if self.playback.paused() {
            return;
        }
        self.latest = Some((at, imu));
        if let Imu::Live(data) = imu {
            self.gyro.push(at, gyro(data));
            self.accel.push(at, accel(data));
        }
    }

    fn current(&self, now: Instant) -> Option<Imu> {
        self.latest
            .filter(|(at, _)| now.saturating_duration_since(*at) < Duration::from_millis(250))
            .map(|(_, imu)| imu)
    }

    pub fn show(&mut self, ui: &mut Ui, link: &Link) {
        let palette = theme::current(ui);
        let now = ui
            .horizontal_wrapped(|ui| {
                ui.heading(text().sensors);
                ui.weak(text().sensors_rate);
                let now = self.playback.poll(ui, link, Topic::Imu);
                if self.playback.paused() {
                    ui.colored_label(palette.connecting, text().paused);
                }
                now
            })
            .inner;
        ui.add_space(6.);
        let imu = self.current(now);
        let Some(Imu::Live(data)) = imu else {
            ui.colored_label(palette.connecting, status(imu));
            return;
        };
        ScrollArea::vertical().show(ui, |ui| {
            let acceleration = accel(data);
            chart(ui, now, text().gyroscope, &mut self.gyro, gyro(data), 5.);
            chart(
                ui,
                now,
                text().accelerometer,
                &mut self.accel,
                acceleration,
                2.,
            );

            // at rest the total should be close to one g at any tilt
            let magnitude = nalgebra::Vector3::from(acceleration).norm();
            let [x, y, z] = data.bias_mdps.map(|v| f32::from(v) / 1000.);
            ui.weak(format!(
                "{} {magnitude:.3} g     {}     X {x:+.3}    Y {y:+.3}    Z {z:+.3}",
                text().acceleration,
                text().gyro_bias
            ));
        });
    }
}

fn chart(
    ui: &mut Ui,
    now: Instant,
    title: &str,
    graph: &mut Graph<3>,
    values: [f32; 3],
    min_range: f32,
) {
    let palette = theme::current(ui);
    let axes = [
        ("X", palette.roll),
        ("Y", palette.pitch),
        ("Z", palette.yaw),
    ];
    // keep each chart's buttons independent
    ui.push_id(title, |ui| {
        ui.group(|ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(theme::bold(title));
                graph.window(ui);
                for ((name, color), value) in axes.into_iter().zip(values) {
                    ui.colored_label(color, format!("{name} {value:+.3}"));
                }
            });
            graph.show(ui, now, axes, min_range);
        });
    });
}

#[cfg(test)]
mod tests {
    use super::{Duration, Imu, ImuSample, Instant, Playback, Sensors};

    #[test]
    fn units_pause_and_stale_frames() {
        let data = ImuSample {
            attitude: [32767, 0, 0, 0],
            gyro_decidps: [-71, 1800, 0],
            accel_mg: [-1000, 0, 500],
            bias_mdps: [0; 3],
        };
        assert_eq!(super::gyro(data), [-7.1, 180., 0.]);
        assert_eq!(super::accel(data), [-1., 0., 0.5]);
        let at = Instant::now();
        let mut sensors = Sensors::default();
        sensors.sample(at, Imu::Live(data));
        sensors.playback = Playback::Paused(at);
        sensors.sample(at, Imu::Fault);
        assert_eq!(sensors.current(at), Some(Imu::Live(data)));
        assert_eq!(sensors.current(at + Duration::from_secs(1)), None);
    }
}
