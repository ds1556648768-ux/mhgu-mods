//! Additional quest species and custom variants. GU still allocates and initializes the native actor.
use crate::save::CHARACTER;
use alloc::{collections::BTreeMap, ffi::CString};
use core::ffi::CStr;
use mhgu_sdk::{
    monster::{
        MonsterKind,
        species::{
            self, ALERTS_FALSE, ALERTS_INHERIT, ALERTS_TRUE, BASE_KIND_COMMON_LARGE,
            BASE_KIND_COMMON_LARGE_NO_TERRAIN, BASE_KIND_NATIVE, ICON_KIND_ATLAS,
            ICON_KIND_INHERIT, ICON_KIND_TEXTURE, LANGUAGE_SLOTS, NAME_KIND_INHERIT,
            NAME_KIND_LOCALIZED, RESOURCE_KIND_CUSTOM, RESOURCE_KIND_NATIVE, SpeciesRegistration,
        },
    },
    sync::Shared,
};
mod custom;
mod hunt;
pub(crate) mod icon;
mod notes;
pub(crate) mod response;
mod spawn;
mod templates;

struct Definition {
    layout: u32,
    actor: spawn::SpeciesActor,
    data: custom::Data,
    callbacks: response::Callbacks,
    // GU's per-quest row at +272: largest, smallest, slain, captured.
    encounter: [u16; 4],
    credited: bool,
}
static DEFINITIONS: Shared<BTreeMap<MonsterKind, Definition>> = Shared::new(BTreeMap::new());

fn retail(id: u32) -> Option<u32> {
    let address = forge::mem::text_addr() + 0x1597ea4;
    let entries = unsafe { &*(address as *const [[u32; 2]; 137]) };
    entries
        .iter()
        .find(|entry| entry[0] == id)
        .map(|entry| entry[1])
}

pub(crate) fn install_resource_hook() {
    custom::install_resource_hook();
}

pub(crate) fn common_large(id: MonsterKind) -> bool {
    DEFINITIONS.with(|defs| {
        defs.get(&id)
            .is_some_and(|d| d.data.base_template.is_none())
    })
}

pub(crate) fn is_retail(id: MonsterKind) -> bool {
    retail(id.get().into()).is_some()
}

pub(crate) fn registered(id: MonsterKind) -> bool {
    DEFINITIONS.with(|defs| defs.contains_key(&id))
}

