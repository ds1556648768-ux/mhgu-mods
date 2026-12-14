//! Dalamadur meteor rain (`uShell029` subtypes 2/3/4) and mineable Shattered Omen
//! meteorite nodes (`uShell038`, MH4U `0x76DA88`, `0xC7D268`, `0xC846C0`).
//!
//! Uses all 6 verified XZ coordinate tables from MH4U `0xD25968` (`0x10B6590..0x10B6770`),
//! exact cadence intervals (`150` / `80` / `90`), mode 3 `7200`-frame cooldown, and
//! `1800`-frame mineable meteorite nodes yielding *Shattered Omen* (`40687`) & native GU ores.
use crate::{
    effects::Effect,
    mining::is_g_rank,
    port,
    shared::{ENCOUNTER, SOUND_BODY},
};
use alloc::vec::Vec;
use mhgu_sdk::{
    monster::{
        context::MonsterContext,
        world::{GatherDropRow, GatherKind, GatherNodeHandle, GatherNodeSpec, WorldAttack},
    },
    particle::Anchor,
    sync::Shared,
};

const CUE_METEOR_WARN: u16 = 210;
const CUE_METEOR_NODE_SPAWN: u16 = 213;
const CUE_METEOR_NODE_DESPAWN: u16 = 214;
const MODE3_COOLDOWN: f32 = 7200.0;
const METEOR_NODE_LIFETIME: f32 = 1800.0;
const METEOR_SPAWN_Y: f32 = 10000.0;

// Exact 6 XZ coordinate tables from MH4U `main.elf` `0xD25968` -> `0x10B6590..0x10B6770`.
const OFFSET_TABLE_0: &[(f32, f32)] = &[
    (-480.0, -720.0),
    (-400.0, 10.0),
    (780.0, -340.0),
    (500.0, -1020.0),
    (1000.0, 300.0),
    (280.0, 50.0),
    (60.0, -1250.0),
    (-860.0, -600.0),
    (-140.0, -610.0),
    (-400.0, -380.0),
    (600.0, 840.0),
    (-30.0, -30.0),
    (300.0, -460.0),
    (610.0, 30.0),
    (-860.0, 110.0),
    (790.0, 640.0),
    (-200.0, 1200.0),
    (-580.0, 1100.0),
    (200.0, 800.0),
    (1100.0, 600.0),
];

const OFFSET_TABLE_1: &[(f32, f32)] = &[
    (940.0, -560.0),
    (550.0, 1180.0),
    (-1000.0, 370.0),
    (-310.0, -600.0),
    (40.0, 750.0),
    (-240.0, 1400.0),
    (610.0, -1050.0),
    (4.0, -1000.0),
    (-1000.0, -300.0),
    (-560.0, -1110.0),
    (1170.0, -50.0),
    (1060.0, 530.0),
    (-500.0, 240.0),
    (560.0, -80.0),
    (-170.0, -1260.0),
    (-30.0, -35.0),
    (1160.0, -270.0),
    (740.0, -1000.0),
    (90.0, -1270.0),
];

const OFFSET_TABLE_2: &[(f32, f32)] = &[
    (170.0, -100.0),
    (660.0, 20.0),
    (540.0, 410.0),
    (710.0, -610.0),
    (-700.0, -340.0),
    (950.0, 100.0),
    (50.0, 900.0),
    (-330.0, 420.0),
    (-280.0, -210.0),
    (590.0, -1000.0),
    (40.0, 20.0),
    (120.0, -960.0),
    (340.0, -710.0),
    (200.0, 400.0),
    (360.0, -110.0),
];

const SPECIAL_ABS_0: &[(f32, f32)] = &[(-2112.0, 2087.0), (-485.0, -92.0), (-1646.0, 3188.0)];
const SPECIAL_ABS_1: &[(f32, f32)] = &[(1551.0, 1167.0), (-485.0, -92.0), (799.0, -777.0)];
const SPECIAL_ABS_2: &[(f32, f32)] = &[(751.0, 2981.0), (-757.0, 3738.0)];

