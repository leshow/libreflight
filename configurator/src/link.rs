//! connection to a flight controller, runs on its own thread so the window never freezes

use std::{
    io::{self, BufRead, BufReader, ErrorKind, Write},
    sync::mpsc::{Receiver, Sender, TryRecvError, channel},
    time::{Duration, Instant},
};

use protocol::{BadFrame, Decoder, MAX_FRAME, ToFc, ToHost};
use serialport::SerialPort;
use tracing::{info, warn};

/// how often to ask the board to stay in config mode, it reboots after a second without
const ASK_EVERY: Duration = Duration::from_millis(100);
/// how long to wait for the answer we want
const GIVE_UP: Duration = Duration::from_secs(3);

/// what a board said about itself
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Board {
    pub name: String,
    pub firmware: String,
}

/// something that happened on the link
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// the board is in config mode
    Connected(Board),
    /// link is gone, with the reason. nothing comes after this
    Closed(String),
}

/// An open link, dropping it disconnects
pub struct Link {
    events: Receiver<Event>,
    // the thread stops once this is dropped
    _stop: Sender<()>,
}

impl Link {
    /// Connects to the board on serial port `path`. `wake` gets called after every event
    pub fn open<F: Fn() + Send + 'static>(path: String, wake: F) -> Self {
        let (tx, events) = channel();
        let (stop_tx, stop) = channel();
        std::thread::spawn(move || {
            info!(path, "connecting");
            let tx_send = |event| {
                // fails when the link was dropped, stop covers that
                let _ = tx.send(event);
                wake();
            };
            match run(&path, &stop, &tx_send) {
                Ok(()) => info!(path, "disconnected"),
                Err(reason) => {
                    warn!(path, reason, "link closed");
                    tx_send(Event::Closed(reason));
                }
            }
        });
        Self {
            events,
            _stop: stop_tx,
        }
    }

    /// The next event, none if nothing happened since the last call
    pub fn next_event(&self) -> Option<Event> {
        self.events.try_recv().ok()
    }
}

/// sends and receives whole messages over a serial port
struct Serial {
    port: BufReader<Box<dyn SerialPort>>,
    decoder: Decoder,
}

impl Serial {
    fn open(path: &str) -> io::Result<Self> {
        // usb serial ignores the baud rate
        let port = serialport::new(path, 115_200)
            .timeout(Duration::from_millis(100))
            .open()?;
        Ok(Self {
            port: BufReader::new(port),
            decoder: Decoder::default(),
        })
    }

    fn send(&mut self, msg: &ToFc) -> io::Result<()> {
        let mut buf = [0; MAX_FRAME];
        let bytes = protocol::encode(msg, &mut buf).ok_or(ErrorKind::InvalidInput)?;
        self.port.get_mut().write_all(bytes)?;
        self.port.get_mut().flush()
    }

    /// The next message, none if there isn't a whole one yet
    fn recv(&mut self) -> io::Result<Option<ToHost<'_>>> {
        let bytes = match self.port.fill_buf() {
            Ok([]) => return Err(ErrorKind::BrokenPipe.into()),
            Ok(bytes) => bytes,
            Err(e) if e.kind() == ErrorKind::TimedOut => return Ok(None),
            Err(e) => return Err(e),
        };
        let mut rest = bytes;
        let msg = self.decoder.decode(&mut rest);
        let used = bytes.len() - rest.len();
        self.port.consume(used);
        if msg == Some(Err(BadFrame)) {
            // the first message can be cut short
            warn!("skipped a bad frame");
        }
        Ok(msg.and_then(Result::ok))
    }
}

// runs until the link gets dropped, fails if the board goes away
fn run<F: Fn(Event)>(path: &str, stop: &Receiver<()>, send: &F) -> Result<(), String> {
    let lost = |e| format!("lost the board: {e}");
    let mut serial = Serial::open(path).map_err(|e| format!("can't open {path}: {e}"))?;

    // says hello until the board answers, then keeps asking for config mode
    let mut ask = ToFc::Hello;
    let mut waiting_for = "no answer, is this a libreflight board?";
    let mut asked: Option<Instant> = None;
    let mut answered = Instant::now();
    let mut board = None;

    while stop.try_recv() != Err(TryRecvError::Disconnected) {
        if asked.is_none_or(|at| at.elapsed() >= ASK_EVERY) {
            serial.send(&ask).map_err(lost)?;
            asked = Some(Instant::now());
        }
        match serial.recv().map_err(lost)? {
            Some(ToHost::Hello {
                msgv,
                board: name,
                firmware,
            }) if ask == ToFc::Hello => {
                check_version(msgv)?;
                info!(name, firmware, "board answered");
                board = Some(Board {
                    name: name.into(),
                    firmware: firmware.into(),
                });
                ask = ToFc::Config;
                waiting_for = "board is busy, disarm it and try again";
                answered = Instant::now();
            }
            Some(ToHost::Config) => {
                // only the first one is news
                if let Some(board) = board.take() {
                    info!("in config mode");
                    send(Event::Connected(board));
                    waiting_for = "board stopped answering";
                }
                answered = Instant::now();
            }
            // busy, a late hello, or nothing yet
            _ => {}
        }
        if answered.elapsed() > GIVE_UP {
            return Err(waiting_for.into());
        }
    }
    serial.send(&ToFc::Reboot).map_err(lost)
}

