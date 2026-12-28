//! finds a board over usb and asks who it is. with several boards plugged in, pass the port:
//! `cargo run --example hello /dev/ttyACM0`

use std::{
    error::Error,
    io::{ErrorKind, Read, Write},
    time::{Duration, Instant},
};

use protocol::{Decoder, MAX_FRAME, ToFc, ToHost};
use serialport::SerialPortType;
use tracing::{info, warn};

const RETRY: Duration = Duration::from_millis(500);
const GIVE_UP: Duration = Duration::from_secs(2);

fn main() -> Result<(), Box<dyn Error>> {
    tracing_subscriber::fmt::init();

    let path = match std::env::args().nth(1) {
        Some(path) => path,
        None => find_board()?,
    };
    info!(path, "connecting");
    // usb serial ignores the baud rate
    let mut port = serialport::new(path, 115_200)
        .timeout(Duration::from_millis(100))
        .open()?;

    let mut buf = [0; MAX_FRAME];
    let hello = protocol::encode(&ToFc::Hello, &mut buf).ok_or("hello doesn't fit")?;

    let mut decoder = Decoder::default();
    let mut buf = [0; 64];
    let start = Instant::now();
    let mut asked: Option<Instant> = None;
    while start.elapsed() < GIVE_UP {
        // the first one gets lost if another program left stray bytes on the port
        if asked.is_none_or(|at| at.elapsed() > RETRY) {
            port.write_all(hello)?;
            asked = Some(Instant::now());
        }
        let n = match port.read(&mut buf) {
            Ok(n) => n,
            Err(e) if e.kind() == ErrorKind::TimedOut => continue,
            Err(e) => return Err(e.into()),
        };
        let mut input = &buf[..n];
        while let Some(msg) = decoder.decode(&mut input) {
            // the first message can be cut short, so skip whatever doesn't decode
            let Ok(ToHost::Hello {
                msgv,
                board,
                firmware,
            }) = msg
            else {
                warn!("skipped a bad frame");
                continue;
            };
            info!(board, firmware, msgv, "board answered");
            return Ok(());
        }
    }
    Err("no answer".into())
}

/// Finds our board by its usb manufacturer name, fails unless there's exactly one
fn find_board() -> Result<String, Box<dyn Error>> {
    let mut found = Vec::new();
    for port in serialport::available_ports()? {
        if let SerialPortType::UsbPort(usb) = port.port_type
            && usb.manufacturer.as_deref() == Some("libreflight")
        {
            info!(path = port.port_name, board = usb.product, "found a board");
            found.push(port.port_name);
        }
    }
    match found.len() {
        0 => Err("no board found, is it plugged in?".into()),
        1 => Ok(found.remove(0)),
        _ => Err("found several boards, pass the port of the one you want".into()),
    }
}
