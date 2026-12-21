//! Dalamadur meteor rain (`uShell029` subtypes 2/3/4 and 5/6/7) and mineable Shattered Omen
//! meteorite nodes (`uShell038`, MH4U `0x76DA88`, `0xC7D268`, `0xC846C0`).
//!
//! Uses all 6 verified XZ coordinate tables from MH4U `0xD25968` (`0x10B6590..0x10B6770`),
//! exact cadence intervals (`150` / `80` / `90`), mode 3 `7200`-frame cooldown, and
//! `1800`-frame mineable meteorite nodes yielding *Shattered Omen* (`40687`) & native GU ores.
use super::{effects::Effect, encounter::STANCE_TRANSITIONS, mining::is_g_rank};
use alloc::vec::Vec;
use mhgu_sdk::{
    gather::{GatherDropRow, GatherKind, GatherNodeHandle, GatherNodeSpec},
    hunter::Hunter,
    monster::{ActionId, context::MonsterContext, world::WorldAttack},
    particle::Anchor,
    stage::{self, trace_with_object},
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

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Rock {
    Heavy,    // 2 / 5
    Mineable, // 3 / 6
    Light,    // 4 / 7
}

struct FallingMeteor {
    kind: Rock,
    sound_timer: f32,
    pos: [f32; 3],
    vy: f32,
    remaining: f32,
    contact: Option<u32>,
    fx: Option<Effect>,
    /// True once the landing sweep has been submitted so the contact stays alive for one GU
    /// collision pass before cancellation on the next tick.
    retired: bool,
}

struct LiveMeteorNode {
    fx: Option<Effect>,
    handle: GatherNodeHandle,
    object: u8,
    pos: [f32; 3],
    remaining: f32,
}

pub(super) struct MeteorScheduler {
    mode: u8,
    anchor: [f32; 3],
    spawned_count: u16,
    duration: f32,
    next_delay: f32,
    table_idx: usize,
    table_cursor: usize,
    mode3_cooldown: f32,
    special_roll: usize,
    bursts: Vec<(f32, Effect)>,
    falling: Vec<FallingMeteor>,
    nodes: Vec<LiveMeteorNode>,
}

impl MeteorScheduler {
    pub(super) const fn new() -> Self {
        Self {
            mode: 0,
            anchor: [0.0; 3],
            spawned_count: 0,
            duration: 0.0,
            next_delay: 0.0,
            table_idx: 0,
            table_cursor: 0,
            mode3_cooldown: 0.0,
            special_roll: 0,
            bursts: Vec::new(),
            falling: Vec::new(),
            nodes: Vec::new(),
        }
    }
}

/// Release all gather nodes and clear scheduler state on actor destruction (`0xC9D98`).
/// Native `WorldAttack` contacts owned by the destroyed actor are retired automatically by GU/SDK.
pub fn teardown_without_actor(pair: &super::Pair) {
    let mut old_nodes = Vec::new();
    pair.meteors.with(|s| {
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
    let pair = crate::pair(ctx);
    let mut old_contacts = Vec::new();
    let mut old_nodes = Vec::new();
    pair.meteors.with(|s| {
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

// 773F34 -> 77274C for both species. The table, seed and target belong
// to the body command that started this rain, even after it has ended.
pub(crate) fn schedule(ctx: &MonsterContext<'_>, action: ActionId) {
    let slot = action.slot;
    let (mode, table, duration, delay) = match (action.group, slot) {
        (1, 6..=11) => {
            let i = usize::from(slot - 6);
            let mode = if i < 3 { 1 } else { 3 };
            let duration = if i % 3 == 0 { 1200. } else { 2100. };
            (
                mode,
                i % 3,
                duration,
                [216., 276., 250., 226., 282., 262.][i],
            )
        }
        (2, 0..=5) => {
            let tr = STANCE_TRANSITIONS[usize::from(slot)];
            let delay = [960., 710., 800.][usize::from(tr.from)];
            (tr.meteor_mode, 2, tr.meteor_duration, delay)
        }
        (7, 3 | 4 | 24..=26 | 44..=46) => (2, usize::from(slot / 20), 480., 30.),
        (7, 65..=85) => {
            let mode = if matches!(slot, 65..=67 | 70..=72 | 75..=77 | 83) {
                1
            } else {
                2
            };
            let table = match slot {
                70..=74 => 0,
                75..=79 | 82 => 1,
                _ => 2,
            };
            (mode, table, 300., 60.)
        }
        _ => return,
    };
    let seed = usize::from(ctx.action_seed());
    let target = ctx.primary_target_position().unwrap_or([0.; 3]);
    crate::pair(ctx).meteors.with(|rain| {
        rain.mode = match mode {
            3 if rain.mode3_cooldown > 0. => 2,
            3 => {
                rain.mode3_cooldown = MODE3_COOLDOWN;
                3
            }
            m => m,
        };
        rain.anchor = target;
        rain.spawned_count = 0;
        rain.duration = duration + delay;
        rain.next_delay = delay;
        rain.table_idx = table;
        rain.table_cursor = seed;
        rain.special_roll = seed;
    });
}

// C7CEDC projects the warning sound onto the vertical path at the
// local listener's height. C7D268 tests the actual moving segment instead.
fn warning_height(start: f32) -> f32 {
    unsafe { Hunter::local() }.map_or(start, |h| {
        h.character().position()[1].clamp(start - 20000., start)
    })
}

fn landing(ctx: &MonsterContext<'_>, start: [f32; 3], end: [f32; 3]) -> Option<([f32; 3], u8)> {
    trace_with_object(ctx.character().area(), start, end, 16, 64)
        .filter(|(hit, _)| hit.kind & 0x11 != 0)
        .map(|(hit, id)| (hit.position, id))
}

// D25968 populates FDC964 at startup. Its file-backed zeroes are not centers.
const A: (f32, f32) = (-1977., 2269.);
const B: (f32, f32) = (796., 472.);
const C: (f32, f32) = (-503., 3651.);
const CENTERS: [(u16, (f32, f32), (f32, f32)); 6] = [
    (11, A, B),
    (10, B, C),
    (19, C, A),
    (19, A, C),
    (11, B, A),
    (12, C, B),
];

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
    anchor: [f32; 3],
) -> FallingMeteor {
    let pair = crate::pair(ctx);
    let aimed = if mode == 1 { Rock::Light } else { Rock::Heavy };
    let (x, z, start_y, kind) = pair.meteors.with(|s| {
        if count == 0 && mode <= 3 {
            return (anchor[0], anchor[2], anchor[1] + 9000.0, aimed);
        }
        if mode == 3 && count == 1 {
            let abs_tbl: &[(f32, f32)] = match s.table_idx {
                0 => SPECIAL_ABS_0,
                1 => SPECIAL_ABS_1,
                _ => SPECIAL_ABS_2,
            };
            let pick = s.special_roll % abs_tbl.len();
            let (sx, sz) = abs_tbl[pick];
            return (sx, sz, METEOR_SPAWN_Y, Rock::Mineable);
        }
        let tbl: &[(f32, f32)] = match s.table_idx {
            0 => OFFSET_TABLE_0,
            1 => OFFSET_TABLE_1,
            _ => OFFSET_TABLE_2,
        };
        let (ox, oz) = tbl[s.table_cursor % tbl.len()];
        s.table_cursor = s.table_cursor.wrapping_add(1);
        let ((cx, cz), kind) = if mode > 3 {
            let (split, first, second) = CENTERS[usize::from(mode - 4)];
            (if count < split { first } else { second }, Rock::Light)
        } else {
            ((anchor[0], anchor[2]), aimed)
        };
        (cx + ox, cz + oz, METEOR_SPAWN_Y, kind)
    });

    let listener_y = warning_height(start_y);
    let (vy, row) = if kind == Rock::Light {
        (-70.0, pair.assets.meteor_rows[1])
    } else {
        (-90.0, pair.assets.meteor_rows[0])
    };
    let pos = [x, start_y, z];
    let contact = ctx.spawn_world_attack(&WorldAttack {
        row,
        yaw: 0,
        position: pos,
        scale: 1.0,
        delay: 0.0,
        elapsed: 0.0,
        damage_flags: 0,
    });
    pair.assets
        .body_sound
        .play_monster_cue_at(ctx, CUE_METEOR_WARN, [x, listener_y, z]);
    // 0xC7CEDC projects cue 210 to the listener height. Subtypes
    // 2..7 attach an EFL 003 to the falling shell with pitch 0x4000.
    FallingMeteor {
        kind,
        sound_timer: 0.,
        pos,
        vy,
        remaining: 180.0,
        contact,
        fx: None,
        retired: false,
    }
}

// Bound the lifetime of world bursts even if the converted generator loops.
pub(crate) fn burst(ctx: &MonsterContext<'_>, route: usize, pos: [f32; 3]) {
    let pair = crate::pair(ctx);
    burst_at(ctx, pair, route, Anchor::World(pos, 0));
}

pub(super) fn burst_at(ctx: &MonsterContext<'_>, pair: &super::Pair, route: usize, anchor: Anchor) {
    if let Some(fx) = Effect::spawn(ctx, route, anchor) {
        pair.meteors.with(|s| s.bursts.push((30.0, fx)));
    }
}

pub fn update(ctx: &mut MonsterContext<'_>, dt: f32) {
    let pair = crate::pair(ctx);
    let dead = pair.encounter.with(|e| e.is_dead());
    if dead {
        clear(ctx);
        return;
    }

    // 1. Advance mode timer & spawn scheduled meteors.
    let spawn_req = pair.meteors.with(|s| {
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
            Some((s.mode, count, s.anchor))
        } else {
            None
        }
    });
    if let Some((mode, count, anchor)) = spawn_req {
        let meteor = spawn_one_meteor(ctx, mode, count, anchor);
        pair.meteors.with(|s| s.falling.push(meteor));
    }

    // 2. Step falling meteors, sweep HDE contacts, and keep landing sweep active for one full
    // GU collision pass before cancelling on the following tick.
    let visible = ctx.in_active_area();
    let (mut falling, mut bursts) = pair.meteors.with(|s| {
        (
            core::mem::take(&mut s.falling),
            core::mem::take(&mut s.bursts),
        )
    });
    bursts.retain_mut(|(remaining, _)| {
        *remaining -= dt;
        visible && *remaining > 0.0
    });
    pair.meteors.with(|s| s.bursts = bursts);
    let mut impacts = Vec::new();
    falling.retain_mut(|m| {
        if m.retired {
            if let Some(id) = m.contact.take() {
                ctx.cancel_world_attack(id);
            }
            return false;
        }
        m.remaining -= dt;
        let mut end = m.pos;
        end[1] += m.vy * dt;
        if m.remaining <= 0. {
            // Never invent a floor for a missing or destroyed platform.
            m.fx = None;
            m.retired = true;
            return true;
        }
        let landed = if let Some((point, id)) = landing(ctx, m.pos, end) {
            end = point;
            Some(id)
        } else {
            m.sound_timer -= dt;
            if m.sound_timer <= 0. {
                m.sound_timer = 12.;
                pair.assets.body_sound.play_monster_cue_at(ctx, 205, end);
            }
            None
        };
        m.pos = end;
        if let Some(id) = m.contact {
            ctx.sustain_world_attack_swept(id, m.pos);
        }
        if let Some(object) = landed {
            m.fx = None;
            impacts.push((m.kind, m.pos, object));
            m.retired = true;
        } else if !visible {
            m.fx = None;
        } else if let Some(fx) = &m.fx {
            fx.follow(m.pos);
        } else {
            m.fx = Effect::spawn(
                ctx,
                pair.assets.meteor_fx[0],
                Anchor::RotatedWorld(m.pos, [0x4000, 0, 0]),
            );
        }
        true
    });
    pair.meteors.with(|s| s.falling = falling);

    for (kind, pos, object) in impacts {
        // C7D268: 113/160 or 126/162 has its own hit window after contact.
        let row = pair.assets.impact_rows[usize::from(kind == Rock::Light)];
        ctx.world_attack_at(row, pos, 1., 0., 0.);
        if kind != Rock::Mineable {
            pair.assets.body_sound.play_monster_cue_at(ctx, 204, pos);
        }
        burst(ctx, pair.assets.meteor_fx[1], pos);
        if kind == Rock::Mineable {
            pair.assets
                .body_sound
                .play_monster_cue_at(ctx, CUE_METEOR_NODE_SPAWN, pos);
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
                pair.meteors.with(|s| {
                    s.nodes.push(LiveMeteorNode {
                        fx: None,
                        handle,
                        object,
                        pos,
                        remaining: METEOR_NODE_LIFETIME,
                    });
                });
            }
        }
    }

    // 3. Track mineable meteorite lifetimes & despawn cues (`214` + `FX_EM024_007`).
    let mut nodes = pair.meteors.with(|s| core::mem::take(&mut s.nodes));
    nodes.retain_mut(|n| {
        n.remaining -= dt;
        // C7D268 stores contact byte 3 in the remnant. C8489C checks that
        // particular destructible, even when another platform is underneath.
        if n.remaining <= 0.0
            || !n.handle.is_active()
            || stage::koware_is_disappearing(ctx.character().area(), n.object)
        {
            n.fx = None;
            n.handle.unregister();
            pair.assets
                .body_sound
                .play_monster_cue_at(ctx, CUE_METEOR_NODE_DESPAWN, n.pos);
            burst(ctx, pair.assets.meteor_fx[3], n.pos);
            return false;
        }
        if !visible {
            n.fx = None;
        } else if n.fx.is_none() {
            n.fx = Effect::spawn(ctx, pair.assets.meteor_fx[2], Anchor::World(n.pos, 0));
        }
        true
    });
    pair.meteors.with(|s| s.nodes = nodes);
}
