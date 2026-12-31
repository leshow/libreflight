//! messages between the flight controller and the configurator, sent over usb serial.
//! each one is postcard encoded, then cobs framed so it ends in a zero byte
#![no_std]

use postcard::accumulator::{CobsAccumulator, FeedResult};
use serde::{Deserialize, Serialize};

/// usb message format, independent of the flash record version
pub const VERSION: u8 = 1;

/// largest encoded message, including framing
pub const MAX_FRAME: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Pad {
    One,
    Two,
    Three,
    Four,
}

impl Pad {
    pub const ALL: [Self; 4] = [Self::One, Self::Two, Self::Three, Self::Four];

    pub fn number(self) -> u8 {
        self as u8 + 1
    }
}

// fixed point keeps edits exact and excludes nan and infinity
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Gains {
    pub kp_milli: u16,
    pub ki_milli: u16,
    pub kd_micro: u16,
    pub limit_milli: u16,
}

impl Gains {
    pub const KP: core::ops::RangeInclusive<u16> = 1..=300;
    pub const KI: core::ops::RangeInclusive<u16> = 0..=5000;
    pub const KD: core::ops::RangeInclusive<u16> = 0..=10000;
    pub const LIMIT: core::ops::RangeInclusive<u16> = 0..=500;

    fn valid(self) -> bool {
        Self::KP.contains(&self.kp_milli)
            && Self::KI.contains(&self.ki_milli)
            && Self::KD.contains(&self.kd_micro)
            && Self::LIMIT.contains(&self.limit_milli)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tuning {
    pub roll: Gains,
    pub pitch: Gains,
    pub yaw: Gains,
    pub level_centi: u16,
    pub tilt_deg: u8,
}

impl Default for Tuning {
    fn default() -> Self {
        let roll = Gains {
            kp_milli: 80,
            ki_milli: 1120,
            kd_micro: 1000,
            limit_milli: 300,
        };
        Self {
            roll,
            pitch: Gains {
                ki_milli: 1180,
                ..roll
            },
            yaw: Gains {
                kp_milli: 100,
                ki_milli: 60,
                kd_micro: 0,
                limit_milli: 18,
            },
            level_centi: 300,
            tilt_deg: 25,
        }
    }
}

impl Tuning {
    pub const LEVEL: core::ops::RangeInclusive<u16> = 10..=1000;
    pub const TILT: core::ops::RangeInclusive<u8> = 1..=60;

    pub fn valid(self) -> bool {
        self.roll.valid()
            && self.pitch.valid()
            && self.yaw.valid()
            && Self::LEVEL.contains(&self.level_centi)
            && Self::TILT.contains(&self.tilt_deg)
    }

    pub fn level_gain(self) -> f32 {
        f32::from(self.level_centi) / 100.0
    }
}

/// actual rates for one acro axis, in degrees per second
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActualRates {
    pub center_dps: u16,
    pub max_dps: u16,
    pub expo_pct: u8,
}

impl Default for ActualRates {
    fn default() -> Self {
        Self {
            center_dps: 70,
            max_dps: 670,
            expo_pct: 0,
        }
    }
}

impl ActualRates {
    // the icm42688 runs at +/-2000 deg/s
    pub const MAX: core::ops::RangeInclusive<u16> = 1..=2000;

    fn valid(self) -> bool {
        Self::MAX.contains(&self.max_dps) && self.center_dps <= self.max_dps && self.expo_pct <= 100
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rates {
    pub roll: ActualRates,
    pub pitch: ActualRates,
    pub throttle_pct: u8,
}

impl Default for Rates {
    fn default() -> Self {
        Self {
            roll: ActualRates::default(),
            pitch: ActualRates::default(),
            throttle_pct: 100,
        }
    }
}

impl Rates {
    pub fn valid(self) -> bool {
        self.roll.valid() && self.pitch.valid() && self.throttle_pct <= 100
    }

    // the board can enforce a lower ceiling for testing
    pub fn throttle_limit(self, firmware_cap: u8) -> u8 {
        self.throttle_pct.min(firmware_cap)
    }
}

/// physical pads in front left, front right, rear left, rear right order
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Layout {
    pub pads: [Pad; 4],
    pub props_out: bool,
}

impl Layout {
    pub const MINI: Self = Self {
        pads: Pad::ALL,
        props_out: false,
    };
    pub const LIBRE: Self = Self {
        pads: [Pad::Two, Pad::One, Pad::Four, Pad::Three],
        props_out: false,
    };

    pub fn valid(self) -> bool {
        Pad::ALL.iter().all(|pad| self.pads.contains(pad))
    }

    pub fn assign(&mut self, previous: Pad, next: Pad) {
        for pad in &mut self.pads {
            if *pad == previous {
                *pad = next;
            } else if *pad == next {
                *pad = previous;
            }
        }
    }

    /// route mixer outputs into the fixed pio lane order
    pub fn route<T: Copy + Default>(self, lanes: Self, values: [T; 4]) -> [T; 4] {
        lanes.pads.map(|pad| {
            self.pads
                .into_iter()
                .zip(values)
                .find_map(|(p, v)| (p == pad).then_some(v))
                .unwrap_or_default()
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Spin {
    Stop,
    Hold { pad: Pad, press: u32 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Direction {
    Normal,
    Reversed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Edit {
    SetDirection { pad: Pad, direction: Direction },
    SaveDirection(Pad),
    SaveLayout(Layout),
    SaveTuning(Tuning),
    SaveRates(Rates),
    EraseSettings,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Outcome {
    Rejected,
    SentToEsc,
    LayoutSaved,
    StorageError,
    TuningSaved,
    RatesSaved,
    SettingsErased,
}

/// a receiver frame this old no longer counts as control input
pub const RX_TIMEOUT_MS: u64 = 500;

/// live data offered by the board in config mode
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Topic {
    Receiver,
    Imu,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Switch {
    Low,
    Mid,
    High,
}

/// normalized aetr inputs in thousandths, throttle is unsigned
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReceiverSample {
    pub age_ms: u32,
    pub roll: i16,
    pub pitch: i16,
    pub throttle: u16,
    pub yaw: i16,
    pub arm_switch: bool,
    pub sb: Switch,
    pub sc: Switch,
    pub sd: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImuSample {
    /// normalized w, x, y, z scaled by i16::MAX
    pub attitude: [i16; 4],
    pub gyro_decidps: [i16; 3],
    pub accel_mg: [i16; 3],
    pub bias_mdps: [i16; 3],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Imu {
    Missing,
    Calibrating,
    Starting,
    Fault,
    Live(ImuSample),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArmInputs {
    pub age_ms: u32,
    pub arm_switch: bool,
    pub low_throttle: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Telemetry {
    /// none until the first valid crsf frame
    Receiver(Option<ReceiverSample>),
    Imu {
        imu: Imu,
        inputs: Option<ArmInputs>,
    },
}

/// Sent by the configurator
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ToFc {
    /// ask who's there
    Hello,
    /// go into config mode, or stay in it. the board leaves if this stops coming
    Config,
    /// done, reboot into flight mode
    Reboot,
    GetLayout,
    Spin(Spin),
    Edit {
        id: u32,
        edit: Edit,
    },
    Read(Topic),
}

/// Sent by the flight controller
// keep hello first and the version at the start of its payload
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ToHost<'a> {
    /// answer to [`ToFc::Hello`]
    Hello {
        msgv: u8,
        board: &'a str,
        firmware: &'a str,
        can_save: bool,
        throttle_cap: u8,
    },
    /// answer to [`ToFc::Config`], we're in config mode
    Config,
    /// answer to [`ToFc::Config`], can't go into config mode right now. armed or still starting
    Busy,
    Layout(Layout),
    Edited {
        id: u32,
        outcome: Outcome,
    },
    Available(Topic),
    Telemetry(Telemetry),
    Tuning(Tuning),
    Rates(Rates),
}

/// Encodes a message into `buf`, none if it doesn't fit
pub fn encode<'b, T: Serialize>(msg: &T, buf: &'b mut [u8]) -> Option<&'b [u8]> {
    postcard::to_slice_cobs(msg, buf).ok().map(|b| &*b)
}

/// Bytes that didn't decode into a message
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BadFrame;

/// Turns a stream of bytes back into messages
#[derive(Default)]
pub struct Decoder(CobsAccumulator<MAX_FRAME>);

impl Decoder {
    /// Takes bytes off the front of `input` and returns the next message, or none once it needs
    /// more bytes. Call it until it returns none, `input` can hold several messages
    ///
    /// ```
    /// use protocol::{Decoder, MAX_FRAME, ToFc};
    ///
    /// let mut buf = [0; MAX_FRAME];
    /// let mut input = protocol::encode(&ToFc::Hello, &mut buf).unwrap();
    /// let mut decoder = Decoder::default();
    /// while let Some(msg) = decoder.decode(&mut input) {
    ///     assert_eq!(msg, Ok(ToFc::Hello));
    /// }
    /// ```
    pub fn decode<'a, T: Deserialize<'a>>(
        &'a mut self,
        input: &mut &[u8],
    ) -> Option<Result<T, BadFrame>> {
        let (msg, rest) = match self.0.feed_ref(input) {
            FeedResult::Consumed => (None, &[][..]),
            FeedResult::Success { data, remaining } => (Some(Ok(data)), remaining),
            FeedResult::DeserError(rest) | FeedResult::OverFull(rest) => {
                (Some(Err(BadFrame)), rest)
            }
        };
        *input = rest;
        msg
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIRST: ToHost = ToHost::Hello {
        msgv: VERSION,
        board: "libre_fc",
        firmware: "0.1.0",
        can_save: true,
        throttle_cap: 100,
    };
    const SECOND: ToHost = ToHost::Hello {
        msgv: 0,
        board: "mini_zero",
        firmware: "",
        can_save: false,
        throttle_cap: 65,
    };

    // both messages back to back, returns the length
    fn stream(out: &mut [u8]) -> usize {
        let first = super::encode(&FIRST, out).unwrap().len();
        first + super::encode(&SECOND, &mut out[first..]).unwrap().len()
    }

    #[test]
    fn decodes_any_chunk_size() {
        let mut buf = [0; 2 * MAX_FRAME];
        let len = stream(&mut buf);
        for size in 1..=len {
            let mut decoder = Decoder::default();
            let mut seen = 0;
            for mut chunk in buf[..len].chunks(size) {
                while let Some(msg) = decoder.decode(&mut chunk) {
                    assert_eq!(msg, Ok([FIRST, SECOND][seen]));
                    seen += 1;
                }
            }
            assert_eq!(seen, 2, "chunk size {size}");
        }
    }

    #[test]
    fn handshake_and_layout_fit_one_usb_packet() {
        let mut buf = [0; MAX_FRAME];
        for msg in [FIRST, SECOND, ToHost::Layout(Layout::LIBRE)] {
            let mut frame = super::encode(&msg, &mut buf).unwrap();
            assert!(frame.len() < MAX_FRAME);
            assert_eq!(Decoder::default().decode(&mut frame), Some(Ok(msg)));
        }
    }

    #[test]
    fn telemetry_fits_one_usb_packet() {
        let mut buf = [0; MAX_FRAME];
        for topic in [Topic::Receiver, Topic::Imu] {
            let request = ToFc::Read(topic);
            let mut bytes = super::encode(&request, &mut buf).unwrap();
            assert_eq!(Decoder::default().decode(&mut bytes), Some(Ok(request)));
        }
        for msg in [
            ToHost::Available(Topic::Receiver),
            ToHost::Available(Topic::Imu),
            ToHost::Telemetry(Telemetry::Imu {
                imu: Imu::Missing,
                inputs: None,
            }),
            ToHost::Telemetry(Telemetry::Imu {
                imu: Imu::Live(ImuSample {
                    attitude: [i16::MIN; 4],
                    gyro_decidps: [i16::MAX; 3],
                    accel_mg: [i16::MIN; 3],
                    bias_mdps: [i16::MAX; 3],
                }),
                inputs: Some(ArmInputs {
                    age_ms: u32::MAX,
                    arm_switch: true,
                    low_throttle: false,
                }),
            }),
            ToHost::Telemetry(Telemetry::Receiver(None)),
            ToHost::Telemetry(Telemetry::Receiver(Some(ReceiverSample {
                age_ms: u32::MAX,
                roll: i16::MIN,
                pitch: i16::MAX,
                throttle: u16::MAX,
                yaw: i16::MIN,
                arm_switch: true,
                sb: Switch::High,
                sc: Switch::Mid,
                sd: false,
            }))),
        ] {
            let mut bytes = super::encode(&msg, &mut buf).unwrap();
            assert!(bytes.len() < MAX_FRAME);
            assert_eq!(Decoder::default().decode(&mut bytes), Some(Ok(msg)));
        }
    }

    #[test]
    fn recovers_after_junk() {
        let mut buf = [0; 2 * MAX_FRAME];
        let len = stream(&mut buf);
        // nothing at all, some that fits in the buffer and some that doesn't
        for junk in [&[][..], &[7; 3], &[7; MAX_FRAME + 10]] {
            let mut decoder = Decoder::default();
            for mut input in [junk, &[0]] {
                while let Some(msg) = decoder.decode::<ToHost>(&mut input) {
                    assert_eq!(msg, Err(BadFrame));
                }
            }
            assert_eq!(decoder.decode(&mut &buf[..len]), Some(Ok(FIRST)));
        }
    }
}

#[cfg(test)]
mod motor_tests {
    use super::*;

    #[test]
    fn physical_pads_are_independent_of_lane_order() {
        for lanes in [Layout::MINI, Layout::LIBRE] {
            assert_eq!(lanes.route(lanes, [1, 2, 3, 4]), [1, 2, 3, 4]);
            for a in Pad::ALL {
                for b in Pad::ALL {
                    let mut layout = lanes;
                    layout.assign(a, b);
                    assert!(layout.valid());
                    assert_eq!(
                        layout.route(lanes, layout.pads.map(Pad::number)),
                        lanes.pads.map(Pad::number)
                    );
                }
            }
        }
        assert!(
            !Layout {
                pads: [Pad::One; 4],
                props_out: false
            }
            .valid()
        );
    }

    #[test]
    fn old_requests_keep_their_wire_values() {
        let mut buf = [0; MAX_FRAME];
        for (msg, tag) in [(ToFc::Hello, 0), (ToFc::Config, 1), (ToFc::Reboot, 2)] {
            assert_eq!(postcard::to_slice(&msg, &mut buf).unwrap(), &[tag]);
        }
        for msg in [
            ToFc::GetLayout,
            ToFc::Edit {
                id: u32::MAX,
                edit: Edit::EraseSettings,
            },
            ToFc::Spin(Spin::Hold {
                pad: Pad::Two,
                press: u32::MAX,
            }),
            ToFc::Spin(Spin::Stop),
            ToFc::Edit {
                id: u32::MAX,
                edit: Edit::SaveLayout(Layout::LIBRE),
            },
        ] {
            let mut input = super::encode(&msg, &mut buf).unwrap();
            assert_eq!(Decoder::default().decode(&mut input), Some(Ok(msg)));
        }
    }

    #[test]
    fn tuning_bounds_cover_all_axes_and_level_settings() {
        let mut t = Tuning::default();
        assert!(t.valid());
        t.roll.kp_milli = 0;
        assert!(!t.valid());
        t.roll = Tuning::default().roll;
        t.pitch.ki_milli = 5001;
        assert!(!t.valid());
        t.pitch = Tuning::default().pitch;
        t.yaw.kd_micro = 10001;
        assert!(!t.valid());
        t.yaw = Tuning::default().yaw;
        t.yaw.limit_milli = 501;
        assert!(!t.valid());
        t.yaw = Tuning::default().yaw;
        t.level_centi = 0;
        assert!(!t.valid());
        t.level_centi = 300;
        t.tilt_deg = 61;
        assert!(!t.valid());
    }

    #[test]
    fn tuning_fits_even_the_longest_postcard_integers() {
        let axis = Gains {
            kp_milli: u16::MAX,
            ki_milli: u16::MAX,
            kd_micro: u16::MAX,
            limit_milli: u16::MAX,
        };
        let tuning = Tuning {
            roll: axis,
            pitch: axis,
            yaw: axis,
            level_centi: u16::MAX,
            tilt_deg: u8::MAX,
        };
        let edit = ToFc::Edit {
            id: u32::MAX,
            edit: Edit::SaveTuning(tuning),
        };
        let reply = ToHost::Tuning(tuning);
        let mut buf = [0; MAX_FRAME];
        let mut decoder = Decoder::default();
        let mut frame = super::encode(&edit, &mut buf).unwrap();
        assert_eq!(frame.len(), 49);
        assert_eq!(decoder.decode::<ToFc>(&mut frame), Some(Ok(edit)));
        let mut frame = super::encode(&reply, &mut buf).unwrap();
        assert_eq!(frame.len(), 43);
        assert_eq!(decoder.decode::<ToHost>(&mut frame), Some(Ok(reply)));
    }

    #[test]
    fn rates_reject_invalid_axes_and_percentages() {
        let mut r = Rates::default();
        assert!(r.valid());
        for axis in [
            ActualRates {
                center_dps: 0,
                max_dps: 0,
                expo_pct: 0,
            },
            ActualRates {
                max_dps: 2001,
                ..r.roll
            },
            ActualRates {
                center_dps: 671,
                ..r.roll
            },
            ActualRates {
                expo_pct: 101,
                ..r.roll
            },
        ] {
            assert!(!Rates { roll: axis, ..r }.valid());
            assert!(!Rates { pitch: axis, ..r }.valid());
        }
        r.throttle_pct = 101;
        assert!(!r.valid());
    }

    #[test]
    fn throttle_uses_the_lower_limit_without_compounding() {
        for (saved, cap, expected) in [
            (100, 100, 100),
            (60, 80, 60),
            (80, 60, 60),
            (0, 100, 0),
            (100, 0, 0),
        ] {
            let rates = Rates {
                throttle_pct: saved,
                ..Rates::default()
            };
            assert!(rates.valid());
            assert_eq!(rates.throttle_limit(cap), expected);
        }
    }

    #[test]
    fn rates_fit_even_with_max_length_integers() {
        let axis = ActualRates {
            center_dps: u16::MAX,
            max_dps: u16::MAX,
            expo_pct: u8::MAX,
        };
        let rates = Rates {
            roll: axis,
            pitch: axis,
            throttle_pct: u8::MAX,
        };
        let edit = ToFc::Edit {
            id: u32::MAX,
            edit: Edit::SaveRates(rates),
        };
        let reply = ToHost::Rates(rates);
        let mut buf = [0; MAX_FRAME];
        let mut decoder = Decoder::default();
        let mut frame = super::encode(&edit, &mut buf).unwrap();
        assert_eq!(frame.len(), 24);
        assert_eq!(decoder.decode::<ToFc>(&mut frame), Some(Ok(edit)));
        let mut frame = super::encode(&reply, &mut buf).unwrap();
        assert_eq!(frame.len(), 18);
        assert_eq!(decoder.decode::<ToHost>(&mut frame), Some(Ok(reply)));
    }
}
