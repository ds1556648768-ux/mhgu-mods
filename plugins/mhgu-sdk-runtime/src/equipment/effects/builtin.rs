//! Built-in GU native equipment effect templates (`mhgu:*`).

use super::runtime::register_builtin_template;
use crate::weapon::resource;
use alloc::{boxed::Box, collections::BTreeMap, ffi::CString, vec::Vec};
use core::ffi::{CStr, c_char};
use mhgu_sdk::{
    character::Character,
    equipment_effect::{
        EffectTemplate, EquipmentTarget, EquipmentTargetKind, InstanceHandle, ParamField,
        ParamType, ParamView, PartUpdateContext, part_fx,
    },
    hunter,
    particle,
    sync::Shared,
};

const DTI_LMT: u32 = 0x2125210;
const DTI_SRQR: u32 = 0x2125bec;
const DTI_PEL: u32 = 0x1889fdc;

#[derive(Clone)]
struct TriggerSpec {
    native_mask: u64,
    custom_mask: u32,
    match_all: bool,
    part_slot: i8,
    role_mask: u8,
    motions: Vec<u32>,
}

impl TriggerSpec {
    fn parse(view: &ParamView) -> Option<Self> {
        let mut native_mask = 0u64;
        if let Some(states) = view.get_i32_slice(c"states") {
            for &bit in states {
                if !(0..=63).contains(&bit) {
                    return None;
                }
                native_mask |= 1u64 << (bit as u32);
            }
        }
        let mut custom_mask = 0u32;
        if let Some(bits) = view.get_i32_slice(c"custom_states") {
            for &bit in bits {
                if !(0..=31).contains(&bit) {
                    return None;
                }
                custom_mask |= 1u32 << (bit as u32);
            }
        }
        let match_all = view.get_bool(c"match_all").unwrap_or(false);
        let part_slot = view.get_int(c"part_slot").unwrap_or(-1);
        if !(-1..=4).contains(&part_slot) {
            return None;
        }
        let mut role_mask = 0u8;
        if let Some(roles) = view.get_i32_slice(c"roles") {
            for &role in roles {
                if !(0..=3).contains(&role) {
                    return None;
                }
                role_mask |= 1u8 << (role as u8);
            }
        }
        let mut motions = Vec::new();
        if let Some(list) = view.get_i32_slice(c"motions") {
            for &m in list {
                if m < 0 {
                    return None;
                }
                motions.push(m as u32);
            }
        }
        Some(Self {
            native_mask,
            custom_mask,
            match_all,
            part_slot: part_slot as i8,
            role_mask,
            motions,
        })
    }

    fn matches(&self, ctx: &PartUpdateContext) -> bool {
        if self.part_slot >= 0 && ctx.part_slot != self.part_slot as u8 {
            return false;
        }
        if self.role_mask != 0 && (ctx.role >= 4 || (self.role_mask & (1u8 << ctx.role)) == 0) {
            return false;
        }
        if !self.motions.is_empty() && !self.motions.contains(&ctx.motion_id) {
            return false;
        }
        ctx.matches_states(self.native_mask, self.custom_mask, self.match_all)
    }
}

fn leak_cstr(cs: &CStr) -> &'static CStr {
    Box::leak(CString::from(cs).into_boxed_c_str())
}

fn push_instance<T: 'static>(
    table: &Shared<Vec<&'static T>>,
    value: T,
) -> InstanceHandle {
    let leaked: &'static T = Box::leak(Box::new(value));
    table.with(|list| {
        list.push(leaked);
        list.len()
    })
}

fn get_instance<T: 'static>(
    table: &Shared<Vec<&'static T>>,
    handle: InstanceHandle,
) -> Option<&'static T> {
    if handle == 0 {
        return None;
    }
    table.with(|list| list.get(handle - 1).copied())
}

// ============================================================================
// mhgu:draw_group
// ============================================================================

struct DrawGroupConfig {
    groups: Vec<u8>,
    visible_when_active: bool,
    visible_when_inactive: bool,
    trigger: TriggerSpec,
}

static DRAW_GROUPS: Shared<Vec<&'static DrawGroupConfig>> = Shared::new(Vec::new());

