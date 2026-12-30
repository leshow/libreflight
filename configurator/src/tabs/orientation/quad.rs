//! quad preview with a fixed camera above and behind the frame
//! one model unit runs from the centerline to a motor
//! screen sizes use egui points and angles use radians

use crate::{text::text, theme};
use eframe::egui::{self, Align2, Color32, FontId, Pos2, Sense, Shape, Stroke, Ui};
use nalgebra::{UnitQuaternion, Vector3};
use std::f32::consts::TAU;

type Vec3 = Vector3<f32>;

// the front label sits level with the propellers
const PROP_HEIGHT: f32 = 0.29;

// the board uses forward, left and up
// the screen uses right, down and depth toward the camera
fn project(point: Vec3) -> Vec3 {
    // camera elevation uses the short and long legs of a 3-4-5 triangle
    const SIN_ELEVATION: f32 = 3. / 5.;
    const COS_ELEVATION: f32 = 4. / 5.;

    let (forward, left, up) = (point.x, point.y, point.z);
    let down = -SIN_ELEVATION * forward - COS_ELEVATION * up;
    let depth = -COS_ELEVATION * forward + SIN_ELEVATION * up;
    Vec3::new(-left, down, depth)
}

// unit vector in the propeller plane
fn direction(angle: f32) -> Vec3 {
    let (sin, cos) = angle.sin_cos();
    Vec3::new(cos, sin, 0.)
}

struct Scene {
    palette: &'static theme::Palette,
    center: Pos2,
    scale: f32,
    attitude: UnitQuaternion<f32>,
    faces: Vec<(f32, Shape)>,
}

impl Scene {
    fn pixel(&self, p: Vec3) -> Pos2 {
        self.center + egui::vec2(p.x, p.y) * self.scale
    }

    fn face<const N: usize>(&mut self, points: [Vec3; N], color: Color32) {
        // rotate the model first, then look at it through the fixed camera
        let view = points.map(|point| project(self.attitude * point));
        // one depth per face is enough to paint far faces first
        let depth = view.iter().map(|v| v.z).sum::<f32>() / N as f32;
        let polygon = view.map(|v| self.pixel(v)).to_vec();
        self.faces
            .push((depth, Shape::convex_polygon(polygon, color, Stroke::NONE)));
    }

    fn solid<const N: usize>(&mut self, base: [Vec3; N], height: f32, color: Color32) {
        const UNDERSIDE_SHADE: f32 = 0.55;
        const SIDE_SHADE: f32 = 0.58;
        const LIGHT_STRENGTH: f32 = 0.23;

        let lift = Vec3::z() * height;
        self.face(base, color.gamma_multiply(UNDERSIDE_SHADE));
        self.face(base.map(|point| point + lift), color);

        // walk the rim once, starting with the closing edge
        let Some(&last) = base.last() else { return };
        let mut start = last;
        for end in base {
            // the side facing the light gets a brighter shade
            let edge = (end - start).normalize();
            let normal = self.attitude * edge.cross(&Vec3::z());
            let shade = SIDE_SHADE + LIGHT_STRENGTH * normal.y;
            self.face(
                [start, end, end + lift, start + lift],
                color.gamma_multiply(shade),
            );
            start = end;
        }
    }

    fn disc(&mut self, center: Vec3, radius: f32, height: f32, color: Color32) {
        // approximate the circular rim with short straight edges
        const SIDES: usize = 16;
        let step = TAU / SIDES as f32;
        let ring: [_; SIDES] =
            std::array::from_fn(|i| center + direction(i as f32 * step) * radius);
        self.solid(ring, height, color);
    }

    fn propeller(&mut self, axle: Vec3, phase: f32, color: Color32) {
        const BLADE_COUNT: usize = 3;
        const ANGLE_STEP: f32 = TAU / BLADE_COUNT as f32;
        const CAP_RADIUS: f32 = 0.095;
        const CAP_HEIGHT: f32 = 0.06;

        // distance along the blade and offset across it, from root to tip and back
        const BLADE_OUTLINE: [(f32, f32); 6] = [
            (0., -0.04),
            (0.47, -0.12),
            (0.68, -0.09),
            (0.72, -0.02),
            (0.52, 0.08),
            (0., 0.05),
        ];

        for i in 0..BLADE_COUNT {
            let along = direction(phase + i as f32 * ANGLE_STEP);
            // turn left a quarter turn to get the width direction
            let across = Vec3::new(-along.y, along.x, 0.);
            let blade =
                BLADE_OUTLINE.map(|(length, offset)| axle + along * length + across * offset);
            self.face(blade, color);
        }
        self.disc(axle, CAP_RADIUS, CAP_HEIGHT, self.palette.prop_cap);
    }

