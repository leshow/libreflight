#![allow(async_fn_in_trait)]

use nalgebra::Vector3;

pub trait ImuRead {
    type Error;
    /// returns acceleration in m/s^2 and angular rate in rad/s.
    async fn read(&mut self) -> Result<(Vector3<f32>, Vector3<f32>), Self::Error>;
}

pub trait ImuReadMag: ImuRead {
    /// Returns (accel, gyro, mag). For 9DOF sensors.
    async fn read_mag(&mut self)
    -> Result<(Vector3<f32>, Vector3<f32>, Vector3<f32>), Self::Error>;
}

// 125 centiseconds at 1 khz. betaflight's 48 counts at +/-2000 dps.
pub const CALIBRATION_SAMPLES: u16 = 1250;
const MOTION: f32 = (48.0_f32 * 2000.0 / 32768.0).to_radians();

#[derive(Clone, Copy, Debug)]
pub struct GyroBias(Vector3<f32>);

impl GyroBias {
    pub fn offset(self) -> Vector3<f32> {
        self.0
    }

    pub fn correct(self, rate: Vector3<f32>) -> Vector3<f32> {
        rate - self.0
    }
}

#[derive(Default)]
pub struct GyroCalibration {
    n: u16,
    mean: Vector3<f32>,
    m2: Vector3<f32>,
}

impl GyroCalibration {
    // welford's algorithm keeps only the mean and sum of squared deviations
    pub fn push(&mut self, rate: Vector3<f32>) {
        self.n = self.n.saturating_add(1);
        let delta = rate - self.mean;
        self.mean += delta / f32::from(self.n);
        self.m2 += delta.component_mul(&(rate - self.mean));
    }

    pub fn finish(self) -> Option<GyroBias> {
        // also reject steady turns large enough to be implausible as bias
        let limit = MOTION * MOTION * f32::from(CALIBRATION_SAMPLES - 1);
        (self.n == CALIBRATION_SAMPLES
            && self.m2.iter().all(|v| *v <= limit)
            && self.mean.iter().all(|v| v.abs() <= MOTION))
        .then_some(GyroBias(self.mean))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window(a: Vector3<f32>, b: Vector3<f32>) -> GyroCalibration {
        let mut cal = GyroCalibration::default();
        for _ in 0..CALIBRATION_SAMPLES / 2 {
            cal.push(a);
            cal.push(b);
        }
        cal
    }

    #[test]
    fn subtracts_each_offset_without_removing_a_real_turn() {
        let bias = Vector3::new(0.004, -0.001, 0.008);
        let noise = Vector3::repeat(0.0003);
        let measured = window(bias + noise, bias - noise).finish().unwrap();
        assert!((bias - measured.offset()).norm() < 1e-6);
        let turn = Vector3::new(0., 0., -1.);
        assert!((measured.correct(turn + bias) - turn).norm() < 1e-6);
    }

    #[test]
    fn requires_a_complete_still_window_on_all_axes() {
        let zero = Vector3::zeros();
        assert!(GyroCalibration::default().finish().is_none());
        for axis in [Vector3::x(), Vector3::y(), Vector3::z()] {
            let moving = axis * 3_f32.to_radians();
            assert!(window(moving, -moving).finish().is_none());
            assert!(window(moving, moving).finish().is_none());
            assert!(window(moving * 0.95, -moving * 0.95).finish().is_some());
        }
        assert!(window(Vector3::repeat(f32::NAN), zero).finish().is_none());
        assert!(window(zero, zero).finish().is_some());
    }
}
