//! connection to a flight controller, runs on its own thread so the window never freezes

use std::{
    cell::Cell,
    io::{self, BufRead, BufReader, ErrorKind, Write},
    sync::mpsc::{self, Receiver, Sender, SyncSender, TryRecvError},
    time::{Duration, Instant},
};

use protocol::{
    BadFrame, Decoder, Edit, Layout, MAX_FRAME, Outcome, Spin, Telemetry, ToFc, ToHost, Topic,
};
use serialport::SerialPort;
use tracing::{info, warn};

use crate::text::text;

/// how often to ask the board to stay in config mode, it reboots after a second without
const ASK_EVERY: Duration = Duration::from_millis(100);
const MAX_REQUEST_AGE: Duration = Duration::from_millis(100);
const MAX_HEARTBEAT_AGE: Duration = Duration::from_millis(250);
/// how long to wait for the answer we want
const GIVE_UP: Duration = Duration::from_secs(3);

/// what a board said about itself
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Board {
    pub name: String,
    pub firmware: String,
    pub can_save: bool,
    pub throttle_cap: u8,
}

#[cfg(test)]
impl Board {
    pub fn preview() -> Self {
        Self {
            name: "mini_zero".into(),
            firmware: "test".into(),
            can_save: false,
            throttle_cap: 65,
        }
    }
}

/// something that happened on the link
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// the board is in config mode
    Connected(Board),
    Settings(SettingsReply),
    Available(Topic),
    Sample(Instant, Telemetry),
    /// link is gone, with the reason. nothing comes after this
    Closed(CloseReason),
}

/// why the link closed
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CloseReason {
    CantOpen {
        path: String,
        error: String,
    },
    Lost(String),
    NoAnswer,
    Busy,
    BoardStopped,
    EditTimedOut,
    /// the protocol version the board speaks
    WrongVersion(u8),
}

