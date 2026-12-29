//! the window: connection bar on top, tabs on the left, status at the bottom

use std::time::{Duration, Instant};

use eframe::egui::{
    Align, Button, CentralPanel, Color32, ComboBox, Context, Frame, Grid, Layout, Panel, RichText,
    Ui, Vec2, vec2,
};
use serialport::{SerialPortType, UsbPortInfo};

use crate::{
    link::{self, Board, Event, Link, MotorReply},
    motors::Motors,
    theme,
};

/// how often to look for new ports
const PORT_REFRESH: Duration = Duration::from_secs(1);

const STATUS_STRIP_HEIGHT: f32 = 3.0;
const TABS_WIDTH: f32 = 130.0;
const TAB_HEIGHT: f32 = 30.0;
const PORT_PICKER_WIDTH: f32 = 210.0;
const CONNECT_SIZE: Vec2 = vec2(100.0, 28.0);

/// a usb serial port
#[derive(Clone, Debug, PartialEq, Eq)]
struct Port {
    path: String,
    label: String,
    ours: bool,
}

impl Port {
    fn new(path: String, usb: UsbPortInfo) -> Self {
        let name = usb.product.as_deref().unwrap_or("usb serial");
        Self {
            label: format!("{name} ({path})"),
            ours: usb.manufacturer.as_deref() == Some("libreflight"),
            path,
        }
    }
}

/// where the connection is at
#[derive(Default)]
enum State {
    #[default]
    Disconnected,
    Connecting(Link),
    Connected(Box<Session>),
    Failed(String),
}

struct Session {
    board: Board,
    link: Link,
    motors: Option<MotorTab>,
}

struct MotorTab {
    panel: Motors,
    selected: Tab,
}

#[derive(PartialEq, Eq)]
enum Tab {
    Setup,
    Motors,
}

impl Session {
    fn reply(&mut self, reply: MotorReply) {
        match reply {
            MotorReply::Layout { layout, can_save } => {
                self.motors = Some(MotorTab {
                    panel: Motors::new(layout, can_save),
                    selected: Tab::Setup,
                });
            }
            MotorReply::Edited { id, outcome } => {
                if let Some(tab) = &mut self.motors {
                    tab.panel.edited(id, outcome)
                }
            }
        }
    }
}

impl State {
    fn handle(&mut self, event: Event) {
        match event {
            Event::Closed(reason) => *self = Self::Failed(reason),
            Event::Connected(board) => {
                *self = match std::mem::take(self) {
                    Self::Connecting(link) => Self::Connected(Box::new(Session {
                        board,
                        link,
                        motors: None,
                    })),
                    state => state,
                };
            }
            Event::Motors(reply) => {
                if let Self::Connected(session) = self {
                    session.reply(reply);
                }
            }
        }
    }

    fn link(&self) -> Option<&Link> {
        match self {
            Self::Connecting(link) => Some(link),
            Self::Connected(session) => Some(&session.link),
            Self::Disconnected | Self::Failed(_) => None,
        }
    }
}

#[derive(Default)]
pub struct App {
    ports: Vec<Port>,
    ports_checked: Option<Instant>,
    selected: Option<String>,
    state: State,
}

impl eframe::App for App {
    fn logic(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        self.poll_link();
        if self.state.link().is_none() {
            self.refresh_ports();
            ctx.request_repaint_after(PORT_REFRESH);
        }
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        Panel::top("header")
            .frame(theme::bar(ui))
            .show_separator_line(false)
            .show(ui, |ui| self.header(ui));
        // a strip in the status color, so the state is easy to spot
        let (color, text) = self.status(ui);
        Panel::top("strip")
            .frame(Frame::new().fill(color))
            .show_separator_line(false)
            .exact_size(STATUS_STRIP_HEIGHT)
            .show(ui, |_| {});
        Panel::bottom("status").show(ui, |ui| {
            ui.colored_label(color, text);
        });
        Panel::left("tabs")
            .frame(theme::bar(ui))
            .show_separator_line(false)
            .resizable(false)
            .exact_size(TABS_WIDTH)
            .show(ui, |ui| self.tabs(ui));
        CentralPanel::default()
            .frame(theme::content(ui))
            .show(ui, |ui| self.content(ui));
    }
}

impl App {
    fn connect(&mut self, port: String, ctx: &Context) {
        let ctx = ctx.clone();
        self.state = State::Connecting(link::run(port, move || ctx.request_repaint()));
    }

    fn poll_link(&mut self) {
        while let Some(event) = self.state.link().and_then(Link::next_event) {
            self.state.handle(event);
        }
    }

    fn refresh_ports(&mut self) {
        if self
            .ports_checked
            .is_some_and(|at| at.elapsed() < PORT_REFRESH)
        {
            return;
        }
        self.ports_checked = Some(Instant::now());
        self.ports = serialport::available_ports()
            .unwrap_or_default()
            .into_iter()
            .filter_map(|port| match port.port_type {
                SerialPortType::UsbPort(usb) => Some(Port::new(port.port_name, usb)),
                _ => None,
            })
            .collect();

        let connected = |path: &String| self.ports.iter().any(|port| port.path == *path);
        if !self.selected.as_ref().is_some_and(connected) {
            // only pick our own boards, anything else is up to the user
            let ours = self.ports.iter().find(|port| port.ours);
            self.selected = ours.map(|port| port.path.clone());
        }
    }

