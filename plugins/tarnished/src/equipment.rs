use crate::{TYPE, media::Media, moveset::Graph, starscourge};
use core::{
    ffi::CStr,
    sync::atomic::{AtomicU32, Ordering},
};
use mhgu_sdk::{
    equipment::{
        EquipmentManager, EquipmentSlot, EquipmentTarget, EquipmentTargetKind, EquipmentView,
        InstanceHandle, ParamField, ParamType, ParamView, TemplateId, traits::TraitTemplate,
    },
    weapon::style::{
        RegisterError,
        action::{Actions, MotionBanks},
        part_motion::Socket,
    },
};

pub struct Set {
    pub name: &'static CStr,
    pub graph: Graph,
    pub motions: MotionBanks<1>,
    pub hands: [Socket; 2],
    pub back: [Socket; 2],
    pub media: Media,
}

static SETS: &[&Set] = &[&starscourge::SET];

pub static ACTIONS: Actions = {
    let mut actions = Actions::new(0);
    let mut i = 0;
    while i < SETS.len() {
        let moves = SETS[i].graph.moves;
        let mut j = 0;
        while j < moves.len() {
            actions = actions.with(moves[j].slot);
            j += 1;
        }
        i += 1;
    }
    actions
};

static TEMPLATE: TraitTemplate = TraitTemplate::new(
    c"tarnished:moveset",
    &[ParamField::required(c"set", ParamType::Str)],
    instantiate,
);
static TEMPLATE_ID: AtomicU32 = AtomicU32::new(0);

unsafe extern "C" fn instantiate(
    target: EquipmentTarget,
    params: *const ParamView,
) -> InstanceHandle {
    if target.kind != EquipmentTargetKind::ExtendedWeapon {
        return 0;
    }
    let Some(name) = (unsafe { &*params }).get_cstr(c"set") else {
        return 0;
    };
    SETS.iter()
        .position(|s| s.name == name)
        .map_or(0, |i| i + 1)
}

pub fn register() -> Result<(), RegisterError> {
    let manager = EquipmentManager::current().ok_or(RegisterError::Invalid)?;
    let id = manager
        .traits()
        .register_template(&TEMPLATE)
        .map_err(|_| RegisterError::Invalid)?;
    TEMPLATE_ID.store(id.get(), Ordering::Release);
    Ok(())
}

#[derive(Clone, Copy)]
pub struct Binding {
    pub weapon: u16,
    pub set: &'static Set,
}

fn binding(manager: EquipmentManager, view: EquipmentView) -> Option<Binding> {
    let EquipmentView::Weapon { class, id, .. } = view else {
        return None;
    };
    if class != TYPE.get() {
        return None;
    }
    let template = TemplateId::new(TEMPLATE_ID.load(Ordering::Acquire))?;
    let handle = manager
        .traits()
        .resolve_for_target(view.target()?, template)?;
    let set = *SETS.get(handle - 1)?;
    Some(Binding { weapon: id, set })
}

/// Only the equipped weapon can provide combat rules. Avoid scanning the armor slots on every tick.
pub unsafe fn resolve(actor: u32) -> Option<Binding> {
    let manager = EquipmentManager::current()?;
    binding(manager, unsafe {
        manager.equipped(actor, EquipmentSlot::Weapon)?
    })
}

pub unsafe fn displayed(actor: u32) -> Option<Binding> {
    let manager = EquipmentManager::current()?;
    binding(manager, unsafe {
        manager.displayed(actor, EquipmentSlot::Weapon)?
    })
}
