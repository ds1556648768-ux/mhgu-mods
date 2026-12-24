//! Supply expansion rows to GU's weapon shop and smithy controllers.
use super::upgrade;
use super::{
    ACCEPT, Catalogue, PAGE_SIZE, Place, Transaction, global, inventory, offers, put, read,
};
use crate::weapon::{menu, model, records};
use mhgu_sdk::sync::Shared;

static ACTIVE: Shared<Option<u32>> = Shared::new(None);

fn current() -> Option<&'static Catalogue> {
    let address = ACTIVE.with(|active| *active)?;
    if !mhgu_sdk::service::on_game_thread() {
        return None;
    }
    // Only valid for the synchronous native controller invocation.
    Some(unsafe { &*(address as *const Catalogue) })
}

fn active(owner: u32, place: Place) -> Option<&'static Catalogue> {
    let catalogue = current()?;
    (catalogue.owner == owner && catalogue.place == place).then_some(catalogue)
}

fn with_catalogue<T>(catalogue: &Catalogue, invoke: impl FnOnce() -> T) -> T {
    let previous = ACTIVE.with(|active| active.replace(catalogue as *const Catalogue as u32));
    let result = invoke();
    ACTIVE.with(|active| *active = previous);
    result
}

pub(super) fn preview_pose(id: u16) -> (u16, u16) {
    if let Some(w) = inventory::definition(id)
        && let Some(n) = w.native
    {
        return (u16::from(n.kind) + 7, 1);
    }
    if inventory::definition(id).is_some_and(|item| item.offhand.is_some()) {
        // 4AD8CC sets both display transforms and render flags for GU Dual Blades.
        return (18, 1);
    }
    let equipment = unsafe { inventory::current_equipment() };
    if equipment == 0 {
        return (0, 0);
    }
    let category = unsafe { read::<u16>(equipment + 28) } & 31;
    if (7..=21).contains(&category) {
        (category, unsafe { read(equipment + 30) })
    } else {
        (0, 0)
    }
}

pub(crate) fn catalogue_preview(dest: u32, carrier: u32) -> Option<records::DisplayEquipment> {
    let catalogue = current()?;
    if dest != catalogue.scratch() || catalogue.weapon >= 16 {
        return None;
    }
    let offer = catalogue.offer(catalogue.selected())?;
    let weapon = records::DisplayEquipment::registered(offer.equipment, 0)?;
    (carrier & 0xffff001f == weapon.carrier()).then_some(weapon)
}

unsafe fn preview(catalogue: &Catalogue) {
    let viewer = catalogue.viewer();
    if viewer == 0 {
        return;
    }
    let id = catalogue
        .offer(catalogue.selected())
        .map_or(0, |offer| offer.equipment);
    unsafe {
        if !model::select_trade_preview(viewer, records::DisplayEquipment::registered(id, 0))
            && id == 0
        {
            return;
        }
        match catalogue.place {
            Place::Shop => {
                let pad = global(0x188c670);
                with_catalogue(catalogue, || {
                    gu!(0x6ed600, catalogue.owner, read::<u32>(pad + 27636))
                });
                put(viewer + 53, 0u8);
                put(viewer + 60, 1u32);
            }
            Place::Smith => {
                put(catalogue.owner + 59, 0u8);
                with_catalogue(catalogue, || gu!(0x6fc2c8, catalogue.owner));
            }
        }
    }
}

unsafe fn init_shop_cursor(catalogue: &Catalogue) {
    let owner = catalogue.owner;
    unsafe {
        put(catalogue.cursor() + 8, 0u32);
        gu!(0x54edec, catalogue.cursor(), PAGE_SIZE as u32, 1, 0);
        gu!(0x54ee34, catalogue.cursor(), catalogue.total() as u32, 3);
        gu!(0x54ecc0, catalogue.cursor(), 0);
        gu!(0x54edec, owner + 128, 1, 5, 0);
        gu!(0x54ecc0, owner + 128, 0);
        gu!(0x54edec, owner + 164, 10, 1, 0);
        gu!(0x54edec, owner + 200, 1, 3, 0);
    }
}

