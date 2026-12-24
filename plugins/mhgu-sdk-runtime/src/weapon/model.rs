//! Bind the equipment's rModel at GU's weapon-part construction boundary.
use super::{gu, guild, inventory, profile, resource, set};
use crate::weapon::records;
use mhgu_sdk::sync::Shared;
use mhgu_sdk::weapon::EquipmentModel;
use mhgu_sdk::{character::Character, hunter};

mod part_motion;
mod parts;
pub(crate) mod projection;

pub(super) use parts::{forget_actor, refresh_weapon};
pub(crate) use part_motion::{bind_state_provider, install_gimmick_update, state_provider};

static PREVIEW: Shared<Option<records::DisplayEquipment>> = Shared::new(None);

pub(crate) fn clear_preview() {
    PREVIEW.with(|w| *w = None);
}

fn trade_preview() -> Option<records::DisplayEquipment> {
    PREVIEW.with(|w| *w)
}

pub(super) unsafe fn select_trade_preview(
    viewer: u32,
    shown: Option<records::DisplayEquipment>,
) -> bool {
    let previous = PREVIEW.with(|w| core::mem::replace(w, shown));
    if previous.map(records::DisplayEquipment::key) == shown.map(records::DisplayEquipment::key) {
        return false;
    }
    // 4AD8CC skips building the preview hunter's equipment while +44 is 2.
    unsafe { set(viewer, 44, 0u32) };
    true
}

// 4AD8CC rebuilds a separate cEquip after the facility callback returns.
// Resolve its carrier only while this trade preview is selected. Do not store
// an identity on the shared hunter, which also serves other menus.
pub(super) unsafe fn native_preview(equipment: u32) -> Option<records::DisplayEquipment> {
    let weapon = trade_preview()?;
    let manager = unsafe { read(forge::mem::text_addr() + 0x1885b58) };
    if manager == 0 || equipment != manager + 12508 {
        return None;
    }
    weapon.definition.native?;
    let carrier = unsafe { read(equipment + 28) } & 0xffff001f;
    (carrier == weapon.carrier()).then_some(weapon)
}

unsafe fn read(addr: u32) -> u32 {
    unsafe { (addr as *const u32).read_unaligned() }
}

pub(super) fn mesh(model: EquipmentModel) -> Option<u32> {
    match request_mesh(model) {
        resource::Load::Ready(mesh) => Some(mesh),
        _ => None,
    }
}

fn request_mesh(model: EquipmentModel) -> resource::Load {
    match resource::request_async(0x2124df0, model.archive) {
        resource::Load::Ready(_) => resource::request_async(0x21251c8, model.model),
        status => status,
    }
}

unsafe fn display(manager: u32, actor: u32) -> Option<records::DisplayEquipment> {
    unsafe {
        let equipment = read(actor + 5060);
        if equipment == manager + 13884 {
            guild::preview_equipment(manager, actor)
        } else if equipment == manager + 12508 || actor == read(manager + 44) {
            trade_preview()
                .or_else(|| parts::applying(actor)?.resolve())
                .or_else(|| records::display(equipment))
        } else if (manager + 7004..manager + 12508).contains(&equipment)
            && read(actor + 5064) == 1 && read(equipment + 1292) != actor
        {
            // A departed peer can finish its part update after the room has
            // accepted its replacement's profile, before the new hunter binds.
            None
        } else {
            records::display(equipment).or_else(|| profile::peer_model(actor, equipment))
        }
    }
}

unsafe fn equipment(manager: u32, actor: u32) -> Option<inventory::RegisteredEquipment> {
    unsafe { display(manager, actor) }.map(|w| w.definition)
}

pub(crate) unsafe fn active_display(actor: u32) -> Option<records::DisplayEquipment> {
    if actor == 0 {
        return None;
    }
    let manager = unsafe { read(forge::mem::text_addr() + 0x1885b58) };
    if manager == 0 {
        return None;
    }
    unsafe { display(manager, actor) }
}

// GU reapplies the copied equipment while constructing its preview hunter.
#[forge::hook(offset = 0x276478)]
unsafe fn apply_preview_equipment(kind: u32, actor: u32, source: u32) -> u32 {
    unsafe {
        let manager = read(forge::mem::text_addr() + 0x1885b58);
        if manager == 0 || source != manager + 12508 || actor != read(manager + 44) {
            return original!(kind, actor, source);
        }
        let Some(weapon @ (records::Identity::Title(..) | records::Identity::Display(_))) = records::copied(source) else {
            return original!(kind, actor, source);
        };
        let result = parts::during_apply(actor, weapon, || {
            original!(kind, actor, source)
        });
        // An unavailable retail row is replaced from a temporary record by
        // 26E964. Keep the save slot's weapon identity through that rebuild.
        records::store(source + 24, Some(weapon));
        result
    }
}

