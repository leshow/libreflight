//! board independent flight controller firmware. each binary in `src/bin` wires up one board and
//! hands its peripherals to [`run`]
#![no_std]

use defmt::error;
use embassy_executor::Executor;
use embassy_futures::{
    join,
    select::{self, Either},
};
use embassy_rp::{
    Peri,
    gpio::Input,
    multicore::{self, Stack},
    peripherals::CORE1,
    uart::{Async, UartRx},
    watchdog::Watchdog,
};
use embassy_sync::{blocking_mutex::raw::CriticalSectionRawMutex, watch};
use embassy_time::{Instant, Timer};
use embedded_hal_async::spi::SpiDevice;
use static_cell::StaticCell;

use {defmt_rtt as _, panic_probe as _};

mod config;
mod flash;
mod flight;
pub mod imu;
pub mod motors;
mod pins;
pub mod radio;
mod sensors;
mod usb;

pub use flash::Flash;
pub use motors::Dshot;
pub use usb::UsbDriver;

use motors::Motors;
use radio::{CONTROLS, Controls};

pub(crate) type CtrlRx<'a> = watch::Receiver<'a, CriticalSectionRawMutex, (Controls, Instant), 1>;
pub(crate) type CtrlTx<'a> = watch::Sender<'a, CriticalSectionRawMutex, (Controls, Instant), 1>;

/// How many loop iterations to skip between log lines.
/// Override at build time: `LOG_RATE=200 just flash mini_zero` (default: 500).
const LOG_EVERY_N: u32 = {
    let every = match option_env!("LOG_RATE") {
        Some(s) => flight_core::flight::parse_u64(s),
        None => 500,
    };
    every as u32
};

/// cap on throttle for testing
const THROTTLE_CAP: u8 = {
    match option_env!("THROTTLE_CAP") {
        Some(s) => {
            let v = flight_core::flight::parse_u64(s);
            assert!(v <= 100, "THROTTLE_CAP must be 0..=100");
            v as u8
        }
        None => 100, // no cap default
    }
};

static mut CORE1_STACK: Stack<16384> = Stack::new();
static EX1: StaticCell<Executor> = StaticCell::new();

/// peripherals a board has to provide
pub struct Board<D, R, U> {
    /// name to show in the configurator
    pub name: &'static str,
    /// spi device for the ICM42688
    pub imu: D,
    /// data ready pulse from the imu
    pub int1: Input<'static>,
    /// esc outputs, in fl, fr, rl, rr order
    pub dshot: Dshot,
    /// reboots the board when leaving config mode
    pub watchdog: Watchdog,
    /// core the radio and usb run on
    pub core1: Peri<'static, CORE1>,
    /// builds the receiver uart. called on core1, because embassy enables the uart interrupt on
    /// whichever core creates it
    pub radio: R,
    /// builds the usb driver, called on core1 for the same reason
    pub usb: U,
}

/// starts the radio and usb on core1 and runs the flight loop on this core
pub async fn run<D, R, U>(board: Board<D, R, U>, flash: Flash)
where
    D: SpiDevice,
    D::Error: defmt::Format,
    R: FnOnce() -> UartRx<'static, Async> + Send + 'static,
    U: FnOnce() -> UsbDriver + Send + 'static,
{
    // radio is the chattiest task here (~250 frames/sec), running it on core1 keeps its uart/dma
    // work off the core running the 1kHz control loop. usb goes there for the same reason
    let (radio, usb, name) = (board.radio, board.usb, board.name);
    let can_save = flash.can_save();
    multicore::spawn_core1(
        board.core1,
        // SAFETY: we own CORE1, there is only one of it, so this runs once and nothing else
        // touches the stack
        unsafe { &mut *core::ptr::addr_of_mut!(CORE1_STACK) },
        move || {
            let ex = EX1.init(Executor::new());
            ex.run(|spawner| {
                spawner.spawn(radio::run(radio()).expect("failed to run radio"));
                spawner.spawn(usb::run(usb(), name, can_save).expect("failed to run usb"));
            });
        },
    );
    let rx = CONTROLS.receiver().expect("failed to create receiver");
    let mut wanted = config::WANTED
        .receiver()
        .expect("failed to create receiver");

    let mut int1 = board.int1;
    let (mut motors, mut state) = join::join(
        Motors::init(board.dshot),
        imu::State::init(board.imu, &mut int1),
    )
    .await;
    motors.configure(flash.lanes(), flash.layout());

    // keep sending motor stop through any calibration retries
    while !config::wanted(&mut wanted) {
        match state {
            imu::State::Ready(mut sensor) => {
                let reset = embassy_time::with_timeout(imu::READ_TIMEOUT, sensor.reset_fifo());
                if !matches!(reset.await, Ok(Ok(()))) {
                    error!("ICM42688 fifo reset failed or timed out");
                    state = imu::State::Missing;
                    continue;
                }
                (sensor, int1) = flight::run(
                    sensor,
                    &mut motors,
                    int1,
                    rx,
                    &mut wanted,
                    (flash.tuning(), flash.rates()),
                )
                .await;
                state = imu::State::Ready(sensor);
                break;
            }
            imu::State::Missing => {
                motors.turn_off().await;
                Timer::after_millis(1).await;
            }
            imu::State::Pending(_) => {
                let stop = async {
                    loop {
                        motors.turn_off().await;
                        Timer::after_millis(1).await;
                    }
                };
                state = match select::select(state.calibrate(&mut int1), stop).await {
                    Either::First(next) => next,
                    Either::Second(never) => never,
                };
            }
        }
    }
    configure(
        motors.into_config(),
        wanted,
        board.watchdog,
        flash,
        state,
        int1,
    )
    .await
}

async fn configure<D: SpiDevice>(
    motors: Motors<'_, motors::Config>,
    wanted: config::WantedRx<'_>,
    watchdog: Watchdog,
    flash: Flash,
    state: imu::State<D>,
    int1: Input<'static>,
) -> !
where
    D::Error: defmt::Format,
{
    join::join(
        config::run(motors, wanted, watchdog, flash),
        sensors::run(state, int1),
    )
    .await
    .0
}
