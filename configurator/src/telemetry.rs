//! one request per display interval, only from the visible tab

use crate::{link::Link, text::text};
use eframe::egui::Ui;
use protocol::Topic;
use std::time::{Duration, Instant};

#[derive(Default)]
pub enum Playback {
    #[default]
    Start,
    Live(Instant),
    Paused(Instant),
}

impl Playback {
    pub fn paused(&self) -> bool {
        matches!(self, Self::Paused(_))
    }

    // freeze the time axis with the samples
    pub fn poll(&mut self, ui: &mut Ui, link: &Link, topic: Topic) -> Instant {
        let now = Instant::now();
        if ui
            .button(if self.paused() {
                text().resume
            } else {
                text().pause
            })
            .clicked()
        {
            *self = if self.paused() {
                Self::Start
            } else {
                Self::Paused(now)
            };
        }
        let period = match topic {
            Topic::Receiver => Duration::from_millis(40),
            Topic::Imu => Duration::from_millis(20),
        };
        self.request(ui, link, topic, period)
    }

    pub fn request(&mut self, ui: &Ui, link: &Link, topic: Topic, period: Duration) -> Instant {
        let now = Instant::now();
        match *self {
            Self::Paused(at) => at,
            Self::Live(last) if now.duration_since(last) < period => {
                ui.ctx()
                    .request_repaint_after(period - now.duration_since(last));
                now
            }
            _ => {
                link.read(topic);
                *self = Self::Live(now);
                ui.ctx().request_repaint_after(period);
                now
            }
        }
    }
}
