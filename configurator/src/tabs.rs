//! connected views, enabled as the board announces them

pub mod motors;
mod orientation;
mod pid;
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
}

#[derive(Default)]
pub struct Tabs {
    selected: Tab,
    sensors: Option<sensors::Sensors>,
    orientation: orientation::Orientation,
    receiver: Option<Receiver>,
    motors: Option<Motors>,
    pid: Option<pid::Editor>,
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
    [
        (setup, Tab::Setup),
        (sensors, Tab::Sensors),
        (receiver, Tab::Receiver),
        (motors, Tab::Motors),
        (pid, Tab::Pid),
    ]
    .into_iter()
    .find_map(|(response, tab)| response.clicked().then_some(tab))
}

impl Tabs {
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

    pub fn tuning(&mut self, tuning: protocol::Tuning, can_save: bool) {
        self.pid
            .get_or_insert_with(|| pid::Editor::new(tuning, can_save));
    }

    pub fn reply(&mut self, reply: SettingsReply) {
        match reply {
            SettingsReply::Layout { layout, can_save } => {
                self.motors = Some(Motors::new(layout, can_save))
            }
            SettingsReply::Edited { id, outcome } => {
                if let Some(motors) = &mut self.motors {
                    motors.edited(id, outcome);
                }
                if let Some(pid) = &mut self.pid {
                    pid.edited(id, outcome);
                }
            }
        }
    }

    pub fn show(&mut self, ui: &mut Ui, link: &Link, board: &Board, port: &str) {
        match self.selected {
            Tab::Setup if self.sensors.is_some() => self.orientation.show(ui, link, board, port),
            Tab::Setup => setup::show(ui, board, port),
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
                    pid.show(ui, link);
                }
            }
            Tab::Motors => {
                if let Some(motors) = &mut self.motors {
                    motors.show(ui, link);
                }
            }
        }
    }
}
