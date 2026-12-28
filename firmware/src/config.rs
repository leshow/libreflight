//! config mode: the board talks to the app instead of flying. entered from the flight loop while
//! disarmed, and the only way out is a reboot

use defmt::info;
use embassy_rp::watchdog::Watchdog;
use embassy_sync::{
    blocking_mutex::raw::CriticalSectionRawMutex,
    watch::{Receiver, Watch},
};
use embassy_time::{Duration, Instant, Timer};

use crate::motors::{Config, Motors};

/// the app asks every 100ms, so this long without a word means it's gone
const APP_TIMEOUT: Duration = Duration::from_secs(1);

/// what the board is doing
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mode {
    Flight,
    Config,
}

/// mode the app last asked for and when, sent from usb on core1
pub(crate) static WANTED: Watch<CriticalSectionRawMutex, (Mode, Instant), 1> = Watch::new();
/// mode we're in, sent from core0
pub(crate) static MODE: Watch<CriticalSectionRawMutex, Mode, 0> = Watch::new_with(Mode::Flight);

pub(crate) type WantedRx<'a> = Receiver<'a, CriticalSectionRawMutex, (Mode, Instant), 1>;

/// True while the app keeps asking for config mode
pub(crate) fn wanted(rx: &mut WantedRx) -> bool {
    rx.try_get()
        .is_some_and(|(mode, at)| mode == Mode::Config && at.elapsed() < APP_TIMEOUT)
}

/// Keeps the motors stopped until the app is done or goes quiet, then reboots
pub(crate) async fn run(
    mut motors: Motors<'_, Config>,
    mut rx: WantedRx<'_>,
    mut watchdog: Watchdog,
) -> ! {
    info!("config mode");
    MODE.sender().send(Mode::Config);

    while wanted(&mut rx) {
        motors.turn_off().await;
        Timer::after_millis(1).await;
    }

    info!("leaving config mode, rebooting");
    watchdog.trigger_reset();
    // takes a moment to kick in
    loop {
        cortex_m::asm::wfe();
    }
}