// Verified HR (`0x1001472`) & G-Rank (`0x1002926`) meteorite mining drop tables using
// Shattered Omen (`40687`) + equivalent native GU ores (`332` Novacrystal, `329` Carbalite,
// `334` Fucium, `333` Purecrystal, `330` Eltalite).
static METEOR_DROPS_HR: [GatherDropRow; 5] = [
    GatherDropRow::new(50, 1, 40687),
    GatherDropRow::new(30, 1, 329),
    GatherDropRow::new(12, 1, 334),
    GatherDropRow::new(8, 1, 332),
    GatherDropRow::END,
];

static METEOR_DROPS_G: [GatherDropRow; 4] = [
    GatherDropRow::new(80, 1, 40687),
    GatherDropRow::new(12, 1, 330),
    GatherDropRow::new(8, 1, 333),
    GatherDropRow::END,
];

struct FallingMeteor {
    subtype: u8, // 2 = heavy, 3 = heavy + Shattered Omen node, 4 = light
    pos: [f32; 3],
    floor_y: f32,
    vy: f32,
    remaining: f32,
    contact: Option<u32>,
    fx: Option<Effect>,
    /// True once the landing sweep has been submitted so the contact stays alive for one GU
    /// collision pass before cancellation on the next tick.
    impacted: bool,
}

struct LiveMeteorNode {
    fx: Option<Effect>,
    handle: GatherNodeHandle,
    pos: [f32; 3],
    remaining: f32,
}

struct MeteorScheduler {
    mode: u8,
    anchor_xz: [f32; 2],
    spawned_count: u16,
    duration: f32,
    next_delay: f32,
    table_idx: usize,
    table_cursor: usize,
    mode3_cooldown: f32,
    rng: u32,
    bursts: Vec<(f32, Effect)>,
    falling: Vec<FallingMeteor>,
    nodes: Vec<LiveMeteorNode>,
}

impl MeteorScheduler {
    const fn new() -> Self {
        Self {
            mode: 0,
            anchor_xz: [0.0, 0.0],
            spawned_count: 0,
            duration: 0.0,
            next_delay: 0.0,
            table_idx: 0,
            table_cursor: 0,
            mode3_cooldown: 0.0,
            rng: 0x2408_3191,
            bursts: Vec::new(),
            falling: Vec::new(),
            nodes: Vec::new(),
        }
    }

    fn next_rand(&mut self) -> u32 {
        let mut x = self.rng;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.rng = x;
        x
    }
}

static SCHED: Shared<MeteorScheduler> = Shared::new(MeteorScheduler::new());

/// Release all gather nodes and clear scheduler state on actor destruction (`0xC9D98`).
/// Native `WorldAttack` contacts owned by the destroyed actor are retired automatically by GU/SDK.
pub fn teardown_without_actor() {
    let mut old_nodes = Vec::new();
    SCHED.with(|s| {
        s.mode = 0;
        s.duration = 0.0;
        s.spawned_count = 0;
        s.mode3_cooldown = 0.0;
        s.bursts.clear();
        s.falling.clear();
        for n in s.nodes.drain(..) {
            old_nodes.push(n.handle);
        }
    });
    for handle in old_nodes {
        handle.unregister();
    }
}

pub fn clear(ctx: &MonsterContext<'_>) {
    let mut old_contacts = Vec::new();
    let mut old_nodes = Vec::new();
    SCHED.with(|s| {
        s.mode = 0;
        s.duration = 0.0;
        s.spawned_count = 0;
        s.bursts.clear();
        for m in s.falling.drain(..) {
            if let Some(id) = m.contact {
                old_contacts.push(id);
            }
        }
        for n in s.nodes.drain(..) {
            old_nodes.push(n.handle);
        }
    });
    for id in old_contacts {
        ctx.cancel_world_attack(id);
    }
    for handle in old_nodes {
        handle.unregister();
    }
}