pub(super) unsafe fn tick(catalogue: &mut Catalogue, original: impl FnOnce() -> u32) -> u32 {
    let owner = catalogue.owner;
    let selected = catalogue.selected();
    unsafe {
        let was_open = catalogue.list;
        let state = read::<u8>(owner + 5);
        if !was_open {
            catalogue.stock_cursor = read(catalogue.cursor());
        } else {
            if catalogue.place == Place::Smith
                && read::<u8>(owner + 60) != 0
                && usize::from(read::<u16>(owner + 104)) >= catalogue.stock.get()
            {
                // 6F9A04 only wraps its asynchronous scan index once. An
                // SDK-only page can start far beyond the physical recipe list.
                put(owner + 104, 0u16);
            }
            if state == 0 && read::<u32>(global(0x188c670) + 27644) & ACCEPT != 0 {
                catalogue.transaction.set(Transaction::Native);
                catalogue.write_offers();
            }
        }
        let result = with_catalogue(catalogue, original);
        catalogue.list = read::<u8>(owner + 4) == catalogue.place.trade_phase();
        if !catalogue.list {
            model::clear_preview();
            records::remember(catalogue.scratch(), None);
            if was_open {
                put(catalogue.cursor(), catalogue.stock_cursor);
            }
            return result;
        }

        let transaction = catalogue.transaction.get();
        let refresh = matches!(transaction, Transaction::Finished | Transaction::Failed);
        if catalogue.place == Place::Smith
            && matches!(
                transaction,
                Transaction::PendingEquip(_) | Transaction::Failed
            )
        {
            // A projected reward suppresses GU's post-commit unlock lookup
            // until the native controller has finished processing this frame.
            put(catalogue.category_field(), catalogue.category());
        }
        if refresh {
            catalogue.transaction.set(Transaction::Native);
            catalogue
                .resume
                .set(catalogue.offer(selected).map(|offer| offer.equipment));
            catalogue.entries = offers(catalogue.place == Place::Smith, catalogue.weapon);
            // The native storage widget cannot display an SDK-only slot.
            with_catalogue(catalogue, || match catalogue.place {
                Place::Shop => {
                    put(owner + 5, 0u8);
                    gu!(0x6e94b4, owner)
                }
                Place::Smith => gu!(0x6f2c90, owner),
            });
            if matches!(transaction, Transaction::Failed) {
                gu!(0x54f260, 0, 3);
            }
        }
        let loading = catalogue.place == Place::Smith && read::<u8>(owner + 5) == 9;
        if !loading && (!was_open || selected != catalogue.selected() || refresh || state == 9) {
            preview(catalogue);
        }
        result
    }
}

// Rebuild the correct raw page after GU resets its cursor at the end of a
// transaction. New stock or changed unlocks can move the offer to another row.
unsafe fn resume(catalogue: &Catalogue) {
    let Some(id) = catalogue.resume.take() else {
        return;
    };
    let Some(position) = catalogue.entries.iter().position(|o| o.equipment == id) else {
        return;
    };
    let index = catalogue.stock.get() + position;
    if index == 0 || index >= catalogue.total() {
        return;
    }
    unsafe {
        gu!(0x557d90, catalogue.cursor(), index as u32);
        let page = (index / PAGE_SIZE) as u32;
        match catalogue.place {
            Place::Shop => gu!(0x6eb9fc, catalogue.owner, page, 0),
            Place::Smith => gu!(0x6f53e4, catalogue.owner, page, 0),
        };
    }
}

unsafe fn shop_prompt(catalogue: &Catalogue) {
    unsafe {
        let status = read::<u16>(catalogue.record(catalogue.selected() % PAGE_SIZE));
        let message = if status & 2 != 0 {
            11
        } else if status & 4 != 0 {
            10
        } else {
            9
        };
        gu!(0x65e5bc, 4, 1, 13, message, 0, 0, 0);
    }
}

