//! motor setup, looking down from above

use crate::{link::Link, text::text, theme};
use eframe::egui::{
    self, Align2, Button, Color32, FontId, Key, Painter, Pos2, Sense, Shape, Stroke, Ui, Vec2,
};
use protocol::{Direction, Edit, Layout, Outcome, Pad, Spin};
use std::{
    f32::consts::PI,
    time::{Duration, Instant},
};

const RENEW: Duration = Duration::from_millis(40);

const COAST: Duration = Duration::from_millis(1100);
const LIMIT: Duration = Duration::from_secs(2);

#[derive(Clone, Copy)]
enum Activity {
    Idle,
    Spinning {
        started: Instant,
        last_sent: Instant,
    },
    Coasting(Instant),
    Editing {
        id: u32,
        edit: Edit,
    },
}

// last thing that happened, shown under the controls
#[derive(Clone, Copy)]
enum Status {
    Empty,
    Testing(Pad),
    StopSent,
    Sending,
    Rejected,
    WriteFailed,
    LayoutSaved,
    DirectionSaved,
    DirectionSent,
    Unexpected,
}

impl Status {
    fn message(self) -> String {
        match self {
            Self::Empty => "",
            Self::Testing(pad) => {
                return text()
                    .testing_pad
                    .replace("{pad}", &pad.number().to_string());
            }
            Self::StopSent => text().stop_sent,
            Self::Sending => text().sending,
            Self::Rejected => text().edit_rejected,
            Self::WriteFailed => text().layout_write_failed,
            Self::LayoutSaved => text().layout_saved,
            Self::DirectionSaved => text().direction_saved,
            Self::DirectionSent => text().direction_sent,
            Self::Unexpected => text().unexpected_reply,
        }
        .into()
    }
}

pub struct Motors {
    layout: Layout,
    // preview-only boards have no saved layout
    saved: Option<Layout>,
    selected: Pad,
    props_removed: bool,
    press: u32,
    activity: Activity,
    status: Status,
}

impl Motors {
    pub fn new(layout: Layout, can_save: bool) -> Self {
        let [selected, ..] = layout.pads;
        Self {
            layout,
            saved: can_save.then_some(layout),
            selected,
            props_removed: false,
            press: 0,
            activity: Activity::Idle,
            status: Status::Empty,
        }
    }

    pub fn edited(&mut self, id: u32, outcome: Outcome) {
        let Activity::Editing { id: expected, edit } = self.activity else {
            return;
        };
        if id != expected {
            return;
        }
        self.activity = Activity::Idle;
        self.status = match (edit, outcome) {
            (_, Outcome::Rejected) => Status::Rejected,
            (_, Outcome::StorageError) => Status::WriteFailed,
            (Edit::SaveLayout(layout), Outcome::LayoutSaved) => {
                self.saved = Some(layout);
                Status::LayoutSaved
            }
            (Edit::SaveDirection(_), Outcome::SentToEsc) => Status::DirectionSaved,
            (Edit::SetDirection { .. }, Outcome::SentToEsc) => Status::DirectionSent,
            _ => Status::Unexpected,
        };
    }

    fn spinning(&self) -> bool {
        matches!(self.activity, Activity::Spinning { .. })
    }

    fn release(&mut self, link: &Link) {
        link.spin(Spin::Stop);
        if self.spinning() {
            self.activity = Activity::Coasting(Instant::now());
            self.status = Status::StopSent;
        }
    }

    pub fn stop(&mut self, link: &Link) {
        self.props_removed = false;
        self.release(link);
    }

    fn edit(&mut self, link: &Link, edit: Edit) {
        if !matches!(self.activity, Activity::Idle) {
            return;
        }
        self.activity = Activity::Editing {
            id: link.submit(edit),
            edit,
        };
        self.status = Status::Sending;
    }

