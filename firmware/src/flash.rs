//! save the motor layout without erasing the last good copy

use embassy_rp::{
    Peri,
    flash::{Blocking, ERASE_SIZE, Flash as Driver},
    peripherals::FLASH,
};

use flight_core::flash::{RECORD_SIZE, Record, Target};
use protocol::Layout;

const SIZE: usize = 2 * 1024 * 1024;
const FIRST: u32 = (SIZE - 2 * ERASE_SIZE) as u32;
const SECOND: u32 = (SIZE - ERASE_SIZE) as u32;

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
        let mut bytes = [0; RECORD_SIZE];
        self.driver.blocking_read(offset, &mut bytes).ok()?;
        Record::decode(bytes, self.target)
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
                .blocking_write(offset, &record.bytes(self.target))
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