#[forge::hook(offset = 0x6eb9fc)]
unsafe fn shop_page(owner: u32, page: u32, init: u32) -> u32 {
    let Some(catalogue) = active(owner, Place::Shop) else {
        return original!(owner, page, init);
    };
    unsafe {
        if catalogue.has_stock_table() && (init != 0 || catalogue.stock_rows() != 0) {
            catalogue.loading_page.set(true);
            original!(owner, page, init);
        } else {
            put(catalogue.category_field(), catalogue.category());
            if init != 0 {
                catalogue.stock.set(0);
                init_shop_cursor(catalogue);
            }
            catalogue.finish_page();
            gu!(0x6ec2cc, owner, init);
            shop_prompt(catalogue);
        }
        if init != 0 {
            resume(catalogue);
        }
    }
    0
}

#[forge::hook(offset = 0x6eb6c0)]
unsafe fn shop_rows(owner: u32) -> u32 {
    let Some(catalogue) = active(owner, Place::Shop) else {
        return original!(owner);
    };
    unsafe { catalogue.render(|| original!(owner)) }
}

unsafe fn details(catalogue: &Catalogue, original: impl FnOnce() -> u32) -> u32 {
    let Some(offer) = catalogue.offer(catalogue.selected()) else {
        records::remember(catalogue.scratch(), None);
        return original();
    };
    unsafe {
        let panel = gu!(0x65cb3c, catalogue.owner, 5);
        if catalogue.weapon < 16 && panel != 0 {
            return with_preview_pose(catalogue, original);
        }
        menu::details(
            panel,
            records::DisplayEquipment::registered(offer.equipment, 0),
            0,
        );
    }
    0
}

#[forge::hook(offset = 0x6ec2cc)]
unsafe fn shop_details(owner: u32, init: u32) -> u32 {
    let Some(catalogue) = active(owner, Place::Shop) else {
        return original!(owner, init);
    };
    unsafe {
        if catalogue.loading_page.replace(false) {
            if init != 0 {
                catalogue
                    .stock
                    .set(usize::from(read::<u16>(catalogue.cursor() + 20)));
            }
            catalogue.finish_page();
        }
        details(catalogue, || original!(owner, init))
    }
}

fn quote(catalogue: &Catalogue) -> bool {
    let index = catalogue.selected();
    let Some(offer) = catalogue.offer(index) else {
        return false;
    };
    catalogue.transaction.set(Transaction::Quoted(index, offer));
    true
}

unsafe fn commit(catalogue: &Catalogue, original: impl FnOnce() -> u32) -> u32 {
    let owner = catalogue.owner;
    let (row, slot) = match catalogue.place {
        Place::Shop => (58, 72),
        Place::Smith => (68, 102),
    };
    unsafe {
        let index = catalogue.page_start() + usize::from(read::<u8>(owner + row));
        let transaction = catalogue.transaction.get();
        if matches!(transaction, Transaction::Native)
            && index < catalogue.stock.get()
            && index == catalogue.selected()
        {
            return original();
        }
        // GU's forge grant reads the row as a byte. Only its debit is valid
        // for SDK offers. Category zero also skips the insect and unlock paths.
        put(catalogue.category_field(), 0u16);
        let reward = match transaction {
            Transaction::Quoted(quoted, offer)
                if quoted == index && catalogue.matches_quote(index, offer) =>
            {
                offer
                    .complete(|| {
                        original();
                    })
                    .ok()
            }
            _ => None,
        };
        catalogue
            .transaction
            .set(reward.map_or(Transaction::Failed, Transaction::PendingEquip));
        put(owner + slot, u16::MAX);
        if catalogue.place == Place::Shop {
            put(catalogue.category_field(), catalogue.category());
        }
    }
    0
}

