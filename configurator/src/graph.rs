//! bounded desktop history, with gaps for missed samples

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

    pub fn show(&mut self, ui: &mut Ui, now: Instant, axes: [(&str, Color32); N], limit: f32) {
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
        let window = self.seconds as f32;
        let peak = self
            .samples
            .iter()
            .rev()
            .take_while(|(at, _)| now.saturating_duration_since(*at).as_secs_f32() <= window)
            .flat_map(|(_, values)| values.iter().zip(self.visible))
            .filter_map(|(v, on)| on.then_some(v.abs()))
            .fold(limit, f32::max);
        let limit = limit * (peak / limit).log2().ceil().exp2();
        let x = |age: f32| area.right() - age / window * area.width();
        let y = |v: f32| area.center().y - v / limit * area.height() * 0.5;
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
                if i == 0 {
                    "0 s".into()
                } else {
                    format!("-{age:.1}")
                },
                font.clone(),
                dim,
            );
        }
        let mut previous = None;
        let hover = response.hover_pos().filter(|pos| area.contains(*pos));
        let mut nearest = None;
        let mut distance = f32::INFINITY;
        for &(at, values) in &self.samples {
            let age = now.saturating_duration_since(at).as_secs_f32();
            if age > window {
                continue;
            }
            let px = x(age);
            if let Some(pos) = hover
                && (pos.x - px).abs() < distance
            {
                distance = (pos.x - px).abs();
                nearest = Some((age, values));
            }
            let points = values.map(|v| egui::pos2(px, y(v.clamp(-limit, limit))));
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
            && distance * window / area.width() <= GAP.as_secs_f32()
        {
            painter.vline(x(age), area.y_range(), Stroke::new(1., dim));
            response.on_hover_ui_at_pointer(|ui| {
                ui.label(format!("{age:.2} s ago"));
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
