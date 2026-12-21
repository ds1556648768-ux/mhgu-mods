//! GU owns the unlocked prefix, including sort order, flags and recipe variants.
//! Extend only its cursor and the unused part of its two eight-row page buffers.
use super::super::{Blocked, Offer};
use super::{Catalogue, PAGE_SIZE, Place, inventory, put, read};
use crate::save::CHARACTER;
use crate::weapon::{icon, menu};

impl Catalogue {
    pub(super) fn category_field(&self) -> u32 {
        self.owner + if self.place == Place::Shop { 66 } else { 92 }
    }

    pub(super) fn category(&self) -> u16 {
        if self.weapon < 16 { self.weapon + 7 } else { 0 }
    }

    pub(super) fn has_stock_table(&self) -> bool {
        if self.weapon >= 16 {
            return false;
        }
        // 6EC160 and 6F9658 omit GU's unused type 5.
        let slot = u32::from(self.weapon) - u32::from(self.weapon > 5);
        let offset = if self.place == Place::Shop {
            2020
        } else {
            7884
        };
        unsafe { read::<u32>(self.owner + offset + 4 * slot) != 0 }
    }

    pub(super) fn record(&self, row: usize) -> u32 {
        self.owner
            + match self.place {
                Place::Shop => 1652 + 12 * row as u32,
                Place::Smith => 10452 + 48 * row as u32,
            }
    }

    pub(super) fn scratch(&self) -> u32 {
        self.owner + if self.place == Place::Shop { 272 } else { 8432 }
    }

    unsafe fn count(&self, total: usize) {
        unsafe {
            put(self.cursor() + 18, total.div_ceil(PAGE_SIZE) as u16);
            put(self.cursor() + 20, total as u16);
        }
    }

    // The native page providers call the detail hook after filling the raw
    // rows, before reading the selected row's prompt and material fields.
    pub(super) unsafe fn finish_page(&self) {
        unsafe {
            self.count(self.total());
            self.write_offers();
            let count = self
                .total()
                .saturating_sub(self.page_start())
                .min(PAGE_SIZE);
            let field = if self.place == Place::Shop { 70 } else { 100 };
            put(self.owner + field, count as u16);
            if self.place == Place::Smith && self.offer(self.selected()).is_some() {
                put(self.owner + 75, 0u8);
            }
        }
    }

    pub(super) unsafe fn write_offers(&self) {
        let first = self.page_start();
        for row in self.stock_rows()..PAGE_SIZE {
            let record = self.record(row);
            let size = if self.place == Place::Shop { 12 } else { 48 };
            unsafe {
                core::ptr::write_bytes(record as *mut u8, 0, size);
                let Some(offer) = self.offer(first + row) else {
                    put(record, 16u16);
                    continue;
                };
                let status = CHARACTER.with(|data| match offer.check(&data.equipment_box) {
                    Ok(()) => 0u16,
                    Err(Blocked::Space) => 2,
                    Err(Blocked::Money) => 4,
                    Err(Blocked::Material) => 8,
                    Err(_) => 16,
                });
                put(record, status);
                if self.place == Place::Shop {
                    put(record + 8, offer.zenny);
                } else {
                    put(record + 16, offer.zenny);
                    for (index, material) in offer.materials.iter().enumerate() {
                        put(record + 20 + 4 * index as u32, material.item);
                        put(record + 22 + 4 * index as u32, material.quantity as u8);
                    }
                }
            }
        }
    }

    pub(super) unsafe fn matches_quote(&self, index: usize, offer: Offer) -> bool {
        if self.selected() != index || self.offer(index) != Some(offer) {
            return false;
        }
        let record = self.record(index % PAGE_SIZE);
        unsafe {
            if read::<u16>(record) != 0 {
                return false;
            }
            match self.place {
                Place::Shop => {
                    read::<u8>(record + 3) == 0
                        && read::<u16>(record + 4) == 0
                        && read::<u32>(record + 8) == offer.zenny
                }
                Place::Smith => {
                    read::<u16>(record + 2) == 0
                        && read::<u16>(record + 6) == 0
                        && read::<u32>(record + 16) == offer.zenny
                        && offer.materials.iter().enumerate().all(|(i, m)| {
                            let addr = record + 20 + 4 * i as u32;
                            read::<u16>(addr) == m.item
                                && u16::from(read::<u8>(addr + 2)) == m.quantity
                        })
                        && read::<[u32; 3]>(record + 36) == [0; 3]
                }
            }
        }
    }

    pub(super) unsafe fn render(&self, original: impl FnOnce() -> u32) -> u32 {
        let stock = self.stock_rows();
        if stock == PAGE_SIZE {
            return original();
        }
        let first = self.page_start();
        let selected = self.selected();
        let header = self.owner + self.place.rows();
        unsafe {
            if stock != 0 {
                // Restrict GU's renderer (including its "new" flag updates)
                // to real catalogue rows, keeping the current page and focus.
                self.count(self.stock.get());
                original();
                self.count(self.total());
            }
            let locked = read::<u32>(self.cursor() + 4) != 0;
            for row in stock..PAGE_SIZE {
                let widget = header + 16 + 24 * row as u32;
                core::ptr::write_bytes(widget as *mut u8, 0, 24);
                let index = first + row;
                let Some(offer) = self.offer(index) else {
                    continue;
                };
                let Some(weapon) = inventory::definition(offer.equipment) else {
                    continue;
                };
                let weapon = weapon.at_upgrade(0);
                put(widget, icon::equipment_color(weapon));
                put(widget + 4, u16::from(weapon.kind.icon));
                let enabled = (!locked || selected == index) && read::<u16>(self.record(row)) == 0;
                put(widget + 6, if enabled { 1u8 } else { 2u8 });
                put(widget + 8, offer.zenny);
                put(widget + 16, weapon.name.as_ptr() as u32);
                put(widget + 20, weapon.name.as_ptr() as u32);
                if selected == index {
                    let (count, room) = menu::owned_count(offer.equipment);
                    put(header, weapon.equipment.rarity - 1);
                    put(header + 1, if room { 0u8 } else { 4 });
                    put(header + 2, 1u8);
                    put(header + 3, 0u8);
                    put(header + 6, count as u16);
                    put(header + 13, self.category() as u8 + 2);
                }
            }
        }
        0
    }
}
