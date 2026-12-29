use crate::{
    CtrlRx,
    config::{self, WantedRx},
    motors::{Flight, Motors},
};
use defmt::{debug, error, info, warn};
use embassy_rp::gpio::Input;
use embassy_time::{Duration, Instant};

use {defmt_rtt as _, panic_probe as _};

use libs::{
    arming::{ArmGate, ArmInput, MIN_THROTTLE},
    flight::{
        filters,
        fusion::{FusionBuilder, RAD_TO_DEG},
        pid::Pid,
        sensors::ImuRead,
    },
};
use nalgebra::Vector3;

mod vals {
    use libs::flight::{filters, fusion};

    // icm426xx scales raw counts by STD_GRAVITY internally, so Sensor::read hands back m/s^2, not
    // g like the esp32-s3's driver does.
    const ONE_G: f32 = 9.80665;
    pub const ACCEL_MIN: f32 = filters::ACCEL_HEALTHY_MIN * ONE_G;
    pub const ACCEL_MAX: f32 = filters::ACCEL_HEALTHY_MAX * ONE_G;

    // scales max tilt between 0 to MAX_TILT_RAD
    pub const MAX_TILT_RAD: f32 = 25.0 * fusion::DEG_TO_RAD;

    // outer loop p gains
    pub const ANGLE_P_ROLL_PITCH: f32 = 3.0;
    // and angle_p_yaw means the controller will eventually torque
    // quad to chase drift
    pub const ANGLE_P_YAW: f32 = 0.0;

    // inner loop gains, all untuned. tune P first, then D, then I.
    // INTEGRAL_LIMIT does nothing on an axis while its Ki is 0
    pub const RATE_KP_ROLL_PITCH: f32 = 0.08;
    pub const RATE_KI_ROLL_PITCH: f32 = 0.0; // off until P and D are tuned
    pub const RATE_KD_ROLL_PITCH: f32 = 0.001; // was 0.001

    pub const RATE_KP_YAW: f32 = 0.1; // flix 0.3 was set to 0.2
    pub const RATE_KI_YAW: f32 = 0.06; // was 0.05
    pub const RATE_KD_YAW: f32 = 0.0; // was 0.001

    pub const INTEGRAL_LIMIT: f32 = 0.3;

    // outer loop angle error deadband - a resting tilt under this is mounting tolerance subtracts the band rather than clamping to it, so there's
    // no discontinuity in commanded rate right at the edge. roll/pitch only: yaw has its
    // own heading-hold handling already
    #[allow(dead_code)] // see the commented-out deadband in the angle loop
    pub const ANGLE_DEADBAND_RAD: f32 = 0.5 * fusion::DEG_TO_RAD;
}

mod util {

    #[allow(dead_code)] // still referenced by the commented-out angle deadband
    pub(crate) fn deadband(x: f32, band: f32) -> f32 {
        if x > band {
            x - band
        } else if x < -band {
            x + band
        } else {
            0.0
        }
    }

