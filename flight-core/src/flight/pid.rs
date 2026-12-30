use crate::flight::filters;

#[derive(Clone, Copy)]
pub enum Integral {
    Accumulate,
    Reset,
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
        let error = setpoint - rate;
        // matches flix: reset if dt is zero or impossibly large
        if !dt.is_finite() || dt <= 0.0 || dt > 0.5 {
            self.reset();
            return self.kp * error;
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

        self.kp * error + self.i_term + self.kd * self.d_filter
    }

    pub fn reset(&mut self) {
        self.i_term = 0.0;
        self.d_filter = 0.0;
        self.prev_rate = None;
    }
}

#[cfg(test)]
mod tests {
    use super::{Integral, Pid};

    const DT: f32 = 0.001;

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
}