/// Start a meteor barrage (`mode = 1..=9`, `duration` in GU frames).
/// Mode 3 respects the verified `7200`-frame cooldown and degrades to mode 2 while on cooldown.
pub fn start_mode(ctx: &MonsterContext<'_>, requested_mode: u8, duration: f32) {
    if requested_mode == 0 || duration <= 0.0 {
        return;
    }
    let anchor = ctx
        .primary_target_position()
        .map(|p| [p[0], p[2]])
        .unwrap_or([0.0, 0.0]);
    SCHED.with(|s| {
        let mode = if requested_mode == 3 && s.mode3_cooldown > 0.0 {
            2
        } else {
            requested_mode
        };
        if mode == 3 {
            s.mode3_cooldown = MODE3_COOLDOWN;
        }
        s.mode = mode;
        s.anchor_xz = anchor;
        s.spawned_count = 0;
        s.duration = duration;
        s.next_delay = 30.0;
        s.table_idx = (s.next_rand() as usize) % 3;
        s.table_cursor = 0;
    });
}

fn interval_for_mode(mode: u8) -> f32 {
    match mode {
        1 => 150.0,
        2 | 3 => 80.0,
        _ => 90.0,
    }
}

fn spawn_one_meteor(
    ctx: &mut MonsterContext<'_>,
    mode: u8,
    count: u16,
    anchor: [f32; 2],
) -> FallingMeteor {
    let stage = ENCOUNTER.with(|e| e.stage_progress().clamp(0, 2) as usize);
    let (x, z, start_y, subtype) = SCHED.with(|s| {
        if count == 0 {
            let y0 = ctx.primary_target_position().map_or(0.0, |p| p[1]) + 9000.0;
            let st = if mode == 1 { 4 } else { 2 };
            return (anchor[0], anchor[1], y0, st);
        }
        if mode == 3 && count == 1 {
            let abs_tbl: &[(f32, f32)] = match stage {
                0 => SPECIAL_ABS_0,
                1 => SPECIAL_ABS_1,
                _ => SPECIAL_ABS_2,
            };
            let pick = (s.next_rand() as usize) % abs_tbl.len();
            let (sx, sz) = abs_tbl[pick];
            return (sx, sz, METEOR_SPAWN_Y, 3u8);
        }
        let tbl: &[(f32, f32)] = match s.table_idx % 3 {
            0 => OFFSET_TABLE_0,
            1 => OFFSET_TABLE_1,
            _ => OFFSET_TABLE_2,
        };
        let (ox, oz) = tbl[s.table_cursor % tbl.len()];
        s.table_cursor = s.table_cursor.wrapping_add(1);
        let st = if mode == 1 { 4 } else { 2 };
        (anchor[0] + ox, anchor[1] + oz, METEOR_SPAWN_Y, st)
    });

    let floor_y = ctx.character().floor_at([x, 2500.0, z]).unwrap_or(0.0);
    let (vy, row) = if subtype == 4 {
        (-70.0, port::HDE_SHELL_METEOR_LIGHT)
    } else {
        (-90.0, port::HDE_SHELL_METEOR_HEAVY)
    };
    let pos = [x, start_y.min(floor_y + 3600.0), z];
    let contact = ctx.spawn_world_attack(&WorldAttack {
        row,
        yaw: 0,
        position: pos,
        scale: 1.0,
        delay: 0.0,
        elapsed: 0.0,
        damage_flags: 0,
    });
    SOUND_BODY.play_monster_cue_at(ctx, CUE_METEOR_WARN, [x, floor_y, z]);
    // 0xC7CEDC uses the ground projection for cue 210 only. Subtypes
    // 2..4 attach one em024_003 to the falling shell with pitch 0x4000.

    FallingMeteor {
        subtype,
        pos,
        floor_y,
        vy,
        remaining: 180.0,
        contact,
        fx: None,
        impacted: false,
    }
}

// Bound the lifetime of world bursts even if the converted generator loops.
fn burst(ctx: &MonsterContext<'_>, route: usize, pos: [f32; 3]) {
    if let Some(fx) = Effect::spawn(ctx, route, Anchor::World(pos, 0)) {
        SCHED.with(|s| s.bursts.push((30.0, fx)));
    }
}