    /// normalises an angle to [-pi, pi] for the shortest-path
    pub(crate) fn wrap_angle(a: f32) -> f32 {
        use core::f32::consts::PI;
        // fmodf gives the same sign as the dividend, so shift into [0, 2pi) before subtracting back
        let r = libm::fmodf(a + PI, 2.0 * PI);
        (if r < 0.0 { r + 2.0 * PI } else { r }) - PI
    }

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
    mut sensor: crate::imu::Sensor<icm426xx::ICM42688<D, icm426xx::Ready>>,
    motors: &mut Motors<'a, Flight>,
    mut int1: Input<'static>,
    mut rx: CtrlRx<'a>,
    wanted: &mut WantedRx<'a>,
) where
    D: embedded_hal_async::spi::SpiDevice,
    D::Error: defmt::Format,
{
    let mut log_count: u32 = 0;
    let mut fusion = FusionBuilder::new().icm42688().madgwick().build();
    let mut last = Instant::now();
    let mut dt_stats = util::DtStats::new();
    let mut accel_filter = filters::Lpf3::new_two_pole(filters::ACCEL_LPF_HZ);
    // TODO: delete me
    // norm of every accel sample over a log window, plus how many the health gate threw out.
    // this is the measurement that says whether vibration is actually reaching the estimator
    let mut accel_stats = util::DtStats::new();
    let mut accel_rejects: u32 = 0;

    // inner rate PIDs
    let mut roll_pid = Pid::new(
        vals::RATE_KP_ROLL_PITCH,
        vals::RATE_KI_ROLL_PITCH,
        vals::RATE_KD_ROLL_PITCH,
        vals::INTEGRAL_LIMIT,
    );
    let mut pitch_pid = Pid::new(
        vals::RATE_KP_ROLL_PITCH,
        vals::RATE_KI_ROLL_PITCH,
        vals::RATE_KD_ROLL_PITCH,
        vals::INTEGRAL_LIMIT,
    );
    let mut yaw_pid = Pid::new(
        vals::RATE_KP_YAW,
        vals::RATE_KI_YAW,
        vals::RATE_KD_YAW,
        vals::INTEGRAL_LIMIT,
    );

    let mut target_yaw: f32 = 0.0;
    let mut yaw_init = false;
    let mut arm_gate = ArmGate::default();
    let mut last_armed = false;
    let mut last_refused = false;

    loop {
        int1.wait_for_high().await;

        // gyro still goes in raw - no LPF or bias tracking on it yet unlike esp32s3
        let (accel, gyro) = match sensor.read().await {
            Ok(sample) => sample,
            Err(e) => {
                error!("ICM42688 read_sample failed: {}", e);
                continue;
            }
        };

        let now = Instant::now();
        let dt = now.duration_since(last).as_micros() as f32 / 1_000_000.0;
        last = now;
        dt_stats.record(dt);

        // the chip's anti-alias filter is set to 1/2 the imu ODR (currently 1khz)
        // everything below that arrives unfiltered
        // madgwick uses accel as its gravity reference, so a corrupted sample tilts the estimate
        // and the angle loop below then chases it with real motor output
        let accel = accel_filter.update(accel, dt);

        // outside this band the reading isn't gravity, it's vibration or motion, so its direction
        // can't be trusted as "down" no matter how smooth it is. feeding zeros makes madgwick
        // treat it as "no accel this tick" and coast on gyro integration instead of being pulled
        // by a bad reference
        let accel = if (vals::ACCEL_MIN..=vals::ACCEL_MAX).contains(&{
            let accel_norm = accel.norm();
            accel_stats.record(accel_norm);
            accel_norm
        }) {
            accel
        } else {
            accel_rejects += 1;
            Vector3::zeros()
        };

        let quat = fusion.update(dt, accel, gyro);
        let (actual_roll, actual_pitch, actual_yaw) = quat.euler_angles();

        log_count += 1;
        if log_count >= crate::LOG_EVERY_N {
            log_count = 0;
            debug!(
                "loop dt min: {} max: {} avg: {} | roll: {}\u{b0} pitch: {}\u{b0} yaw: {}\u{b0} | accel g min: {} max: {} avg: {} rejects: {}",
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
        let armed = arm_gate.update(arm_input);

        // say why once, not every tick
        let refused = !armed && arm_input.is_some_and(|i| i.switch);
        if refused && !last_refused {
            warn!("arming refused: turn the arm switch off and lower the throttle first");
        }
        last_refused = refused;

        if !last_armed && armed {
            info!("ARMED");
            roll_pid.reset();
            pitch_pid.reset();
            yaw_pid.reset();
            yaw_init = false;
        } else if last_armed && !armed {
            info!("DISARMED");
        }
        last_armed = armed;

        // fusion tracking above always runs regardless of arm state, so there's no cold-start
        // lag in the attitude estimate the moment it does arm
        let Some((ctrl, _)) = controls.filter(|_| armed) else {
            motors.turn_off().await;
            if config::wanted(wanted) {
                return;
            }
            continue;
        };

        if !yaw_init {
            target_yaw = actual_yaw;
            yaw_init = true;
        }
        // near the ground, keep target tracking actual so handling the drone doesn't build a
        // large yaw error
        if ctrl.throttle < 0.15 {
            target_yaw = actual_yaw;
        }
        // heading hold: only update target when yaw stick is actually being pushed
        if ctrl.yaw.abs() >= 0.1 {
            target_yaw = actual_yaw;
        }
        // stick feedforward adds directly to yaw rate setpoint
        let yaw_ff = if ctrl.yaw.abs() >= 0.1 {
            -ctrl.yaw * core::f32::consts::PI // +/- pi rad/s
        } else {
            0.0
        };

        // TODO: this is like betaflight's MOTOR_STOP, off by default
        // a stick dip below 5% mid-flight kills all attitude authority
        // dropping this early return would let
        // THROTTLE_MIN idle the motors from arm instead. means armed always = spinning
        if ctrl.throttle < MIN_THROTTLE {
            motors.turn_off().await;
            continue;
        }

        // outer angle-P loop: stick angle -> rate setpoint
        let target_roll = ctrl.roll * vals::MAX_TILT_RAD;
        let target_pitch = ctrl.pitch * vals::MAX_TILT_RAD;
        // deadband off: it sits on the feedback path, so any tilt under the band never got
        // corrected and the craft held a standing lean. 0.5 deg is ~4m of drift in 10s.
        // betaflight has no angle-error deadband either, only rc stick ones
        let roll_diff = util::wrap_angle(target_roll - actual_roll);
        let pitch_diff = util::wrap_angle(target_pitch - actual_pitch);
        // let roll_diff = util::deadband(
        //     util::wrap_angle(target_roll - actual_roll),
        //     vals::ANGLE_DEADBAND_RAD,
        // );
        // let pitch_diff = util::deadband(
        //     util::wrap_angle(target_pitch - actual_pitch),
        //     vals::ANGLE_DEADBAND_RAD,
        // );
        let roll_rate_sp = vals::ANGLE_P_ROLL_PITCH * roll_diff;
        let pitch_rate_sp = vals::ANGLE_P_ROLL_PITCH * pitch_diff;
        let yaw_rate_sp = vals::ANGLE_P_YAW * util::wrap_angle(target_yaw - actual_yaw) + yaw_ff;

        // inner rate PID: rate setpoint vs actual gyro rate -> torque
        let roll_torque = roll_pid.update(roll_rate_sp - gyro.x, dt);
        let pitch_torque = pitch_pid.update(pitch_rate_sp - gyro.y, dt);
        let yaw_torque = motors.yaw(yaw_pid.update(yaw_rate_sp - gyro.z, dt));

        // THROTTLE_CAP applied to the commanded throttle here, before mixing like betaflight's scale
        let capped_throttle = ctrl.throttle * (crate::THROTTLE_CAP as f32 / 100.0);
        let (fl, fr, rl, rr) =
            libs::mixer::mix_motors(capped_throttle, roll_torque, pitch_torque, yaw_torque);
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
}
