//! motor setup rules shared by the board and host tests

use protocol::{Pad, Spin};

const SILENCE_MS: u64 = 200;
const MAX_SPIN_MS: u64 = 2000;
const COAST_MS: u64 = 1000;

#[derive(Default)]
pub struct Control {
    last_press: Option<u32>,
    active: Option<Run>,
    last_spin: u64,
}

struct Run {
    pad: Pad,
    start: u64,
    last_message: u64,
}

impl Control {
    pub fn active_pad(&mut self, now: u64, request: Option<(Spin, u64)>) -> Option<Pad> {
        if self.active.as_ref().is_some_and(|run| {
            now.saturating_sub(run.last_message) >= SILENCE_MS
                || now.saturating_sub(run.start) >= MAX_SPIN_MS
        }) {
            self.active = None;
        }
        if let Some((command, received)) = request {
            self.receive(command, received, now);
        }
        let run = self.active.as_ref()?;
        self.last_spin = now;
        Some(run.pad)
    }

    fn receive(&mut self, command: Spin, received: u64, now: u64) {
        let Spin::Hold { pad, press } = command else {
            self.active = None;
            return;
        };

        // a stopped press can't restart the motor
        let new_press = self.last_press.is_none_or(|prev| press > prev);
        let same_press = self.last_press == Some(press);
        if new_press {
            self.last_press = Some(press);
        }
        self.active = match self.active.take() {
            _ if now.saturating_sub(received) >= SILENCE_MS => None,
            None if new_press => Some(Run {
                pad,
                start: received,
                last_message: received,
            }),
            Some(run) if same_press && run.pad == pad => Some(Run {
                last_message: received,
                ..run
            }),
            _ => None,
        };
    }

    pub fn can_edit(&self, now: u64) -> bool {
        self.active.is_none() && now.saturating_sub(self.last_spin) >= COAST_MS
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn hold(t: u64, id: u32) -> Option<(Spin, u64)> {
        Some((
            Spin::Hold {
                pad: Pad::Two,
                press: id,
            },
            t,
        ))
    }
    #[test]
    fn dropped_or_expired_press_needs_release() {
        let mut c = Control::default();
        assert_eq!(c.active_pad(0, None), None);
        assert_eq!(c.active_pad(10, hold(10, 1)), Some(Pad::Two));
        assert_eq!(c.active_pad(210, hold(210, 1)), None);
        assert_eq!(c.active_pad(211, hold(211, 1)), None);
        assert_eq!(c.active_pad(300, hold(300, 2)), Some(Pad::Two));
        assert_eq!(c.active_pad(301, Some((Spin::Stop, 301))), None);
        assert_eq!(c.active_pad(302, hold(302, 2)), None);
        assert!(!c.can_edit(500));
        assert!(c.can_edit(1300));
        assert_eq!(c.active_pad(1400, hold(1000, 3)), None);
    }
    #[test]
    fn hard_limit_even_with_fresh_usb() {
        let mut c = Control::default();
        for t in (0..2000).step_by(50) {
            assert_eq!(c.active_pad(t, hold(t, 1)), Some(Pad::Two));
        }
        assert_eq!(c.active_pad(2000, hold(2000, 1)), None);
        assert_eq!(c.active_pad(2100, hold(2100, 1)), None);
        assert_eq!(c.active_pad(2200, hold(2200, 2)), Some(Pad::Two));
    }
    #[test]
    fn release_and_silence_both_require_a_new_press() {
        let mut c = Control::default();
        assert_eq!(c.active_pad(0, hold(0, 1)), Some(Pad::Two));
        assert_eq!(c.active_pad(40, hold(40, 1)), Some(Pad::Two));
        assert_eq!(c.active_pad(239, None), Some(Pad::Two));
        assert_eq!(c.active_pad(240, None), None);
        assert_eq!(c.active_pad(241, hold(241, 1)), None);
        assert_eq!(c.active_pad(250, hold(250, 2)), Some(Pad::Two));
        assert_eq!(c.active_pad(251, Some((Spin::Stop, 251))), None);
        assert_eq!(c.active_pad(252, hold(252, 2)), None);
        assert_eq!(c.active_pad(253, hold(253, 1)), None);
    }

    #[test]
    fn no_hold_no_motion_and_switching_during_a_press_stops() {
        let mut c = Control::default();
        assert_eq!(c.active_pad(3000, None), None);
        assert_eq!(c.active_pad(3010, hold(3010, 1)), Some(Pad::Two));
        assert_eq!(
            c.active_pad(
                3020,
                Some((
                    Spin::Hold {
                        pad: Pad::Three,
                        press: 1
                    },
                    3020
                ))
            ),
            None
        );
        assert_eq!(c.active_pad(3030, hold(3030, 1)), None);
        assert_eq!(c.active_pad(3100, hold(3100, 2)), Some(Pad::Two));
        assert_eq!(c.active_pad(3300, None), None);
    }
}
