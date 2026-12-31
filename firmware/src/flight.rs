use crate::{
    CtrlRx,
    config::{self, WantedRx},
    imu,
    motors::{Flight, Motors},
};
use defmt::{debug, error, info, warn};
use embassy_rp::gpio::Input;
use embassy_time::{Duration, Instant, Timer};

use {defmt_rtt as _, panic_probe as _};

use flight_core::{
    arming::{ArmGate, ArmInput, MIN_THROTTLE},
    flight::{
        FlightMode,
        filters::{GYRO_LPF_HZ, Lpf3},
        fusion::RAD_TO_DEG,
        pid::{Integral, Level, Pid},
        rates,
        sensors::AttitudeEstimator,
    },
};

mod util {
    /// running min/max/avg of loop dt between periodic log lines - lets the actual loop rate be
    /// checked without needing per-tick logging
    pub struct DtStats {
        pub min: f32,
        pub max: f32,
        pub sum: f32,
        pub n: u32,
    }

    impl DtStats {
        pub const fn new() -> Self {
            Self {
                min: f32::MAX,
                max: 0.0,
                sum: 0.0,
                n: 0,
            }
        }

        pub fn record(&mut self, dt: f32) {
            self.min = self.min.min(dt);
            self.max = self.max.max(dt);
            self.sum += dt;
            self.n += 1;
        }

        pub fn avg(&self) -> f32 {
            self.sum / self.n as f32
        }
    }
}