impl CloseReason {
    /// what to tell the user
    pub fn message(&self) -> String {
        match self {
            // error goes last, so nothing inside it gets replaced
            Self::CantOpen { path, error } => text()
                .cant_open
                .replace("{path}", path)
                .replace("{error}", error),
            Self::Lost(error) => text().lost_board.replace("{error}", error),
            Self::NoAnswer => text().no_answer.into(),
            Self::Busy => text().board_busy.into(),
            Self::BoardStopped => text().board_stopped.into(),
            Self::EditTimedOut => text().edit_timed_out.into(),
            Self::WrongVersion(board) => text()
                .wrong_version
                .replace("{board}", &board.to_string())
                .replace("{app}", &protocol::VERSION.to_string()),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsReply {
    Layout(Layout),
    Tuning(protocol::Tuning),
    Rates(protocol::Rates),
    Edited { id: u32, outcome: Outcome },
}

enum Command {
    Spin(Spin),
    Edit { id: u32, edit: Edit },
}

type Request = (Instant, Command);

/// An open link, dropping it disconnects
pub struct Link {
    edit_id: Cell<u32>,
    events: Receiver<Event>,
    requests: Sender<Request>,
    reads: SyncSender<(Instant, Topic)>,
}

/// Connects to the board on serial port `path`. `wake` gets called after every event
pub fn run<F: Fn() + Send + 'static>(path: String, wake: F) -> Link {
    let (tx, events) = mpsc::channel();
    let (requests, incoming) = mpsc::channel();
    let (reads, polls) = mpsc::sync_channel(1);
    std::thread::spawn(move || {
        info!(path, "connecting");
        let send = |event| {
            if tx.send(event).is_ok() {
                wake();
            }
        };
        if let Err(reason) = exchange(&path, &incoming, &polls, &send) {
            warn!(path, ?reason, "link closed");
            send(Event::Closed(reason));
        }
    });
    Link {
        edit_id: Cell::new(0),
        events,
        requests,
        reads,
    }
}

impl Link {
    // don't queue stale reads or displace a stop command
    pub fn read(&self, topic: Topic) {
        let _ = self.reads.try_send((Instant::now(), topic));
    }

    pub fn spin(&self, spin: Spin) {
        let _ = self.requests.send((Instant::now(), Command::Spin(spin)));
    }

    // all tabs share one sequence because the board caches the last reply
    pub fn submit(&self, edit: Edit) -> u32 {
        let id = self.edit_id.get().wrapping_add(1);
        self.edit_id.set(id);
        let _ = self
            .requests
            .send((Instant::now(), Command::Edit { id, edit }));
        id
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
        // macos ptys do not support the baud rate ioctl
        let baud = if cfg!(all(test, target_os = "macos")) {
            0
        } else {
            115_200
        };
        let port = serialport::new(path, baud)
            .timeout(Duration::from_millis(10))
            .open()?;
        Ok(Self {
            port: BufReader::new(port),
            decoder: Decoder::default(),
        })
    }

    fn send(&mut self, msg: &ToFc) -> io::Result<()> {
        let mut buf = [0; MAX_FRAME];
        let bytes = protocol::encode(msg, &mut buf).ok_or(ErrorKind::InvalidInput)?;
        // unbuffered writes. tcdrain can block the watchdog on a stalled port
        self.port.get_mut().write_all(bytes)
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

enum Phase {
    Hello,
    Entering(Board),
    Setup,
    Ready,
    Editing { id: u32, since: Instant },
}

struct Connection {
    phase: Phase,
    answered: Instant,
}

impl Connection {
    fn heartbeat(&self) -> ToFc {
        if matches!(self.phase, Phase::Hello) {
            ToFc::Hello
        } else {
            ToFc::Config
        }
    }

    fn check_timeout(&self) -> Result<(), CloseReason> {
        if let Phase::Editing { since, .. } = self.phase
            && since.elapsed() > Duration::from_secs(1)
        {
            return Err(CloseReason::EditTimedOut);
        }
        if self.answered.elapsed() <= GIVE_UP {
            return Ok(());
        }
        Err(match self.phase {
            Phase::Hello => CloseReason::NoAnswer,
            Phase::Entering(_) => CloseReason::Busy,
            _ => CloseReason::BoardStopped,
        })
    }

    fn receive(&mut self, msg: ToHost<'_>) -> Result<Option<Event>, CloseReason> {
        match (&self.phase, msg) {
            (
                Phase::Hello,
                ToHost::Hello {
                    msgv,
                    board,
                    firmware,
                    can_save,
                    throttle_cap,
                },
            ) if throttle_cap <= 100 => {
                check_version(msgv)?;
                self.phase = Phase::Entering(Board {
                    name: board.into(),
                    firmware: firmware.into(),
                    can_save,
                    throttle_cap,
                });
                self.answered = Instant::now();
            }
            (Phase::Hello, _) => {}
            (phase, ToHost::Config) => {
                self.answered = Instant::now();
                if let Phase::Entering(board) = phase {
                    let event = Event::Connected(board.clone());
                    self.phase = Phase::Setup;
                    return Ok(Some(event));
                }
            }
            (Phase::Setup, ToHost::Layout(layout)) if layout.valid() => {
                self.phase = Phase::Ready;
                return Ok(Some(Event::Settings(SettingsReply::Layout(layout))));
            }
            (Phase::Ready | Phase::Editing { .. }, ToHost::Tuning(tuning)) if tuning.valid() => {
                return Ok(Some(Event::Settings(SettingsReply::Tuning(tuning))));
            }
            (Phase::Ready | Phase::Editing { .. }, ToHost::Rates(rates)) if rates.valid() => {
                return Ok(Some(Event::Settings(SettingsReply::Rates(rates))));
            }
            (Phase::Ready, ToHost::Available(topic)) => return Ok(Some(Event::Available(topic))),
            (Phase::Ready, ToHost::Telemetry(sample)) => {
                return Ok(Some(Event::Sample(Instant::now(), sample)));
            }
            (Phase::Editing { id: expected, .. }, ToHost::Edited { id, outcome })
                if id == *expected =>
            {
                self.phase = Phase::Ready;
                return Ok(Some(Event::Settings(SettingsReply::Edited { id, outcome })));
            }
            _ => {}
        }
        Ok(None)
    }

    fn ready(&self, sent: Instant) -> bool {
        matches!(self.phase, Phase::Ready)
            && sent.elapsed() < MAX_REQUEST_AGE
            && self.answered.elapsed() < MAX_HEARTBEAT_AGE
    }

    fn command(&mut self, (sent, cmd): Request) -> Result<ToFc, u32> {
        let ready = self.ready(sent);
        match cmd {
            Command::Edit { id, edit } if ready => {
                self.phase = Phase::Editing {
                    id,
                    since: Instant::now(),
                };
                Ok(ToFc::Edit { id, edit })
            }
            Command::Edit { id, .. } => Err(id),
            Command::Spin(spin) => Ok(ToFc::Spin(if ready { spin } else { Spin::Stop })),
        }
    }
}

fn reject(id: u32) -> Event {
    Event::Settings(SettingsReply::Edited {
        id,
        outcome: Outcome::Rejected,
    })
}

// drain buffered holds so a stalled window cannot replay them
fn latest<F: Fn(Event)>(
    incoming: &Receiver<Request>,
    send: &F,
) -> Result<Option<Request>, TryRecvError> {
    let mut request = None;
    loop {
        match incoming.try_recv() {
            Ok(next) => {
                if let Some((_, Command::Edit { id, .. })) = request.replace(next) {
                    send(reject(id))
                }
            }
            Err(TryRecvError::Empty) => return Ok(request),
            Err(e) => return Err(e),
        }
    }
}

fn exchange<F: Fn(Event)>(
    path: &str,
    incoming: &Receiver<Request>,
    polls: &Receiver<(Instant, Topic)>,
    send: &F,
) -> Result<(), CloseReason> {
    let mut port = Serial::open(path).map_err(|e| CloseReason::CantOpen {
        path: path.into(),
        error: e.to_string(),
    })?;
    let mut connection = Connection {
        phase: Phase::Hello,
        answered: Instant::now(),
    };
    let mut asked: Option<Instant> = None;
    let lost = |e: io::Error| CloseReason::Lost(e.to_string());

    while let Ok(request) = latest(incoming, send) {
        connection.check_timeout()?;
        let poll = polls.try_recv().ok();
        if let Some(request) = request {
            match connection.command(request) {
                Ok(msg) => port.send(&msg).map_err(lost)?,
                Err(id) => send(reject(id)),
            }
        } else if let Some((sent, topic)) = poll
            && connection.ready(sent)
        {
            port.send(&ToFc::Read(topic)).map_err(lost)?;
        }
        if asked.is_none_or(|at| at.elapsed() >= ASK_EVERY) {
            port.send(&connection.heartbeat()).map_err(lost)?;
            asked = Some(Instant::now());
        }
        if let Some(msg) = port.recv().map_err(lost)?
            && let Some(event) = connection.receive(msg)?
        {
            if matches!(event, Event::Connected(_)) {
                port.send(&ToFc::GetLayout).map_err(lost)?;
            }
            send(event);
        }
    }
    if matches!(connection.phase, Phase::Ready | Phase::Editing { .. }) {
        port.send(&ToFc::Spin(Spin::Stop)).map_err(lost)?;
    }
    port.send(&ToFc::Reboot).map_err(lost)
}

fn check_version(msgv: u8) -> Result<(), CloseReason> {
    if msgv != protocol::VERSION {
        return Err(CloseReason::WrongVersion(msgv));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::link;
    use std::io::Read;

    fn next(link: &Link) -> Event {
        link.events.recv_timeout(Duration::from_secs(5)).unwrap()
    }

    #[test]
    fn missing_port_closes_with_a_reason() {
        let link = link::run("/dev/not-a-port".into(), || {});
        assert!(
            matches!(next(&link), Event::Closed(CloseReason::CantOpen { path, .. }) if path == "/dev/not-a-port")
        );
    }

    #[test]
    fn close_messages_fill_in_the_details() {
        let reason = CloseReason::CantOpen {
            path: "/dev/x".into(),
            error: "denied".into(),
        };
        assert_eq!(reason.message(), "can't open /dev/x: denied");
        let message = CloseReason::WrongVersion(99).message();
        assert!(
            message.contains("99") && !message.contains('{'),
            "{message}"
        );
    }

    #[test]
    fn rejects_other_protocol_versions() {
        assert!(link::check_version(protocol::VERSION).is_ok());
        assert!(link::check_version(protocol::VERSION + 1).is_err());
    }

    #[test]
    fn only_a_valid_hello_can_supply_board_settings() {
        let mut conn = Connection {
            phase: Phase::Hello,
            answered: Instant::now(),
        };
        let hello = |throttle_cap| ToHost::Hello {
            msgv: protocol::VERSION,
            board: "mini_zero",
            firmware: "test",
            can_save: false,
            throttle_cap,
        };
        assert_eq!(conn.receive(hello(101)).unwrap(), None);
        assert_eq!(conn.heartbeat(), ToFc::Hello);
        conn.receive(hello(65)).unwrap();
        conn.receive(hello(100)).unwrap();
        assert_eq!(
            conn.receive(ToHost::Config).unwrap(),
            Some(Event::Connected(Board::preview()))
        );
    }

    #[test]
    fn motor_commands_require_a_valid_layout_and_fresh_link() {
        let mut conn = Connection {
            phase: Phase::Hello,
            answered: Instant::now(),
        };
        let layout = ToHost::Layout(Layout::MINI);
        let spin = Spin::Hold {
            pad: protocol::Pad::One,
            press: 1,
        };
        let request = || (Instant::now(), Command::Spin(spin));
        assert_eq!(conn.receive(ToHost::Config).unwrap(), None);
        assert_eq!(conn.receive(layout).unwrap(), None);
        assert_eq!(conn.heartbeat(), ToFc::Hello);
        conn.phase = Phase::Setup;
        assert_eq!(conn.command(request()), Ok(ToFc::Spin(Spin::Stop)));
        let invalid = Layout {
            pads: [protocol::Pad::One; 4],
            props_out: false,
        };
        assert_eq!(conn.receive(ToHost::Layout(invalid)).unwrap(), None);
        assert!(matches!(conn.phase, Phase::Setup));
        let rates = |throttle_pct| {
            ToHost::Rates(protocol::Rates {
                throttle_pct,
                ..Default::default()
            })
        };
        assert_eq!(conn.receive(rates(100)).unwrap(), None);
        conn.receive(layout).unwrap();
        assert_eq!(conn.receive(rates(101)).unwrap(), None);
        assert_eq!(conn.command(request()), Ok(ToFc::Spin(spin)));
        assert_eq!(
            conn.command((Instant::now() - MAX_REQUEST_AGE, Command::Spin(spin))),
            Ok(ToFc::Spin(Spin::Stop))
        );
        conn.answered = Instant::now() - Duration::from_millis(300);
        assert_eq!(conn.command(request()), Ok(ToFc::Spin(Spin::Stop)));
    }

    #[test]
    fn only_matching_acknowledgement_unlocks_commands() {
        let mut conn = Connection {
            phase: Phase::Ready,
            answered: Instant::now(),
        };
        let edit = Edit::SaveDirection(protocol::Pad::One);
        let request = |id| (Instant::now(), Command::Edit { id, edit });
        assert_eq!(conn.command(request(4)), Ok(ToFc::Edit { id: 4, edit }));
        assert_eq!(conn.command(request(5)), Err(5));
        let reply = |id| ToHost::Edited {
            id,
            outcome: Outcome::SentToEsc,
        };
        assert_eq!(conn.receive(reply(3)).unwrap(), None);
        assert_eq!(conn.receive(ToHost::Config).unwrap(), None);
        assert!(matches!(conn.phase, Phase::Editing { id: 4, .. }));
        assert!(conn.receive(reply(4)).unwrap().is_some());
        assert_eq!(conn.command(request(5)), Ok(ToFc::Edit { id: 5, edit }));
    }

    #[test]
    fn samples_never_refresh_the_heartbeat_or_unlock_edits() {
        let mut conn = Connection {
            phase: Phase::Setup,
            answered: Instant::now() - GIVE_UP,
        };
        let sample = ToHost::Telemetry(Telemetry::Receiver(None));
        assert_eq!(conn.receive(sample).unwrap(), None);
        conn.phase = Phase::Editing {
            id: 3,
            since: Instant::now(),
        };
        assert_eq!(conn.receive(sample).unwrap(), None);
        assert!(matches!(conn.phase, Phase::Editing { id: 3, .. }));
        conn.phase = Phase::Ready;
        assert!(matches!(
            conn.receive(sample).unwrap(),
            Some(Event::Sample(..))
        ));
        assert!(conn.check_timeout().is_err());
    }

    #[test]
    fn visible_tabs_poll_only_advertised_topics_and_never_displace_stop() {
        for mode in [eframe::egui::Theme::Dark, eframe::egui::Theme::Light] {
            check_tabs(mode);
        }
    }

    fn check_tabs(mode: eframe::egui::Theme) {
        use crate::{
            tabs::{Tab, Tabs},
            text,
        };
        use eframe::egui;

        let (requests, commands) = mpsc::channel();
        let (_, events) = mpsc::channel();
        let (reads, polls) = mpsc::sync_channel(1);
        let link = Link {
            edit_id: Cell::new(0),
            events,
            requests,
            reads,
        };
        let board = Board::preview();
        let mut tabs = Tabs::default();
        tabs.reply(SettingsReply::Layout(Layout::MINI));
        assert!(!tabs.has_receiver());
        tabs.available(Topic::Receiver);
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx);
        ctx.set_theme(mode);
        let show = |tabs: &mut Tabs| {
            let mut view = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(770., 515.),
                    )),
                    ..Default::default()
                },
                |ui| tabs.show(ui, &link, &board, "test"),
            );
            view.textures_delta.clear();
            view.shapes
        };
        show(&mut tabs);
        tabs.select(Tab::Motors, &link);
        show(&mut tabs);
        assert!(polls.try_recv().is_err());
        tabs.reply(SettingsReply::Tuning(protocol::Tuning::default()));
        tabs.select(Tab::Pid, &link);
        show(&mut tabs);
        assert!(polls.try_recv().is_err());
        tabs.reply(SettingsReply::Rates(protocol::Rates::default()));
        tabs.select(Tab::Rates, &link);
        show(&mut tabs);
        let shapes = show(&mut tabs);
        for label in [
            "185.0 deg/s",
            "Firmware cap 65% / effective limit 65%",
            text::text().settings_read_only,
        ] {
            assert!(
                shapes
                    .iter()
                    .any(|s| matches!(&s.shape, egui::Shape::Text(t) if t.galley.text() == label)),
                "missing {label}"
            );
        }
        assert!(polls.try_recv().is_err());
        tabs.select(Tab::Receiver, &link);
        show(&mut tabs);
        link.read(Topic::Receiver);
        assert!(matches!(
            commands.try_recv(),
            Ok((_, Command::Spin(Spin::Stop)))
        ));
        assert_eq!(polls.try_recv().unwrap().1, Topic::Receiver);
        assert!(polls.try_recv().is_err());
        tabs.select(Tab::Setup, &link);
        show(&mut tabs);
        assert!(polls.try_recv().is_err());

        tabs.available(Topic::Imu);
        show(&mut tabs);
        assert_eq!(polls.try_recv().unwrap().1, Topic::Imu);
        let frame = Telemetry::Imu {
            imu: protocol::Imu::Live(protocol::ImuSample {
                attitude: [32767, 0, 0, 0],
                gyro_decidps: [0; 3],
                accel_mg: [0, 0, 1000],
                bias_mdps: [0; 3],
            }),
            inputs: None,
        };
        tabs.sample(Instant::now(), frame);
        show(&mut tabs);
        tabs.select(Tab::Sensors, &link);
        tabs.sample(Instant::now(), frame);
        show(&mut tabs);
        assert_eq!(polls.try_recv().unwrap().1, Topic::Imu);
        tabs.sample(
            Instant::now(),
            Telemetry::Imu {
                imu: protocol::Imu::Missing,
                inputs: None,
            },
        );
        show(&mut tabs);
        // a slow frame can leave one more request behind
        let _ = polls.try_recv();
        tabs.select(Tab::Motors, &link);
        show(&mut tabs);
        assert!(polls.try_recv().is_err());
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
            let link = link::run(app.name().unwrap(), || {});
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
            can_save: true,
            throttle_cap: 75,
        };

