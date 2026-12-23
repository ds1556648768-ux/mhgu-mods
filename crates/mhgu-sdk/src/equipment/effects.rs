//! Equipment effect templates and GU callbacks. Register with the equipment manager.

use super::{EquipmentTarget, InstanceHandle, ParamField, ParamView};
use core::ffi::{CStr, c_char};

/// Bit positions used by GU 1.4 in `uPlWeapon + 5088` (`native_states`) and synthesized
/// for extended weapons in `PartUpdateContext`.
pub mod native_state {
    pub const SHEATHED: u8 = 0;
    pub const DRAWN: u8 = 1;
    pub const PREVIEW: u8 = 2;
    pub const LOBBY: u8 = 3;
    /// Switch Axe (`w08`, `sub_311A24`) / Charge Blade (`w14`) phial/gauge state bits (`4`, `5`, `42`).
    pub const SPIRIT_RED: u8 = 4;
    pub const SPIRIT_BASE: u8 = 5;
    pub const CHARGE_NONE: u8 = 9;
    pub const CHARGE_1: u8 = 10;
    pub const CHARGE_2: u8 = 11;
    pub const CHARGE_3: u8 = 12;
    pub const FORM_AXE: u8 = 13;
    pub const FORM_SWORD: u8 = 14;
    /// Long Sword (`w07`, `sub_310AC0`) non-glow spirit state bit (`20`) and spirit glow bit (`23`).
    pub const LS_SPIRIT_BASE: u8 = 20;
    pub const LS_SPIRIT_GLOW: u8 = 23;
    pub const DB_DEMON: u8 = 24;
    pub const DB_ARCHDEMON: u8 = 25;
    pub const CB_SHIELD_RED: u8 = 39;
    pub const CB_SHIELD_NONE: u8 = 40;
    /// Switch Axe (`w08`, `sub_311A24`) sword/amp visual bit `42` (historical constant name retained).
    pub const LS_SPIRIT_YELLOW: u8 = 42;
}

/// Snapshot passed to [`EffectTemplate::on_part_update`] on GU's game thread.
#[derive(Clone, Copy)]
#[repr(C)]
pub struct PartUpdateContext {
    pub actor: u32,
    pub part: u32,
    pub target: EquipmentTarget,
    pub part_slot: u8,
    pub role: u8,
    pub drawn: bool,
    pub is_quest: bool,
    pub native_states: u64,
    pub prev_states: u64,
    pub motion_id: u32,
    pub delta_frames: f32,
    pub custom_states: u32,
}

impl PartUpdateContext {
    pub const fn state_active(&self, bit: u8) -> bool {
        bit < 64 && (self.native_states & (1u64 << bit)) != 0
    }

    pub const fn state_entered(&self, bit: u8) -> bool {
        bit < 64
            && (self.native_states & (1u64 << bit)) != 0
            && (self.prev_states & (1u64 << bit)) == 0
    }

    pub const fn state_exited(&self, bit: u8) -> bool {
        bit < 64
            && (self.native_states & (1u64 << bit)) == 0
            && (self.prev_states & (1u64 << bit)) != 0
    }

    pub const fn matches_states(
        &self,
        native_mask: u64,
        custom_mask: u32,
        match_all: bool,
    ) -> bool {
        if native_mask == 0 && custom_mask == 0 {
            return true;
        }
        if match_all {
            (self.native_states & native_mask) == native_mask
                && (self.custom_states & custom_mask) == custom_mask
        } else {
            (self.native_states & native_mask) != 0 || (self.custom_states & custom_mask) != 0
        }
    }
}

/// Process-lifetime equipment effect template descriptor registered by plugins or built-ins.
#[repr(C)]
pub struct EffectTemplate {
    pub name: *const c_char,
    pub schema: *const ParamField,
    pub schema_len: usize,
    pub allow_unknown_fields: bool,
    pub _pad: [u8; 3],
    pub instantiate: unsafe extern "C" fn(EquipmentTarget, *const ParamView) -> InstanceHandle,
    pub on_preload: Option<unsafe extern "C" fn(InstanceHandle, u32)>,
    pub on_attach: Option<unsafe extern "C" fn(InstanceHandle, u32, u32, EquipmentTarget, u8)>,
    pub on_part_update: Option<unsafe extern "C" fn(InstanceHandle, *const PartUpdateContext)>,
    pub on_detach: Option<unsafe extern "C" fn(InstanceHandle, u32, u32)>,
    pub on_particle_release: Option<unsafe extern "C" fn(InstanceHandle, u32)>,
    pub resolve_arc: Option<unsafe extern "C" fn(InstanceHandle, u32, u32, u32) -> *const c_char>,
}

// SAFETY: `EffectTemplate` carries process-lifetime C strings, schema slices, and fn pointers.
unsafe impl Sync for EffectTemplate {}

