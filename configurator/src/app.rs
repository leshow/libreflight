//! the window: connection bar on top, tabs on the left, status at the bottom

use std::time::{Duration, Instant};

use eframe::egui::{
    Align, Button, CentralPanel, Color32, ComboBox, Context, Frame, Grid, Layout, Panel, RichText,
    Ui, Vec2, vec2,
};
use serialport::{SerialPortType, UsbPortInfo};

use crate::{
    link::{Board, Event, Link},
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

/// an open connection
struct Session {
    link: Link,
    port: String,
    /// none until the board answers
    board: Option<Board>,
}

#[derive(Default)]
pub struct App {
    ports: Vec<Port>,
    ports_checked: Option<Instant>,
    selected: Option<String>,
    session: Option<Session>,
    error: Option<String>,
}

impl eframe::App for App {
    fn logic(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        self.poll_link();
        if self.session.is_none() {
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
        let (color, _) = self.status(ui);
        Panel::top("strip")
            .frame(Frame::new().fill(color))
            .show_separator_line(false)
            .exact_size(STATUS_STRIP_HEIGHT)
            .show(ui, |_| {});
        Panel::bottom("status").show(ui, |ui| {
            let (color, text) = self.status(ui);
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
        self.error = None;
        let ctx = ctx.clone();
        self.session = Some(Session {
            link: Link::open(port.clone(), move || ctx.request_repaint()),
            port,
            board: None,
        });
    }

    fn poll_link(&mut self) {
        let Some(session) = &mut self.session else {
            return;
        };
        let mut closed = None;
        for event in session.link.events() {
            match event {
                Event::Hello(board) => session.board = Some(board),
                Event::Closed(reason) => closed = Some(reason),
            }
        }
        if closed.is_some() {
            self.session = None;
            self.error = closed;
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

        let still_there = |path: &String| self.ports.iter().any(|port| port.path == *path);
        if !self.selected.as_ref().is_some_and(still_there) {
            // only pick our own boards, anything else is up to the user
            let ours = self.ports.iter().find(|port| port.ours);
            self.selected = ours.map(|port| port.path.clone());
        }
    }

    /// color and text for the current state
    fn status(&self, ui: &Ui) -> (Color32, String) {
        match (&self.session, &self.error) {
            (Some(Session { board: Some(b), .. }), _) => {
                (theme::CONNECTED, format!("connected to {}", b.name))
            }
            (Some(session), _) => (
                theme::CONNECTING,
                format!("connecting to {}...", session.port),
            ),
            (None, Some(error)) => (theme::ERROR, error.clone()),
            (None, None) => (ui.visuals().weak_text_color(), "not connected".into()),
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
        let (text, color) = match &self.session {
            Some(_) => ("Disconnect", theme::DISCONNECT_BUTTON),
            None => ("Connect", theme::CONNECT_BUTTON),
        };
        let button = Button::new(theme::bold(text).color(Color32::WHITE))
            .fill(color)
            .min_size(CONNECT_SIZE);
        let enabled = self.session.is_some() || self.selected.is_some();
        if !ui.add_enabled(enabled, button).clicked() {
            return;
        }
        if self.session.is_some() {
            self.session = None;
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
        ui.add_enabled_ui(self.session.is_none(), |ui| {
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

    fn tabs(&self, ui: &mut Ui) {
        let connected = matches!(&self.session, Some(Session { board: Some(_), .. }));
        let size = vec2(ui.available_width(), TAB_HEIGHT);
        let setup = Button::selectable(connected, "Setup").min_size(size);
        ui.add_enabled(connected, setup);
        // the firmware can't do these yet
        for name in ["Sensors", "Motors"] {
            let soon = RichText::new("soon").small();
            let tab = Button::selectable(false, name).right_text(soon);
            ui.add_enabled(false, tab.min_size(size));
        }
    }

    fn content(&self, ui: &mut Ui) {
        let Some((session, board)) = self
            .session
            .as_ref()
            .and_then(|session| Some((session, session.board.as_ref()?)))
        else {
            welcome(ui);
            return;
        };
        ui.heading("Setup");
        ui.horizontal_wrapped(|ui| {
            theme::card(ui, "Board", |ui| {
                rows(ui, &[("Name", &board.name), ("Firmware", &board.firmware)]);
            });
            theme::card(ui, "Connection", |ui| {
                let version = protocol::VERSION.to_string();
                rows(ui, &[("Port", &session.port), ("Protocol", &version)]);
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
    Grid::new(rows[0].0).num_columns(2).show(ui, |ui| {
        for (name, value) in rows {
            ui.weak(*name);
            ui.label(*value);
            ui.end_row();
        }
    });
}
