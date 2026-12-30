//! the window: connection bar on top, tabs on the left, status at the bottom

use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align, Button, CentralPanel, Color32, ComboBox, Context, Frame, Layout, Panel, RichText,
    Ui, Vec2,
};
use serialport::{SerialPortType, UsbPortInfo};

use crate::{
    link::{self, Board, Event, Link},
    tabs::{self, Tabs},
    theme::{self, Lang, Text},
};

/// how often to look for new ports
const PORT_REFRESH: Duration = Duration::from_secs(1);

const STATUS_STRIP_HEIGHT: f32 = 3.0;
const TABS_WIDTH: f32 = 130.0;
const PORT_PICKER_WIDTH: f32 = 210.0;
const CONNECT_SIZE: Vec2 = egui::vec2(100.0, 28.0);

/// a usb serial port
#[derive(Clone, Debug, PartialEq, Eq)]
struct Port {
    path: String,
    is_libreflight: bool,
    usb: UsbPortInfo,
}

impl Port {
    fn new(path: String, usb: UsbPortInfo) -> Self {
        Self {
            is_libreflight: matches!(usb.manufacturer.as_deref(), Some("libreflight")),
            usb,
            path,
        }
    }
    fn to_label(&self) -> String {
        let name = self.usb.product.as_deref().unwrap_or("usb serial");
        format!("{name} ({})", self.path)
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
    tabs: Tabs,
}

impl State {
    fn handle(&mut self, event: Event) {
        match (self, event) {
            (state, Event::Closed(reason)) => *state = Self::Failed(reason),
            (state, Event::Connected(board)) => {
                *state = match std::mem::take(state) {
                    Self::Connecting(link) => Self::Connected(Box::new(Session {
                        board,
                        link,
                        tabs: Tabs::default(),
                    })),
                    state => state,
                };
            }
            (Self::Connected(s), Event::Motors(reply)) => s.tabs.reply(reply),
            (Self::Connected(s), Event::Available(topic)) => s.tabs.available(topic),
            (Self::Connected(s), Event::Sample(at, data)) => s.tabs.sample(at, data),
            _ => {}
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
    last_checked: Option<Instant>,
    selected: Option<String>,
    state: State,
    lang: Lang,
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
            .last_checked
            .is_some_and(|at| at.elapsed() < PORT_REFRESH)
        {
            return;
        }
        self.last_checked = Some(Instant::now());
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
            let ours = self.ports.iter().find(|port| port.is_libreflight);
            self.selected = ours.map(|port| port.path.clone());
        }
    }

    /// color and text for the current state
    fn status(&self, ui: &Ui) -> (Color32, String) {
        let palette = theme::current(ui);
        match &self.state {
            State::Disconnected => (
                ui.visuals().weak_text_color(),
                self.text().disconnected.into(),
            ),
            State::Connecting(_) => (palette.connecting, self.text().connecting.into()),
            State::Connected(session) => (
                palette.connected,
                format!("{} {}", self.text().connected_to, session.board.name),
            ),
            State::Failed(reason) => (palette.error, reason.clone()),
        }
    }

    fn header(&mut self, ui: &mut Ui) {
        // as tall as the button, so the title lines up with it
        let size = egui::vec2(ui.available_width(), CONNECT_SIZE.y);
        ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |ui| {
            ui.horizontal(|ui| {
                // one word in two colors, so no gap
                ui.spacing_mut().item_spacing.x = 0.0;
                ui.heading("libre");
                ui.heading(RichText::new("flight").color(theme::current(ui).accent));
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                self.connect_button(ui);
                self.port_picker(ui);
            });
        });
    }

    fn connect_button(&mut self, ui: &mut Ui) {
        let palette = theme::current(ui);
        let (text, color) = match self.state.link() {
            Some(_) => (self.text().disconnect, palette.disconnect_button),
            None => (self.text().connect, palette.connect_button),
        };
        let button = Button::new(theme::bold(text).color(palette.button_text))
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
            Some(port) => port.to_label(),
            None if self.ports.is_empty() => self.text().no_boards_found.into(),
            None => self.text().pick_port.into(),
        };
        // can't switch while connected
        ui.add_enabled_ui(self.state.link().is_none(), |ui| {
            let combo = ComboBox::from_id_salt("port")
                .width(PORT_PICKER_WIDTH)
                .selected_text(text)
                .show_ui(ui, |ui| {
                    for port in &self.ports {
                        let path = Some(port.path.clone());
                        ui.selectable_value(&mut self.selected, path, port.to_label());
                    }
                });
            // laid out right to left, so this ends up in front
            let label = ui.weak(self.text().port);
            combo.response.labelled_by(label.id);
        });
    }

    fn tabs(&mut self, ui: &mut Ui) {
        match &mut self.state {
            State::Connected(session) => {
                if let Some(tab) = tabs::navigation(ui, Some(&session.tabs)) {
                    session.tabs.select(tab, &session.link);
                }
            }
            _ => {
                tabs::navigation(ui, None);
            }
        }
        // keep the selector at the bottom even without a board
        ui.with_layout(Layout::bottom_up(Align::Center), |ui| {
            egui::global_theme_preference_buttons(ui);
            ui.separator();
        });
    }

    fn content(&mut self, ui: &mut Ui) {
        let text = self.text();
        let State::Connected(session) = &mut self.state else {
            ui.vertical_centered(|ui| {
                // a third of the way down
                ui.add_space(ui.available_height() / 3.0);
                ui.heading(text.welcome);
                ui.weak(text.welcome_hint);
            });
            return;
        };
        session.tabs.show(
            ui,
            &session.link,
            &session.board,
            self.selected.as_deref().unwrap_or_default(),
        );
    }

    fn text(&self) -> &'static Text {
        self.lang.text()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::link::MotorReply;

    #[test]
    fn sidebar_switches_themes_and_can_follow_the_system_again() {
        use eframe::App as _;
        use egui::{Theme, ThemePreference};

        let ctx = Context::default();
        theme::apply(&ctx);
        let mut app = App::default();
        let mut frame = eframe::Frame::_new_kittest();
        let mut render = |system, events| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(600., 350.),
                )),
                system_theme: Some(system),
                events,
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| app.ui(ui, &mut frame));
            output.textures_delta.clear();
            output
        };
        render(Theme::Dark, vec![]);
        let mut screen = render(Theme::Dark, vec![]);
        for (choice, expected) in [
            (ThemePreference::Light, Theme::Light),
            (ThemePreference::Dark, Theme::Dark),
            (ThemePreference::System, Theme::Dark),
        ] {
            let pos = screen
                .shapes
                .iter()
                .find_map(|s| match &s.shape {
                    egui::Shape::Text(t) if t.galley.text() == choice.icon() => {
                        Some(t.visual_bounding_rect().center())
                    }
                    _ => None,
                })
                .expect("theme button");
            assert!(pos.x < TABS_WIDTH && pos.y > 280., "button at {pos:?}");
            for pressed in [true, false] {
                render(
                    Theme::Dark,
                    vec![
                        egui::Event::PointerMoved(pos),
                        egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                );
            }
            screen = render(Theme::Dark, vec![]);
            assert_eq!(ctx.options(|o| o.theme_preference), choice);
            assert_eq!(ctx.theme(), expected);
        }
        render(Theme::Light, vec![]);
        assert_eq!(ctx.theme(), Theme::Light);
    }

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
        assert!(
            matches!(&state, State::Connected(session) if session.tabs.has_motors() && !session.tabs.has_receiver())
        );
        state.handle(Event::Closed("disconnected".into()));
        assert!(matches!(state, State::Failed(_)));
    }
}
