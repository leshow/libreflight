//! usb serial link to the configurator, runs on core1

use defmt::warn;
use embassy_futures::join;
use embassy_rp::{peripherals::USB, usb::Driver};
use embassy_sync::{blocking_mutex::raw::CriticalSectionRawMutex, signal::Signal, watch::Watch};
use embassy_time::{Duration, Instant};
use embassy_usb::{
    Builder, Config,
    class::cdc_acm::{CdcAcmClass, State},
    driver::EndpointError,
};
use protocol::{
    ArmInputs, BadFrame, Decoder, Edit, Imu, MAX_FRAME, Outcome, ReceiverSample, Spin, Switch,
    Telemetry, ToFc, ToHost, Topic,
};
use static_cell::StaticCell;

use crate::{
    config::{LAYOUT, MODE, Mode, RATES, TUNING, WANTED},
    radio::{CONTROLS, ThreeToggle},
};

pub(crate) static SPIN: Signal<CriticalSectionRawMutex, (Spin, Instant)> = Signal::new();
pub(crate) static EDIT: Signal<CriticalSectionRawMutex, (Edit, Instant)> = Signal::new();
pub(crate) static RESULT: Signal<CriticalSectionRawMutex, Outcome> = Signal::new();

pub(crate) static IMU_REQUEST: Signal<CriticalSectionRawMutex, Instant> = Signal::new();
pub(crate) static IMU: Watch<CriticalSectionRawMutex, (Imu, Instant), 0> = Watch::new();

fn stop() {
    SPIN.signal((Spin::Stop, Instant::now()));
}

/// usb driver a board has to provide
pub type UsbDriver = Driver<'static, USB>;

type Serial = CdcAcmClass<'static, UsbDriver>;

// full speed bulk packet size
const PACKET: usize = 64;

#[embassy_executor::task]
pub(crate) async fn run(driver: UsbDriver, board: &'static str, can_save: bool) {
    // pid.codes test id, needs a real one before this gets released
    let mut config = Config::new(0x1209, 0x0001);
    config.manufacturer = Some("libreflight");
    config.product = Some(board);

    // the driver is 'static, so everything it borrows has to be too
    static CONFIG_DESCRIPTOR: StaticCell<[u8; 256]> = StaticCell::new();
    static BOS_DESCRIPTOR: StaticCell<[u8; 256]> = StaticCell::new();
    static CONTROL_BUF: StaticCell<[u8; 64]> = StaticCell::new();
    static STATE: StaticCell<State<'static>> = StaticCell::new();
    let mut builder = Builder::new(
        driver,
        config,
        CONFIG_DESCRIPTOR.init([0; 256]),
        BOS_DESCRIPTOR.init([0; 256]),
        &mut [],
        CONTROL_BUF.init([0; 64]),
    );
    let mut serial = CdcAcmClass::new(&mut builder, STATE.init(State::new()), PACKET as u16);
    let mut usb = builder.build();

    let hello = ToHost::Hello {
        msgv: protocol::VERSION,
        board,
        firmware: env!("CARGO_PKG_VERSION"),
        can_save,
        throttle_cap: crate::THROTTLE_CAP,
    };
    let serve = async {
        loop {
            serial.wait_connection().await;
            // unplugging only makes this wait, it returns when usb gets plugged in again
            let _ = answer(&mut serial, &hello).await;
            stop();
        }
    };
    join::join(usb.run(), serve).await;
}

impl From<ThreeToggle> for Switch {
    fn from(value: ThreeToggle) -> Self {
        match value {
            ThreeToggle::Low => Self::Low,
            ThreeToggle::Mid => Self::Mid,
            ThreeToggle::High => Self::High,
        }
    }
}

// only sample the existing controls when the app asks
fn read(topic: Topic) -> Telemetry {
    match topic {
        Topic::Imu => {
            IMU_REQUEST.signal(Instant::now());
            let imu = IMU
                .try_get()
                .and_then(|(data, at)| {
                    (!matches!(data, Imu::Live(_)) || at.elapsed() < Duration::from_millis(100))
                        .then_some(data)
                })
                .unwrap_or(Imu::Starting);
            let inputs = CONTROLS.try_get().map(|(ctrl, at)| ArmInputs {
                age_ms: at.elapsed().as_millis().min(u64::from(u32::MAX)) as u32,
                arm_switch: ctrl.armed,
                low_throttle: ctrl.throttle < flight_core::arming::MIN_THROTTLE,
            });
            Telemetry::Imu { imu, inputs }
        }
        Topic::Receiver => {
            Telemetry::Receiver(CONTROLS.try_get().map(|(ctrl, at)| ReceiverSample {
                age_ms: at.elapsed().as_millis().min(u64::from(u32::MAX)) as u32,
                roll: (ctrl.roll * 1000.0) as i16,
                pitch: (ctrl.pitch * 1000.0) as i16,
                throttle: (ctrl.throttle * 1000.0) as u16,
                yaw: (ctrl.yaw * 1000.0) as i16,
                arm_switch: ctrl.armed,
                sb: ctrl.sb.into(),
                sc: ctrl.sc.into(),
                sd: ctrl.sd,
            }))
        }
    }
}

