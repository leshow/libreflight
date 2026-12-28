//! connection to a flight controller, runs on its own thread so the window never freezes

use std::{
    io::{ErrorKind, Read, Write},
    sync::mpsc::{Receiver, Sender, TryRecvError, channel},
    time::{Duration, Instant},
};

use protocol::{BadFrame, Decoder, MAX_FRAME, ToFc, ToHost};
use tracing::{info, warn};

/// how long to wait for an answer before asking again
const RETRY: Duration = Duration::from_millis(500);
/// how long to keep asking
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
    Hello(Board),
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
            let send = |event| {
                // fails when the link was dropped, stop covers that
                let _ = tx.send(event);
                wake();
            };
            match run(&path, &stop, &send) {
                Ok(()) => info!(path, "disconnected"),
                Err(reason) => {
                    warn!(path, reason, "link closed");
                    send(Event::Closed(reason));
                }
            }
        });
        Self {
            events,
            _stop: stop_tx,
        }
    }

    /// Events that arrived since the last call
    pub fn events(&self) -> impl Iterator<Item = Event> {
        self.events.try_iter()
    }
}

// runs until the link gets dropped, fails if the board goes away
fn run<F: Fn(Event)>(path: &str, stop: &Receiver<()>, send: &F) -> Result<(), String> {
    // usb serial ignores the baud rate
    let mut port = serialport::new(path, 115_200)
        .timeout(Duration::from_millis(100))
        .open()
        .map_err(|e| format!("can't open {path}: {e}"))?;

    let mut buf = [0; MAX_FRAME];
    let hello = protocol::encode(&ToFc::Hello, &mut buf).expect("hello fits in a frame");

    let mut decoder = Decoder::default();
    let mut buf = [0; 1024];
    let start = Instant::now();
    let mut asked: Option<Instant> = None;
    let mut answered = false;

    while stop.try_recv() != Err(TryRecvError::Disconnected) {
        if !answered {
            if start.elapsed() > GIVE_UP {
                return Err("no answer, is this a libreflight board?".into());
            }
            // the first one gets lost if another program left stray bytes on the port
            if asked.is_none_or(|at| at.elapsed() > RETRY) {
                port.write_all(hello).map_err(|e| lost(&e))?;
                asked = Some(Instant::now());
            }
        }
        let n = match port.read(&mut buf) {
            Ok(n) => n,
            Err(e) if matches!(e.kind(), ErrorKind::TimedOut | ErrorKind::Interrupted) => continue,
            Err(e) => return Err(lost(&e)),
        };
        if n == 0 {
            return Err("board unplugged".into());
        }
        let mut input = &buf[..n];
        while let Some(msg) = decoder.decode(&mut input) {
            match msg {
                Ok(msg) => {
                    let board = check_hello(msg)?;
                    info!(board.name, board.firmware, "board answered");
                    answered = true;
                    send(Event::Hello(board));
                }
                // the first message can be cut short
                Err(BadFrame) => warn!("skipped a bad frame"),
            }
        }
    }
    Ok(())
}

fn lost(e: &std::io::Error) -> String {
    match e.kind() {
        ErrorKind::BrokenPipe | ErrorKind::NotConnected => "board unplugged".into(),
        _ => format!("lost the board: {e}"),
    }
}

// fails if the board speaks a different protocol version
fn check_hello(
    ToHost::Hello {
        msgv,
        board,
        firmware,
    }: ToHost,
) -> Result<Board, String> {
    if msgv != protocol::VERSION {
        return Err(format!(
            "board speaks protocol version {msgv}, this app needs {}. update the older one",
            protocol::VERSION
        ));
    }
    Ok(Board {
        name: board.into(),
        firmware: firmware.into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let hello = |msgv| ToHost::Hello {
            msgv,
            board: "b",
            firmware: "f",
        };
        assert!(check_hello(hello(protocol::VERSION)).is_ok());
        assert!(check_hello(hello(protocol::VERSION + 1)).is_err());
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

        fn wait_for_hello(board: &mut TTYPort) {
            let mut decoder = Decoder::default();
            let mut byte = [0];
            loop {
                board.read_exact(&mut byte).unwrap();
                if let Some(msg) = decoder.decode(&mut &byte[..]) {
                    assert_eq!(msg, Ok(ToFc::Hello));
                    return;
                }
            }
        }

        #[test]
        fn connects_then_notices_the_unplug() {
            let (mut board, _app, link) = fake_board();
            // ignore the first one, so it has to ask again
            wait_for_hello(&mut board);
            wait_for_hello(&mut board);

            let hello = ToHost::Hello {
                msgv: protocol::VERSION,
                board: "libre_fc",
                firmware: "0.1.0",
            };
            let mut buf = [0; MAX_FRAME];
            board.write_all(b"junk\0").unwrap();
            board
                .write_all(protocol::encode(&hello, &mut buf).unwrap())
                .unwrap();
            assert!(matches!(next(&link), Event::Hello(board) if board.name == "libre_fc"));

            drop(board);
            assert!(matches!(next(&link), Event::Closed(_)));
        }

        #[test]
        fn gives_up_without_an_answer() {
            let (_board, _app, link) = fake_board();
            assert!(matches!(next(&link), Event::Closed(reason) if reason.contains("no answer")));
        }
    }
}
