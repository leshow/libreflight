//! alternate between the two reserved settings sectors

use embassy_rp::{
    Peri,
    flash::{Blocking, ERASE_SIZE, Flash as Driver},
    peripherals::FLASH,
};

use flight_core::flash::{RECORD_SIZE, Record, Target};
use protocol::{Layout, Rates, Tuning};

const SIZE: usize = 2 * 1024 * 1024;
const FIRST: u32 = (SIZE - 2 * ERASE_SIZE) as u32;
const SECOND: u32 = (SIZE - ERASE_SIZE) as u32;

pub struct Flash {
    driver: Driver<'static, FLASH, Blocking, SIZE>,
    target: Target,
    current: Record,
    next: Option<u32>,
}

impl Flash {
    pub fn mini_zero(flash: Peri<'static, FLASH>) -> Self {
        Self::open(flash, Target::MiniZero)
    }

    pub fn libre_fc(flash: Peri<'static, FLASH>) -> Self {
        Self::open(flash, Target::LibreFc)
    }

    fn open(flash: Peri<'static, FLASH>, target: Target) -> Self {
        let can_save = match target {
            Target::MiniZero => cfg!(feature = "mini_flash_2m"),
            Target::LibreFc => true,
        };
        let mut store = Self {
            driver: Driver::new_blocking(flash),
            target,
            current: Record::defaults(target),
            next: can_save.then_some(FIRST),
        };
        if store.can_save() {
            for (offset, other) in [(FIRST, SECOND), (SECOND, FIRST)] {
                if let Some(record) = store.read(offset)
                    && record.generation > store.current.generation
                {
                    store.current = record;
                    store.next = Some(other);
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

    pub(crate) fn tuning(&self) -> Tuning {
        self.current.tuning
    }

    pub(crate) fn rates(&self) -> Rates {
        self.current.rates
    }

    pub(crate) fn save_rates(&mut self, rates: Rates) -> bool {
        self.write(Record {
            rates,
            ..self.current
        })
    }

    pub(crate) fn can_save(&self) -> bool {
        self.next.is_some()
    }

    fn read(&mut self, offset: u32) -> Option<Record> {
        let mut bytes = [0; RECORD_SIZE];
        self.driver.blocking_read(offset, &mut bytes).ok()?;
        Record::decode(bytes, self.target)
    }

    pub(crate) fn save(&mut self, layout: Layout) -> bool {
        self.write(Record {
            layout,
            ..self.current
        })
    }

    pub(crate) fn save_tuning(&mut self, tuning: Tuning) -> bool {
        self.write(Record {
            tuning,
            ..self.current
        })
    }

    fn other_sector(offset: u32) -> u32 {
        if offset == FIRST { SECOND } else { FIRST }
    }

    fn erase_verified(&mut self, start: u32) -> bool {
        let end = start + ERASE_SIZE as u32;
        if self.driver.blocking_erase(start, end).is_err() {
            return false;
        }
        // check the whole sector without putting 4 kib on the stack
        let mut chunk = [0; RECORD_SIZE];
        for offset in (start..end).step_by(RECORD_SIZE) {
            if self.driver.blocking_read(offset, &mut chunk).is_err()
                || chunk != [0xff; RECORD_SIZE]
            {
                return false;
            }
        }
        true
    }

    pub(crate) fn erase_settings(&mut self) -> bool {
        // keep writes locked until reboot if we can't verify the erase
        let Some(older) = self.next.take() else {
            return false;
        };
        // erase the older copy first so an interruption cannot roll settings back
        if !self.erase_verified(older) || !self.erase_verified(Self::other_sector(older)) {
            return false;
        }
        self.current = Record::defaults(self.target);
        self.next = Some(FIRST);
        true
    }

    fn write(&mut self, mut record: Record) -> bool {
        let Some(offset) = self.next else {
            return false;
        };
        if self.current == record {
            return true;
        }
        let Some(generation) = self.current.generation.checked_add(1) else {
            return false;
        };
        record.generation = generation;
        // finish validation and encoding before erasing the older sector
        let Some(bytes) = record.bytes(self.target) else {
            return false;
        };
        if self
            .driver
            .blocking_erase(offset, offset + ERASE_SIZE as u32)
            .is_err()
            || self.driver.blocking_write(offset, &bytes).is_err()
            || self.read(offset) != Some(record)
        {
            return false;
        }
        self.next = Some(Self::other_sector(offset));
        self.current = record;
        true
    }
}