    fn hold(&mut self, spin: &egui::Response, link: &Link) {
        let held =
            self.props_removed && spin.is_pointer_button_down_on() && spin.contains_pointer();
        match &mut self.activity {
            Activity::Spinning { started, last_sent } => {
                if !held || started.elapsed() >= LIMIT {
                    self.release(link);
                    return;
                }
                if last_sent.elapsed() < RENEW {
                    spin.ctx
                        .request_repaint_after(RENEW.saturating_sub(last_sent.elapsed()));
                    return;
                }
                *last_sent = Instant::now();
            }
            Activity::Idle | Activity::Coasting(_)
                if held && spin.ctx.input(|i| i.pointer.primary_pressed()) =>
            {
                self.press = self.press.wrapping_add(1);
                let now = Instant::now();
                self.activity = Activity::Spinning {
                    started: now,
                    last_sent: now,
                };
                self.status = Status::Testing(self.selected);
            }
            _ => return,
        }
        link.spin(Spin::Hold {
            pad: self.selected,
            press: self.press,
        });
        spin.ctx.request_repaint_after(RENEW);
    }

    pub fn show(&mut self, ui: &mut Ui, link: &Link) {
        let palette = theme::current(ui);
        if let Activity::Coasting(at) = self.activity {
            if at.elapsed() >= COAST {
                self.activity = Activity::Idle
            } else {
                ui.ctx()
                    .request_repaint_after(COAST.saturating_sub(at.elapsed()));
            }
        }
        let escape = ui.input(|i| i.key_pressed(Key::Escape) || !i.focused);
        if escape && self.props_removed {
            self.stop(link);
        }
        ui.horizontal(|ui| {
            ui.heading(text().motors);
            ui.weak("DShot300");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add(
                        Button::new(theme::bold(text().stop_all).color(palette.button_text))
                            .fill(palette.disconnect_button),
                    )
                    .clicked()
                {
                    self.stop(link)
                }
            });
        });
        ui.separator();
        let width = (ui.available_width() - 232.).clamp(180., 520.);
        let busy = matches!(
            self.activity,
            Activity::Spinning { .. } | Activity::Editing { .. }
        );
        egui::ScrollArea::vertical().show(ui, |ui| {
            ui.horizontal_top(|ui| {
                ui.vertical(|ui| {
                    ui.set_width(width);
                    if let Some(pad) =
                        diagram(ui, width, self.layout, self.selected, self.spinning())
                        && !busy
                    {
                        self.selected = pad;
                    }
                    ui.weak(text().top_view);
                });
                ui.separator();
                ui.vertical(|ui| {
                    ui.set_width(202.);
                    ui.add_enabled_ui(!busy, |ui| self.mapping(ui, link));
                    ui.separator();
                    ui.checkbox(&mut self.props_removed, text().props_removed);
                    let ready = self.props_removed
                        && !escape
                        && !matches!(self.activity, Activity::Editing { .. });
                    let spin = ui.add_enabled(
                        ready,
                        Button::new(theme::bold(text().hold_to_spin))
                            .min_size(egui::vec2(195., 34.)),
                    );
                    self.hold(&spin, link);
                    ui.separator();
                    ui.label(theme::bold(text().esc_direction));
                    ui.add_enabled_ui(ready && matches!(self.activity, Activity::Idle), |ui| {
                        ui.horizontal(|ui| {
                            for (label, direction) in [
                                (text().normal, Direction::Normal),
                                (text().reverse, Direction::Reversed),
                            ] {
                                if ui.button(label).clicked() {
                                    self.edit(
                                        link,
                                        Edit::SetDirection {
                                            pad: self.selected,
                                            direction,
                                        },
                                    );
                                }
                            }
                        });
                        if ui.button(text().save_direction).clicked() {
                            self.edit(link, Edit::SaveDirection(self.selected));
                        }
                    });
                    ui.weak(text().verify_by_sight);
                    ui.colored_label(palette.accent, self.status.message());
                });
            });
        });
    }

    fn mapping(&mut self, ui: &mut Ui, link: &Link) {
        let names = [
            text().front_left,
            text().front_right,
            text().rear_left,
            text().rear_right,
        ];
        let Some(((_, cw), name)) = corners(self.layout)
            .into_iter()
            .zip(names)
            .find(|((p, _), _)| *p == self.selected)
        else {
            return;
        };
        ui.label(theme::bold(name).color(theme::current(ui).accent));
        ui.horizontal(|ui| {
            ui.label(text().pad);
            for pad in Pad::ALL {
                if ui
                    .selectable_label(pad == self.selected, pad.number().to_string())
                    .clicked()
                {
                    self.layout.assign(self.selected, pad);
                    self.selected = pad;
                }
            }
        });
        ui.label(format!(
            "GP{}    {} {}",
            9 + self.selected.number(),
            text().target,
            if cw { text().cw } else { text().ccw }
        ));
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.layout.props_out, false, text().props_in);
            ui.selectable_value(&mut self.layout.props_out, true, text().props_out);
        });
        if let Some(saved) = self.saved {
            let changed = saved != self.layout && matches!(self.activity, Activity::Idle);
            if ui
                .add_enabled(changed, Button::new(text().save_layout))
                .clicked()
            {
                self.edit(link, Edit::SaveLayout(self.layout));
            }
        } else {
            ui.weak(text().preview_only);
        }
    }
}

