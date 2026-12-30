//! motor layout records shared by both boards

use protocol::{Layout, Pad};

pub const RECORD_SIZE: usize = 16;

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
}

impl Record {
    pub fn bytes(self, board: Target) -> [u8; RECORD_SIZE] {
        let [a, b, c, d] = self.layout.pads.map(Pad::number);
        let [g, h, i, j] = self.generation.to_le_bytes();
        let mut bytes = [
            b'L',
            b'F',
            1,
            board as u8,
            g,
            h,
            i,
            j,
            a,
            b,
            c,
            d,
            u8::from(self.layout.props_out),
            0,
            0,
            0,
        ];
        let [data @ .., lo, hi] = &mut bytes;
        let mut crc = 0xffffu16;
        for &byte in data.iter() {
            crc ^= u16::from(byte) << 8;
            for _ in 0..8 {
                crc = if crc & 0x8000 != 0 {
                    (crc << 1) ^ 0x1021
                } else {
                    crc << 1
                };
            }
        }
        [*lo, *hi] = crc.to_le_bytes();
        bytes
    }

    pub fn decode(bytes: [u8; RECORD_SIZE], board: Target) -> Option<Self> {
        let [_, _, _, _, g, h, i, j, a, b, c, d, props, ..] = bytes;
        let pad = |n| Pad::ALL.into_iter().find(|p| p.number() == n);
        let record = Self {
            generation: u32::from_le_bytes([g, h, i, j]),
            layout: Layout {
                pads: [pad(a)?, pad(b)?, pad(c)?, pad(d)?],
                props_out: props == 1,
            },
        };
        (record.layout.valid() && record.bytes(board) == bytes).then_some(record)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_original_libre_fc_layout() {
        // v1, libre fc, generation 64, pads 2 1 4 3, props in, crc
        let bytes = [b'L', b'F', 1, 2, 64, 0, 0, 0, 2, 1, 4, 3, 0, 0, 0xcc, 0x22];
        let record = Record {
            generation: 64,
            layout: Layout::LIBRE,
        };
        assert_eq!(Record::decode(bytes, Target::LibreFc), Some(record));
        assert_eq!(record.bytes(Target::LibreFc), bytes);
    }

    #[test]
    fn corrupt_or_foreign_records_are_ignored() {
        let r = Record {
            generation: 64,
            layout: Layout::LIBRE,
        };
        assert_eq!(
            Record::decode(r.bytes(Target::MiniZero), Target::MiniZero),
            Some(r)
        );
        assert_eq!(
            Record::decode(r.bytes(Target::MiniZero), Target::LibreFc),
            None
        );
        assert_eq!(Record::decode([255; RECORD_SIZE], Target::MiniZero), None);
        for i in 0..RECORD_SIZE {
            let mut bytes = r.bytes(Target::MiniZero);
            bytes[i] ^= 1;
            assert_eq!(Record::decode(bytes, Target::MiniZero), None);
        }
    }
}