        fn connect(board: &mut TTYPort, link: &Link) -> Board {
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
            let Event::Connected(board) = super::next(link) else {
                panic!("missing board")
            };
            assert_eq!(board.name, "libre_fc");
            assert!(board.can_save);
            assert_eq!(board.throttle_cap, 75);
            board
        }

        #[test]
        fn setup_cancels_then_confirms_one_erase_over_serial() {
            use crate::{tabs::Tabs, text};
            use eframe::egui;

            let (mut port, _app, link) = fake_board();
            let board = connect(&mut port, &link);
            wait_for(&mut port, ToFc::GetLayout);
            answer(&mut port, ToHost::Layout(Layout::LIBRE));
            let mut tabs = Tabs::default();
            let Event::Settings(layout) = super::next(&link) else {
                panic!("missing layout")
            };
            tabs.reply(layout);
            let ctx = egui::Context::default();
            let mut frame = |events| {
                let mut output = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(720., 500.),
                        )),
                        events,
                        ..Default::default()
                    },
                    |ui| tabs.show(ui, &link, &board, "test"),
                );
                output.textures_delta.clear();
                output
            };
            let mut click = |label: &str| {
                frame(vec![]);
                let screen = frame(vec![]);
                let pos = screen
                    .shapes
                    .iter()
                    .find_map(|s| match &s.shape {
                        egui::Shape::Text(t) if t.galley.text() == label => {
                            Some(t.visual_bounding_rect().center())
                        }
                        _ => None,
                    })
                    .unwrap_or_else(|| panic!("missing {label}"));
                for pressed in [true, false] {
                    frame(vec![
                        egui::Event::PointerMoved(pos),
                        egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ]);
                }
            };
            let t = text::text();
            click(t.erase_settings);
            click(t.cancel);
            assert_eq!(link.edit_id.get(), 0);
            click(t.erase_settings);
            click(t.erase_confirm);
            assert_eq!(link.edit_id.get(), 1);
            wait_for(
                &mut port,
                ToFc::Edit {
                    id: 1,
                    edit: Edit::EraseSettings,
                },
            );
            assert!(!tabs.erased());
            answer(
                &mut port,
                ToHost::Edited {
                    id: 1,
                    outcome: Outcome::SettingsErased,
                },
            );
            let Event::Settings(reply) = super::next(&link) else {
                panic!("missing erase result")
            };
            tabs.reply(reply);
            assert!(tabs.erased());
            drop(link);
            wait_for(&mut port, ToFc::Spin(Spin::Stop));
            wait_for(&mut port, ToFc::Reboot);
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
        fn settings_edits_share_one_sequence_over_serial() {
            let (mut board, _app, link) = fake_board();
            connect(&mut board, &link);
            wait_for(&mut board, ToFc::GetLayout);
            answer(&mut board, ToHost::Layout(Layout::MINI));
            assert_eq!(
                super::next(&link),
                Event::Settings(SettingsReply::Layout(Layout::MINI))
            );
            let pad = protocol::Pad::Two;
            let hold = Spin::Hold { pad, press: 1 };
            link.spin(hold);
            wait_for(&mut board, ToFc::Spin(hold));
            link.spin(Spin::Stop);
            wait_for(&mut board, ToFc::Spin(Spin::Stop));
            let edit = Edit::SetDirection {
                pad,
                direction: protocol::Direction::Reversed,
            };
            assert_eq!(link.submit(edit), 1);
            wait_for(&mut board, ToFc::Edit { id: 1, edit });
            answer(
                &mut board,
                ToHost::Edited {
                    id: 1,
                    outcome: Outcome::SentToEsc,
                },
            );
            assert_eq!(
                super::next(&link),
                Event::Settings(SettingsReply::Edited {
                    id: 1,
                    outcome: Outcome::SentToEsc
                })
            );
            // a new tab must never reuse the previous motor command id
            let mut tuning = protocol::Tuning::default();
            answer(&mut board, ToHost::Tuning(tuning));
            assert_eq!(
                super::next(&link),
                Event::Settings(SettingsReply::Tuning(tuning))
            );
            tuning.pitch.ki_milli = 1200;
            let edit = Edit::SaveTuning(tuning);
            assert_eq!(link.submit(edit), 2);
            wait_for(&mut board, ToFc::Edit { id: 2, edit });
            answer(
                &mut board,
                ToHost::Edited {
                    id: 1,
                    outcome: Outcome::SentToEsc,
                },
            );
            answer(
                &mut board,
                ToHost::Edited {
                    id: 2,
                    outcome: Outcome::TuningSaved,
                },
            );
            assert_eq!(
                super::next(&link),
                Event::Settings(SettingsReply::Edited {
                    id: 2,
                    outcome: Outcome::TuningSaved
                })
            );
            let mut rates = protocol::Rates::default();
            answer(&mut board, ToHost::Rates(rates));
            assert_eq!(
                super::next(&link),
                Event::Settings(SettingsReply::Rates(rates))
            );
            rates.roll.expo_pct = 20;
            rates.pitch.max_dps = 520;
            rates.throttle_pct = 60;
            let edit = Edit::SaveRates(rates);
            assert_eq!(link.submit(edit), 3);
            wait_for(&mut board, ToFc::Edit { id: 3, edit });
            answer(
                &mut board,
                ToHost::Edited {
                    id: 3,
                    outcome: Outcome::RatesSaved,
                },
            );
            assert_eq!(
                super::next(&link),
                Event::Settings(SettingsReply::Edited {
                    id: 3,
                    outcome: Outcome::RatesSaved
                })
            );
            drop(link);
            wait_for(&mut board, ToFc::Spin(Spin::Stop));
            wait_for(&mut board, ToFc::Reboot);
        }

        #[test]
        fn receiver_and_imu_telemetry_over_serial() {
            let (mut board, _app, link) = fake_board();
            connect(&mut board, &link);
            wait_for(&mut board, ToFc::GetLayout);
            answer(&mut board, ToHost::Layout(Layout::MINI));
            answer(&mut board, ToHost::Available(Topic::Receiver));
            assert!(matches!(super::next(&link), Event::Settings(_)));
            assert_eq!(super::next(&link), Event::Available(Topic::Receiver));
            link.read(Topic::Receiver);
            wait_for(&mut board, ToFc::Read(Topic::Receiver));
            answer(&mut board, ToHost::Telemetry(Telemetry::Receiver(None)));
            assert!(matches!(
                super::next(&link),
                Event::Sample(_, Telemetry::Receiver(None))
            ));
            answer(&mut board, ToHost::Available(Topic::Imu));
            assert_eq!(super::next(&link), Event::Available(Topic::Imu));
            link.read(Topic::Imu);
            wait_for(&mut board, ToFc::Read(Topic::Imu));
            let missing = Telemetry::Imu {
                imu: protocol::Imu::Missing,
                inputs: None,
            };
            answer(&mut board, ToHost::Telemetry(missing));
            assert!(matches!(super::next(&link),Event::Sample(_,value) if value==missing));
            link.spin(Spin::Stop);
            wait_for(&mut board, ToFc::Spin(Spin::Stop));
        }

        #[test]
        fn notices_the_unplug() {
            let (mut board, _app, link) = fake_board();
            connect(&mut board, &link);
            drop(board);
            assert!(matches!(super::next(&link), Event::Closed(_)));
        }

        #[test]
        fn notices_a_frozen_board() {
            let (mut board, _app, link) = fake_board();
            connect(&mut board, &link);
            assert!(matches!(
                super::next(&link),
                Event::Closed(CloseReason::BoardStopped)
            ));
        }

        #[test]
        fn gives_up_on_an_armed_board() {
            let (mut board, _app, link) = fake_board();
            wait_for(&mut board, ToFc::Hello);
            answer(&mut board, HELLO);
            wait_for(&mut board, ToFc::Config);
            answer(&mut board, ToHost::Busy);
            assert!(matches!(
                super::next(&link),
                Event::Closed(CloseReason::Busy)
            ));
        }

        #[test]
        fn gives_up_without_an_answer() {
            let (_board, _app, link) = fake_board();
            assert!(matches!(
                super::next(&link),
                Event::Closed(CloseReason::NoAnswer)
            ));
        }
    }
}
