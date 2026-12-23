//! Deprecated source paths, EEF1 / ETR1 ABI tables and startup queues.
use super::{EquipmentTarget, EquipmentTargetKind};
use crate::weapon::{EquipmentId, WeaponKind};

impl EquipmentTarget {
    #[doc(hidden)]
    #[deprecated(
        note = "Use EquipmentManager::weapons().target(id) for a global ID or EquipmentManager::record for a GU record"
    )]
    pub const fn native_weapon(kind: WeaponKind, index: u16, model_id: u16) -> Self {
        Self {
            kind: EquipmentTargetKind::NativeWeapon,
            sub_kind: kind.gu_id(),
            id: index,
            model_id,
            _pad: 0,
        }
    }

    #[doc(hidden)]
    #[deprecated(
        note = "Use EquipmentManager::weapons().target(id) to resolve the registered class and model"
    )]
    pub const fn extended_weapon(id: EquipmentId) -> Self {
        Self {
            kind: EquipmentTargetKind::ExtendedWeapon,
            sub_kind: 0,
            id: id.get(),
            model_id: 0,
            _pad: 0,
        }
    }
}

#[deprecated(note = "Use mhgu_sdk::equipment::effects and mhgu_sdk::equipment::EquipmentManager")]
pub mod equipment_effect {
    pub use crate::equipment::effects::*;
    pub use crate::equipment::{
        EquipmentTarget, EquipmentTargetKind, InstanceHandle, ParamField, ParamType, ParamValue,
        ParamView, RegisterError, TemplateId,
    };

    #[cfg(all(target_arch = "arm", target_endian = "little"))]
    mod runtime {
        use super::*;
        use crate::service;
        use core::ffi::c_char;

        const SERVICE: service::Endpoint<ServiceV1> =
            service::Endpoint::new(c"mhgu::EquipmentEffectV1", *b"EEF1");

        #[doc(hidden)]
        #[repr(C)]
        pub struct ServiceV1 {
            pub register_template: unsafe extern "C" fn(*const EffectTemplate, *mut u32) -> i32,
            pub bind_state_provider: unsafe extern "C" fn(u16, StateProviderFn) -> i32,
            pub resolve_for_actor: unsafe extern "C" fn(u32, u32) -> InstanceHandle,
            pub resolve_for_target: unsafe extern "C" fn(EquipmentTarget, u32) -> InstanceHandle,
            pub attach_json:
                unsafe extern "C" fn(EquipmentTarget, *const c_char, *const u8, usize, bool) -> i32,
            pub register_preset_json:
                unsafe extern "C" fn(*const c_char, *const c_char, *const u8, usize, bool) -> i32,
        }

        #[doc(hidden)]
        pub unsafe fn publish(api: &'static ServiceV1) -> bool {
            unsafe { SERVICE.publish(api) }
        }

        #[deprecated(note = "Use mhgu_sdk::equipment::when_ready")]
        pub fn when_ready(init: extern "C" fn()) {
            crate::equipment::when_ready(init);
        }

        /// Typed access to the equipment manager's effect templates.
        #[deprecated(note = "Use EquipmentManager::current()?.effects()")]
        pub type EquipmentEffectRegistry = crate::equipment::Templates<EffectTemplate>;
    }
    #[cfg(all(target_arch = "arm", target_endian = "little"))]
    pub use runtime::*;
}

#[deprecated(note = "Use mhgu_sdk::equipment::traits and mhgu_sdk::equipment::EquipmentManager")]
pub mod equipment_trait {
    pub use crate::equipment::traits::*;
    pub use crate::equipment::{
        EquipmentTarget, EquipmentTargetKind, InstanceHandle, ParamField, ParamType, ParamValue,
        ParamView, RegisterError, TemplateId,
    };

    #[cfg(all(target_arch = "arm", target_endian = "little"))]
    mod runtime {
        use super::*;

        use crate::service;

        const SERVICE: service::Endpoint<ServiceV1> =
            service::Endpoint::new(c"mhgu::EquipmentTraitV1", *b"ETR1");

        #[doc(hidden)]
        pub type ServiceV1 = crate::equipment::TemplateService<TraitTemplate>;

        #[doc(hidden)]
        pub unsafe fn publish(api: &'static ServiceV1) -> bool {
            unsafe { SERVICE.publish(api) }
        }

        #[deprecated(note = "Use mhgu_sdk::equipment::when_ready")]
        pub fn when_ready(init: extern "C" fn()) {
            crate::equipment::when_ready(init);
        }

        /// Typed access to the equipment manager's trait templates.
        #[deprecated(note = "Use EquipmentManager::current()?.traits()")]
        pub type EquipmentTraitRegistry = crate::equipment::Templates<TraitTemplate>;
    }
    #[cfg(all(target_arch = "arm", target_endian = "little"))]
    pub use runtime::*;
}

#[cfg(all(target_arch = "arm", target_endian = "little"))]
#[allow(deprecated)]
pub(super) unsafe fn publish(api: &'static super::ServiceV1) {
    use crate::{amulet, armor};
    let effects = alloc::boxed::Box::leak(alloc::boxed::Box::new(equipment_effect::ServiceV1 {
        register_template: api.effects.register_template,
        bind_state_provider: api.bind_state_provider,
        resolve_for_actor: weapon_effect,
        resolve_for_target: api.effects.resolve_for_target,
        attach_json: api.effects.attach_json,
        register_preset_json: api.effects.register_preset_json,
    }));
    unsafe {
        crate::weapon::native::publish(api.weapons.native);
        armor::publish(api.armor);
        amulet::publish(api.amulets);
        equipment_effect::publish(effects);
        equipment_trait::publish(&api.traits);
    }
}

#[cfg(all(target_arch = "arm", target_endian = "little"))]
pub(super) unsafe fn finish_startup() {
    use crate::service;
    unsafe {
        service::finish_startup(&service::Endpoint::new(
            c"mhgu::EquipmentEffectStartupV1",
            *b"EES1",
        ));
        service::finish_startup(&service::Endpoint::new(
            c"mhgu::EquipmentTraitStartupV1",
            *b"ETS1",
        ));
    }
}

// EEF1 promised a weapon-only lookup. EQM1 also searches visible armor.
#[cfg(all(target_arch = "arm", target_endian = "little"))]
unsafe extern "C" fn weapon_effect(actor: u32, id: u32) -> super::InstanceHandle {
    use super::{EquipmentManager, EquipmentSlot, TemplateId};
    let Some(manager) = EquipmentManager::current() else {
        return 0;
    };
    let Some(view) = (unsafe { manager.displayed(actor, EquipmentSlot::Weapon) }) else {
        return 0;
    };
    view.target()
        .and_then(|target| manager.effects().resolve_for_target(target, TemplateId(id)))
        .unwrap_or(0)
}
