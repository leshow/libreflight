use crate::flight::filters;
use protocol::{Gains, Tuning};

/// converts a roll or pitch stick position to a target rate
pub struct Level {
    max_tilt: f32,
    kp: f32,
}

impl From<Tuning> for Level {
    fn from(settings: Tuning) -> Self {
        Self {
            max_tilt: f32::from(settings.tilt_deg).to_radians(),
            kp: settings.level_gain(),
        }
    }
}

impl Level {
    pub fn rate(&self, stick: f32, angle: f32) -> f32 {
        let target_angle = stick * self.max_tilt; // (capped to max_tilt)
        let error_angle = wrap_angle(target_angle - angle); // get error angle between target and where we are
        self.kp * error_angle // multple by kp gain
    }
}

fn wrap_angle(error: f32) -> f32 {
    use core::f32::consts::PI;
    // take the shortest turn across the +/- pi boundary
    let wrapped = libm::fmodf(error + PI, 2.0 * PI);
    let delta = if wrapped < 0.0 {
        wrapped + 2.0 * PI
    } else {
        wrapped
    };
    delta - PI
}

#[derive(Clone, Copy)]
pub enum Integral {
    Accumulate,
    Reset,
}

/// one axis for one control step, in normalized mixer units
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PidTerms {
    pub p: f32,
    pub i: f32,
    pub d: f32,
}

impl PidTerms {
    pub fn sum(self) -> f32 {
        self.p + self.i + self.d
    }
}

/// rate pid with damping on measured motion
pub struct Pid {
    kp: f32,
    ki: f32,
    kd: f32,
    // both in normalized mixer units
    i_term: f32,
    i_limit: f32,
    prev_rate: Option<f32>,
    d_filter: f32,
}

impl From<Gains> for Pid {
    fn from(gains: Gains) -> Self {
        Self::new(
            f32::from(gains.kp_milli) / 1000.0,
            f32::from(gains.ki_milli) / 1000.0,
            f32::from(gains.kd_micro) / 1_000_000.0,
            f32::from(gains.limit_milli) / 1000.0,
        )
    }
}

impl Pid {
    pub const fn new(kp: f32, ki: f32, kd: f32, i_limit: f32) -> Self {
        Self {
            kp,
            ki,
            kd,
            i_term: 0.0,
            prev_rate: None,
            i_limit,
            d_filter: 0.0,
        }
    }

    pub fn update(&mut self, setpoint: f32, rate: f32, dt: f32, integral: Integral) -> f32 {
        self.terms(setpoint, rate, dt, integral).sum()
    }

    /// advances the controller once and returns each contribution separately
    pub fn terms(&mut self, setpoint: f32, rate: f32, dt: f32, integral: Integral) -> PidTerms {
        let error = setpoint - rate;
        // matches flix: reset if dt is zero or impossibly large
        if !dt.is_finite() || dt <= 0.0 || dt > 0.5 {
            self.reset();
            return PidTerms {
                p: self.kp * error,
                i: 0.0,
                d: 0.0,
            };
        }
        // clamp the correction itself so changing ki only changes how fast it builds
        self.i_term = match integral {
            Integral::Accumulate => {
                (self.i_term + self.ki * error * dt).clamp(-self.i_limit, self.i_limit)
            }
            Integral::Reset => 0.0,
        };

        // moving the stick alone must not kick d
        let previous = self.prev_rate.replace(rate).unwrap_or(rate);
        let derivative = (previous - rate) / dt;
        self.d_filter +=
            filters::lpf_alpha(filters::RATE_LPF_HZ, dt) * (derivative - self.d_filter);

        PidTerms {
            p: self.kp * error,
            i: self.i_term,
            d: self.kd * self.d_filter,
        }
    }

    pub fn reset(&mut self) {
        self.i_term = 0.0;
        self.d_filter = 0.0;
        self.prev_rate = None;
    }
}

#[cfg(test)]
mod tests {
    use super::{Integral, Level, Pid};

    const DT: f32 = 0.001;

    #[test]
    fn contributions_match_the_flight_output() {
        let mut pid = Pid::from(protocol::Tuning::default().roll);
        let mut preview = Pid::from(protocol::Tuning::default().roll);
        for (rate, dt) in [(0.0, DT), (0.5, DT), (0.5, 0.0)] {
            let terms = preview.terms(1.0, rate, dt, Integral::Accumulate);
            assert_eq!(terms.sum(), pid.update(1.0, rate, dt, Integral::Accumulate));
            assert_eq!(terms.p, 0.08 * (1.0 - rate));
            if dt == 0.0 {
                assert_eq!((terms.i, terms.d), (0.0, 0.0));
            } else {
                assert!(terms.i > 0.0);
                assert_eq!(terms.d < 0.0, rate > 0.0);
            }
        }
    }

