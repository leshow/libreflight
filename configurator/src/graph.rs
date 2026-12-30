//! bounded desktop history, with gaps for missed samples

use crate::text;
use eframe::egui::{self, Align2, Color32, FontId, Rect, RichText, Sense, Stroke, Ui};
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

const CAPACITY: usize = 512;
const GAP: Duration = Duration::from_millis(120);

pub struct Graph<const N: usize> {
    samples: VecDeque<(Instant, [f32; N])>,
    seconds: u32,
    visible: [bool; N],
}

impl<const N: usize> Default for Graph<N> {
    fn default() -> Self {
        Self {
            samples: VecDeque::new(),
            seconds: 5,
            visible: [true; N],
        }
    }
}

impl<const N: usize> Graph<N> {
    pub fn push(&mut self, at: Instant, values: [f32; N]) {
        // a repeated frame can arrive with a slightly earlier estimated time
        if self.samples.back().is_some_and(|(last, _)| *last >= at) {
            return;
        }
        if self.samples.len() == CAPACITY {
            self.samples.pop_front();
        }
        self.samples.push_back((at, values));
    }

    pub fn window(&mut self, ui: &mut Ui) {
        for seconds in [3, 5, 10] {
            ui.selectable_value(&mut self.seconds, seconds, format!("{seconds} s"));
        }
    }

    fn vertical_limit(&self, now: Instant, window: Duration, minimum: f32) -> f32 {
        let mut limit = minimum.max(f32::EPSILON);
        // work backwards until we hit the left edge
        for (at, values) in self.samples.iter().rev() {
            if now.saturating_duration_since(*at) > window {
                break;
            }
            for (value, visible) in values.iter().zip(self.visible) {
                // double the range only when a visible trace needs it
                while visible && value.abs() > limit {
                    limit *= 2.;
                }
            }
        }
        limit
    }

    pub fn show(&mut self, ui: &mut Ui, now: Instant, axes: [(&str, Color32); N], min_range: f32) {
        let window = Duration::from_secs(u64::from(self.seconds));
        self.draw(ui, now, window, false, axes, min_range);
    }

    // replay a short trace from zero, keeping the same legend toggles
    pub fn preview<I: Iterator<Item = [f32; N]>>(
        &mut self,
        ui: &mut Ui,
        samples: I,
        step: Duration,
        axes: [(&str, Color32); N],
    ) {
        self.samples.clear();
        let start = Instant::now();
        let mut at = start;
        for values in samples {
            self.push(at, values);
            at += step;
        }
        if let Some(&(end, _)) = self.samples.back().filter(|(end, _)| *end > start) {
            self.draw(ui, end, end - start, true, axes, 5.);
        }
    }

    fn draw(
        &mut self,
        ui: &mut Ui,
        now: Instant,
        window: Duration,
        elapsed_ms: bool,
        axes: [(&str, Color32); N],
        min_range: f32,
    ) {
        ui.horizontal_wrapped(|ui| {
            for ((name, color), on) in axes.iter().zip(&mut self.visible) {
                ui.toggle_value(on, RichText::new(*name).color(*color));
            }
        });
        let (outer, response) =
            ui.allocate_exact_size(egui::vec2(ui.available_width(), 146.), Sense::hover());
        let area = Rect::from_min_max(
            outer.min + egui::vec2(37., 10.),
            outer.max - egui::vec2(12., 21.),
        );
        let painter = ui.painter();
        let font = FontId::proportional(11.);
        let dim = ui.visuals().weak_text_color();
        let grid = ui.visuals().widgets.noninteractive.bg_stroke;
        let limit = self.vertical_limit(now, window, min_range);
        let window = window.as_secs_f32();
        let time_ms = |age: f32| format!("{:.0} ms", (window - age) * 1000.);
        // newest on the right, positive values above the middle
        let x = |age: f32| egui::remap(age, 0.0..=window, area.right()..=area.left());
        let y = |value: f32| egui::remap(value, -limit..=limit, area.bottom()..=area.top());
        for value in [-limit, 0., limit] {
            painter.hline(area.x_range(), y(value), grid);
            painter.text(
                egui::pos2(area.left() - 5., y(value)),
                Align2::RIGHT_CENTER,
                format!("{value:.0}"),
                font.clone(),
                dim,
            );
        }
        for i in 0..=5 {
            let age = window * i as f32 / 5.;
            painter.vline(x(age), area.y_range(), grid);
            painter.text(
                egui::pos2(x(age), area.bottom() + 4.),
                Align2::CENTER_TOP,
                if elapsed_ms {
                    time_ms(age)
                } else if i == 0 {
                    "0 s".into()
                } else {
                    format!("-{age:.1}")
                },
                font.clone(),
                dim,
            );
        }
        let mut previous = None;
        // measure the cursor gap in seconds so zooming keeps the same cutoff
        let hover_age = response
            .hover_pos()
            .filter(|pos| area.contains(*pos) && area.width() > 0.)
            .map(|pos| egui::remap(pos.x, area.left()..=area.right(), window..=0.0));
        let mut nearest = None;
        let mut distance = f32::INFINITY;
        for &(at, values) in &self.samples {
            let age = now.saturating_duration_since(at).as_secs_f32();
            if age > window {
                continue;
            }
            let px = x(age);
            if let Some(cursor) = hover_age
                && (cursor - age).abs() < distance
            {
                distance = (cursor - age).abs();
                nearest = Some((age, values));
            }
            let points = values.map(|v| egui::pos2(px, y(v.clamp(-limit, limit))));
            // leave a gap when samples stop arriving
            if let Some((last, old)) = previous
                && at.duration_since(last) <= GAP
            {
                for (((a, b), (_, color)), on) in
                    points.into_iter().zip(old).zip(axes).zip(self.visible)
                {
                    if on {
                        painter.line_segment([a, b], Stroke::new(1.6, color));
                    }
                }
            }
            previous = Some((at, points));
        }
        if let Some((age, values)) = nearest
            && distance <= GAP.as_secs_f32()
        {
            painter.vline(x(age), area.y_range(), Stroke::new(1., dim));
            response.on_hover_ui_at_pointer(|ui| {
                ui.label(if elapsed_ms {
                    time_ms(age)
                } else {
                    text::text().ago.replace("{age}", &format!("{age:.2}"))
                });
                for (((name, color), v), on) in axes.into_iter().zip(values).zip(self.visible) {
                    if on {
                        ui.colored_label(color, format!("{name} {v:.3}"));
                    }
                }
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_visible_samples_set_the_range() {
        let mut graph = Graph::default();
        let start = Instant::now();
        let now = start + Duration::from_secs(6);
        graph.push(start, [999., 0.]);
        graph.push(now, [-11., 100.]);
        graph.visible = [true, false];
        assert_eq!(graph.vertical_limit(now, Duration::from_secs(5), 5.), 20.);
        graph.visible = [true, true];
        assert_eq!(graph.vertical_limit(now, Duration::from_secs(5), 5.), 160.);
        graph.visible = [false, false];
        assert_eq!(graph.vertical_limit(now, Duration::from_secs(5), 5.), 5.);
    }

    #[test]
    fn history_is_bounded_and_monotonic() {
        let mut graph = Graph::default();
        let now = Instant::now();
        for i in 0..=CAPACITY {
            graph.push(now + Duration::from_millis(i as u64), [i as f32]);
        }
        graph.push(now, [-1.]);
        assert_eq!(graph.samples.len(), CAPACITY);
        assert_eq!(graph.samples.front().unwrap().1, [1.]);
    }
}