impl EffectTemplate {
    pub const fn new(
        name: &'static CStr,
        schema: &'static [ParamField],
        instantiate: unsafe extern "C" fn(EquipmentTarget, *const ParamView) -> InstanceHandle,
    ) -> Self {
        Self {
            name: name.as_ptr(),
            schema: schema.as_ptr(),
            schema_len: schema.len(),
            allow_unknown_fields: false,
            _pad: [0; 3],
            instantiate,
            on_preload: None,
            on_attach: None,
            on_part_update: None,
            on_detach: None,
            on_particle_release: None,
            resolve_arc: None,
        }
    }
}

/// Custom weapon-state bitmask callback registered per custom `WeaponId`.
pub type StateProviderFn = extern "C" fn(actor: u32) -> u32;

#[cfg(all(target_arch = "arm", target_endian = "little"))]
mod runtime {
    /// GU 1.4 native part draw-group, material animation, skeletal gimmick, audio,
    /// and particle primitives shared by built-in templates and third-party plugins.
    pub mod part_fx {
        use crate::{
            character::Character,
            memory::{Field, Object, entry, singleton},
            particle,
        };

        core::arch::global_asm!(
            ".syntax unified",
            ".arm",
            ".fpu vfpv3",
            ".text",
            ".align 2",
            ".global mhgu_effect_part_track",
            ".hidden mhgu_effect_part_track",
            ".type mhgu_effect_part_track,%function",
            "mhgu_effect_part_track:",
            "vmov s0,r3",
            "ldr ip,[sp]",
            "vmov s1,ip",
            "vmov.f32 s2,#1.0",
            "mov r3,#0",
            "ldr ip,[sp,#4]",
            "bx ip",
        );

        unsafe extern "C" {
            fn mhgu_effect_part_track(
                part: u32,
                layer: u32,
                packed: u32,
                blend: u32,
                frame: u32,
                entry: usize,
            );
        }

        /// Toggle visibility of a draw group (`0..=255`) in `part + 272`.
        ///
        /// # Safety
        /// `part` must be a live GU `uPlParts` on the game thread.
        pub unsafe fn set_draw_group(part: u32, group: u8, visible: bool) {
            if let Some(character) = unsafe { Character::from_raw(part) } {
                unsafe { character.set_draw_group_visible(u16::from(group), visible) };
            }
        }

        /// Read visibility bit of a draw group (`0..=255`) in `part + 272`.
        ///
        /// # Safety
        /// `part` must be a live GU `uPlParts` on the game thread.
        pub unsafe fn get_draw_group(part: u32, group: u8) -> bool {
            unsafe { Character::from_raw(part) }
                .is_some_and(|character| character.draw_group_visible(u16::from(group)))
        }

        /// Switch MRL material animation track (`0x890ADC` + `0xB0CAB0`).
        /// Pass `mat_group < 0` to match all animated materials on `part`.
        ///
        /// # Safety
        /// `part` must be a live GU `uPlParts` on the game thread.
        pub unsafe fn play_material_anim(
            part: u32,
            mat_group: i16,
            anim_id: u16,
            jump_to_end: bool,
        ) {
            if part == 0 {
                return;
            }
            unsafe {
                let count = ((part + 252) as *const u32).read_unaligned();
                if count == 0 {
                    return;
                }
                let get_mat: unsafe extern "C" fn(u32, u32) -> u32 =
                    core::mem::transmute(entry(0x890adc));
                let set_anim: unsafe extern "C" fn(u32, u32, u16) -> u32 =
                    core::mem::transmute(entry(0xb0cab0));
                for i in 0..count {
                    let mat = get_mat(part, i);
                    if mat == 0 {
                        continue;
                    }
                    if mat_group >= 0 {
                        let group = (((mat + 24) as *const u32).read_unaligned() >> 22) & 0xFF;
                        if group != mat_group as u32 {
                            continue;
                        }
                    }
                    let ctrl = ((mat + 116) as *const u32).read_unaligned();
                    if ctrl == 0 {
                        continue;
                    }
                    set_anim(mat, 0, anim_id);
                    if jump_to_end {
                        let track_list = ((ctrl + 16) as *const u32).read_unaligned();
                        if track_list != 0 {
                            let track_count = (track_list as *const u32).read_unaligned();
                            let mut max_frame = 0.0f32;
                            for t in 0..track_count {
                                let ptr = ((track_list + 4 + 4 * t) as *const u32).read_unaligned();
                                if ptr != 0 {
                                    let frames = (ptr as *const u32).read_unaligned() as f32;
                                    if frames > max_frame {
                                        max_frame = frames;
                                    }
                                }
                            }
                            ((mat + 84) as *mut f32).write_unaligned(max_frame);
                        }
                    }
                }
            }
        }

