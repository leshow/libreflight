//! usb serial link to the configurator, runs on core1

use defmt::warn;
use embassy_futures::join::join;
use embassy_rp::{peripherals::USB, usb::Driver};
use embassy_time::Instant;
use embassy_usb::{
    Builder, Config,
    class::cdc_acm::{CdcAcmClass, State},
    driver::EndpointError,
};
use protocol::{BadFrame, Decoder, MAX_FRAME, ToFc, ToHost};
use static_cell::StaticCell;

use crate::config::{MODE, Mode, WANTED};

/// usb driver a board has to provide
pub type UsbDriver = Driver<'static, USB>;

type Serial = CdcAcmClass<'static, UsbDriver>;

// full speed bulk packet size
const PACKET: usize = 64;

#[embassy_executor::task]
pub(crate) async fn run(driver: UsbDriver, board: &'static str) {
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

    let serve = async {
        loop {
            serial.wait_connection().await;
            // unplugging only makes this wait, it returns when usb gets plugged in again
            let _ = answer(&mut serial, board).await;
        }
    };
    join(usb.run(), serve).await;
}

// answers requests until the connection resets
async fn answer(serial: &mut Serial, board: &str) -> Result<(), EndpointError> {
    let wanted = WANTED.sender();
    let mut decoder = Decoder::default();
    let mut packet = [0; PACKET];
    loop {
        let n = serial.read_packet(&mut packet).await?;
        let mut input = &packet[..n];
        while let Some(msg) = decoder.decode(&mut input) {
            match msg {
                Ok(ToFc::Hello) => {
                    let hello = ToHost::Hello {
                        msgv: protocol::VERSION,
                        board,
                        firmware: env!("CARGO_PKG_VERSION"),
                    };
                    send(serial, &hello).await?;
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
                Ok(ToFc::Reboot) => wanted.send((Mode::Flight, Instant::now())),
                Err(BadFrame) => warn!("usb: bad frame"),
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
