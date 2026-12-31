//! board settings stored in alternating flash sectors

use protocol::{Layout, Rates, Tuning};

pub const RECORD_SIZE: usize = 64;
const VERSION: u8 = 1;

// these ids are stored in flash
#[derive(Clone, Copy)]
#[repr(u8)]
pub enum Target {
    MiniZero = 1,
    LibreFc = 2,
}

impl Target {
    pub fn lanes(self) -> Layout {
        match self {
            Self::MiniZero => Layout::MINI,
            Self::LibreFc => Layout::LIBRE,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Record {
    pub generation: u32,
    pub layout: Layout,
    pub tuning: Tuning,
    pub rates: Rates,
}

// crc-16/ccitt-false
fn crc16(data: &[u8]) -> [u8; 2] {
    let mut crc = 0xffffu16;
    for &byte in data {
        crc ^= u16::from(byte) << 8;
        for _ in 0..8 {
            crc = if crc & 0x8000 != 0 {
                (crc << 1) ^ 0x1021
            } else {
                crc << 1
            };
        }
    }
    crc.to_le_bytes()
}

impl Record {
    pub fn defaults(board: Target) -> Self {
        Self {
            generation: 0,
            layout: board.lanes(),
            tuning: Tuning::default(),
            rates: Rates::default(),
        }
    }

    fn valid(self) -> bool {
        self.layout.valid() && self.tuning.valid() && self.rates.valid()
    }

    pub fn bytes(self, board: Target) -> Option<[u8; RECORD_SIZE]> {
        if !self.valid() {
            return None;
        }
        // protect the header and unused bytes too
        let mut bytes = [0; RECORD_SIZE];
        let [data @ .., lo, hi] = &mut bytes;
        let [l, f, version, id, payload @ ..] = data;
        [*l, *f, *version, *id] = [b'L', b'F', VERSION, board as u8];
        postcard::to_slice(
            &(self.generation, self.layout, self.tuning, self.rates),
            payload,
        )
        .ok()?;
        [*lo, *hi] = crc16(data);
        Some(bytes)
    }

    pub fn decode(bytes: [u8; RECORD_SIZE], board: Target) -> Option<Self> {
        let [data @ .., lo, hi] = &bytes;
        let [b'L', b'F', VERSION, id, payload @ ..] = data else {
            return None;
        };
        if *id != board as u8 || crc16(data) != [*lo, *hi] {
            return None;
        }
        let (generation, layout, tuning, rates) = postcard::from_bytes(payload).ok()?;
        let record = Self {
            generation,
            layout,
            tuning,
            rates,
        };
        record.valid().then_some(record)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use protocol::Pad;

    const BOARD: Target = Target::LibreFc;

    #[test]
    fn only_v1_records_are_accepted_even_with_a_valid_crc() {
        let record = Record::defaults(BOARD);
        let mut bytes = record.bytes(BOARD).unwrap();
        assert_eq!(&bytes[..4], &[b'L', b'F', 1, BOARD as u8]);
        assert_eq!(Record::decode(bytes, BOARD), Some(record));
        bytes[2] = 2;
        let [data @ .., lo, hi] = &mut bytes;
        [*lo, *hi] = super::crc16(data);
        assert_eq!(Record::decode(bytes, BOARD), None);
    }

    #[test]
    fn rates_edits_preserve_custom_motor_order_and_pid_gains() {
        let mut record = Record::defaults(BOARD);
        record.layout = Layout {
            pads: [Pad::Four, Pad::One, Pad::Two, Pad::Three],
            props_out: true,
        };
        record.tuning.roll.kp_milli = 123;
        let mut edited = Record::decode(record.bytes(BOARD).unwrap(), BOARD).unwrap();
        edited.rates.pitch.expo_pct = 45;
        edited.rates.roll.max_dps = 800;
        edited.rates.throttle_pct = 65;
        edited.generation += 1;
        let saved = Record::decode(edited.bytes(BOARD).unwrap(), BOARD).unwrap();
        assert_eq!(saved.layout, record.layout);
        assert_eq!(saved.tuning, record.tuning);
        assert_eq!(saved, edited);
    }

    #[test]
    fn corrupt_or_foreign_records_are_ignored() {
        let mut r = Record::defaults(BOARD);
        r.generation = u32::MAX;
        r.layout.props_out = true;
        r.tuning.pitch.ki_milli = 2345;
        r.rates.throttle_pct = 60;
        let bytes = r.bytes(BOARD).unwrap();
        assert_eq!(Record::decode(bytes, BOARD), Some(r));
        assert_eq!(Record::decode(bytes, Target::MiniZero), None);
        assert_eq!(Record::decode([255; RECORD_SIZE], BOARD), None);
        for i in 0..RECORD_SIZE {
            for bit in 0..8 {
                let mut corrupt = bytes;
                corrupt[i] ^= 1 << bit;
                assert_eq!(Record::decode(corrupt, BOARD), None);
            }
            let mut interrupted = bytes;
            interrupted[i..].fill(0xff);
            if interrupted != bytes {
                assert_eq!(Record::decode(interrupted, BOARD), None);
            }
        }
    }

    fn assert_invalid_record(r: Record) {
        assert_eq!(r.bytes(BOARD), None);
        // bypass the encoder's validation to exercise the decoder with a correct crc
        let mut bytes = Record::defaults(BOARD).bytes(BOARD).unwrap();
        let [data @ .., lo, hi] = &mut bytes;
        let [_, _, _, _, payload @ ..] = data;
        payload.fill(0);
        postcard::to_slice(&(r.generation, r.layout, r.tuning, r.rates), payload).unwrap();
        [*lo, *hi] = super::crc16(data);
        assert_eq!(Record::decode(bytes, BOARD), None);
    }

    #[test]
    fn valid_crc_cannot_authorize_invalid_settings() {
        let mut bad_layout = Record::defaults(BOARD);
        bad_layout.layout.pads = [Pad::One; 4];
        assert_invalid_record(bad_layout);

        let mut gains = Record::defaults(BOARD);
        gains.tuning.pitch.ki_milli = u16::MAX;
        assert_invalid_record(gains);

        let mut rates = Record::defaults(BOARD);
        rates.rates.throttle_pct = 101;
        assert_invalid_record(rates);
    }

    #[test]
    fn largest_valid_settings_fit() {
        let mut r = Record::defaults(BOARD);
        r.generation = u32::MAX;
        let gains = protocol::Gains {
            kp_milli: 300,
            ki_milli: 5000,
            kd_micro: 10000,
            limit_milli: 500,
        };
        r.tuning = Tuning {
            roll: gains,
            pitch: gains,
            yaw: gains,
            level_centi: 1000,
            tilt_deg: 60,
        };
        r.rates.roll = protocol::ActualRates {
            center_dps: 2000,
            max_dps: 2000,
            expo_pct: 100,
        };
        r.rates.pitch = r.rates.roll;
        let bytes = r.bytes(BOARD).unwrap();
        assert_eq!(Record::decode(bytes, BOARD), Some(r));
    }
}