static DRAW_GROUP_SCHEMA: [ParamField; 10] = [
    ParamField::optional(c"group", ParamType::Int).with_int_range(0, 255),
    ParamField::optional(c"groups", ParamType::IntArray),
    ParamField::optional(c"visible_when_active", ParamType::Bool).with_default_bool(true),
    ParamField::optional(c"visible_when_inactive", ParamType::Bool).with_default_bool(false),
    ParamField::optional(c"states", ParamType::IntArray),
    ParamField::optional(c"custom_states", ParamType::IntArray),
    ParamField::optional(c"match_all", ParamType::Bool).with_default_bool(false),
    ParamField::optional(c"part_slot", ParamType::Int)
        .with_int_range(-1, 4)
        .with_default_int(-1),
    ParamField::optional(c"roles", ParamType::IntArray),
    ParamField::optional(c"motions", ParamType::IntArray),
];

unsafe extern "C" fn draw_group_instantiate(
    _target: EquipmentTarget,
    params: *const ParamView,
) -> InstanceHandle {
    let Some(view) = (unsafe { params.as_ref() }) else {
        return 0;
    };
    let Some(trigger) = TriggerSpec::parse(view) else {
        return 0;
    };
    let mut groups = Vec::new();
    if let Some(g) = view.get_int(c"group") {
        if !(0..=255).contains(&g) {
            return 0;
        }
        groups.push(g as u8);
    }
    if let Some(arr) = view.get_i32_slice(c"groups") {
        for &g in arr {
            if !(0..=255).contains(&g) {
                return 0;
            }
            let gu = g as u8;
            if !groups.contains(&gu) {
                groups.push(gu);
            }
        }
    }
    if groups.is_empty() {
        return 0;
    }
    let visible_when_active = view.get_bool(c"visible_when_active").unwrap_or(true);
    let visible_when_inactive = view.get_bool(c"visible_when_inactive").unwrap_or(false);
    push_instance(
        &DRAW_GROUPS,
        DrawGroupConfig {
            groups,
            visible_when_active,
            visible_when_inactive,
            trigger,
        },
    )
}

unsafe extern "C" fn draw_group_update(handle: InstanceHandle, ctx: *const PartUpdateContext) {
    let Some(cfg) = get_instance(&DRAW_GROUPS, handle) else {
        return;
    };
    let Some(ctx) = (unsafe { ctx.as_ref() }) else {
        return;
    };
    let visible = if cfg.trigger.matches(ctx) {
        cfg.visible_when_active
    } else {
        cfg.visible_when_inactive
    };
    for &group in &cfg.groups {
        unsafe { part_fx::set_draw_group(ctx.part, group, visible) };
    }
}

static DRAW_GROUP_TEMPLATE: EffectTemplate = {
    let mut t = EffectTemplate::new(c"mhgu:draw_group", &DRAW_GROUP_SCHEMA, draw_group_instantiate);
    t.on_part_update = Some(draw_group_update);
    t
};

// ============================================================================
// mhgu:material_anim
// ============================================================================

struct MaterialAnimConfig {
    anim_id: u16,
    inactive_anim_id: i32,
    mat_group: i16,
    jump_to_end: bool,
    edge_only: bool,
    trigger: TriggerSpec,
}

static MAT_ANIMS: Shared<Vec<&'static MaterialAnimConfig>> = Shared::new(Vec::new());
static MAT_STATES: Shared<BTreeMap<(InstanceHandle, u32, u32), bool>> =
    Shared::new(BTreeMap::new());

static MAT_ANIM_SCHEMA: [ParamField; 11] = [
    ParamField::required(c"anim_id", ParamType::Int).with_int_range(0, 65535),
    ParamField::optional(c"inactive_anim_id", ParamType::Int)
        .with_int_range(-1, 65535)
        .with_default_int(-1),
    ParamField::optional(c"mat_group", ParamType::Int)
        .with_int_range(-1, 255)
        .with_default_int(-1),
    ParamField::optional(c"jump_to_end", ParamType::Bool).with_default_bool(false),
    ParamField::optional(c"edge_only", ParamType::Bool).with_default_bool(true),
    ParamField::optional(c"states", ParamType::IntArray),
    ParamField::optional(c"custom_states", ParamType::IntArray),
    ParamField::optional(c"match_all", ParamType::Bool).with_default_bool(false),
    ParamField::optional(c"part_slot", ParamType::Int)
        .with_int_range(-1, 4)
        .with_default_int(-1),
    ParamField::optional(c"roles", ParamType::IntArray),
    ParamField::optional(c"motions", ParamType::IntArray),
];