// answers requests until the connection resets
async fn answer(serial: &mut Serial, hello: &ToHost<'_>) -> Result<(), EndpointError> {
    let wanted = WANTED.sender();
    let mut enabled = false;
    let mut last_edit = None;
    let mut decoder = Decoder::default();
    let mut packet = [0; PACKET];
    loop {
        let n = serial.read_packet(&mut packet).await?;
        let mut input = &packet[..n];
        while let Some(msg) = decoder.decode(&mut input) {
            match msg {
                Ok(ToFc::Hello) => {
                    stop();
                    enabled = false;
                    last_edit = None;
                    send(serial, hello).await?;
                }
                Ok(ToFc::Config) => {
                    wanted.send((Mode::Config, Instant::now()));
                    let answer = match MODE.try_get() {
                        Some(Mode::Config) => ToHost::Config,
                        // the flight loop picks this up if it's disarmed, the app asks again
                        _ => ToHost::Busy,
                    };
                    send(serial, &answer).await?;
                }
                Ok(ToFc::Reboot) => {
                    stop();
                    enabled = false;
                    wanted.send((Mode::Flight, Instant::now()));
                }
                Ok(ToFc::GetLayout) => {
                    stop();
                    if let Some(layout) = LAYOUT
                        .try_get()
                        .filter(|_| MODE.try_get() == Some(Mode::Config))
                    {
                        enabled = true;
                        send(serial, &ToHost::Layout(layout)).await?;
                        if let Some(tuning) = TUNING.try_get() {
                            send(serial, &ToHost::Tuning(tuning)).await?;
                        }
                        if let Some(rates) = RATES.try_get() {
                            send(serial, &ToHost::Rates(rates)).await?;
                        }
                        send(serial, &ToHost::Available(Topic::Receiver)).await?;
                        send(serial, &ToHost::Available(Topic::Imu)).await?;
                    } else {
                        send(serial, &ToHost::Busy).await?;
                    }
                }
                Ok(ToFc::Read(topic)) => {
                    if enabled && MODE.try_get() == Some(Mode::Config) {
                        send(serial, &ToHost::Telemetry(read(topic))).await?;
                    }
                }
                Ok(ToFc::Spin(spin)) => {
                    if enabled && MODE.try_get() == Some(Mode::Config) {
                        SPIN.signal((spin, Instant::now()));
                    }
                }
                Ok(ToFc::Edit { id, edit }) => {
                    let outcome = if !enabled || MODE.try_get() != Some(Mode::Config) {
                        Outcome::Rejected
                    } else if let Some((_, previous, result)) =
                        last_edit.filter(|(prev, _, _)| *prev == id)
                    {
                        if previous == edit {
                            result
                        } else {
                            Outcome::Rejected
                        }
                    } else {
                        RESULT.reset();
                        EDIT.signal((edit, Instant::now()));
                        let Ok(result) =
                            embassy_time::with_timeout(Duration::from_millis(800), RESULT.wait())
                                .await
                        else {
                            stop();
                            return Err(EndpointError::Disabled);
                        };
                        last_edit = Some((id, edit, result));
                        result
                    };
                    send(serial, &ToHost::Edited { id, outcome }).await?;
                }
                Err(BadFrame) => {
                    stop();
                    warn!("usb: bad frame");
                }
            }
        }
    }
}

async fn send(serial: &mut Serial, msg: &ToHost<'_>) -> Result<(), EndpointError> {
    let mut buf = [0; MAX_FRAME];
    let Some(bytes) = protocol::encode(msg, &mut buf) else {
        warn!("usb: message too big");
        return Ok(());
    };
    // the host waits for more after a full packet, so stay one byte under
    for chunk in bytes.chunks(PACKET - 1) {
        serial.write_packet(chunk).await?;
    }
    Ok(())
}