unsafe extern "C" fn register_species(raw: *const SpeciesRegistration) -> i32 {
    if !mhgu_sdk::service::on_game_thread() || raw.is_null() {
        return 2;
    }
    let reg = unsafe { &*raw };
    if reg.keys.is_null() || !reg.id.is_valid_large() {
        return 2;
    }
    if retail(reg.id.get().into()).is_some() {
        return 1;
    }

    let base_template = match reg.base_kind {
        BASE_KIND_COMMON_LARGE | BASE_KIND_COMMON_LARGE_NO_TERRAIN => None,
        BASE_KIND_NATIVE => {
            if !reg.base_template.is_valid_large() {
                return 2;
            }
            let Some(row) = retail(reg.base_template.get().into()) else {
                return 2;
            };
            Some((reg.base_template, row))
        }
        _ => return 2,
    };

    let keys = unsafe { &*reg.keys };
    if keys.present[1] & !((1 << 19) - 1) != 0 || keys.present[1] & (1 << 4) != 0 {
        return 2;
    }
    let resource_template = match reg.resource_kind {
        RESOURCE_KIND_CUSTOM => {
            if keys.present[0] & 1 == 0 {
                return 2;
            }
            None
        }
        RESOURCE_KIND_NATIVE => {
            if !reg.resource_template.is_valid_large() {
                return 2;
            }
            let Some(row) = retail(reg.resource_template.get().into()) else {
                return 2;
            };
            Some((reg.resource_template, row))
        }
        _ => return 2,
    };

    let has_native_fallback = base_template.is_some() || resource_template.is_some();

    let names = match reg.name_kind {
        NAME_KIND_INHERIT => {
            if !has_native_fallback {
                return 2;
            }
            None
        }
        NAME_KIND_LOCALIZED => {
            let mut parsed: [Option<CString>; LANGUAGE_SLOTS] = Default::default();
            let mut any = false;
            for (dst, &ptr) in parsed.iter_mut().zip(reg.names.iter()) {
                if ptr.is_null() {
                    continue;
                }
                let s = unsafe { CStr::from_ptr(ptr) };
                if s.is_empty() || s.to_str().is_err() {
                    return 2;
                }
                *dst = Some(s.into());
                any = true;
            }
            if !any {
                return 2;
            }
            Some(parsed)
        }
        _ => return 2,
    };

    let (icon, texture) = match reg.icon_kind {
        ICON_KIND_INHERIT => {
            if !has_native_fallback {
                return 2;
            }
            (None, None)
        }
        ICON_KIND_ATLAS => {
            if reg.icon_tile >= 196 {
                return 2;
            }
            (Some(reg.icon_tile), None)
        }
        ICON_KIND_TEXTURE => {
            if reg.icon_texture.is_null() {
                return 2;
            }
            let path = unsafe { CStr::from_ptr(reg.icon_texture) };
            let bytes = path.to_bytes();
            if reg.icon_tile < 196
                || reg.icon_tile == u32::MAX
                || !(1..64).contains(&bytes.len())
                || !bytes.is_ascii()
                || bytes.contains(&b'/')
            {
                return 2;
            }
            (Some(reg.icon_tile), Some(path))
        }
        _ => return 2,
    };

    let points = reg.has_hunter_rank_points.then_some(reg.hunter_rank_points);
    let alerts_hunters = match reg.alerts_mode {
        ALERTS_INHERIT => None,
        ALERTS_FALSE => Some(false),
        ALERTS_TRUE => Some(true),
        _ => return 2,
    };

    let data = custom::Data {
        base_template,
        ignore_terrain: reg.base_kind == BASE_KIND_COMMON_LARGE_NO_TERRAIN,
        resource_template,
        keys: keys.clone(),
        names,
        icon,
        texture,
        points,
        alerts_hunters,
    };

    let needs_custom_row = data.resource_template.is_none()
        || !data.keys.is_empty()
        || data.names.is_some()
        || data.points.is_some();
    let needs_custom_hooks = needs_custom_row
        || data.base_template.is_none()
        || data.base_template != data.resource_template
        || data.icon.is_some()
        || data.alerts_hunters.is_some();

    let mut first_species = false;
    let mut first_callback = false;
    let mut first_texture = false;

    let result = DEFINITIONS.with(|defs| {
        if let Some(existing) = defs.get(&reg.id) {
            let same = existing.data == data
                && existing.actor.on_create.map(|f| f as usize)
                    == reg.on_create.map(|f| f as usize);
            return i32::from(!same);
        }

        if let Some(tile) = data.icon
            && data.texture.is_some()
        {
            let mut textures = defs
                .values()
                .filter(|d| d.data.texture.is_some())
                .peekable();
            first_texture = textures.peek().is_none();
            if textures.any(|d| d.data.icon == Some(tile)) {
                return 1;
            }
        }

        let layout = if needs_custom_row {
            let count = defs
                .values()
                .filter(|d| d.layout >= custom::FIRST as u32)
                .count();
            let Some(row) = custom::next_row(count) else {
                return 2;
            };
            row
        } else {
            // Pure native resource reuse with inherited name and HR points.
            let Some((_, base_row)) = data.resource_template else {
                return 2;
            };
            base_row
        };

        let actor_row = data.base_template.map(|(_, row)| row);
        let actor = match spawn::SpeciesActor::register(
            reg.id,
            actor_row,
            data.ignore_terrain,
            reg.on_create,
        ) {
            Ok(actor) => actor,
            Err(code) => {
                first_texture = false;
                return code;
            }
        };

        if needs_custom_row {
            custom::publish_row(
                layout,
                data.resource_template.map(|(_, row)| row),
                &data.keys,
            );
        }

        first_species = defs.is_empty();
        first_callback =
            reg.on_create.is_some() && !defs.values().any(|d| d.actor.on_create.is_some());
        defs.insert(
            reg.id,
            Definition {
                layout,
                actor,
                data,
                callbacks: response::Callbacks::default(),
                encounter: [0; 4],
                credited: false,
            },
        );
        0
    });

    if result == 0 && first_texture {
        icon::install();
    }
    if result == 0 && needs_custom_hooks {
        custom::install();
    }
    if result == 0 && first_callback {
        spawn::install_init();
    }
    if result == 0 && first_species {
        spawn::install_factory();
        let base = forge::mem::text_addr();
        forge::install_hook!(base, index);
        hunt::install(base);
    }
    if result == 0 {
        crate::monster_rewards::try_activate_pending();
    }
    result
}

// The second instruction of 50B64 is PC-relative. Read GU's immutable table
// directly instead of running a relocated copy of its prologue.
#[forge::hook(offset = 0x50b64)]
unsafe fn index(raw: u32) -> u32 {
    retail(raw)
        .or_else(|| {
            let id = MonsterKind(u16::try_from(raw).ok()?);
            DEFINITIONS.with(|defs| defs.get(&id).map(|d| d.layout))
        })
        .unwrap_or(u32::MAX)
}

extern "C" fn is_native_species(id: MonsterKind) -> bool {
    mhgu_sdk::service::on_game_thread() && retail(id.get().into()).is_some()
}

extern "C" fn is_registered_species(id: MonsterKind) -> bool {
    mhgu_sdk::service::on_game_thread() && registered(id)
}

unsafe extern "C" fn query_hunting_record(
    id: MonsterKind,
    out: *mut species::HuntingRecord,
) -> bool {
    if !mhgu_sdk::service::on_game_thread() || out.is_null() {
        return false;
    }
    let Some([largest, smallest, slain, captured]) = player_record(id.get().into()) else {
        return false;
    };
    unsafe {
        out.write(species::HuntingRecord {
            largest,
            smallest,
            slain,
            captured,
        });
    }
    true
}

pub(crate) fn install() {
    static SERVICE: species::Service = species::Service {
        register: register_species,
        is_native: is_native_species,
        is_registered: is_registered_species,
        hunting_record: query_hunting_record,
    };
    unsafe {
        static REGISTRY: mhgu_sdk::monster::services::MonsterRegistryV1 =
            mhgu_sdk::monster::services::MonsterRegistryV1 {
                species: &SERVICE,
                notes: &notes::SERVICE,
            };
        REGISTRY.publish();
    }
}

fn player_record(raw: u32) -> Option<[u16; 4]> {
    let kind = MonsterKind(u16::try_from(raw).ok()?);
    registered(kind).then(|| {
        CHARACTER.with(|save| {
            save.species_records
                .get(&kind.get())
                .copied()
                .unwrap_or_default()
        })
    })
}