unsafe extern "C" fn mat_anim_instantiate(
    _target: EquipmentTarget,
    params: *const ParamView,
) -> InstanceHandle {
    let Some(view) = (unsafe { params.as_ref() }) else {
        return 0;
    };
    let Some(trigger) = TriggerSpec::parse(view) else {
        return 0;
    };
    let Some(anim_id) = view.get_int(c"anim_id").filter(|v| (0..=65535).contains(v)) else {
        return 0;
    };
    let inactive_anim_id = view.get_int(c"inactive_anim_id").unwrap_or(-1) as i32;
    let mat_group = view.get_int(c"mat_group").unwrap_or(-1) as i16;
    let jump_to_end = view.get_bool(c"jump_to_end").unwrap_or(false);
    let edge_only = view.get_bool(c"edge_only").unwrap_or(true);
    push_instance(
        &MAT_ANIMS,
        MaterialAnimConfig {
            anim_id: anim_id as u16,
            inactive_anim_id,
            mat_group,
            jump_to_end,
            edge_only,
            trigger,
        },
    )
}

unsafe extern "C" fn mat_anim_update(handle: InstanceHandle, ctx: *const PartUpdateContext) {
    let Some(cfg) = get_instance(&MAT_ANIMS, handle) else {
        return;
    };
    let Some(ctx) = (unsafe { ctx.as_ref() }) else {
        return;
    };
    let active = cfg.trigger.matches(ctx);
    let unchanged = MAT_STATES.with(|states| {
        let prev = states.get(&(handle, ctx.actor, ctx.part)).copied();
        if cfg.edge_only && prev == Some(active) {
            return true;
        }
        states.insert((handle, ctx.actor, ctx.part), active);
        false
    });
    if unchanged {
        return;
    }
    let target_anim = if active {
        Some(cfg.anim_id)
    } else if cfg.inactive_anim_id >= 0 {
        Some(cfg.inactive_anim_id as u16)
    } else {
        None
    };
    if let Some(anim) = target_anim {
        unsafe { part_fx::play_material_anim(ctx.part, cfg.mat_group, anim, cfg.jump_to_end) };
    }
}

unsafe extern "C" fn mat_anim_detach(handle: InstanceHandle, actor: u32, part: u32) {
    MAT_STATES.with(|states| {
        states.remove(&(handle, actor, part));
    });
}

static MAT_ANIM_TEMPLATE: EffectTemplate = {
    let mut t = EffectTemplate::new(c"mhgu:material_anim", &MAT_ANIM_SCHEMA, mat_anim_instantiate);
    t.on_part_update = Some(mat_anim_update);
    t.on_detach = Some(mat_anim_detach);
    t
};

// ============================================================================
// mhgu:bone_gimmick
// ============================================================================

struct BoneGimmickConfig {
    lmt: Option<&'static CStr>,
    bank: i8,
    slot: u16,
    inactive_slot: i16,
    stop_when_inactive: bool,
    layer: u32,
    blend: f32,
    frame: f32,
    restart_on_enter: bool,
    trigger: TriggerSpec,
}

static BONE_GIMMICKS: Shared<Vec<&'static BoneGimmickConfig>> = Shared::new(Vec::new());
static BONE_STATES: Shared<BTreeMap<(InstanceHandle, u32, u32), bool>> =
    Shared::new(BTreeMap::new());

static BONE_GIMMICK_SCHEMA: [ParamField; 15] = [
    ParamField::optional(c"lmt", ParamType::ResourcePath),
    ParamField::optional(c"bank", ParamType::Int)
        .with_int_range(-1, 15)
        .with_default_int(-1),
    ParamField::required(c"slot", ParamType::Int).with_int_range(0, 255),
    ParamField::optional(c"inactive_slot", ParamType::Int)
        .with_int_range(-1, 255)
        .with_default_int(-1),
    ParamField::optional(c"stop_when_inactive", ParamType::Bool).with_default_bool(true),
    ParamField::optional(c"layer", ParamType::Int)
        .with_int_range(0, 3)
        .with_default_int(1),
    ParamField::optional(c"blend", ParamType::Float)
        .with_float_range(0.0, 60.0)
        .with_default_float(0.0),
    ParamField::optional(c"frame", ParamType::Float)
        .with_float_range(0.0, 10000.0)
        .with_default_float(0.0),
    ParamField::optional(c"restart_on_enter", ParamType::Bool).with_default_bool(true),
    ParamField::optional(c"states", ParamType::IntArray),
    ParamField::optional(c"custom_states", ParamType::IntArray),
    ParamField::optional(c"match_all", ParamType::Bool).with_default_bool(false),
    ParamField::optional(c"part_slot", ParamType::Int)
        .with_int_range(-1, 4)
        .with_default_int(-1),
    ParamField::optional(c"roles", ParamType::IntArray),
    ParamField::optional(c"motions", ParamType::IntArray),
];

