#![allow(async_fn_in_trait)]

use super::{
    filters,
    fusion::{Fusion, FusionBuilder, ICM42688, Madgwick},
};
use nalgebra::{UnitQuaternion, Vector3};

pub trait ImuRead {
    type Error;
    /// returns acceleration in m/s^2 and angular rate in rad/s
    async fn read(&mut self) -> Result<(Vector3<f32>, Vector3<f32>), Self::Error>;
}

pub trait ImuReadMag: ImuRead {
    /// Returns (accel, gyro, mag). For 9DOF sensors.
    async fn read_mag(&mut self)
    -> Result<(Vector3<f32>, Vector3<f32>, Vector3<f32>), Self::Error>;
}

// the icm driver reports acceleration in m/s^2
pub const ONE_G: f32 = 9.80665;
const ACCEL_MIN: f32 = filters::ACCEL_HEALTHY_MIN * ONE_G;
const ACCEL_MAX: f32 = filters::ACCEL_HEALTHY_MAX * ONE_G;

// flight and setup each own their filter history
pub struct AttitudeEstimator {
    accel_filter: filters::Lpf3,
    fusion: Fusion<ICM42688, Madgwick>,
}

impl Default for AttitudeEstimator {
    fn default() -> Self {
        Self {
            accel_filter: filters::Lpf3::new_two_pole(filters::ACCEL_LPF_HZ),
            fusion: FusionBuilder::new().icm42688().madgwick().build(),
        }
    }
}

pub struct Estimate {
    pub attitude: UnitQuaternion<f32>,
    pub accel_norm: f32,
    pub used_accel: bool,
}

impl AttitudeEstimator {
    // dt in seconds, gyro already has the startup bias removed
    pub fn update(&mut self, dt: f32, accel: Vector3<f32>, gyro: Vector3<f32>) -> Estimate {
        let filtered = self.accel_filter.update(accel, dt);
        let accel_norm = filtered.norm();
        // only use accel for tilt when it looks like gravity
        let used_accel = (ACCEL_MIN..=ACCEL_MAX).contains(&accel_norm);
        // passing zero tells madgwick to go by gyro alone this tick
        let gravity = if used_accel {
            filtered
        } else {
            Vector3::zeros()
        };
        Estimate {
            attitude: self.fusion.update(dt, gravity, gyro),
            accel_norm,
            used_accel,
        }
    }
}

// betaflight uses 125 centiseconds and 48 counts at +/-2000 dps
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

    #[test]
    fn rejects_bad_gravity_but_keeps_integrating_turns() {
        let mut estimator = AttitudeEstimator::default();
        let sample = estimator.update(0.001, Vector3::x() * (2. * ONE_G), Vector3::z());
        assert!(!sample.used_accel);
        assert_eq!(sample.accel_norm, 2. * ONE_G);
        let (roll, pitch, yaw) = sample.attitude.euler_angles();
        assert_eq!((roll, pitch), (0., 0.));
        assert!((yaw - 0.001).abs() < 1e-6);
    }

    #[test]
    fn checks_filtered_accel_and_keeps_sessions_independent() {
        let mut flight = AttitudeEstimator::default();
        let mut setup = AttitudeEstimator::default();
        let still = Vector3::z() * ONE_G;
        let bump = still * 1.5;
        let gyro = Vector3::zeros();
        assert!(flight.update(0.001, still, gyro).used_accel);
        assert!(flight.update(0.001, bump, gyro).used_accel);
        assert!(!setup.update(0.001, bump, gyro).used_accel);
        for _ in 0..100 {
            flight.update(0.001, bump, gyro);
        }
        assert!(!flight.update(0.001, bump, gyro).used_accel);
    }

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