// uPlParts' weapon vtable uses 3077F0 as its update entry.
#[forge::hook(offset = 0x3077f0)]
unsafe fn update_preview_weapon(part: u32) -> u32 {
    // The native update calls 3078B8, 308B3C and 307B70 in that order.
    // The kind must remain consistent through all three, including w08.
    let update = || unsafe {
        let actor = read(part + 48);
        if let Some(weapon) = part_motion::bound_native(part, actor) {
            projection::with_weapon(actor, weapon, |_| original!(part))
        } else {
            original!(part)
        }
    };
    unsafe {
        let actor = read(part + 48);
        let manager = read(forge::mem::text_addr() + 0x1885b58);
        if actor == 0 || manager == 0 {
            return update();
        }
        let source = read(actor + 5060);
        let trade = trade_preview().is_some()
            && (source == manager + 12508 || actor == read(manager + 44));
        if (!trade && source != manager + 13884) || !mhgu_sdk::service::on_game_thread() {
            return update();
        }
        let index = if read(actor + 9120) == part {
            0
        } else if read(actor + 9124) == part {
            1
        } else {
            return update();
        };
        let Some(weapon) = equipment(manager, actor) else {
            return update();
        };
        let Some(model) = weapon.part_model(index) else {
            return update();
        };
        // 289670 binds once. The archive and its rModel can finish loading
        // on different frames. The primary bind also creates a secondary
        // part whose resource became available after the initial bind.
        if let Some(ready) = mesh(model)
            && (read(part + 240) != ready
                || index == 0 && read(actor + 9124) == 0
                    && weapon.part_model(1).and_then(mesh).is_some())
        {
            let args = [
                index as u32,
                read(part + 5104),
                read(part + 5108),
                read(part + 5112),
                ready,
                0,
                0,
                0,
                0,
                0,
            ];
            gu!(0x307f18, part, args.as_ptr() as u32);
        }
        update()
    }
}

// 288248 only constructs slot 8 for retail categories with a second
// socket. Use that constructor for a registered second model as well. GU
// owns the resulting part in its ordinary nine-slot hunter array.
unsafe fn offhand(actor: u32) -> u32 {
    unsafe {
        let existing = read(actor + 9124);
        if existing != 0 { return existing; }
        let part = gu!(0x30765c, 5152, 16);
        if part == 0 { return 0; }
        gu!(0x307698, part);
        set(actor, 9124, part);
        let attach: unsafe extern "C" fn(u32, u32, i32) =
            core::mem::transmute(read(read(part) + 72));
        attach(part, actor, -1);
        set(part, 4177, *((actor + 4177) as *const u8));
        set(part, 4980, 8u32);
        // GU normally registers all existing parts immediately after 288248.
        // A late-created slot must join the same sUnit update and draw group.
        gu!(0x27acd8, actor);
        part
    }
}

// 3094D4 initializes 48-byte carry rows per weapon class. 30899C and
// 3084C4 index them with carry_type - 1 without a bounds check.
fn carry_type(kind: u8, requested: u32) -> u32 {
    const ROWS: [u32; 15] = [6, 3, 0, 3, 2, 0, 1, 1, 1, 1, 8, 14, 5, 1, 0];
    if requested <= ROWS[usize::from(kind)] { requested } else { 0 }
}