#[forge::hook(offset = 0x6ece8c)]
unsafe fn shop_delivery(owner: u32, kind: u32, item: u32) -> u32 {
    if active(owner, Place::Shop).is_some_and(quote) {
        1
    } else {
        unsafe { inventory::with_effective_weapon_kind(|| original!(owner, kind, item)) }
    }
}

#[forge::hook(offset = 0x6ed128)]
unsafe fn shop_commit(owner: u32) -> u32 {
    let Some(catalogue) = active(owner, Place::Shop) else {
        return original!(owner);
    };
    unsafe { commit(catalogue, || original!(owner)) }
}

#[forge::hook(offset = 0x6ed200)]
unsafe fn shop_equipment_box(owner: u32) -> u32 {
    answer_equip(owner, Place::Shop, false, || original!(owner))
}

#[forge::hook(offset = 0x6ed344)]
unsafe fn shop_equip(owner: u32) -> u32 {
    answer_equip(owner, Place::Shop, true, || original!(owner))
}

// The native smithy enters phase 9 while its list provider gathers rows.
#[forge::hook(offset = 0x6f9438)]
unsafe fn smith_catalogue(owner: u32) -> u32 {
    let Some(catalogue) = active(owner, Place::Smith) else {
        return original!(owner);
    };
    unsafe {
        put(catalogue.category_field(), catalogue.category());
        if catalogue.has_stock_table() {
            original!(owner);
        } else {
            put(owner + 98, 0u16);
            put(owner + 60, 0u8);
        }
        // 6F9A04 scans six-byte records at +204 using this physical count.
        catalogue.stock.set(usize::from(read::<u16>(owner + 98)));
    }
    0
}

#[forge::hook(offset = 0x6f53e4)]
unsafe fn smith_page(owner: u32, page: u32, init: u32) -> u32 {
    let Some(catalogue) = active(owner, Place::Smith) else {
        return original!(owner, page, init);
    };
    unsafe {
        // 6F53E4 checks +98 before reading a recipe, even on a page
        // entirely beyond GU's prefix. Keep its panel and cursor setup.
        catalogue.loading_page.set(true);
        original!(owner, page, init);
        if init != 0 {
            resume(catalogue);
        }
    }
    0
}

#[forge::hook(offset = 0x6f8648)]
unsafe fn smith_rows(owner: u32) -> u32 {
    let Some(catalogue) = active(owner, Place::Smith) else {
        return original!(owner);
    };
    unsafe { catalogue.render(|| original!(owner)) }
}

#[forge::hook(offset = 0x6f9b18)]
unsafe fn smith_details(owner: u32, mode: u32) -> u32 {
    if let Some(item) = upgrade::selection(owner) {
        return unsafe { upgrade::details(owner, item) };
    }
    let Some(catalogue) = active(owner, Place::Smith) else {
        return original!(owner, mode);
    };
    unsafe {
        if catalogue.loading_page.replace(false) {
            catalogue.finish_page();
        }
        details(catalogue, || original!(owner, mode))
    }
}

#[forge::hook(offset = 0x6fcabc)]
unsafe fn smith_delivery(owner: u32, kind: u32, item: u32) -> u32 {
    if upgrade::selection(owner).is_some() || active(owner, Place::Smith).is_some_and(quote) {
        // 70B6EC returns bit 0 for a compatible weapon.
        1
    } else {
        unsafe { inventory::with_effective_weapon_kind(|| original!(owner, kind, item)) }
    }
}

#[forge::hook(offset = 0x70361c)]
unsafe fn smith_upgrade_delivery(owner: u32) -> u32 {
    unsafe { inventory::with_effective_weapon_kind(|| original!(owner)) }
}

#[forge::hook(offset = 0x6fb224)]
unsafe fn smith_commit(owner: u32) -> u32 {
    let Some(catalogue) = active(owner, Place::Smith) else {
        return original!(owner);
    };
    unsafe { commit(catalogue, || original!(owner)) }
}

