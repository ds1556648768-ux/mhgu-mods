//! Equipment trait templates and GU callbacks. Register with the equipment manager.

use super::{EquipmentTarget, InstanceHandle, ParamField, ParamView};
use core::ffi::{CStr, c_char};

/// Combat evade event context passed to [`TraitTemplate::on_evade`].
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct TraitEvadeContext {
    pub player: u32,
    pub target: EquipmentTarget,
    pub weapon_kind: u8,
    pub evade_type: u8,
    pub drawn: bool,
    pub has_bladescale_skill: bool,
    pub sharpness: i32,
    pub max_sharpness: i32,
    pub restore_sharpness: i32,
    pub reload_ammo: i32,
    pub bladescale_sound_id: u16,
    /// `0` = no reload SE, `1` = weapon reload (`3, 24`), `2` = skill (`4, 85`, type `1`),
    /// `3` = stacked weapon + skill (`4, 85`, type `3`).
    pub reload_sound_mode: u8,
    pub handled_native: bool,
}

/// Source of Hunter Art / Alchemy gauge accumulation in [`TraitArtGaugeContext`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum ArtGaugeSource {
    Hit = 0,
    Other = 1,
    Alchemy = 2,
}

/// Hunter Art / Alchemy gauge event context passed to [`TraitTemplate::on_art_gauge`].
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct TraitArtGaugeContext {
    pub player: u32,
    pub target: EquipmentTarget,
    /// See [`ArtGaugeSource`] (`0` = weapon hit, `1` = other `0x2A2720`, `2` = alchemy `0x11E3690`).
    pub source: u8,
    pub alchemy_kind: u8,
    pub _pad: [u8; 2],
    pub base_amount: i32,
    pub multiplier: f32,
    pub flat_bonus: i32,
}

/// Melee/shot critical roll outcome passed to [`TraitTemplate::on_crit_roll`].
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct TraitCritContext {
    pub player: u32,
    pub monster: u32,
    pub hit_data: u32,
    pub part_data: u32,
    pub target: EquipmentTarget,
    pub affinity: i16,
    pub roll: u8,
    /// `0` = normal, `1` = feeble/negative crit, `2` = critical hit.
    pub crit_result: u8,
    pub crit_multiplier: f32,
}

/// Equipment stat calculation snapshot passed to [`TraitTemplate::on_stats`].
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct TraitStatsContext {
    pub equip_calc: u32,
    pub player: u32,
    pub target: EquipmentTarget,
    pub weapon_kind: u8,
    pub _pad: u8,
    pub bow_close_coating: u16,
    pub attack: i16,
    pub affinity: i16,
    pub element_1: i16,
    pub element_2: i16,
    pub defense: i16,
    pub resistances: [i16; 5],
}

/// Process-lifetime equipment trait descriptor registered by plugins or built-ins.
#[repr(C)]
pub struct TraitTemplate {
    pub name: *const c_char,
    pub schema: *const ParamField,
    pub schema_len: usize,
    pub allow_unknown_fields: bool,
    pub _pad: [u8; 3],
    pub instantiate: unsafe extern "C" fn(EquipmentTarget, *const ParamView) -> InstanceHandle,
    pub on_evade: Option<unsafe extern "C" fn(InstanceHandle, *mut TraitEvadeContext)>,
    pub on_art_gauge: Option<unsafe extern "C" fn(InstanceHandle, *mut TraitArtGaugeContext)>,
    pub on_crit_roll: Option<unsafe extern "C" fn(InstanceHandle, *mut TraitCritContext)>,
    pub on_stats: Option<unsafe extern "C" fn(InstanceHandle, *mut TraitStatsContext)>,
    /// Optional Chaotic Gore dual-affinity query: `-1` = none, `0` = GU weapon-class table,
    /// `1..=100` = custom negative affinity percentage before克服.
    pub query_chaotic_affinity: Option<unsafe extern "C" fn(InstanceHandle) -> i32>,
    /// Optional deviant (`mNamed == 1`) identity query for GU hooks.
    pub query_named: Option<unsafe extern "C" fn(InstanceHandle) -> bool>,
}

// SAFETY: `TraitTemplate` carries process-lifetime C strings, schema slices, and fn pointers.
unsafe impl Sync for TraitTemplate {}

impl TraitTemplate {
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
            on_evade: None,
            on_art_gauge: None,
            on_crit_roll: None,
            on_stats: None,
            query_chaotic_affinity: None,
            query_named: None,
        }
    }
}

#[cfg(all(target_arch = "arm", target_endian = "little"))]
mod runtime {
    /// GU 1.4 combat and stat helpers shared by built-in and third-party traits.
    pub mod combat_fx {
        use crate::memory::entry;

        /// Query whether a GU skill ID is active on `player` (`0x2864C4`).
        ///
        /// # Safety
        /// `player` must be a live hunter on the game thread.
        pub unsafe fn has_skill(player: u32, skill_id: u32) -> bool {
            if player == 0 {
                return false;
            }
            let f: unsafe extern "C" fn(u32, u32) -> u32 =
                unsafe { core::mem::transmute(entry(0x2864C4)) };
            unsafe { f(player, skill_id) != 0 }
        }