unsafe extern "C" fn bone_gimmick_instantiate(
    _target: EquipmentTarget,
    params: *const ParamView,
) -> InstanceHandle {
    let Some(view) = (unsafe { params.as_ref() }) else {
        return 0;
    };
    let Some(trigger) = TriggerSpec::parse(view) else {
        return 0;
    };
    let lmt = view.get_cstr(c"lmt").map(leak_cstr);
    let bank = view.get_int(c"bank").unwrap_or(-1) as i8;
    if lmt.is_none() && bank < 0 {
        return 0;
    }
    let Some(slot) = view.get_int(c"slot").filter(|v| (0..=255).contains(v)) else {
        return 0;
    };
    let inactive_slot = view.get_int(c"inactive_slot").unwrap_or(-1) as i16;
    let stop_when_inactive = view.get_bool(c"stop_when_inactive").unwrap_or(true);
    let layer = view.get_int(c"layer").unwrap_or(1) as u32;
    let blend = view.get_f32(c"blend").unwrap_or(0.0);
    let frame = view.get_f32(c"frame").unwrap_or(0.0);
    let restart_on_enter = view.get_bool(c"restart_on_enter").unwrap_or(true);
    push_instance(
        &BONE_GIMMICKS,
        BoneGimmickConfig {
            lmt,
            bank,
            slot: slot as u16,
            inactive_slot,
            stop_when_inactive,
            layer,
            blend,
            frame,
            restart_on_enter,
            trigger,
        },
    )
}

unsafe extern "C" fn bone_gimmick_preload(handle: InstanceHandle, _actor: u32) {
    if let Some(cfg) = get_instance(&BONE_GIMMICKS, handle)
        && let Some(lmt) = cfg.lmt
    {
        let _ = resource::request(DTI_LMT, lmt);
    }
}

unsafe extern "C" fn bone_gimmick_update(handle: InstanceHandle, ctx: *const PartUpdateContext) {
    let Some(cfg) = get_instance(&BONE_GIMMICKS, handle) else {
        return;
    };
    let Some(ctx) = (unsafe { ctx.as_ref() }) else {
        return;
    };
    let bank = if cfg.bank >= 0 {
        cfg.bank as u32
    } else if let Some(lmt) = cfg.lmt {
        let Some(res) = resource::load(DTI_LMT, lmt) else {
            return;
        };
        let Some(b) = (unsafe { part_fx::bind_lmt_bank(ctx.part, res, 8, 15) }) else {
            return;
        };
        b
    } else {
        return;
    };
    unsafe { part_fx::ensure_motion_layers(ctx.part, cfg.layer + 1) };

    let active = cfg.trigger.matches(ctx);
    let prev = BONE_STATES.with(|states| states.insert((handle, ctx.actor, ctx.part), active));
    if active {
        let restart = cfg.restart_on_enter && prev != Some(true);
        unsafe {
            part_fx::play_motion_layer(
                ctx.part,
                cfg.layer,
                bank,
                cfg.slot,
                cfg.blend,
                cfg.frame,
                restart,
            );
        }
    } else if cfg.inactive_slot >= 0 {
        let restart = cfg.restart_on_enter && prev == Some(true);
        unsafe {
            part_fx::play_motion_layer(
                ctx.part,
                cfg.layer,
                bank,
                cfg.inactive_slot as u16,
                cfg.blend,
                cfg.frame,
                restart,
            );
        }
    } else if cfg.stop_when_inactive {
        unsafe { part_fx::stop_motion_layer(ctx.part, cfg.layer) };
    }
}

unsafe extern "C" fn bone_gimmick_detach(handle: InstanceHandle, actor: u32, part: u32) {
    BONE_STATES.with(|states| {
        states.remove(&(handle, actor, part));
    });
}

static BONE_GIMMICK_TEMPLATE: EffectTemplate = {
    let mut t = EffectTemplate::new(
        c"mhgu:bone_gimmick",
        &BONE_GIMMICK_SCHEMA,
        bone_gimmick_instantiate,
    );
    t.on_preload = Some(bone_gimmick_preload);
    t.on_part_update = Some(bone_gimmick_update);
    t.on_detach = Some(bone_gimmick_detach);
    t
};

// ============================================================================
// mhgu:sound_bank
// ============================================================================

struct SoundBankConfig {
    srqr_path: Option<&'static CStr>,
    archive: Option<&'static CStr>,
    srqr_no: Option<u16>,
    target_weapon_kind: Option<u8>,
    bind_slot: i8,
    enter_cue: i16,
    exit_cue: i16,
    use_native_bank_slot: i8,
    priority: i16,
    trigger: TriggerSpec,
}