    #[test]
    fn changing_the_setpoint_only_changes_p_when_i_is_off() {
        let mut pid = Pid::new(0.08, 0.0, 0.001, 0.3);
        assert_eq!(pid.update(0.0, 0.0, DT, Integral::Accumulate), 0.0);
        assert_eq!(pid.update(1.0, 0.0, DT, Integral::Accumulate), 0.08);
        assert_eq!(pid.update(-1.0, 0.0, DT, Integral::Accumulate), -0.08);
    }

    #[test]
    fn d_opposes_measured_acceleration_even_at_constant_error() {
        let mut pid = Pid::new(0.0, 0.0, 0.001, 0.3);
        assert_eq!(pid.update(1.0, 1.0, DT, Integral::Accumulate), 0.0);
        assert!(pid.update(2.0, 2.0, DT, Integral::Accumulate) < 0.0);
        pid.reset();
        assert_eq!(pid.update(2.0, 2.0, DT, Integral::Accumulate), 0.0);
        assert!(pid.update(1.0, 1.0, DT, Integral::Accumulate) > 0.0);
    }

    #[test]
    fn invalid_dt_resets_derivative_history() {
        for dt in [0.0, -DT, 1.0, f32::NAN] {
            let mut pid = Pid::new(1.0, 0.0, 0.001, 0.3);
            pid.update(1.0, 0.0, DT, Integral::Accumulate);
            assert_eq!(pid.update(2.0, 1.0, dt, Integral::Accumulate), 1.0);
            assert_eq!(pid.update(3.0, 3.0, DT, Integral::Accumulate), 0.0);
        }
    }

    #[test]
    fn i_limit_is_independent_of_gain_and_unwinds_immediately() {
        for ki in [0.25, 1.0, 2.0] {
            let mut pid = Pid::new(0.0, ki, 0.0, 0.3);
            for sign in [1.0, -1.0] {
                assert_eq!(
                    pid.update(10.0 * sign, 0.0, 0.5, Integral::Accumulate),
                    sign * 0.3
                );
                let next = pid.update(-sign, 0.0, DT, Integral::Accumulate);
                assert!((next - sign * (0.3 - ki * DT)).abs() < 1e-6);
            }
            pid.reset();
            assert_eq!(pid.update(0.0, 0.0, DT, Integral::Accumulate), 0.0);
        }
    }

    #[test]
    fn zero_ki_never_builds_a_correction() {
        let mut pid = Pid::new(0.0, 0.0, 0.0, 0.3);
        assert_eq!(pid.update(100.0, 0.0, 0.5, Integral::Accumulate), 0.0);
        assert_eq!(pid.update(0.0, 0.0, DT, Integral::Accumulate), 0.0);
    }

    #[test]
    fn low_throttle_clears_i_but_keeps_rate_damping() {
        let mut pid = Pid::new(0.0, 1.0, 0.001, 0.3);
        assert!(pid.update(1.0, 0.0, DT, Integral::Accumulate) > 0.0);
        assert_eq!(pid.update(1.0, 0.0, DT, Integral::Reset), 0.0);
        assert_eq!(pid.update(0.0, 0.0, DT, Integral::Accumulate), 0.0);
        assert!(pid.update(1.0, 1.0, DT, Integral::Reset) < 0.0);
    }

    #[test]
    fn factory_settings_match_the_original_flight_controllers() {
        let t = protocol::Tuning::default();
        for (axis, expected) in [
            (t.roll, [0.08, 1.12, 0.001, 0.3]),
            (t.pitch, [0.08, 1.18, 0.001, 0.3]),
            (t.yaw, [0.1, 0.06, 0.0, 0.018]),
        ] {
            let pid = Pid::from(axis);
            assert_eq!([pid.kp, pid.ki, pid.kd, pid.i_limit], expected);
        }
        let level = Level::from(t);
        assert!((level.rate(1.0, 0.0).to_degrees() - 75.0).abs() < 0.001);
    }

    #[test]
    fn configured_level_gain_and_tilt_set_rate_in_radians() {
        let level = Level::from(protocol::Tuning {
            level_centi: 450,
            tilt_deg: 40,
            ..Default::default()
        });
        assert!((level.rate(0.5, 10f32.to_radians()).to_degrees() - 45.0).abs() < 0.001);
        assert!(level.rate(1.0, -175f32.to_radians()) < 0.0);
    }

    #[test]
    fn angle_error_takes_the_shorter_turn_in_both_directions() {
        for (error, expected) in [(185_f32, -175.), (-185., 175.), (0., 0.)] {
            let wrapped = super::wrap_angle(error.to_radians());
            assert!((wrapped.to_degrees() - expected).abs() < 0.001);
        }
    }

    #[test]
    fn centered_stick_commands_leveling_toward_zero() {
        let level = Level::from(protocol::Tuning::default());
        for (tilt, expected) in [(-15_f32, 45.), (0., 0.), (15., -45.)] {
            let rate = level.rate(0., tilt.to_radians());
            assert!((rate.to_degrees() - expected).abs() < 0.001);
        }
    }
}