        /// Modify hunter weapon sharpness through GU `0x2AD288` (`amount > 0` restores).
        ///
        /// # Safety
        /// `player` must be a live hunter on the game thread.
        pub unsafe fn restore_sharpness(player: u32, amount: i32) {
            if player == 0 || amount == 0 {
                return;
            }
            let f: unsafe extern "C" fn(u32, i32, u32) -> u32 =
                unsafe { core::mem::transmute(entry(0x2AD288)) };
            unsafe { f(player, amount, 0) };
        }

        /// Add Hunter Art gauge through GU `0x2A2720`.
        ///
        /// # Safety
        /// `player` must be a live hunter on the game thread.
        pub unsafe fn add_art_gauge(player: u32, amount: i32) {
            if player == 0 {
                return;
            }
            let f: unsafe extern "C" fn(u32, i32) -> u32 =
                unsafe { core::mem::transmute(entry(0x2A2720)) };
            unsafe { f(player, amount) };
        }

        /// Trigger Bladescale Hone sharpen sound (`player vtable + 916`, default `sound_id = 129`).
        ///
        /// # Safety
        /// `player` must be a live hunter on the game thread with a valid vtable.
        pub unsafe fn play_bladescale_se(player: u32, sound_id: u16) {
            if player == 0 {
                return;
            }
            unsafe {
                let vt = (player as *const u32).read_unaligned();
                if vt == 0 {
                    return;
                }
                let fn_ptr = ((vt + 916) as *const u32).read_unaligned();
                if fn_ptr == 0 {
                    return;
                }
                let play: unsafe extern "C" fn(u32, u32, u32, u32) = core::mem::transmute(fn_ptr);
                play(player, u32::from(sound_id), player + 2388 * 4, 1);
            }
        }

        /// Reload bowgun magazine rounds during evade (`player vtable + 1492`).
        ///
        /// # Safety
        /// `player` must be a live hunter on the game thread with a valid vtable.
        pub unsafe fn reload_bowgun_ammo(player: u32, count: u32) -> bool {
            if player == 0 || count == 0 {
                return false;
            }
            unsafe {
                let vt = (player as *const u32).read_unaligned();
                if vt == 0 {
                    return false;
                }
                let fn_ptr = ((vt + 1492) as *const u32).read_unaligned();
                if fn_ptr == 0 {
                    return false;
                }
                let reload: unsafe extern "C" fn(u32, u32) -> u32 = core::mem::transmute(fn_ptr);
                reload(player, count) == 1
            }
        }

        /// Play bowgun evade-reload visual/audio feedback (`player + 11249` + `vtable + 912`).
        ///
        /// # Safety
        /// `player` must be a live hunter on the game thread with a valid vtable.
        pub unsafe fn play_reload_feedback(player: u32, mode: u8) {
            if player == 0 || !matches!(mode, 1..=3) {
                return;
            }
            unsafe {
                let vt = (player as *const u32).read_unaligned();
                if vt == 0 {
                    return;
                }
                let fn_ptr = ((vt + 912) as *const u32).read_unaligned();
                if fn_ptr == 0 {
                    return;
                }
                let (flag, arg1, arg2): (u8, u32, u32) = match mode {
                    1 => (1, 3, 24),
                    2 => (1, 4, 85),
                    3 => (3, 4, 85),
                    _ => return,
                };
                ((player + 11249) as *mut u8).write_unaligned(flag);
                let notify: unsafe extern "C" fn(u32, u32, u32, u32) = core::mem::transmute(fn_ptr);
                notify(player, arg1, arg2, 0);
            }
        }
    }
}

#[cfg(all(target_arch = "arm", target_endian = "little"))]
pub use runtime::*;

#[cfg(test)]
mod tests {
    use super::*;
    use core::mem::{align_of, offset_of, size_of};

    unsafe extern "C" fn dummy_inst(_: EquipmentTarget, _: *const ParamView) -> InstanceHandle {
        1
    }

    #[test]
    fn trait_context_and_template_layouts_match_c_abi() {
        assert_eq!(size_of::<TraitEvadeContext>(), 36);
        assert_eq!(align_of::<TraitEvadeContext>(), 4);
        assert_eq!(offset_of!(TraitEvadeContext, handled_native), 35);

        assert_eq!(size_of::<TraitArtGaugeContext>(), 28);
        assert_eq!(offset_of!(TraitArtGaugeContext, multiplier), 20);

        assert_eq!(size_of::<TraitCritContext>(), 32);
        assert_eq!(offset_of!(TraitCritContext, crit_result), 27);

        assert_eq!(size_of::<TraitStatsContext>(), 40);
        assert_eq!(offset_of!(TraitStatsContext, resistances), 30);

        let tpl = TraitTemplate::new(c"custom:test_trait", &[], dummy_inst);
        assert!(!tpl.allow_unknown_fields);
        assert_eq!(tpl.schema_len, 0);
        assert!(tpl.on_evade.is_none());
        assert!(tpl.on_art_gauge.is_none());
        assert!(tpl.on_crit_roll.is_none());
        assert!(tpl.on_stats.is_none());
        assert!(tpl.query_chaotic_affinity.is_none());
        assert!(tpl.query_named.is_none());
    }
}