#[derive(Clone, Copy, Default)]
struct SoundState {
    bound: bool,
    was_active: Option<bool>,
}

static SOUND_BANKS: Shared<Vec<&'static SoundBankConfig>> = Shared::new(Vec::new());
static SOUND_STATES: Shared<BTreeMap<(InstanceHandle, u32, u32), SoundState>> =
    Shared::new(BTreeMap::new());

static SOUND_BANK_SCHEMA: [ParamField; 14] = [
    ParamField::optional(c"srqr_path", ParamType::ResourcePath),
    ParamField::optional(c"archive", ParamType::ResourcePath),
    ParamField::optional(c"srqr_no", ParamType::Int).with_int_range(200, 65535),
    ParamField::optional(c"bind_slot", ParamType::Int)
        .with_int_range(-1, 13)
        .with_default_int(-1),
    ParamField::optional(c"enter_cue", ParamType::Int)
        .with_int_range(-1, 255)
        .with_default_int(-1),
    ParamField::optional(c"exit_cue", ParamType::Int)
        .with_int_range(-1, 255)
        .with_default_int(-1),
    ParamField::optional(c"use_native_bank_slot", ParamType::Int)
        .with_int_range(-1, 13)
        .with_default_int(-1),
    ParamField::optional(c"priority", ParamType::Int)
        .with_int_range(-32768, 32767)
        .with_default_int(0),
    ParamField::optional(c"states", ParamType::IntArray),
    ParamField::optional(c"custom_states", ParamType::IntArray),
    ParamField::optional(c"match_all", ParamType::Bool).with_default_bool(false),
    ParamField::optional(c"part_slot", ParamType::Int)
        .with_int_range(-1, 4)
        .with_default_int(-1),
    ParamField::optional(c"roles", ParamType::IntArray),
    ParamField::optional(c"motions", ParamType::IntArray),
];

unsafe extern "C" fn sound_bank_instantiate(
    target: EquipmentTarget,
    params: *const ParamView,
) -> InstanceHandle {
    let Some(view) = (unsafe { params.as_ref() }) else {
        return 0;
    };
    let Some(trigger) = TriggerSpec::parse(view) else {
        return 0;
    };
    let srqr_path = view.get_cstr(c"srqr_path").map(leak_cstr);
    let archive = view.get_cstr(c"archive").map(leak_cstr);
    let srqr_no = view.get_int(c"srqr_no").map(|v| v as u16);
    if archive.is_some()
        && (srqr_no.is_none_or(|n| n < 200) || target.kind != EquipmentTargetKind::NativeWeapon)
    {
        return 0;
    }
    let bind_slot = view.get_int(c"bind_slot").unwrap_or(-1) as i8;
    let enter_cue = view.get_int(c"enter_cue").unwrap_or(-1) as i16;
    let exit_cue = view.get_int(c"exit_cue").unwrap_or(-1) as i16;
    let use_native_bank_slot = view.get_int(c"use_native_bank_slot").unwrap_or(-1) as i8;
    let priority = view.get_int(c"priority").unwrap_or(0) as i16;

    let has_action = srqr_path.is_some()
        || (archive.is_some() && srqr_no.is_some())
        || (use_native_bank_slot >= 0 && (enter_cue >= 0 || exit_cue >= 0));
    if !has_action {
        return 0;
    }

    let target_weapon_kind = (target.kind == EquipmentTargetKind::NativeWeapon)
        .then_some(target.sub_kind);

    push_instance(
        &SOUND_BANKS,
        SoundBankConfig {
            srqr_path,
            archive,
            srqr_no,
            target_weapon_kind,
            bind_slot,
            enter_cue,
            exit_cue,
            use_native_bank_slot,
            priority,
            trigger,
        },
    )
}

unsafe extern "C" fn sound_bank_preload(handle: InstanceHandle, _actor: u32) {
    if let Some(cfg) = get_instance(&SOUND_BANKS, handle)
        && let Some(path) = cfg.srqr_path
    {
        let _ = resource::request(DTI_SRQR, path);
    }
}

unsafe extern "C" fn sound_bank_attach(
    handle: InstanceHandle,
    actor: u32,
    part: u32,
    _target: EquipmentTarget,
    _part_slot: u8,
) {
    let Some(cfg) = get_instance(&SOUND_BANKS, handle) else {
        return;
    };
    let bound = if cfg.bind_slot >= 0
        && let Some(path) = cfg.srqr_path
        && let Some(res) = resource::load(DTI_SRQR, path)
    {
        unsafe { part_fx::bind_native_sound_request(actor, cfg.bind_slot as u32, res) }
    } else {
        false
    };
    SOUND_STATES.with(|states| {
        states.insert(
            (handle, actor, part),
            SoundState {
                bound,
                was_active: None,
            },
        );
    });
}