// each pad and if it turns clockwise, in fl, fr, rl, rr order
fn corners(layout: Layout) -> [(Pad, bool); 4] {
    let [fl, fr, rl, rr] = layout.pads;
    let inward = !layout.props_out;
    [(fl, inward), (fr, !inward), (rl, !inward), (rr, inward)]
}

fn diagram(ui: &mut Ui, width: f32, layout: Layout, selected: Pad, active: bool) -> Option<Pad> {
    let palette = theme::current(ui);
    let (response, p) = ui.allocate_painter(egui::vec2(width, width * 0.89), Sense::click());
    let center = response.rect.center();
    let radius = width * 0.166;
    let axis = egui::vec2(width * 0.277, width * 0.25);
    let positions = [
        center - axis,
        center + egui::vec2(axis.x, -axis.y),
        center + egui::vec2(-axis.x, axis.y),
        center + axis,
    ];
    let white = ui.visuals().strong_text_color();
    let arm = ui.visuals().widgets.inactive.bg_fill;
    for pos in positions {
        p.line_segment([center, pos], Stroke::new(width * 0.06, arm));
    }
    p.rect_filled(
        egui::Rect::from_center_size(center, Vec2::splat(width * 0.21)),
        6.,
        arm,
    );
    p.arrow(
        center + egui::vec2(0., width * 0.055),
        egui::vec2(0., -width * 0.12),
        Stroke::new(4., white),
    );
    p.text(
        center - egui::vec2(0., width * 0.39),
        Align2::CENTER_CENTER,
        text().forward,
        FontId::proportional((width * 0.035).clamp(10., 15.)),
        white,
    );
    let mut clicked = None;
    for (pos, (pad, cw)) in positions.into_iter().zip(corners(layout)) {
        let chosen = selected == pad;
        let hover = response
            .hover_pos()
            .is_some_and(|point| point.distance(pos) <= radius);
        if hover {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            if response.clicked() {
                clicked = Some(pad)
            }
        }
        let color = if cw {
            palette.accent
        } else {
            palette.connecting
        };
        p.circle_filled(pos, radius, ui.visuals().extreme_bg_color);
        p.circle_filled(
            pos,
            radius,
            color.gamma_multiply(if hover || chosen { 0.21 } else { 0.08 }),
        );
        if chosen {
            p.circle_stroke(pos, radius + 3., Stroke::new(1.5, white));
        }
        let phase = if active && chosen {
            ui.input(|i| i.time as f32) * 4.
        } else {
            0.
        };
        arrows(&p, pos, radius * 0.90, cw, color, phase);
        p.text(
            pos - egui::vec2(0., radius * 0.15),
            Align2::CENTER_CENTER,
            format!("{} {}", text().pad, pad.number()),
            FontId::proportional(radius * 0.38),
            white,
        );
        p.text(
            pos + egui::vec2(0., radius * 0.26),
            Align2::CENTER_CENTER,
            if cw { text().cw } else { text().ccw },
            FontId::proportional((radius * 0.24).max(10.)),
            color,
        );
    }
    clicked
}

