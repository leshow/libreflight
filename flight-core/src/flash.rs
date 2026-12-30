//! board settings stored in alternating flash sectors

use protocol::{Layout, Pad, Tuning};

pub const RECORD_SIZE: usize = 64;
const VERSION: u8 = 2;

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
}

// crc-16/ccitt-false, same as the original layout record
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
        }
    }

    pub fn bytes(self, board: Target) -> Option<[u8; RECORD_SIZE]> {
        if !self.layout.valid() || !self.tuning.valid() {
            return None;
        }
        // protect the header and unused bytes too
        let mut bytes = [0; RECORD_SIZE];
        let [data @ .., lo, hi] = &mut bytes;
        let [l, f, version, id, payload @ ..] = data;
        [*l, *f, *version, *id] = [b'L', b'F', VERSION, board as u8];
        postcard::to_slice(&(self.generation, self.layout, self.tuning), payload).ok()?;
        [*lo, *hi] = crc16(data);
        Some(bytes)
    }

    pub fn decode(bytes: [u8; RECORD_SIZE], board: Target) -> Option<Self> {
        let [data @ .., lo, hi] = &bytes;
        let [b'L', b'F', version, id, payload @ ..] = data else {
            return None;
        };
        if *id != board as u8 {
            return None;
        }
        if *version == 1 {
            return Self::legacy(&bytes);
        }
        if *version != VERSION || crc16(data) != [*lo, *hi] {
            return None;
        }
        let (generation, layout, tuning) = postcard::from_bytes(payload).ok()?;
        let record = Self {
            generation,
            layout,
            tuning,
        };
        (record.layout.valid() && record.tuning.valid()).then_some(record)
    }

    // v1 used just the first 16 bytes and stored pad numbers starting at one
    fn legacy(bytes: &[u8; RECORD_SIZE]) -> Option<Self> {
        let (data, rest) = bytes.split_first_chunk::<14>()?;
        let [lo, hi, ..] = rest else { return None };
        if crc16(data) != [*lo, *hi] {
            return None;
        }
        let [_, _, _, _, g, h, i, j, a, b, c, d, props @ 0..=1, 0] = *data else {
            return None;
        };
        let pad = |n| Pad::ALL.into_iter().find(|p| p.number() == n);
        let layout = Layout {
            pads: [pad(a)?, pad(b)?, pad(c)?, pad(d)?],
            props_out: props == 1,
        };
        layout.valid().then_some(Self {
            generation: u32::from_le_bytes([g, h, i, j]),
            layout,
            tuning: Tuning::default(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BOARD: Target = Target::LibreFc;

    #[test]
    fn migrates_original_layout_only_after_validating_its_crc() {
        let mut bytes = [0xff; RECORD_SIZE];
        bytes[..16].copy_from_slice(&[b'L', b'F', 1, 2, 64, 0, 0, 0, 2, 1, 4, 3, 0, 0, 0xcc, 0x22]);
        let r = Record::decode(bytes, BOARD).unwrap();
        assert_eq!(
            r,
            Record {
                generation: 64,
                ..Record::defaults(BOARD)
            }
        );
        assert_eq!(Record::decode(r.bytes(BOARD).unwrap(), BOARD), Some(r));
        for i in 0..16 {
            let mut corrupt = bytes;
            corrupt[i] ^= 1;
            assert_eq!(Record::decode(corrupt, BOARD), None);
        }
    }

    #[test]
    fn custom_motor_order_survives_upgrade_and_pid_edits() {
        let mut bytes = [0xff; RECORD_SIZE];
        bytes[..14].copy_from_slice(&[b'L', b'F', 1, 2, 7, 0, 0, 0, 4, 1, 2, 3, 1, 0]);
        let checksum = super::crc16(&bytes[..14]);
        bytes[14..16].copy_from_slice(&checksum);
        let mut record = Record::decode(bytes, BOARD).unwrap();
        let layout = Layout {
            pads: [Pad::Four, Pad::One, Pad::Two, Pad::Three],
            props_out: true,
        };
        assert_eq!(record.layout, layout);
        assert_eq!(record.tuning, Tuning::default());
        record.tuning.roll.kp_milli = 123;
        record.generation += 1;
        let saved = Record::decode(record.bytes(BOARD).unwrap(), BOARD).unwrap();
        assert_eq!(saved.layout, layout);
        assert_eq!(saved.tuning.roll.kp_milli, 123);
    }

    #[test]
    fn corrupt_or_foreign_records_are_ignored() {
        let mut r = Record::defaults(BOARD);
        r.generation = u32::MAX;
        r.layout.props_out = true;
        r.tuning.pitch.ki_milli = 2345;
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

    #[test]
    fn valid_crc_cannot_authorize_invalid_gains_or_layout() {
        let mut r = Record::defaults(BOARD);
        let mut bytes = r.bytes(BOARD).unwrap();
        for invalid_layout in [false, true] {
            r = Record::defaults(BOARD);
            if invalid_layout {
                r.layout.pads = [Pad::One; 4];
            } else {
                r.tuning.pitch.ki_milli = u16::MAX;
            }
            assert!(r.bytes(BOARD).is_none());
            postcard::to_slice(&(r.generation, r.layout, r.tuning), &mut bytes[4..62]).unwrap();
            let [data @ .., lo, hi] = &mut bytes;
            [*lo, *hi] = super::crc16(data);
            assert_eq!(Record::decode(bytes, BOARD), None);
        }
    }
}