unsafe fn sound_bank_play_cue(cfg: &SoundBankConfig, actor: u32, cue: i16) {
    if cue < 0 {
        return;
    }
    if cfg.use_native_bank_slot >= 0 {
        unsafe {
            part_fx::play_native_weapon_se(
                actor,
                cfg.use_native_bank_slot as u8,
                cue as u32,
                cfg.priority,
            );
        }
    } else if let Some(path) = cfg.srqr_path {
        if let Some(res) = resource::load(DTI_SRQR, path) {
            unsafe { part_fx::play_srqr_cue(actor, res, cue as u8) };
        }
    } else if cfg.bind_slot >= 0 {
        unsafe {
            part_fx::play_native_weapon_se(actor, cfg.bind_slot as u8, cue as u32, cfg.priority);
        }
    }
}

unsafe extern "C" fn sound_bank_update(handle: InstanceHandle, ctx: *const PartUpdateContext) {
    let Some(cfg) = get_instance(&SOUND_BANKS, handle) else {
        return;
    };
    let Some(ctx) = (unsafe { ctx.as_ref() }) else {
        return;
    };
    let mut state = SOUND_STATES.with(|states| {
        states
            .get(&(handle, ctx.actor, ctx.part))
            .copied()
            .unwrap_or_default()
    });
    if !state.bound
        && cfg.bind_slot >= 0
        && let Some(path) = cfg.srqr_path
        && let Some(res) = resource::load(DTI_SRQR, path)
    {
        state.bound =
            unsafe { part_fx::bind_native_sound_request(ctx.actor, cfg.bind_slot as u32, res) };
    }

    let active = cfg.trigger.matches(ctx);
    let prev = state.was_active;
    state.was_active = Some(active);
    SOUND_STATES.with(|states| {
        states.insert((handle, ctx.actor, ctx.part), state);
    });

    if active && prev != Some(true) {
        unsafe { sound_bank_play_cue(cfg, ctx.actor, cfg.enter_cue) };
    } else if !active && prev == Some(true) {
        unsafe { sound_bank_play_cue(cfg, ctx.actor, cfg.exit_cue) };
    }
}

unsafe extern "C" fn sound_bank_detach(handle: InstanceHandle, actor: u32, part: u32) {
    SOUND_STATES.with(|states| {
        states.remove(&(handle, actor, part));
    });
}

unsafe extern "C" fn sound_bank_resolve_arc(
    handle: InstanceHandle,
    case_id: u32,
    arg4: u32,
    arg5: u32,
) -> *const c_char {
    if case_id != 38 || arg5 < 200 {
        return core::ptr::null();
    }
    let Some(cfg) = get_instance(&SOUND_BANKS, handle) else {
        return core::ptr::null();
    };
    let (Some(archive), Some(srqr_no), Some(wk)) =
        (cfg.archive, cfg.srqr_no, cfg.target_weapon_kind)
    else {
        return core::ptr::null();
    };
    if arg4 == u32::from(wk) && arg5 == u32::from(srqr_no) {
        archive.as_ptr()
    } else {
        core::ptr::null()
    }
}

static SOUND_BANK_TEMPLATE: EffectTemplate = {
    let mut t = EffectTemplate::new(c"mhgu:sound_bank", &SOUND_BANK_SCHEMA, sound_bank_instantiate);
    t.on_preload = Some(sound_bank_preload);
    t.on_attach = Some(sound_bank_attach);
    t.on_part_update = Some(sound_bank_update);
    t.on_detach = Some(sound_bank_detach);
    t.resolve_arc = Some(sound_bank_resolve_arc);
    t
};

// ============================================================================
// mhgu:particle
// ============================================================================

#[derive(Clone, Copy, PartialEq, Eq)]
enum AnchorKind {
    PartJoint,
    ActorJoint,
    World,
}

struct ParticleConfig {
    pel: &'static CStr,
    selectors: Vec<u16>,
    anchor: AnchorKind,
    joint: i16,
    offset: Option<[f32; 3]>,
    joint_pose: bool,
    loop_while_active: bool,
    interval_frames: f32,
    stop_on_exit: bool,
    trigger: TriggerSpec,
}

