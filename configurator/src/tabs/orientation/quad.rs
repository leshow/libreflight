//! orthographic preview. body axes are forward, left, up.

use crate::theme;
use eframe::egui::{self, Align2, Color32, FontId, Pos2, Sense, Shape, Stroke, Ui};
use nalgebra::{UnitQuaternion, Vector3};
use std::f32::consts::TAU;

type V = Vector3<f32>;

fn project(p: V) -> V {
    V::new(-p.y, -0.6 * p.x - 0.8 * p.z, -0.8 * p.x + 0.6 * p.z)
}

struct Scene {
    center: Pos2,
    scale: f32,
    attitude: UnitQuaternion<f32>,
    faces: Vec<(f32, Shape)>,
}

impl Scene {
    fn pixel(&self, p: V) -> Pos2 {
        self.center + egui::vec2(p.x, p.y) * self.scale
    }

    fn face<const N: usize>(&mut self, points: [V; N], color: Color32) {
        let view = points.map(|v| project(self.attitude * v));
        let depth = view.iter().map(|v| v.z).sum::<f32>() / N as f32;
        let polygon = view.map(|v| self.pixel(v)).to_vec();
        self.faces
            .push((depth, Shape::convex_polygon(polygon, color, Stroke::NONE)));
    }

    fn solid<const N: usize>(&mut self, base: [V; N], height: f32, color: Color32) {
        let top = base.map(|p| p + V::z() * height);
        self.face(base, color.gamma_multiply(0.55));
        self.face(top, color);
        for ((a, b), (c, d)) in base
            .iter()
            .zip(base.iter().cycle().skip(1))
            .zip(top.iter().zip(top.iter().cycle().skip(1)))
        {
            let normal = self.attitude * (b - a).normalize().cross(&V::z());
            let shade = 0.58 + 0.23 * normal.y;
            self.face([*a, *b, *d, *c], color.gamma_multiply(shade));
        }
    }

    fn disc(&mut self, center: V, radius: f32, height: f32, color: Color32) {
        let ring: [_; 16] = std::array::from_fn(|i| {
            let (s, c) = (TAU * i as f32 / 16.).sin_cos();
            center + V::new(c, s, 0.) * radius
        });
        self.solid(ring, height, color);
    }

    fn rotor(&mut self, hub: V) {
        let front = hub.x > 0.;
        let accent = if front {
            theme::ACCENT
        } else {
            Color32::from_rgb(185, 199, 216)
        };
        let side = hub.cross(&V::z()).normalize() * 0.10;
        self.solid(
            [side, hub + side, hub - side, -side],
            0.09,
            Color32::from_rgb(82, 103, 129),
        );
        self.disc(hub, 0.21, 0.18, Color32::from_rgb(65, 79, 98));
        self.disc(hub + V::z() * 0.18, 0.19, 0.07, accent);
        let axle = hub + V::z() * 0.29;
        for i in 0..3 {
            let (s, c) = (i as f32 * TAU / 3. + hub.x * hub.y).sin_cos();
            let tip = V::new(c, s, 0.);
            let width = V::new(-s, c, 0.);
            let blade = |length: f32, offset: f32| axle + tip * length + width * offset;
            self.face(
                [
                    blade(0., -0.04),
                    blade(0.47, -0.12),
                    blade(0.68, -0.09),
                    blade(0.72, -0.02),
                    blade(0.52, 0.08),
                    blade(0., 0.05),
                ],
                accent,
            );
        }
        self.disc(axle, 0.095, 0.06, Color32::from_gray(246));
    }

    fn frame(&mut self) {
        for x in [-0.94, 0.94] {
            for y in [-1., 1.] {
                self.rotor(V::new(x, y, 0.));
            }
        }
        for (z, w, color) in [
            (0.05, 0.43, Color32::from_rgb(69, 88, 111)),
            (0.21, 0.35, Color32::from_rgb(95, 121, 148)),
        ] {
            self.solid(
                [
                    V::new(-0.58, -w, z),
                    V::new(0.58, -w, z),
                    V::new(0.58, w, z),
                    V::new(-0.58, w, z),
                ],
                0.10,
                color,
            );
        }
        self.face(
            [
                V::new(0.48, 0., 0.32),
                V::new(-0.05, 0.24, 0.32),
                V::new(-0.05, -0.24, 0.32),
            ],
            Color32::WHITE,
        );
        for y in [-0.24, 0.24] {
            self.disc(V::new(-0.42, y, 0.31), 0.045, 0.03, theme::ACCENT);
        }
    }
}

pub fn show(ui: &mut Ui, attitude: UnitQuaternion<f32>) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(
        egui::vec2(width, (width * 0.76).clamp(220., 365.)),
        Sense::hover(),
    );
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 6., Color32::from_rgb(16, 23, 32));
    let mut scene = Scene {
        center: rect.center(),
        scale: (width / 4.45).min(rect.height() / 3.85),
        attitude,
        faces: Vec::new(),
    };
    for n in -18..=18 {
        let x = n as f32 * 0.34;
        for dir in [-1., 1.] {
            let line = [-7., 7.].map(|d| scene.pixel(project(V::new(x + d, dir * (x - d), -0.32))));
            painter.line_segment(line, Stroke::new(0.65, Color32::from_rgb(35, 49, 65)));
        }
    }
    scene.frame();
    scene.faces.sort_by(|a, b| a.0.total_cmp(&b.0));
    let nose = scene.pixel(project(attitude * V::new(1.66, 0., 0.29)));
    painter.extend(scene.faces.into_iter().map(|(_, shape)| shape));
    painter.text(
        nose,
        Align2::CENTER_CENTER,
        "FRONT",
        FontId::proportional(12.),
        theme::ACCENT,
    );
}

#[cfg(test)]
mod tests {
    use super::{UnitQuaternion, V};

    #[test]
    fn positive_roll_lifts_left_and_positive_pitch_lowers_front() {
        let roll = UnitQuaternion::from_euler_angles(0.5, 0., 0.);
        let pitch = UnitQuaternion::from_euler_angles(0., 0.5, 0.);
        let yaw = UnitQuaternion::from_euler_angles(0., 0., 0.5);
        assert!(super::project(roll * V::y()).y < 0.);
        assert!(super::project(pitch * V::x()).y > super::project(V::x()).y);
        assert!(super::project(yaw * V::x()).x < 0.);
    }
}
