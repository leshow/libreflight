use core::marker::PhantomData;

use defmt::info;
use embassy_dshot::{Command, DshotPioAsync, DshotSpeed, rp::DshotPio};
use embassy_rp::peripherals::PIO0;
use embassy_time::Duration;
use embassy_time::Timer;
use protocol::{Direction, Layout, Pad};

/// dshot driver for four motors
pub type Dshot = DshotPio<'static, 4, PIO0>;

/// dshot bitrate for every board
pub const DSHOT_SPEED: DshotSpeed = DshotSpeed::DShot300;

// DShot throttle range is 0-1999 (embassy-dshot's own 0-based abstraction over the raw
// 48-2047 DShot wire values). THROTTLE_MIN is already the lowest valid *spin* value, not
// "off" - the motor may still creep at it. Command::MotorStop (see turn_off) is the real "off"
// ~5% idle floor, matching betaflight's dshot_idle_value. set_motors rescales [0,1] onto
// [MIN,MAX] rather than clamping, so the mixer keeps all its relative authority - it just can't
// command a literal stop while armed.
const THROTTLE_MIN: u16 = 100;
const THROTTLE_MAX: u16 = 1999;

// raw dshot values for command_async: 0 is a real stop, throttle starts at 48
const RAW_STOP: u16 = 0;
const RAW_THROTTLE: u16 = 48;

/// motors follow the flight controller
pub struct Flight;

/// motors only spin one at a time, slowly, for setting up a board
pub struct Config;

/// Four motors. `M` is [`Flight`] or [`Config`] and decides what they're allowed to do
pub struct Motors<'a, M> {
    dshot: DshotPio<'a, 4, PIO0>,
    mode: PhantomData<M>,
    lanes: Layout,
    layout: Layout,
}

impl<'a> Motors<'a, Flight> {
    // order is fl, fr, rl, rr throughout. ARMS during
    // init (2s of MotorStop)
    pub async fn init(mut dshot: DshotPio<'a, 4, PIO0>) -> Self {
        info!("arming ESCs");
        dshot.arm_async(Duration::from_secs(2)).await;
        info!("motors initialized");

        Self {
            dshot,
            lanes: Layout::MINI,
            layout: Layout::MINI,
            mode: PhantomData,
        }
    }
}

impl<'a, M> Motors<'a, M> {
    /// Sends Command::MotorStop once, unlike PWM, the caller's
    /// loop must keep calling this (or set_motors) every tick while disarmed or the ESC will fail-safe
    /// BLHeli_S's signal-loss failsafe is ~320ms steady-state, tighter (~40-50ms)
    /// during the first few seconds after arm/spool-up
    pub async fn turn_off(&mut self) {
        self.dshot.send_command_async(Command::MotorStop).await;
    }
}

impl<'a> Motors<'a, Flight> {
    pub fn configure(&mut self, lanes: Layout, layout: Layout) {
        self.lanes = lanes;
        self.layout = layout;
    }

    pub fn yaw(&self, torque: f32) -> f32 {
        if self.layout.props_out {
            -torque
        } else {
            torque
        }
    }

    /// Switches to config mode. There's no way back on purpose, that takes a reboot
    pub fn into_config(self) -> Motors<'a, Config> {
        Motors {
            dshot: self.dshot,
            lanes: self.lanes,
            layout: self.layout,
            mode: PhantomData,
        }
    }

    // fl/fr/rl/rr each in [0.0, 1.0] (mixer output) -> returns the actual DShot values sent,
    // for logging. throttle_async can only fail on an out-of-0-1999 value, which the clamp
    // below guarantees can't happen, so the unwrap is safe
    pub async fn set_motors(&mut self, fl: f32, fr: f32, rl: f32, rr: f32) -> [u16; 4] {
        let scale = |v: f32| {
            (v.clamp(0.0, 1.0) * (THROTTLE_MAX - THROTTLE_MIN) as f32) as u16 + THROTTLE_MIN
        };
        let values = [scale(fl), scale(fr), scale(rl), scale(rr)];
        self.dshot
            .throttle_async(self.layout.route(self.lanes, values))
            .await
            .unwrap();
        values
    }
}

impl Motors<'_, Config> {
    pub fn layout(&self) -> Layout {
        self.layout
    }

    async fn one(&mut self, pad: Pad, value: u16) {
        let frame = self
            .lanes
            .pads
            .map(|p| if p == pad { value } else { RAW_STOP });
        if self.dshot.command_async(frame).await.is_err() {
            self.turn_off().await;
        }
    }

    pub async fn spin(&mut self, pad: Pad) {
        self.one(pad, RAW_THROTTLE + THROTTLE_MIN).await;
    }

    // bluejay/bls (after 16.something) counts repeats after the first frame
    async fn repeat(&mut self, pad: Pad, command: u16) {
        // you need to send the command 6 times to get it to save, picked 10
        for _ in 0..10 {
            self.one(pad, command).await;
            Timer::after_millis(1).await;
        }
        self.turn_off().await;
    }

    pub async fn direction(&mut self, pad: Pad, direction: Direction) {
        self.repeat(
            pad,
            match direction {
                Direction::Normal => 7,
                Direction::Reversed => 8,
            },
        )
        .await;
    }

    pub async fn save_direction(&mut self, pad: Pad) {
        self.repeat(pad, 12).await;
        Timer::after_millis(50).await;
    }
}
