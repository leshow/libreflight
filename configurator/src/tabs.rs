//! connected views, enabled as the board announces them

mod editor;
pub mod motors;
mod orientation;
mod pid;
mod rates;
mod receiver;
mod sensors;
mod setup;

use crate::{
    link::{Board, Link, SettingsReply},
    text,
};
use eframe::egui::{self, Button, Ui};
use motors::Motors;
use protocol::{Telemetry, Topic};
use receiver::Receiver;

#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Setup,
    Sensors,
    Receiver,
    Motors,
    Pid,
    Rates,
}

#[derive(Default)]
pub struct Tabs {
    selected: Tab,
    erase: setup::Erase,
    sensors: Option<sensors::Sensors>,
    orientation: orientation::Orientation,
    receiver: Option<Receiver>,
    motors: Option<Motors>,
    pid: Option<pid::Editor>,
    rates: Option<rates::Editor>,
}

pub fn navigation(ui: &mut Ui, tabs: Option<&Tabs>) -> Option<Tab> {
    let size = egui::vec2(ui.available_width(), 30.);
    let button = |tab, name: &'static str| {
        Button::selectable(tabs.is_some_and(|t| t.selected == tab), name).min_size(size)
    };
    let setup = ui.add_enabled(tabs.is_some(), button(Tab::Setup, text::text().setup));
    let sensors = ui
        .add_enabled(
            tabs.is_some_and(|t| t.sensors.is_some()),
            button(Tab::Sensors, text::text().sensors),
        )
        .on_disabled_hover_text(text::text().needs_imu);
    let receiver = ui
        .add_enabled(
            tabs.is_some_and(Tabs::has_receiver),
            button(Tab::Receiver, text::text().receiver),
        )
        .on_disabled_hover_text(text::text().needs_receiver);
    let motors = ui.add_enabled(
        tabs.is_some_and(Tabs::has_motors),
        button(Tab::Motors, text::text().motors),
    );
    let pid = ui
        .add_enabled(
            tabs.is_some_and(|t| t.pid.is_some()),
            button(Tab::Pid, text::text().pid_tuning),
        )
        .on_disabled_hover_text(text::text().needs_pid);
    let rates = ui
        .add_enabled(
            tabs.is_some_and(|t| t.rates.is_some()),
            button(Tab::Rates, text::text().rates),
        )
        .on_disabled_hover_text(text::text().needs_rates);
    [
        (setup, Tab::Setup),
        (sensors, Tab::Sensors),
        (receiver, Tab::Receiver),
        (motors, Tab::Motors),
        (pid, Tab::Pid),
        (rates, Tab::Rates),
    ]
    .into_iter()
    .find_map(|(response, tab)| response.clicked().then_some(tab))
}

impl Tabs {
    pub fn erased(&self) -> bool {
        self.erase == setup::Erase::Erased
    }

    pub fn has_motors(&self) -> bool {
        self.motors.is_some()
    }
    pub fn has_receiver(&self) -> bool {
        self.receiver.is_some()
    }

    pub fn select(&mut self, tab: Tab, link: &Link) {
        if self.selected == tab {
            return;
        }
        if self.selected == Tab::Motors
            && let Some(motors) = &mut self.motors
        {
            motors.stop(link);
        }
        self.selected = tab;
    }

    pub fn available(&mut self, topic: Topic) {
        match topic {
            Topic::Receiver => {
                self.receiver.get_or_insert_default();
            }
            Topic::Imu => {
                self.sensors.get_or_insert_default();
            }
        }
    }

    pub fn sample(&mut self, at: std::time::Instant, data: Telemetry) {
        match data {
            Telemetry::Imu { imu, inputs } if self.selected == Tab::Setup => {
                self.orientation.sample(at, imu, inputs)
            }
            Telemetry::Imu { imu, .. } if self.selected == Tab::Sensors => {
                if let Some(sensors) = &mut self.sensors {
                    sensors.sample(at, imu);
                }
            }
            Telemetry::Receiver(frame) if self.selected == Tab::Receiver => {
                if let Some(receiver) = &mut self.receiver {
                    receiver.sample(at, frame);
                }
            }
            _ => {}
        }
    }

    pub fn reply(&mut self, reply: SettingsReply) {
        match reply {
            SettingsReply::Layout(layout) => {
                self.motors
                    .get_or_insert_with(|| Motors::from_saved(layout));
            }
            SettingsReply::Tuning(tuning) => {
                self.pid
                    .get_or_insert_with(|| pid::Editor::from_saved(tuning));
            }
            SettingsReply::Rates(rates) => {
                self.rates
                    .get_or_insert_with(|| rates::Editor::from_saved(rates));
            }
            SettingsReply::Edited { id, outcome } => {
                self.erase.edited(id, outcome);
                if let Some(motors) = &mut self.motors {
                    motors.edited(id, outcome);
                }
                if let Some(pid) = &mut self.pid {
                    pid.edited(id, outcome);
                }
                if let Some(rates) = &mut self.rates {
                    rates.edited(id, outcome);
                }
            }
        }
    }

    pub fn show(&mut self, ui: &mut Ui, link: &Link, board: &Board, port: &str) {
        match self.selected {
            Tab::Setup => {
                ui.horizontal_wrapped(|ui| {
                    ui.heading(text::text().setup);
                    if self.sensors.is_some() {
                        ui.weak(text::text().setup_rate);
                    }
                    if self.has_motors() {
                        self.erase.show(ui, link, board);
                    }
                });
                if self.sensors.is_some() {
                    self.orientation.show(ui, link, board, port);
                } else {
                    setup::show(ui, board, port);
                }
            }
            Tab::Sensors => {
                if let Some(sensors) = &mut self.sensors {
                    sensors.show(ui, link);
                }
            }
            Tab::Receiver => {
                if let Some(receiver) = &mut self.receiver {
                    receiver.show(ui, link);
                }
            }
            Tab::Pid => {
                if let Some(pid) = &mut self.pid {
                    pid.render(ui, link, board);
                }
            }
            Tab::Rates => {
                if let Some(rates) = &mut self.rates {
                    rates.render(ui, link, board);
                }
            }
            Tab::Motors => {
                if let Some(motors) = &mut self.motors {
                    motors.render(ui, link, board);
                }
            }
        }
    }
}