#[derive(Default)]
struct ParticleState {
    was_active: bool,
    cooldown: f32,
    units: Vec<u32>,
}

static PARTICLES: Shared<Vec<&'static ParticleConfig>> = Shared::new(Vec::new());
static PARTICLE_STATES: Shared<BTreeMap<(InstanceHandle, u32, u32), ParticleState>> =
    Shared::new(BTreeMap::new());

static PARTICLE_SCHEMA: [ParamField; 16] = [
    ParamField::required(c"pel", ParamType::ResourcePath),
    ParamField::optional(c"selectors", ParamType::IntArray),
    ParamField::optional(c"eff_id", ParamType::Int).with_int_range(0, 65535),
    ParamField::optional(c"anchor", ParamType::Str).with_default_str(c"part_joint"),
    ParamField::optional(c"joint", ParamType::Int)
        .with_int_range(-1, 255)
        .with_default_int(0),
    ParamField::optional(c"offset", ParamType::FloatArray),
    ParamField::optional(c"joint_pose", ParamType::Bool).with_default_bool(false),
    ParamField::optional(c"loop_while_active", ParamType::Bool).with_default_bool(true),
    ParamField::optional(c"interval_frames", ParamType::Float)
        .with_float_range(0.0, 3600.0)
        .with_default_float(0.0),
    ParamField::optional(c"stop_on_exit", ParamType::Bool).with_default_bool(true),
    ParamField::optional(c"states", ParamType::IntArray),
    ParamField::optional(c"custom_states", ParamType::IntArray),
    ParamField::optional(c"match_all", ParamType::Bool).with_default_bool(false),
    ParamField::optional(c"part_slot", ParamType::Int)
        .with_int_range(-1, 4)
        .with_default_int(-1),
    ParamField::optional(c"roles", ParamType::IntArray),
    ParamField::optional(c"motions", ParamType::IntArray),
];

unsafe extern "C" fn particle_instantiate(
    _target: EquipmentTarget,
    params: *const ParamView,
) -> InstanceHandle {
    let Some(view) = (unsafe { params.as_ref() }) else {
        return 0;
    };
    let Some(trigger) = TriggerSpec::parse(view) else {
        return 0;
    };
    let Some(pel) = view.get_cstr(c"pel").map(leak_cstr) else {
        return 0;
    };
    let mut selectors = Vec::new();
    if let Some(eff_id) = view.get_int(c"eff_id") {
        if !(0..=65535).contains(&eff_id) {
            return 0;
        }
        selectors.push(eff_id as u16);
    }
    if let Some(arr) = view.get_i32_slice(c"selectors") {
        for &sel in arr {
            if !(0..=65535).contains(&sel) {
                return 0;
            }
            let s = sel as u16;
            if !selectors.contains(&s) {
                selectors.push(s);
            }
        }
    }
    if selectors.is_empty() {
        return 0;
    }
    let anchor = match view
        .get_cstr(c"anchor")
        .and_then(|s| s.to_str().ok())
        .unwrap_or("part_joint")
    {
        "part_joint" => AnchorKind::PartJoint,
        "actor_joint" => AnchorKind::ActorJoint,
        "world" => AnchorKind::World,
        _ => return 0,
    };
    let joint = view.get_int(c"joint").unwrap_or(0) as i16;
    let offset = if let Some(arr) = view.get_f32_slice(c"offset") {
        if arr.len() != 3 {
            return 0;
        }
        Some([arr[0], arr[1], arr[2]])
    } else {
        None
    };
    let joint_pose = view.get_bool(c"joint_pose").unwrap_or(false);
    let loop_while_active = view.get_bool(c"loop_while_active").unwrap_or(true);
    let interval_frames = view.get_f32(c"interval_frames").unwrap_or(0.0);
    let stop_on_exit = view.get_bool(c"stop_on_exit").unwrap_or(true);
    push_instance(
        &PARTICLES,
        ParticleConfig {
            pel,
            selectors,
            anchor,
            joint,
            offset,
            joint_pose,
            loop_while_active,
            interval_frames,
            stop_on_exit,
            trigger,
        },
    )
}

unsafe extern "C" fn particle_preload(handle: InstanceHandle, _actor: u32) {
    if let Some(cfg) = get_instance(&PARTICLES, handle) {
        let _ = resource::request(DTI_PEL, cfg.pel);
    }
}

