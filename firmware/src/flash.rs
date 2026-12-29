//! save the motor layout without erasing the last good copy

use protocol::{Layout, Pad};

#[cfg(target_os = "none")]
pub use rp2350::Flash;

#[cfg(target_os = "none")]
mod rp2350 {
    use super::{Layout, Record};
    use embassy_rp::{
        Peri,
        flash::{Blocking, ERASE_SIZE, Flash as Driver},
        peripherals::FLASH,
    };

    const SIZE: usize = 2 * 1024 * 1024;
    const FIRST: u32 = (SIZE - 2 * ERASE_SIZE) as u32;
    const SECOND: u32 = (SIZE - ERASE_SIZE) as u32;

    #[derive(Clone, Copy)]
    enum Target {
        MiniZero = 1,
        LibreFc = 2,
    }

    impl Target {
        fn lanes(self) -> Layout {
            match self {
                Self::MiniZero => Layout::MINI,
                Self::LibreFc => Layout::LIBRE,
            }
        }
    }

    pub struct Flash {
        driver: Driver<'static, FLASH, Blocking, SIZE>,
        target: Target,
        current: Record,
        next: u32,
    }

    impl Flash {
        pub fn mini_zero(flash: Peri<'static, FLASH>) -> Self {
            Self::open(flash, Target::MiniZero)
        }

        pub fn libre_fc(flash: Peri<'static, FLASH>) -> Self {
            Self::open(flash, Target::LibreFc)
        }

        fn open(flash: Peri<'static, FLASH>, target: Target) -> Self {
            let mut store = Self {
                driver: Driver::new_blocking(flash),
                target,
                current: Record {
                    generation: 0,
                    layout: target.lanes(),
                },
                next: FIRST,
            };
            if store.can_save() {
                for (offset, other) in [(FIRST, SECOND), (SECOND, FIRST)] {
                    if let Some(record) = store.read(offset)
                        && record.generation > store.current.generation
                    {
                        store.current = record;
                        store.next = other;
                    }
                }
            }
            store
        }

        pub(crate) fn lanes(&self) -> Layout {
            self.target.lanes()
        }

        pub(crate) fn layout(&self) -> Layout {
            self.current.layout
        }

        pub(crate) fn can_save(&self) -> bool {
            match self.target {
                Target::MiniZero => cfg!(feature = "mini_flash_2m"),
                Target::LibreFc => true,
            }
        }

        fn read(&mut self, offset: u32) -> Option<Record> {
            let mut bytes = [0; 16];
            self.driver.blocking_read(offset, &mut bytes).ok()?;
            Record::decode(bytes, self.target as u8)
        }

        pub(crate) fn save(&mut self, layout: Layout) -> bool {
            if !self.can_save() || !layout.valid() {
                return false;
            }
            if self.current.layout == layout {
                return true;
            }
            let Some(generation) = self.current.generation.checked_add(1) else {
                return false;
            };
            let record = Record { generation, layout };
            let offset = self.next;
            if self
                .driver
                .blocking_erase(offset, offset + ERASE_SIZE as u32)
                .is_err()
                || self
                    .driver
                    .blocking_write(offset, &record.bytes(self.target as u8))
                    .is_err()
                || self.read(offset) != Some(record)
            {
                return false;
            }
            self.next = if offset == FIRST { SECOND } else { FIRST };
            self.current = record;
            true
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Record {
    generation: u32,
    layout: Layout,
}

impl Record {
    fn bytes(self, board: u8) -> [u8; 16] {
        let [a, b, c, d] = self.layout.pads.map(Pad::number);
        let [g, h, i, j] = self.generation.to_le_bytes();
        let mut bytes = [
            b'L',
            b'F',
            1,
            board,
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

    fn decode(bytes: [u8; 16], board: u8) -> Option<Self> {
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
    fn corrupt_or_foreign_records_are_ignored() {
        let r = Record {
            generation: 64,
            layout: Layout::LIBRE,
        };
        assert_eq!(Record::decode(r.bytes(1), 1), Some(r));
        assert_eq!(Record::decode(r.bytes(1), 2), None);
        assert_eq!(Record::decode([255; 16], 1), None);
        for i in 0..16 {
            let mut bytes = r.bytes(1);
            bytes[i] ^= 1;
            assert_eq!(Record::decode(bytes, 1), None);
        }
    }
}
