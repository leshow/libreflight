//! config mode: the board talks to the app instead of flying. entered from the flight loop while
//! disarmed, and the only way out is a reboot

use defmt::info;
use embassy_rp::watchdog::Watchdog;
use embassy_sync::{
    blocking_mutex::raw::CriticalSectionRawMutex,
    watch::{Receiver, Watch},
};
use embassy_time::{Duration, Instant, Timer};

use crate::{
    Flash,
    motors::{Config, Motors},
    usb,
};
use flight_core::setup::Control;
use protocol::{Edit, Layout, Outcome, Rates, Tuning};

pub(crate) static RATES: Watch<CriticalSectionRawMutex, Rates, 0> = Watch::new();
pub(crate) static TUNING: Watch<CriticalSectionRawMutex, Tuning, 0> = Watch::new();
pub(crate) static LAYOUT: Watch<CriticalSectionRawMutex, Layout, 0> = Watch::new();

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

fn publish_settings(flash: &Flash) {
    LAYOUT.sender().send(flash.layout());
    TUNING.sender().send(flash.tuning());
    RATES.sender().send(flash.rates());
}

pub(crate) async fn run(
    mut motors: Motors<'_, Config>,
    mut rx: WantedRx<'_>,
    mut watchdog: Watchdog,
    mut flash: Flash,
) -> ! {
    info!("config mode");
    let mut motor_test = Control::default();
    usb::SPIN.reset();
    publish_settings(&flash);
    MODE.sender().send(Mode::Config);

    while wanted(&mut rx) {
        let request = usb::SPIN
            .try_take()
            .map(|(spin, at)| (spin, at.as_millis()));
        let now = Instant::now().as_millis();
        if let Some(pad) = motor_test.active_pad(now, request) {
            motors.spin(pad).await;
        } else {
            motors.turn_off().await;
        }
        if let Some((edit, at)) = usb::EDIT.try_take() {
            let result = if !motor_test.can_edit(now) || at.elapsed() >= Duration::from_millis(200)
            {
                Outcome::Rejected
            } else {
                match edit {
                    Edit::SetDirection { pad, direction } => {
                        motors.direction(pad, direction).await;
                        Outcome::SentToEsc
                    }
                    Edit::SaveDirection(pad) => {
                        motors.save_direction(pad).await;
                        Outcome::SentToEsc
                    }
                    Edit::EraseSettings if !flash.can_save() => Outcome::Rejected,
                    Edit::EraseSettings => {
                        if flash.erase_settings() {
                            publish_settings(&flash);
                            Outcome::SettingsErased
                        } else {
                            Outcome::StorageError
                        }
                    }
                    Edit::SaveLayout(layout) if layout.valid() => {
                        if flash.save(layout) {
                            LAYOUT.sender().send(layout);
                            Outcome::LayoutSaved
                        } else {
                            Outcome::StorageError
                        }
                    }
                    Edit::SaveTuning(tuning) if tuning.valid() => {
                        if flash.save_tuning(tuning) {
                            TUNING.sender().send(tuning);
                            Outcome::TuningSaved
                        } else {
                            Outcome::StorageError
                        }
                    }
                    Edit::SaveRates(rates) if rates.valid() => {
                        if flash.save_rates(rates) {
                            RATES.sender().send(rates);
                            Outcome::RatesSaved
                        } else {
                            Outcome::StorageError
                        }
                    }
                    Edit::SaveLayout(_) | Edit::SaveTuning(_) | Edit::SaveRates(_) => {
                        Outcome::Rejected
                    }
                }
            };
            usb::RESULT.signal(result);
        }
        Timer::after_millis(1).await;
    }
    motors.turn_off().await;
    MODE.sender().send(Mode::Flight);
    watchdog.trigger_reset();
    loop {
        cortex_m::asm::wfe();
    }
}