unsafe fn build_particle_anchor(cfg: &ParticleConfig, ctx: &PartUpdateContext) -> Option<particle::Anchor> {
    match cfg.anchor {
        AnchorKind::PartJoint => {
            let parent = unsafe { Character::from_raw(ctx.part) }?.particle_parent()?;
            Some(if cfg.joint_pose {
                particle::Anchor::JointPose {
                    parent,
                    joint: cfg.joint,
                    offset: cfg.offset,
                }
            } else {
                particle::Anchor::Joint {
                    parent,
                    joint: cfg.joint,
                    offset: cfg.offset,
                }
            })
        }
        AnchorKind::ActorJoint => {
            let parent = unsafe { Character::from_raw(ctx.actor) }?.particle_parent()?;
            Some(if cfg.joint_pose {
                particle::Anchor::JointPose {
                    parent,
                    joint: cfg.joint,
                    offset: cfg.offset,
                }
            } else {
                particle::Anchor::Joint {
                    parent,
                    joint: cfg.joint,
                    offset: cfg.offset,
                }
            })
        }
        AnchorKind::World => {
            let (pos, yaw) =
                unsafe { hunter::world_offset(ctx.actor, cfg.offset.unwrap_or([0.0; 3])) };
            Some(particle::Anchor::World(pos, yaw))
        }
    }
}

unsafe extern "C" fn particle_update(handle: InstanceHandle, ctx: *const PartUpdateContext) {
    let Some(cfg) = get_instance(&PARTICLES, handle) else {
        return;
    };
    let Some(ctx) = (unsafe { ctx.as_ref() }) else {
        return;
    };
    let active = cfg.trigger.matches(ctx);

    if !active {
        let to_stop = PARTICLE_STATES.with(|states| {
            let Some(state) = states.get_mut(&(handle, ctx.actor, ctx.part)) else {
                return Vec::new();
            };
            let was = state.was_active;
            state.was_active = false;
            state.cooldown = 0.0;
            if was && cfg.stop_on_exit {
                core::mem::take(&mut state.units)
            } else {
                Vec::new()
            }
        });
        for unit in to_stop {
            unsafe { particle::stop_unit(unit) };
        }
        return;
    }

    let should_emit = PARTICLE_STATES.with(|states| {
        let state = states.entry((handle, ctx.actor, ctx.part)).or_default();
        if !state.was_active {
            true
        } else if !cfg.loop_while_active {
            false
        } else if cfg.interval_frames > 0.0 {
            state.cooldown -= ctx.delta_frames.max(0.0);
            state.cooldown <= 0.0
        } else {
            state.units.is_empty()
        }
    });
    if !should_emit {
        return;
    }

    let Some(pel_res) = resource::load(DTI_PEL, cfg.pel) else {
        return;
    };
    let Some(anchor) = (unsafe { build_particle_anchor(cfg, ctx) }) else {
        return;
    };
    let mut spawned = Vec::new();
    unsafe {
        part_fx::emit_pel_selectors(pel_res, &cfg.selectors, anchor, |unit| spawned.push(unit));
    }
    PARTICLE_STATES.with(|states| {
        let state = states.entry((handle, ctx.actor, ctx.part)).or_default();
        state.was_active = true;
        state.cooldown = if cfg.interval_frames > 0.0 {
            cfg.interval_frames
        } else {
            0.0
        };
        state.units.extend(spawned);
    });
}

unsafe extern "C" fn particle_detach(handle: InstanceHandle, actor: u32, part: u32) {
    let units = PARTICLE_STATES.with(|states| {
        states
            .remove(&(handle, actor, part))
            .map(|s| s.units)
            .unwrap_or_default()
    });
    for unit in units {
        unsafe { particle::stop_unit(unit) };
    }
}

unsafe extern "C" fn particle_release(_handle: InstanceHandle, unit: u32) {
    if unit == 0 {
        return;
    }
    PARTICLE_STATES.with(|states| {
        for state in states.values_mut() {
            state.units.retain(|&u| u != unit);
        }
    });
}

static PARTICLE_TEMPLATE: EffectTemplate = {
    let mut t = EffectTemplate::new(c"mhgu:particle", &PARTICLE_SCHEMA, particle_instantiate);
    t.on_preload = Some(particle_preload);
    t.on_part_update = Some(particle_update);
    t.on_detach = Some(particle_detach);
    t.on_particle_release = Some(particle_release);
    t
};

pub(super) fn register_all() {
    for tpl in [
        &DRAW_GROUP_TEMPLATE,
        &MAT_ANIM_TEMPLATE,
        &BONE_GIMMICK_TEMPLATE,
        &SOUND_BANK_TEMPLATE,
        &PARTICLE_TEMPLATE,
    ] {
        let _ = register_builtin_template(tpl);
    }
}