    fn rotor(&mut self, hub: Vec3, phase: f32) {
        const ARM_HALF_WIDTH: f32 = 0.10;
        const ARM_THICKNESS: f32 = 0.09;
        const MOTOR_RADIUS: f32 = 0.21;
        const MOTOR_HEIGHT: f32 = 0.18;
        const BELL_RADIUS: f32 = 0.19;
        const BELL_HEIGHT: f32 = 0.07;
        const BELL_BASE: Vec3 = Vec3::new(0., 0., MOTOR_HEIGHT);
        const AXLE_OFFSET: Vec3 = Vec3::new(0., 0., PROP_HEIGHT);

        // positive x points toward the nose
        let accent = if hub.x > 0. {
            self.palette.accent
        } else {
            self.palette.rear_prop
        };
        // offset both sides of the arm perpendicular to its length
        let side = hub.cross(&Vec3::z()).normalize() * ARM_HALF_WIDTH;
        let arm = [side, hub + side, hub - side, -side];
        self.solid(arm, ARM_THICKNESS, self.palette.arm);
        self.disc(hub, MOTOR_RADIUS, MOTOR_HEIGHT, self.palette.motor);
        self.disc(hub + BELL_BASE, BELL_RADIUS, BELL_HEIGHT, accent);
        self.propeller(hub + AXLE_OFFSET, phase, accent);
    }

    // the grid stays put as the quad tilts
    fn grid(&self, painter: &egui::Painter) {
        const LINES_PER_SIDE: i32 = 18;
        const SPACING: f32 = 0.34;
        const EXTENT: f32 = 7.;
        const FLOOR_Z: f32 = -0.32;
        const LINE_WIDTH: f32 = 0.65;

        let stroke = Stroke::new(LINE_WIDTH, self.palette.grid);
        for n in -LINES_PER_SIDE..=LINES_PER_SIDE {
            let offset = n as f32 * SPACING;
            // draw both diagonals past the edge of the viewport
            for slope in [-1., 1.] {
                let line = [-EXTENT, EXTENT].map(|distance| {
                    let point = Vec3::new(offset + distance, slope * (offset - distance), FLOOR_Z);
                    self.pixel(project(point))
                });
                painter.line_segment(line, stroke);
            }
        }
    }

    fn frame(&mut self) {
        const MOTOR_X: f32 = 0.94;
        const MOTOR_Y: f32 = 1.;
        // stagger adjacent props independently of the arm length
        const STAGGER: f32 = 0.94;
        const ROTORS: [(Vec3, f32); 4] = [
            (Vec3::new(-MOTOR_X, -MOTOR_Y, 0.), STAGGER),
            (Vec3::new(-MOTOR_X, MOTOR_Y, 0.), -STAGGER),
            (Vec3::new(MOTOR_X, -MOTOR_Y, 0.), -STAGGER),
            (Vec3::new(MOTOR_X, MOTOR_Y, 0.), STAGGER),
        ];

        for (hub, phase) in ROTORS {
            self.rotor(hub, phase);
        }
        self.body();
    }