pub fn update(ctx: &mut MonsterContext<'_>, dt: f32) {
    let dead = ENCOUNTER.with(|e| e.is_dead());
    if dead {
        clear(ctx);
        return;
    }

    // 1. Advance mode timer & spawn scheduled meteors.
    let spawn_req = SCHED.with(|s| {
        if s.mode3_cooldown > 0.0 {
            s.mode3_cooldown = (s.mode3_cooldown - dt).max(0.0);
        }
        if s.mode == 0 {
            return None;
        }
        s.duration -= dt;
        if s.duration <= 0.0 {
            s.mode = 0;
            return None;
        }
        s.next_delay -= dt;
        if s.next_delay <= 0.0 {
            let count = s.spawned_count;
            s.spawned_count = s.spawned_count.saturating_add(1);
            s.next_delay = interval_for_mode(s.mode);
            Some((s.mode, count, s.anchor_xz))
        } else {
            None
        }
    });
    if let Some((mode, count, anchor)) = spawn_req {
        let meteor = spawn_one_meteor(ctx, mode, count, anchor);
        SCHED.with(|s| s.falling.push(meteor));
    }

    // 2. Step falling meteors, sweep HDE contacts, and keep landing sweep active for one full
    // GU collision pass before cancelling on the following tick.
    let visible = ctx.in_active_area();
    let (mut falling, mut bursts) = SCHED.with(|s| {
        (
            core::mem::take(&mut s.falling),
            core::mem::take(&mut s.bursts),
        )
    });
    bursts.retain_mut(|(remaining, _)| {
        *remaining -= dt;
        visible && *remaining > 0.0
    });
    SCHED.with(|s| s.bursts = bursts);
    let mut impacts = Vec::new();
    falling.retain_mut(|m| {
        if m.impacted {
            if let Some(id) = m.contact.take() {
                ctx.cancel_world_attack(id);
            }
            return false;
        }
        m.remaining -= dt;
        let next_y = m.pos[1] + m.vy * dt;
        let landed = next_y <= m.floor_y || m.remaining <= 0.0;
        m.pos[1] = if landed { m.floor_y } else { next_y };
        if let Some(id) = m.contact {
            ctx.sustain_world_attack_swept(id, m.pos);
        }
        if landed {
            m.fx = None;
            impacts.push((m.subtype, m.pos));
            m.impacted = true;
        } else if !visible {
            m.fx = None;
        } else if let Some(fx) = &m.fx {
            fx.follow(m.pos);
        } else {
            m.fx = Effect::spawn(
                ctx,
                port::FX_EM024_003,
                Anchor::RotatedWorld(m.pos, [0x4000, 0, 0]),
            );
        }
        true
    });
    SCHED.with(|s| s.falling = falling);

    for (subtype, pos) in impacts {
        // 0xC7D268 selects uShell003 rows 113 / 126, both (35, 4).
        burst(ctx, port::FX_EM024_005, pos);
        if subtype == 3 {
            SOUND_BODY.play_monster_cue_at(ctx, CUE_METEOR_NODE_SPAWN, pos);
            let drops: &'static [GatherDropRow] = if is_g_rank() {
                &METEOR_DROPS_G
            } else {
                &METEOR_DROPS_HR
            };
            let spec = GatherNodeSpec {
                area: ctx.character().area(),
                position: pos,
                radius: 350.0,
                height: 200.0,
                count: 1,
                lifetime_frames: METEOR_NODE_LIFETIME,
                kind: GatherKind::Mining,
                drops,
            };
            if let Some(handle) = GatherNodeHandle::spawn(&spec) {
                SCHED.with(|s| {
                    s.nodes.push(LiveMeteorNode {
                        fx: None,
                        handle,
                        pos,
                        remaining: METEOR_NODE_LIFETIME,
                    });
                });
            }
        }
    }

    // 3. Track mineable meteorite lifetimes & despawn cues (`214` + `FX_EM024_007`).
    let mut nodes = SCHED.with(|s| core::mem::take(&mut s.nodes));
    nodes.retain_mut(|n| {
        n.remaining -= dt;
        if n.remaining <= 0.0 || !n.handle.is_active() {
            n.fx = None;
            n.handle.unregister();
            SOUND_BODY.play_monster_cue_at(ctx, CUE_METEOR_NODE_DESPAWN, n.pos);
            burst(ctx, port::FX_EM024_007, n.pos);
            return false;
        }
        if !visible {
            n.fx = None;
        } else if n.fx.is_none() {
            n.fx = Effect::spawn(ctx, port::FX_EM024_006, Anchor::World(n.pos, 0));
        }
        true
    });
    SCHED.with(|s| s.nodes = nodes);
}