#[forge::hook(offset = 0x307f18)]
unsafe fn bind(part: u32, args: *const [u32; 10]) -> u32 {
    unsafe {
        let manager = read(forge::mem::text_addr() + 0x1885b58);
        let actor = read(part + 48);
        if manager == 0 || actor == 0 || args.is_null() {
            return original!(part, args);
        }
        // Quest and room hunters bind in GU's part update, which can run on a
        // worker. Preview selection and its late-bind callbacks belong to the UI.
        let role = read(actor + 5064);
        let prepared = role <= 1 && read(part + 4984) == 5;
        if read(actor + 5068) & 8 != 0
            || (role != 0 && !prepared && !mhgu_sdk::service::on_game_thread())
            || (role <= 1 && read(actor + 9344) & 1 != 0)
        {
            return original!(part, args);
        }
        let Some(shown) = display(manager, actor) else {
            return original!(part, args);
        };
        let definition = shown.definition;
        let Some(primary) = definition.model else {
            return projection::with_weapon(actor, shown, |_| original!(part, args));
        };
        if (*args)[0] == 1 && definition.native.is_some_and(|n| n.kind == 13) {
            return projection::with_weapon(actor, shown, |_| original!(part, args));
        }
        // 289670 builds ten words for this call. 939DA4 (virtual +88)
        // retains the mesh and rebinds the skeleton. Each registered part
        // selects its tracks during its own update.
        // At stage 5 consume the retained result, including a retail fallback.
        let resolve = |model: EquipmentModel| {
            if prepared {
                resource::cached_ready(0x21251c8, model.model)
            } else {
                mesh(model)
            }
        };
        let mut binding = *args;
        binding[4] = if let Some(model) = definition.part_model(binding[0] as usize) {
            let Some(ready) = resolve(model) else {
                return original!(part, args);
            };
            if prepared && ready != binding[4] {
                return original!(part, args);
            }
            ready
        } else {
            if resolve(primary).is_none() {
                return original!(part, args);
            }
            0
        };
        let primary_slot = binding[0] as u8;
        let bind_slot = |owner: u32, mut row: [u32; 10], prepared: bool| {
            // Prepared native parts already own their four banks. For a
            // direct preview or a late offhand, acquire this hand's own keys.
            let resources;
            if let Some(native) = definition.native
                && row[4] != 0
            {
                if !prepared {
                    resources = crate::equipment::WeaponResources::load(
                        actor,
                        native.kind,
                        row[0],
                        u32::from(native.current_model_id()),
                        native.pwl,
                    );
                    row[1..4].copy_from_slice(&resources.pwl);
                    row[5..].copy_from_slice(&resources.handles);
                } else if let Some(pwl) = native.pwl {
                    row[1..4].copy_from_slice(&[pwl.gmk_mot_no, pwl.disp_type, pwl.carry_type]);
                } else {
                    row[1..4].copy_from_slice(&crate::gu::read::<[u32; 3]>(owner, 5028));
                }
                row[3] = carry_type(native.kind, row[3]);
            } else {
                // Independent weapon animations are driven by their plugin.
                row[5..].fill(0);
            }
            projection::with_weapon(actor, shown, |_| original!(owner, &row))
        };
        let result = bind_slot(part, binding, prepared);
        if part_motion::registered(definition, usize::from(primary_slot)).is_some() {
            // The registered track runs after 3078B8. Skip the fallback
            // weapon's track and visual effects in the rest of 3077F0.
            enable_part_motion(part, definition);
        }
        crate::equipment::effects::on_part_rebound(actor, part, primary_slot);
        if primary_slot == 0
            && let Some(model) = definition.part_model(1)
            && let Some(ready) = resolve(model)
        {
            let other = offhand(actor);
            if other != 0 && (read(other + 240) != ready || definition.native.is_some_and(|n| {
                read(other + 5072) != gu!(0x277830, manager, u32::from(n.kind), 1)
                    || read(other + 5112) != read(part + 5112)
            })) {
                binding[0] = 1;
                binding[4] = ready;
                bind_slot(other, binding, false);
                if part_motion::registered(definition, 1).is_some() {
                    enable_part_motion(other, definition);
                }
                gu!(0x306e98, other, 7);
                crate::equipment::effects::on_part_rebound(actor, other, 1);
            }
        }
        result
    }
}

unsafe fn enable_part_motion(part: u32, definition: inventory::RegisteredEquipment) {
    unsafe {
        // 307F18 sizes the native layer buffers for the retail model kind.
        // Retail kind 25 has zero layers even when this part owns a registered mesh.
        let layers = if definition.offhand.is_some_and(|hand| hand.overlay.is_some()) { 2 } else { 1 };
        if read(part + 1188) < layers {
            gu!(0x957480, part, layers);
        }
        set(part, 5080, 0u16);
    }
}

#[forge::hook(offset = 0x53aad8)]
unsafe fn hit_joint(actor: u32, joint: i32) -> u32 {
    if !matches!(joint, 0x4000..=0x40fe | 0x4100..=0x41fe) {
        return original!(actor, joint);
    }
    unsafe {
        // HTS primary weapon joints are in a separate namespace from the
        // hunter skeleton. Only the geometry lookup changes owners.
        if actor == 0 {
            return 0;
        }
        let secondary = joint >= 0x4100;
        if !hunter::is_quest(actor) {
            return if secondary { original!(actor, joint) } else { 0 };
        }
        if secondary {
            let manager = read(forge::mem::text_addr() + 0x1885b58);
            if manager == 0 || equipment(manager, actor).and_then(|e| e.offhand).is_none() {
                return original!(actor, joint);
            }
        }
        let part = read(actor + 9120 + 4 * u32::from(secondary));
        if part == 0 || read(part + 48) != actor || read(part + 240) == 0 {
            return 0;
        }
        Character::from_raw(part)
            .and_then(|c| c.direct_joint_matrix_addr(joint as u32 & 0xff))
            .unwrap_or(0)
    }
}

pub(super) fn install(base: u32) {
    forge::install_hook!(base, bind);
    forge::install_hook!(base, apply_preview_equipment);
    forge::install_hook!(base, update_preview_weapon);
    forge::install_hook!(base, hit_joint);
    parts::install(base);
    part_motion::install(base);
}