fn check_version(msgv: u8) -> Result<(), String> {
    if msgv != protocol::VERSION {
        return Err(format!(
            "board speaks protocol version {msgv}, this app needs {}. update the older one",
            protocol::VERSION
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    fn next(link: &Link) -> Event {
        link.events.recv_timeout(Duration::from_secs(5)).unwrap()
    }

    #[test]
    fn missing_port_closes_with_a_reason() {
        let link = Link::open("/dev/not-a-port".into(), || {});
        assert!(matches!(next(&link), Event::Closed(reason) if reason.contains("not-a-port")));
    }

    #[test]
    fn rejects_other_protocol_versions() {
        assert!(check_version(protocol::VERSION).is_ok());
        assert!(check_version(protocol::VERSION + 1).is_err());
    }

    // these play the board over a pseudo terminal, so the real serial code runs
    #[cfg(unix)]
    mod serial {
        use super::*;
        use serialport::{SerialPort, TTYPort};

        // keep the app end around, the pseudo terminal hangs up when nothing has it open
        fn fake_board() -> (TTYPort, TTYPort, Link) {
            let (mut board, app) = TTYPort::pair().unwrap();
            board.set_timeout(Duration::from_secs(5)).unwrap();
            let link = Link::open(app.name().unwrap(), || {});
            (board, app, link)
        }

        // skips everything else
        fn wait_for(board: &mut TTYPort, wanted: ToFc) {
            let mut decoder = Decoder::default();
            let mut byte = [0];
            loop {
                board.read_exact(&mut byte).unwrap();
                if decoder.decode(&mut &byte[..]) == Some(Ok(wanted)) {
                    return;
                }
            }
        }

        fn answer(board: &mut TTYPort, msg: ToHost) {
            let mut buf = [0; MAX_FRAME];
            let bytes = protocol::encode(&msg, &mut buf).unwrap();
            board.write_all(bytes).unwrap();
        }

        const HELLO: ToHost = ToHost::Hello {
            msgv: protocol::VERSION,
            board: "libre_fc",
            firmware: "0.1.0",
        };

        fn connect(board: &mut TTYPort, link: &Link) {
            // ignore the first one, so it has to ask again
            wait_for(board, ToFc::Hello);
            wait_for(board, ToFc::Hello);
            board.write_all(b"junk\0").unwrap();
            answer(board, HELLO);
            // busy at first, like a board that's still starting
            wait_for(board, ToFc::Config);
            answer(board, ToHost::Busy);
            wait_for(board, ToFc::Config);
            answer(board, ToHost::Config);
            assert!(matches!(next(link), Event::Connected(board) if board.name == "libre_fc"));
        }

        #[test]
        fn reboots_the_board_on_disconnect() {
            let (mut board, _app, link) = fake_board();
            connect(&mut board, &link);
            // keeps asking, so the board stays in config mode
            wait_for(&mut board, ToFc::Config);
            drop(link);
            wait_for(&mut board, ToFc::Reboot);
        }

        #[test]
        fn notices_the_unplug() {
            let (mut board, _app, link) = fake_board();
            connect(&mut board, &link);
            drop(board);
            assert!(matches!(next(&link), Event::Closed(_)));
        }

        #[test]
        fn notices_a_frozen_board() {
            let (mut board, _app, link) = fake_board();
            connect(&mut board, &link);
            assert!(matches!(next(&link), Event::Closed(reason) if reason.contains("stopped")));
        }

        #[test]
        fn gives_up_on_an_armed_board() {
            let (mut board, _app, link) = fake_board();
            wait_for(&mut board, ToFc::Hello);
            answer(&mut board, HELLO);
            wait_for(&mut board, ToFc::Config);
            answer(&mut board, ToHost::Busy);
            assert!(matches!(next(&link), Event::Closed(reason) if reason.contains("disarm")));
        }

        #[test]
        fn gives_up_without_an_answer() {
            let (_board, _app, link) = fake_board();
            assert!(matches!(next(&link), Event::Closed(reason) if reason.contains("no answer")));
        }
    }
}
