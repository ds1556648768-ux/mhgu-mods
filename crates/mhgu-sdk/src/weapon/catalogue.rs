//! Registered weapon definitions and character-owned weapon instances.
use super::{
    EquipmentId, EquipmentLevel, EquipmentModel, EquippedWeapon, WeaponEquipment, WeaponInstance,
    native, registry,
};
use crate::equipment::EquipmentTarget;
use core::{marker::PhantomData, mem::MaybeUninit};

#[doc(hidden)]
#[repr(C)]
pub struct Service {
    pub inventory: &'static registry::Service,
    pub native: &'static native::Service,
    pub definition: extern "C" fn(u16) -> *const WeaponEquipment<EquippedWeapon>,
    pub target: unsafe extern "C" fn(u16, *mut EquipmentTarget) -> bool,
}

/// Weapon operations obtained from the equipment manager on the game thread.
#[derive(Clone, Copy)]
pub struct Weapons(&'static Service, PhantomData<*const ()>);

impl Weapons {
    pub(crate) fn new(api: &'static Service) -> Self {
        Self(api, PhantomData)
    }

    /// Register rows and derivations in the appropriate GU class.
    pub fn native(self) -> native::NativeWeaponRegistry {
        native::NativeWeaponRegistry::new(self.0.native)
    }

    /// Common base data for every global equipment ID. The registered class
    /// determines the weapon type, independently of the ID's numeric value.
    pub fn definition(self, id: EquipmentId) -> Option<&'static WeaponEquipment<EquippedWeapon>> {
        unsafe { (self.0.definition)(id.get()).as_ref() }
    }

    /// The upgrade index is zero-based, as in WeaponInstance.
    pub fn level(self, id: EquipmentId, upgrade: u16) -> Option<&'static EquipmentLevel> {
        self.0.inventory.level(id, upgrade)
    }

    pub fn model(self, equipment: EquipmentId) -> Option<EquipmentModel> {
        self.0.inventory.model(equipment)
    }

    /// Grant a new instance to the loaded character.
    pub fn grant(self, equipment: EquipmentId) -> Option<u32> {
        self.0.inventory.grant(equipment)
    }

    pub fn upgrade(self, id: u32) -> bool {
        self.0.inventory.upgrade(id)
    }

    pub fn instance(self, id: u32) -> Option<WeaponInstance> {
        self.0.inventory.instance(id)
    }

    pub fn equipped_instance(self) -> Option<WeaponInstance> {
        self.0.inventory.equipped_instance()
    }

    pub fn equipped(self) -> Option<EquippedWeapon> {
        self.0.inventory.equipped()
    }

    /// Resolve a globally registered weapon. An automatic model may still be
    /// pending. Bindings wait for the assigned model before instantiation.
    pub fn target(self, id: EquipmentId) -> Option<EquipmentTarget> {
        let mut target = MaybeUninit::uninit();
        unsafe { (self.0.target)(id.get(), target.as_mut_ptr()).then(|| target.assume_init()) }
    }
}