        /// Ensure `part` has at least `min_layers` motion layer slots (`0x957480`).
        ///
        /// # Safety
        /// `part` must be a live GU `uPlParts` on the game thread.
        pub unsafe fn ensure_motion_layers(part: u32, min_layers: u32) {
            if part == 0 {
                return;
            }
            unsafe {
                let current = ((part + 1188) as *const u32).read_unaligned();
                if current < min_layers {
                    let alloc_layers: unsafe extern "C" fn(u32, u32) -> u32 =
                        core::mem::transmute(entry(0x957480));
                    alloc_layers(part, min_layers);
                }
            }
        }

        /// Bind a loaded `rMotionList` resource into a free bank slot in `min_bank..=max_bank`.
        ///
        /// # Safety
        /// `part` must be a live GU `uPlParts` and `lmt_resource` a ready `rMotionList`.
        pub unsafe fn bind_lmt_bank(
            part: u32,
            lmt_resource: u32,
            min_bank: u32,
            max_bank: u32,
        ) -> Option<u32> {
            if part == 0 || lmt_resource == 0 || min_bank > max_bank || max_bank >= 16 {
                return None;
            }
            unsafe {
                for bank in min_bank..=max_bank {
                    if ((part + 3844 + 4 * bank) as *const u32).read_unaligned() == lmt_resource {
                        return Some(bank);
                    }
                }
                for bank in min_bank..=max_bank {
                    if ((part + 3844 + 4 * bank) as *const u32).read_unaligned() == 0 {
                        let bind: unsafe extern "C" fn(u32, u32, u32) -> u32 =
                            core::mem::transmute(entry(0x957400));
                        bind(part, lmt_resource, bank);
                        return Some(bank);
                    }
                }
                None
            }
        }

        /// Start or update a part motion layer via GU `0x954640` with VFP args in `s0..s2`.
        ///
        /// # Safety
        /// `part` must be a live GU `uPlParts` with `layer < *(u32*)(part + 1188)`.
        pub unsafe fn play_motion_layer(
            part: u32,
            layer: u32,
            bank: u32,
            slot: u16,
            blend: f32,
            frame: f32,
            restart: bool,
        ) {
            if part == 0 || bank >= 16 {
                return;
            }
            unsafe {
                let count = ((part + 1188) as *const u32).read_unaligned();
                if layer >= count {
                    return;
                }
                let packed = (bank << 8) | u32::from(slot);
                let layer_base = part + 320 * layer;
                let current = ((layer_base + 1204) as *const u16).read_unaligned();
                if restart || u32::from(current) != packed {
                    mhgu_effect_part_track(
                        part,
                        layer,
                        packed,
                        blend.to_bits(),
                        frame.to_bits(),
                        entry(0x954640),
                    );
                }
            }
        }

        /// Stop a part motion layer (`packed = 0xFFFF`) if currently active.
        ///
        /// # Safety
        /// `part` must be a live GU `uPlParts` on the game thread.
        pub unsafe fn stop_motion_layer(part: u32, layer: u32) {
            if part == 0 {
                return;
            }
            unsafe {
                let count = ((part + 1188) as *const u32).read_unaligned();
                if layer >= count {
                    return;
                }
                let layer_base = part + 320 * layer;
                if ((layer_base + 1204) as *const u16).read_unaligned() != 0xFFFF {
                    mhgu_effect_part_track(part, layer, 0xFFFF, 0, 0, entry(0x954640));
                }
            }
        }

        /// Attach a ready `rSoundRequest` into `actor + 4380` slot `0..=13` (`0x4D5E30`).
        ///
        /// # Safety
        /// `actor` must be a live GU hunter and `srqr_resource` a ready `rSoundRequest`.
        pub unsafe fn bind_native_sound_request(actor: u32, slot: u32, srqr_resource: u32) -> bool {
            if actor == 0 || srqr_resource == 0 || slot > 13 {
                return false;
            }
            let bind: unsafe extern "C" fn(u32, u32, u32) -> u32 =
                unsafe { core::mem::transmute(entry(0x4d5e30)) };
            unsafe { bind(actor + 4380, srqr_resource, slot) };
            true
        }

        /// Trigger a cue on GU's hunter weapon SRQR bank (`0x4EF96C`, matching `0x28BA3C`).
        ///
        /// # Safety
        /// `actor` must be a live GU hunter on the game thread.
        pub unsafe fn play_native_weapon_se(actor: u32, bank_slot: u8, cue: u32, priority: i16) {
            if bank_slot > 13 {
                return;
            }
            let Some(character) = (unsafe { Character::from_raw(actor) }) else {
                return;
            };
            unsafe {
                let engine = (entry(0x1896f5c) as *const u32).read_unaligned();
                if engine == 0 {
                    return;
                }
                let play: unsafe extern "C" fn(u32, u32, u32, u32, i32, u32, u32) -> u32 =
                    core::mem::transmute(entry(0x4ef96c));
                play(
                    engine,
                    u32::from(bank_slot),
                    cue,
                    actor,
                    i32::from(priority),
                    u32::from(character.area()),
                    actor,
                );
            }
        }

