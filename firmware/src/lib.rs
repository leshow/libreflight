//! board independent flight controller firmware. each binary in `src/bin` wires up one board and
//! hands its peripherals to [`run`]
#![no_std]

use defmt::error;
use embassy_executor::Executor;
use embassy_rp::{
    Peri,
    gpio::Input,
    multicore::{Stack, spawn_core1},
    peripherals::CORE1,
    uart::{Async, UartRx},
};
use embassy_sync::{blocking_mutex::raw::CriticalSectionRawMutex, watch};
use embassy_time::Instant;
use embedded_hal_async::spi::SpiDevice;
use static_cell::StaticCell;

use {defmt_rtt as _, panic_probe as _};

mod bench;
mod flight;
pub mod imu;
pub mod motors;
mod pins;
pub mod radio;

pub use motors::Dshot;

use imu::Sensor;
use motors::Motors;
use radio::{CONTROLS, Controls};

pub(crate) type CtrlRx<'a> = watch::Receiver<'a, CriticalSectionRawMutex, (Controls, Instant), 1>;
pub(crate) type CtrlTx<'a> = watch::Sender<'a, CriticalSectionRawMutex, (Controls, Instant), 1>;

/// How many loop iterations to skip between log lines.
/// Override at build time: `LOG_RATE=200 cargo flash-s3` (default: 500).
const LOG_EVERY_N: u32 = {
    let every = match option_env!("LOG_RATE") {
        Some(s) => libs::flight::parse_u64(s),
        None => 500,
    };
    every as u32
};

/// cap on throttle for testing
const THROTTLE_CAP: u8 = {
    match option_env!("THROTTLE_CAP") {
        Some(s) => {
            let v = libs::flight::parse_u64(s);
            assert!(v <= 100, "THROTTLE_CAP must be 0..=100");
            v as u8
        }
        None => 100, // no cap default
    }
};

static mut CORE1_STACK: Stack<4096> = Stack::new();
static EX1: StaticCell<Executor> = StaticCell::new();

/// peripherals a board has to provide
pub struct Board<D, F> {
    /// spi device for the ICM42688
    pub imu: D,
    /// data ready pulse from the imu
    pub int1: Input<'static>,
    /// esc outputs, in fl, fr, rl, rr order
    pub dshot: Dshot,
    /// core the radio runs on
    pub core1: Peri<'static, CORE1>,
    /// builds the receiver uart. called on core1, because embassy enables the uart interrupt on
    /// whichever core creates it
    pub radio: F,
}

/// starts the radio on core1 and runs the flight loop on this core
pub async fn run<D, F>(board: Board<D, F>)
where
    D: SpiDevice,
    D::Error: defmt::Format,
    F: FnOnce() -> UartRx<'static, Async> + Send + 'static,
{
    if cfg!(feature = "test_dshot") {
        bench::test_dshot(Motors::init(board.dshot).await).await;
        return;
    }

    if cfg!(feature = "visualize") {
        match Sensor::init(board.imu).await {
            Ok(icm) => bench::visualize(icm, board.int1).await,
            Err(e) => error!("ICM42688 init failed: {}", e),
        }
        return;
    }

    // radio gets core1 to itself - it's the chattiest task here (~250 frames/sec), and this
    // keeps its uart/dma work off the core running the 1kHz control loop
    let radio = board.radio;
    spawn_core1(
        board.core1,
        // SAFETY: we own CORE1, there is only one of it, so this runs once and nothing else
        // touches the stack
        unsafe { &mut *core::ptr::addr_of_mut!(CORE1_STACK) },
        move || {
            let ex = EX1.init(Executor::new());
            ex.run(|spawner| {
                spawner.spawn(radio::read_radio(radio()).expect("failed to run radio"));
            });
        },
    );
    let rx = CONTROLS.receiver().expect("failed to create receiver");

    // motors first
    let motors = Motors::init(board.dshot).await;

    let mut sensor = match Sensor::init(board.imu).await {
        Ok(icm) => icm,
        Err(e) => {
            error!("ICM42688 init failed: {}", e);
            // TODO: should this panic?
            return;
        }
    };
    // flush whatever backlog built up since init
    if let Err(e) = sensor.reset_fifo().await {
        error!("ICM42688 reset_fifo failed: {}", e);
    }
    flight::run(sensor, motors, board.int1, rx).await;
}