/// Flies the quad, returns when the app asks for config mode while disarmed
pub async fn run<'a, D>(
    mut sensor: imu::Calibrated<D>,
    motors: &mut Motors<'a, Flight>,
    mut int1: Input<'static>,
    mut rx: CtrlRx<'a>,
    wanted: &mut WantedRx<'a>,
    (tuning, rates): (protocol::Tuning, protocol::Rates),
) -> (imu::Calibrated<D>, Input<'static>)
where
    D: embedded_hal_async::spi::SpiDevice,
    D::Error: defmt::Format,
{
    let mut log_count: u32 = 0;
    let mut estimator = AttitudeEstimator::default();
    let mut rate_filter = Lpf3::new(GYRO_LPF_HZ);
    let mut last = Instant::now();
    let mut dt_stats = util::DtStats::new();
    // log vibration and how often we ignore accel for tilt
    let mut accel_stats = util::DtStats::new();
    let mut accel_rejects: u32 = 0;

    // convert validated settings once before reading the first sample
    let roll_curve = rates::Curve::from(rates.roll);
    let pitch_curve = rates::Curve::from(rates.pitch);
    // the saved limit cannot raise a lower firmware cap
    let throttle_scale = f32::from(rates.throttle_limit(crate::THROTTLE_CAP)) / 100.0;
    let level = Level::from(tuning);
    let mut roll_pid = Pid::from(tuning.roll);
    let mut pitch_pid = Pid::from(tuning.pitch);
    let mut yaw_pid = Pid::from(tuning.yaw);

    let mut arm_gate = ArmGate::default();
    let mut last_refused = false;

    while let Some((accel, gyro)) = sensor
        .next_sample(&mut int1, last + imu::READ_TIMEOUT)
        .await
    {
        let now = Instant::now();
        let dt = now.duration_since(last).as_micros() as f32 / 1_000_000.0;
        last = now;
        dt_stats.record(dt);

        let estimate = estimator.update(dt, accel, gyro);
        // keep the rate filter warm while disarmed without delaying fusion
        let gyro = rate_filter.update(gyro, dt);
        accel_stats.record(estimate.accel_norm);
        if !estimate.used_accel {
            accel_rejects += 1;
        }
        let (actual_roll, actual_pitch, actual_yaw) = estimate.attitude.euler_angles();

        log_count += 1;
        if log_count >= crate::LOG_EVERY_N {
            log_count = 0;
            debug!(
                "loop dt min: {} max: {} avg: {} | roll: {}\u{b0} pitch: {}\u{b0} yaw: {}\u{b0} | accel m/s^2 min: {} max: {} avg: {} rejects: {}",
                dt_stats.min,
                dt_stats.max,
                dt_stats.avg(),
                actual_roll * RAD_TO_DEG,
                actual_pitch * RAD_TO_DEG,
                actual_yaw * RAD_TO_DEG,
                accel_stats.min,
                accel_stats.max,
                accel_stats.avg(),
                accel_rejects,
            );
            dt_stats = util::DtStats::new();
            accel_stats = util::DtStats::new();
            accel_rejects = 0;
        }

        // latest control input, with a staleness check for failsafe (no pkt in last 500ms)
        let controls = rx.try_get();
        let fresh = controls
            .is_some_and(|(_, at)| at.elapsed() < Duration::from_millis(protocol::RX_TIMEOUT_MS));
        let arm_input = controls.filter(|_| fresh).map(|(c, _)| ArmInput {
            switch: c.armed,
            throttle: c.throttle,
        });
        let was_armed = arm_gate.is_armed();
        let armed = arm_gate.update(arm_input);

        // say why once, not every tick
        let refused = !armed && arm_input.is_some_and(|i| i.switch);
        if refused && !last_refused {
            warn!("arming refused: turn the arm switch off and lower the throttle first");
        }
        last_refused = refused;

        if !was_armed && armed {
            info!("ARMED");
            roll_pid.reset();
            pitch_pid.reset();
            yaw_pid.reset();
        } else if was_armed && !armed {
            info!("DISARMED");
        }

        // fusion tracking above always runs regardless of arm state, so there's no cold-start
        // lag in the attitude estimate the moment it does arm
        let Some((ctrl, _)) = controls.filter(|_| armed) else {
            motors.turn_off().await;
            if config::wanted(wanted) {
                return (sensor, int1);
            }
            continue;
        };

        // zero mixer input maps to the dshot idle floor on all four motors
        if arm_gate == ArmGate::Idle {
            motors.set_motors(0.0, 0.0, 0.0, 0.0).await;
            continue;
        }

        // read sb every tick so switching modes keeps the same running pids
        let mode = FlightMode::from_aux2(ctrl.sb.into());
        // outer PID loop (really just a P loop right now)
        let (roll_rate_sp, pitch_rate_sp) = match mode {
            FlightMode::Angle => {
                let roll_rate_sp = level.rate(ctrl.roll, actual_roll);
                let pitch_rate_sp = level.rate(ctrl.pitch, actual_pitch);
                (roll_rate_sp, pitch_rate_sp)
            }
            // acro skips leveling and sends target rates to the same inner pids
            FlightMode::Acro => {
                // map roll stick to rad/s without using the current bank angle
                let roll_rate_sp = roll_curve.rate(ctrl.roll);
                // pitch uses the same curve and ignores the current tilt
                let pitch_rate_sp = pitch_curve.rate(ctrl.pitch);
                // keep the same axis order as angle mode
                (roll_rate_sp, pitch_rate_sp)
            }
        };

        // yaw always uses rate control
        // TODO: add optional magnetometer-assisted heading hold, keep yaw rate control as the default
        // ignore stick noise near center and cap full stick at 180 deg/s
        const YAW_DEADBAND: f32 = 0.1;
        const MAX_YAW_RATE: f32 = core::f32::consts::PI;
        let yaw_rate_sp = if ctrl.yaw.abs() >= YAW_DEADBAND {
            -ctrl.yaw * MAX_YAW_RATE
        } else {
            0.0
        };

        // keep p and d active on throttle cuts without winding up on the ground
        // prevents integral windup at low throttle
        let integral = if ctrl.throttle < MIN_THROTTLE {
            Integral::Reset
        } else {
            Integral::Accumulate
        };

        // inner PID loop
        let roll_torque = roll_pid.update(roll_rate_sp, gyro.x, dt, integral);
        let pitch_torque = pitch_pid.update(pitch_rate_sp, gyro.y, dt, integral);
        let yaw_torque = motors.yaw(yaw_pid.update(yaw_rate_sp, gyro.z, dt, integral));

        // scale pilot throttle only, leaving room for stabilization
        let capped_throttle = ctrl.throttle * throttle_scale;
        // motor mixer
        let (fl, fr, rl, rr) =
            flight_core::mixer::mix_motors(capped_throttle, roll_torque, pitch_torque, yaw_torque);
        let duty = motors.set_motors(fl, fr, rl, rr).await;

        if log_count == 0 {
            // rate loop tracking in deg/s - what was asked for vs what the gyro saw. in a rig
            // that can't rotate act stays near 0 while sp moves, so a big steady gap there means
            // the loop isn't closing, not that the gains are wrong
            debug!(
                "rate sp/act deg/s roll: {}/{} pitch: {}/{} yaw: {}/{}",
                roll_rate_sp * RAD_TO_DEG,
                gyro.x * RAD_TO_DEG,
                pitch_rate_sp * RAD_TO_DEG,
                gyro.y * RAD_TO_DEG,
                yaw_rate_sp * RAD_TO_DEG,
                gyro.z * RAD_TO_DEG,
            );
            debug!(
                "torques roll: {} pitch: {} yaw: {} | mix fl: {} fr: {} rl: {} rr: {} | duty fl: {} fr: {} rl: {} rr: {}",
                roll_torque,
                pitch_torque,
                yaw_torque,
                fl,
                fr,
                rl,
                rr,
                duty[0],
                duty[1],
                duty[2],
                duty[3],
            );
        }
    }

    // stay stopped until reboot, even if valid samples resume
    motors.turn_off().await;
    error!("imu fault, flight disabled until reboot");
    while !config::wanted(wanted) {
        Timer::after_millis(1).await;
        motors.turn_off().await;
    }
    (sensor, int1)
}