    /// color and text for the current state
    fn status(&self, ui: &Ui) -> (Color32, String) {
        match &self.state {
            State::Disconnected => (ui.visuals().weak_text_color(), "not connected".into()),
            State::Connecting(_) => (theme::CONNECTING, "connecting...".into()),
            State::Connected(session) => (
                theme::CONNECTED,
                format!("connected to {}", session.board.name),
            ),
            State::Failed(reason) => (theme::ERROR, reason.clone()),
        }
    }

    fn header(&mut self, ui: &mut Ui) {
        // as tall as the button, so the title lines up with it
        let size = vec2(ui.available_width(), CONNECT_SIZE.y);
        ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |ui| {
            ui.horizontal(|ui| {
                // one word in two colors, so no gap
                ui.spacing_mut().item_spacing.x = 0.0;
                ui.heading("libre");
                ui.heading(RichText::new("flight").color(theme::ACCENT));
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                self.connect_button(ui);
                self.port_picker(ui);
            });
        });
    }

    fn connect_button(&mut self, ui: &mut Ui) {
        let (text, color) = match self.state.link() {
            Some(_) => ("disconnect", theme::DISCONNECT_BUTTON),
            None => ("connect", theme::CONNECT_BUTTON),
        };
        let button = Button::new(theme::bold(text).color(Color32::WHITE))
            .fill(color)
            .min_size(CONNECT_SIZE);
        let enabled = self.state.link().is_some() || self.selected.is_some();
        if !ui.add_enabled(enabled, button).clicked() {
            return;
        }
        if self.state.link().is_some() {
            self.state = State::Disconnected;
        } else if let Some(port) = self.selected.clone() {
            self.connect(port, ui.ctx());
        }
    }

    fn port_picker(&mut self, ui: &mut Ui) {
        let selected = self
            .ports
            .iter()
            .find(|port| Some(&port.path) == self.selected.as_ref());
        let text = match selected {
            Some(port) => port.label.as_str(),
            None if self.ports.is_empty() => "no boards found",
            None => "pick a port",
        };
        // can't switch while connected
        ui.add_enabled_ui(self.state.link().is_none(), |ui| {
            let combo = ComboBox::from_id_salt("port")
                .width(PORT_PICKER_WIDTH)
                .selected_text(text)
                .show_ui(ui, |ui| {
                    for port in &self.ports {
                        let path = Some(port.path.clone());
                        ui.selectable_value(&mut self.selected, path, &port.label);
                    }
                });
            // laid out right to left, so this ends up in front
            let label = ui.weak("Port");
            combo.response.labelled_by(label.id);
        });
    }

    fn tabs(&mut self, ui: &mut Ui) {
        let size = vec2(ui.available_width(), TAB_HEIGHT);
        let tab = |name, selected| Button::selectable(selected, name).min_size(size);
        let connected = matches!(self.state, State::Connected(_));
        let controls = match &mut self.state {
            State::Connected(session) => session.motors.as_mut().map(|m| (m, &session.link)),
            _ => None,
        };
        let active = controls
            .as_ref()
            .is_some_and(|(m, _)| m.selected == Tab::Motors);
        let setup = ui.add_enabled(connected, tab("Setup", connected && !active));
        let soon = RichText::new("soon").small();
        ui.add_enabled(false, tab("Sensors", false).right_text(soon));
        let motors = ui.add_enabled(controls.is_some(), tab("Motors", active));
        if let Some((m, link)) = controls {
            if setup.clicked() && active {
                m.panel.stop(link);
                m.selected = Tab::Setup;
            } else if motors.clicked() {
                m.selected = Tab::Motors;
            }
        }
    }

    fn content(&mut self, ui: &mut Ui) {
        let State::Connected(session) = &mut self.state else {
            welcome(ui);
            return;
        };
        if let Some(MotorTab {
            selected: Tab::Motors,
            panel,
        }) = &mut session.motors
        {
            panel.show(ui, &session.link);
            return;
        }
        let board = &session.board;
        ui.heading("Setup");
        ui.horizontal_wrapped(|ui| {
            theme::card(ui, "Board", |ui| {
                rows(ui, &[("Name", &board.name), ("Firmware", &board.firmware)]);
            });
            theme::card(ui, "Connection", |ui| {
                let version = protocol::VERSION.to_string();
                rows(
                    ui,
                    &[
                        ("Port", self.selected.as_deref().unwrap_or_default()),
                        ("Protocol", &version),
                    ],
                );
            });
        });
    }
}

fn welcome(ui: &mut Ui) {
    ui.vertical_centered(|ui| {
        // a third of the way down
        ui.add_space(ui.available_height() / 3.0);
        ui.heading("Welcome to libreflight");
        ui.weak("Plug in your board, then press Connect");
    });
}

fn rows(ui: &mut Ui, rows: &[(&str, &str)]) {
    Grid::new("rows").num_columns(2).show(ui, |ui| {
        for (name, value) in rows {
            ui.weak(*name);
            ui.label(*value);
            ui.end_row();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn duplicate_connected_preserves_the_motor_tab() {
        let mut state = State::Connecting(link::run("/dev/not-a-port".into(), || {}));
        let connected = Event::Connected(Board {
            name: "mini_zero".into(),
            firmware: "test".into(),
        });
        let layout = Event::Motors(MotorReply::Layout {
            layout: protocol::Layout::MINI,
            can_save: false,
        });
        state.handle(layout.clone());
        assert!(matches!(state, State::Connecting(_)));
        state.handle(connected.clone());
        state.handle(layout);
        state.handle(connected);
        assert!(matches!(&state, State::Connected(session) if session.motors.is_some()));
        state.handle(Event::Closed("disconnected".into()));
        assert!(matches!(state, State::Failed(_)));
    }
}