fn arrows(p: &Painter, center: Pos2, r: f32, cw: bool, color: Color32, phase: f32) {
    let sign = if cw { 1. } else { -1. };
    for offset in [-PI * 0.5, PI * 0.5] {
        let end = offset + phase * sign;
        let arc = (0..=40)
            .map(|i| center + Vec2::angled(end - sign * (PI - 0.38) * (1. - i as f32 / 40.)) * r)
            .collect();
        p.add(Shape::line(arc, Stroke::new((r * 0.06).max(2.), color)));
        let radial = Vec2::angled(end);
        let base = center + radial * r;
        let tip = base + radial.rot90() * (-sign * r * 0.19);
        p.add(Shape::convex_polygon(
            vec![base - radial * r * 0.12, tip, base + radial * r * 0.12],
            color,
            Stroke::NONE,
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::link;
    #[test]
    fn props_out_flips_all_targets() {
        let layout = Layout::LIBRE;
        assert_eq!(
            corners(layout).map(|(pad, cw)| (pad.number(), cw)),
            [(2, true), (1, false), (4, false), (3, true)]
        );
        assert_eq!(
            corners(Layout {
                props_out: true,
                ..layout
            })
            .map(|(_, cw)| cw),
            [false, true, true, false]
        );
    }

    #[test]
    fn ignore_stale_and_duplicate_edits() {
        let mut motors = Motors::new(Layout::MINI, true);
        motors.activity = Activity::Editing {
            id: 2,
            edit: Edit::SaveLayout(Layout::LIBRE),
        };
        motors.edited(1, Outcome::LayoutSaved);
        assert!(matches!(motors.activity, Activity::Editing { .. }));
        assert_eq!(motors.saved, Some(Layout::MINI));
        motors.edited(2, Outcome::Rejected);
        motors.edited(2, Outcome::LayoutSaved);
        assert!(matches!(motors.activity, Activity::Idle));
        assert_eq!(motors.saved, Some(Layout::MINI));
    }

    #[test]
    fn click_pad_then_hold_and_lose_focus() {
        let link = link::run("/dev/not-a-port".into(), || {});
        let ctx = egui::Context::default();
        let mut motors = Motors::new(Layout::MINI, false);
        let frame = |m: &mut Motors, events, focused| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    Pos2::ZERO,
                    egui::vec2(610., 440.),
                )),
                events,
                focused,
                ..Default::default()
            };
            let mut frame = ctx.run_ui(input, |ui| m.show(ui, &link));
            frame.textures_delta.clear();
            frame
        };
        let locate = |frame: &egui::FullOutput, label: &str| {
            frame
                .shapes
                .iter()
                .find_map(|shape| match &shape.shape {
                    Shape::Text(t) if t.galley.text() == label => {
                        Some(t.visual_bounding_rect().center())
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("missing {label}"))
        };
        let button = |pos, pressed| {
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ]
        };
        frame(&mut motors, vec![], true);
        let screen = frame(&mut motors, vec![], true);
        let pad = locate(&screen, "Pad 3");
        frame(&mut motors, button(pad, true), true);
        frame(&mut motors, button(pad, false), true);
        assert_eq!(motors.selected, Pad::Three);
        let spin = locate(&screen, text().hold_to_spin);
        frame(&mut motors, button(spin, true), true);
        assert!(!motors.spinning());
        frame(&mut motors, button(spin, false), true);
        let check = locate(&screen, text().props_removed);
        frame(&mut motors, button(check, true), true);
        frame(&mut motors, button(check, false), true);
        assert!(motors.props_removed);
        frame(&mut motors, vec![], true);
        frame(&mut motors, button(spin, true), true);
        assert!(motors.spinning());
        let now = Instant::now();
        motors.activity = Activity::Spinning {
            started: now - LIMIT,
            last_sent: now,
        };
        frame(&mut motors, vec![], true);
        frame(&mut motors, vec![], true);
        assert!(!motors.spinning());
        frame(&mut motors, button(spin, false), true);
        frame(&mut motors, button(spin, true), true);
        assert!(motors.spinning());
        frame(&mut motors, vec![], false);
        assert!(!motors.spinning());
        assert!(!motors.props_removed);
    }
}