    fn body(&mut self) {
        const THICKNESS: f32 = 0.10;
        const LOWER_Z: f32 = 0.05;
        const UPPER_Z: f32 = 0.21;
        const TOP: f32 = UPPER_Z + THICKNESS;
        const LOWER_HALF_WIDTH: f32 = 0.43;
        const UPPER_HALF_WIDTH: f32 = 0.35;

        const fn plate(z: f32, half_width: f32) -> [Vec3; 4] {
            const HALF_LENGTH: f32 = 0.58;
            [
                Vec3::new(-HALF_LENGTH, -half_width, z),
                Vec3::new(HALF_LENGTH, -half_width, z),
                Vec3::new(HALF_LENGTH, half_width, z),
                Vec3::new(-HALF_LENGTH, half_width, z),
            ]
        }
        const LOWER: [Vec3; 4] = plate(LOWER_Z, LOWER_HALF_WIDTH);
        const UPPER: [Vec3; 4] = plate(UPPER_Z, UPPER_HALF_WIDTH);

        // lift the arrow just clear of the top plate
        const ARROW_Z: f32 = TOP + 0.01;
        const NOSE_ARROW: [Vec3; 3] = [
            Vec3::new(0.48, 0., ARROW_Z),
            Vec3::new(-0.05, 0.24, ARROW_Z),
            Vec3::new(-0.05, -0.24, ARROW_Z),
        ];
        const FASTENER_RADIUS: f32 = 0.045;
        const FASTENER_HEIGHT: f32 = 0.03;
        const REAR_FASTENERS: [Vec3; 2] =
            [Vec3::new(-0.42, -0.24, TOP), Vec3::new(-0.42, 0.24, TOP)];

        self.solid(LOWER, THICKNESS, self.palette.lower_plate);
        self.solid(UPPER, THICKNESS, self.palette.upper_plate);
        self.face(NOSE_ARROW, self.palette.nose_arrow);
        for center in REAR_FASTENERS {
            self.disc(
                center,
                FASTENER_RADIUS,
                FASTENER_HEIGHT,
                self.palette.accent,
            );
        }
    }
}

pub fn show(ui: &mut Ui, attitude: UnitQuaternion<f32>) {
    const HEIGHT_TO_WIDTH: f32 = 0.76;
    const MIN_HEIGHT: f32 = 220.;
    const MAX_HEIGHT: f32 = 365.;
    const CORNER_RADIUS: f32 = 6.;
    const FRONT_LABEL: Vec3 = Vec3::new(1.66, 0., PROP_HEIGHT);
    const LABEL_SIZE: f32 = 12.;

    // leave room for the blades to swing through the view
    const VIEW_WIDTH: f32 = 4.45;
    const VIEW_HEIGHT: f32 = 3.85;

    let palette = theme::current(ui);
    let width = ui.available_width();
    let height = (width * HEIGHT_TO_WIDTH).clamp(MIN_HEIGHT, MAX_HEIGHT);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, height), Sense::hover());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, CORNER_RADIUS, palette.background);
    let mut scene = Scene {
        palette,
        center: rect.center(),
        scale: (width / VIEW_WIDTH).min(rect.height() / VIEW_HEIGHT),
        attitude,
        faces: Vec::new(),
    };
    scene.grid(&painter);
    scene.frame();
    scene.faces.sort_by(|(a, _), (b, _)| a.total_cmp(b));
    let nose = scene.pixel(project(attitude * FRONT_LABEL));
    painter.extend(scene.faces.into_iter().map(|(_, shape)| shape));
    painter.text(
        nose,
        Align2::CENTER_CENTER,
        text().front,
        FontId::proportional(LABEL_SIZE),
        palette.accent,
    );
}

#[cfg(test)]
mod tests {
    use super::{UnitQuaternion, Vec3};

    #[test]
    fn camera_keeps_left_on_screen_left_and_near_faces_in_front() {
        let left = super::project(Vec3::y());
        let nose = super::project(Vec3::x());
        let up = super::project(Vec3::z());
        assert!(left.x < 0.);
        assert!(nose.y < 0. && nose.z < 0.);
        assert!(up.y < 0. && up.z > 0.);
    }

    #[test]
    fn positive_roll_lifts_left_and_positive_pitch_lowers_front() {
        const TURN: f32 = 0.5;
        let roll = UnitQuaternion::from_euler_angles(TURN, 0., 0.);
        let pitch = UnitQuaternion::from_euler_angles(0., TURN, 0.);
        let yaw = UnitQuaternion::from_euler_angles(0., 0., TURN);
        assert!(super::project(roll * Vec3::y()).y < 0.);
        assert!(super::project(pitch * Vec3::x()).y > super::project(Vec3::x()).y);
        assert!(super::project(yaw * Vec3::x()).x < 0.);
    }
}