        /// Queue a cue from an explicit ready `rSoundRequest` resource (`0xB68280` + `0x4EEAA4`).
        ///
        /// # Safety
        /// `actor` must be a live GU hunter and `srqr_resource` a ready `rSoundRequest`.
        pub unsafe fn play_srqr_cue(actor: u32, srqr_resource: u32, cue: u8) {
            if let Some(character) = unsafe { Character::from_raw(actor) } {
                unsafe {
                    crate::sound::queue_resource_at(
                        7,
                        actor,
                        srqr_resource,
                        cue,
                        character.position(),
                    );
                }
            }
        }

        /// Emit explicit selector indices from a ready PEL resource, returning accepted unit handles.
        ///
        /// # Safety
        /// Call on the game thread with a ready `pel_resource` and a live anchor parent.
        pub unsafe fn emit_pel_selectors(
            pel_resource: u32,
            selectors: &[u16],
            anchor: particle::Anchor,
            mut accepted: impl FnMut(u32),
        ) {
            if pel_resource == 0 || selectors.is_empty() {
                return;
            }
            unsafe {
                let Some(manager) = singleton(0x188a0d4) else {
                    return;
                };
                if singleton(0x2126f48).is_none() {
                    return;
                }
                let acquire: unsafe extern "C" fn(u32, u32, u32) -> u32 =
                    core::mem::transmute(entry(0x3268d8));
                let Some(handle) = Object::at(acquire(manager.addr(), pel_resource, 0)) else {
                    return;
                };
                let id = handle.get(Field::<u32>::at(4));
                if id == u32::MAX {
                    return;
                }
                let allocate: unsafe extern "C" fn(u32, u32) -> u32 =
                    core::mem::transmute(entry(0x3288c4));
                let init: unsafe extern "C" fn(u32) = core::mem::transmute(entry(0x328900));
                let spawn: unsafe extern "C" fn(u32, u32, u32, u32, u32, u32) -> u32 =
                    core::mem::transmute(entry(0x3267d0));
                for &selector in selectors {
                    let Some(unit) = Object::at(allocate(416, 16)) else {
                        continue;
                    };
                    init(unit.addr());
                    anchor.write_proof(unit.embedded(128));
                    if spawn(manager.addr(), unit.addr(), id, 1, u32::from(selector), 0) == 0 {
                        let vtable: *const usize = unit.get(Field::at(0));
                        let destroy: unsafe extern "C" fn(u32) =
                            core::mem::transmute(vtable.add(1).read());
                        destroy(unit.addr());
                    } else {
                        accepted(unit.addr());
                    }
                }
                let release: unsafe extern "C" fn(u32, u32, u32) =
                    core::mem::transmute(entry(0x326c78));
                release(manager.addr(), handle.addr(), 0);
            }
        }
    }
}

#[cfg(all(target_arch = "arm", target_endian = "little"))]
pub use runtime::*;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::equipment::EquipmentTargetKind;

    #[test]
    fn part_update_context_state_matching() {
        let target = EquipmentTarget {
            kind: EquipmentTargetKind::ExtendedWeapon,
            sub_kind: 0,
            id: 4097,
            model_id: 0,
            _pad: 0,
        };
        let ctx = PartUpdateContext {
            actor: 0x1000,
            part: 0x2000,
            target,
            part_slot: 0,
            role: 0,
            drawn: true,
            is_quest: true,
            native_states: (1u64 << native_state::DRAWN) | (1u64 << native_state::CHARGE_3),
            prev_states: 1u64 << native_state::DRAWN,
            motion_id: 1000,
            delta_frames: 1.0,
            custom_states: 0b0101,
        };
        assert!(ctx.state_active(native_state::DRAWN));
        assert!(ctx.state_entered(native_state::CHARGE_3));
        assert!(!ctx.state_entered(native_state::DRAWN));
        assert!(ctx.matches_states(0, 0, false));
        assert!(ctx.matches_states(0, 0, true));
        assert!(ctx.matches_states(1u64 << native_state::CHARGE_3, 0b1000, false));
        assert!(!ctx.matches_states(1u64 << native_state::CHARGE_3, 0b1000, true));
        assert!(ctx.matches_states(1u64 << native_state::CHARGE_3, 0b0100, true));

        let ctx_exit = PartUpdateContext {
            native_states: 1u64 << native_state::DRAWN,
            prev_states: (1u64 << native_state::DRAWN) | (1u64 << native_state::CHARGE_3),
            ..ctx
        };
        assert!(ctx_exit.state_exited(native_state::CHARGE_3));
    }
}