#[forge::hook(offset = 0x6fb364)]
unsafe fn smith_equipment_box(owner: u32) -> u32 {
    answer_equip(owner, Place::Smith, false, || original!(owner))
}

#[forge::hook(offset = 0x6fbf4c)]
unsafe fn smith_equip(owner: u32) -> u32 {
    answer_equip(owner, Place::Smith, true, || original!(owner))
}

fn answer_equip(owner: u32, place: Place, equip: bool, original: impl FnOnce() -> u32) -> u32 {
    let Some(catalogue) = active(owner, place) else {
        return original();
    };
    match catalogue.transaction.get() {
        Transaction::PendingEquip(id) => {
            if equip {
                inventory::select(Some(id));
            }
            catalogue.transaction.set(Transaction::Finished);
            0
        }
        Transaction::Failed => 0,
        _ => original(),
    }
}

// Details and the viewer need a valid pose. Restore the SDK row's empty
// retail identity before GU returns to commerce and checks the debit.
unsafe fn with_preview_pose(catalogue: &Catalogue, invoke: impl FnOnce() -> u32) -> u32 {
    let selected = catalogue.selected();
    let Some(offer) = catalogue.offer(selected) else {
        return invoke();
    };
    let (category, row_id) = preview_pose(offer.equipment);
    let category_field = catalogue.category_field();
    let row_field =
        catalogue.record(selected % PAGE_SIZE) + if catalogue.place == Place::Shop { 4 } else { 2 };
    unsafe {
        let old_category = read::<u16>(category_field);
        let old_row = read::<u16>(row_field);
        put(category_field, category);
        put(row_field, row_id);
        let result = invoke();
        put(row_field, old_row);
        put(category_field, old_category);
        result
    }
}

#[forge::hook(offset = 0x6ed600)]
unsafe fn shop_preview(owner: u32, buttons: u32) -> u32 {
    if let Some(catalogue) = active(owner, Place::Shop) {
        unsafe { with_preview_pose(catalogue, || original!(owner, buttons)) }
    } else {
        original!(owner, buttons)
    }
}

#[forge::hook(offset = 0x6fc2c8)]
unsafe fn smith_preview(owner: u32) -> u32 {
    if let Some(item) = upgrade::selection(owner) {
        return unsafe { upgrade::preview(owner, item) };
    }
    if let Some(catalogue) = active(owner, Place::Smith) {
        unsafe { with_preview_pose(catalogue, || original!(owner)) }
    } else {
        original!(owner)
    }
}

#[forge::hook(offset = 0x54f260)]
unsafe fn trade_sound(group: u32, sound: u32) -> u32 {
    // GU plays these cues immediately after its reward callback, which has
    // no failure return. Suppress them if the scoped SDK debit rolled back.
    if matches!((group, sound), (0, 10) | (1, 117))
        && current().is_some_and(|c| matches!(c.transaction.get(), Transaction::Failed))
    {
        return 0;
    }
    original!(group, sound)
}

pub(super) fn install(base: u32) {
    forge::install_hook!(base, shop_page);
    forge::install_hook!(base, shop_rows);
    forge::install_hook!(base, shop_details);
    forge::install_hook!(base, shop_delivery);
    forge::install_hook!(base, shop_commit);
    forge::install_hook!(base, shop_equipment_box);
    forge::install_hook!(base, shop_equip);
    forge::install_hook!(base, smith_catalogue);
    forge::install_hook!(base, smith_page);
    forge::install_hook!(base, smith_rows);
    forge::install_hook!(base, smith_details);
    forge::install_hook!(base, smith_delivery);
    forge::install_hook!(base, smith_upgrade_delivery);
    forge::install_hook!(base, smith_commit);
    forge::install_hook!(base, smith_equipment_box);
    forge::install_hook!(base, smith_equip);
    forge::install_hook!(base, trade_sound);
    forge::install_hook!(base, shop_preview);
    forge::install_hook!(base, smith_preview);
}
