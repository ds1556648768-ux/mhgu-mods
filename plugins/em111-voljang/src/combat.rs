//! Vita 81095CAA actor events. The frame cursor and the three 30 Hz flame
//! counters have independent lifetimes; only the cursor resets on a clip cut.
use crate::{
    ActionId, BASE, MonsterContext,
    particle::*,
    port,
    shells::{self, SpawnArgs},
    with_state,
};
use alloc::vec::Vec;
use mhgu_sdk::{geometry::Angle, monster::context::AttackChannel::Primary};

struct ScheduledMelee {
    row: u16,
    delay60: f32,
    start: u32,
    end: u32,
    age: u32,
    handle: Option<u32>,
}

#[derive(Default)]
pub struct CombatState {
    cursor: f32,
    entry: bool,
    turn_base: Option<u16>,
    held: Option<u16>,
    attached: Vec<ScheduledMelee>,
    melee_fraction: f32,
    fraction: f32,
    flames: [u8; 3],
    sound: u8,
}

pub fn begin_clip(ctx: &MonsterContext<'_>, previous: u16, clip: u16, start_frame: f32) {
    if matches!(previous, 80 | 81) && (previous, clip) != (80, 81) {
        shells::stop_beam(ctx);
    }
    with_state(ctx, |s| {
        s.combat.cursor = start_frame;
        s.combat.entry = true;
        s.combat.turn_base = None;
    });
}

pub fn on_action_enter(ctx: &mut MonsterContext<'_>) {
    let (held, contacts) = with_state(ctx, |s| {
        (
            s.combat.held.take(),
            core::mem::take(&mut s.combat.attached),
        )
    });
    if held.is_some() {
        ctx.close_attack_channel(Primary);
    }
    for melee in contacts {
        if let Some(id) = melee.handle {
            ctx.cancel_world_attack(id);
        }
    }
}

pub fn clear_all(ctx: &mut MonsterContext<'_>) {
    on_action_enter(ctx);
    with_state(ctx, |s| s.combat = CombatState::default());
    shells::clear(ctx);
}

fn melee(ctx: &mut MonsterContext<'_>, id: u16) {
    if matches!(id, 37 | 41) {
        return;
    }
    let Some((row, delay60, length60)) = port::melee_attack(id, ctx.is_enraged()) else {
        return;
    };
    if matches!(id, 26 | 42 | 67) {
        // Replaying the approach loop must not reset its delay and hit history.
        if with_state(ctx, |s| s.combat.held.replace(id)) != Some(id) {
            ctx.open_attack_channel_scene_clock(Primary, row, 0, 0.);
        }
        return;
    }
    // 81EC6EC2 + 81171DA6: independently truncate D = floor((delay60/2)/speed) and
    // H = floor(((delay60+length60)/2)/speed); eligible Vita ticks are [D + 1, H - 2].
    let speed = with_state(ctx, |s| s.speed).max(0.1);
    let inv = 1.0f32 / speed;
    let d0 = (delay60 as u32) / 2;
    let h0 = d0 + u32::from(length60) / 2;
    let d = (d0 as f32 * inv) as u32;
    let h = (h0 as f32 * inv) as u32;
    let start = d + 1;
    let end = h.saturating_sub(2);
    if start <= end {
        with_state(ctx, |s| {
            s.combat.attached.push(ScheduledMelee {
                row,
                delay60,
                start,
                end,
                age: 0,
                handle: None,
            });
        });
    }
}

fn tick_melee(ctx: &mut MonsterContext<'_>, frames: f32) {
    let (mut list, mut frac) = with_state(ctx, |s| {
        (
            core::mem::take(&mut s.combat.attached),
            s.combat.melee_fraction,
        )
    });
    frac += frames * 0.5;
    while frac >= 1.0 {
        frac -= 1.0;
        list.retain_mut(|m| {
            if m.age > m.end {
                if let Some(id) = m.handle.take() {
                    ctx.cancel_world_attack(id);
                }
                return false;
            }
            if m.age >= m.start && m.handle.is_none() {
                m.handle = ctx.spawn_attached_attack_with_handle(m.row, m.delay60);
            }
            m.age += 1;
            true
        });
    }
    with_state(ctx, |s| {
        s.combat.attached = list;
        s.combat.melee_fraction = frac;
    });
}

pub fn spawn_rush_body(ctx: &mut MonsterContext<'_>) {
    melee(ctx, 26);
}

fn maintain(ctx: &mut MonsterContext<'_>, clip: u16, sample: f32) {
    let keep = match with_state(ctx, |s| s.combat.held) {
        Some(26) => clip == 149,
        Some(42) => clip == 19 || (clip == 20 && sample < 20.),
        Some(67) => clip == 92 || (clip == 93 && sample < 20.),
        _ => return,
    };
    if keep {
        ctx.extend_attack_channel(Primary, 198.);
    } else {
        ctx.close_attack_channel(Primary);
        with_state(ctx, |s| s.combat.held = None);
    }
}

fn turn(ctx: &mut MonsterContext<'_>, clip: u16, prev: f32, sample: f32) {
    if !ctx.locally_owned() {
        return;
    }
    let (start, end, negative) = match clip {
        108 => (106., 134., false),
        127 => (120., 152., false),
        128 => (22., 74., false),
        131 => (152., 204., false),
        145 => (116., 138., false),
        148 => (4., 26., false),
        136 => (44., 88., true),
        139 => (120., 152., true),
        144 => (116., 138., true),
        _ => return,
    };
    if sample < start || prev >= end {
        return;
    }
    let base = with_state(ctx, |s| {
        *s.combat.turn_base.get_or_insert_with(|| ctx.yaw())
    });
    let delta = if sample >= end {
        if negative {
            0u16.wrapping_sub(0x8001)
        } else {
            0x8000
        }
    } else {
        deg_to_u16((sample - start) / (end - start) * if negative { -180. } else { 180. })
    };
    ctx.set_yaw(Angle::from_units(base.wrapping_add(delta)));
}

struct Events {
    clip: u16,
    speed: f32,
    area: bool,
    rage: bool,
    extra: bool,
    glow: bool,
}

impl Events {
    fn send(
        &self,
        ctx: &mut MonsterContext<'_>,
        id: u8,
        pos: [f32; 3],
        angles: Option<(i16, i16)>,
        w0: i32,
        w76: f32,
    ) {
        let (pitch, yaw) = angles.map_or((ctx.pitch(), ctx.yaw()), |(p, y)| {
            (p as u16, ctx.yaw().wrapping_add_signed(y))
        });
        shells::spawn(
            ctx,
            SpawnArgs {
                id,
                pos,
                pitch,
                yaw,
                w0,
                w76,
                source_clip: self.clip,
                speed: self.speed,
            },
        );
    }
    fn actor(&self, ctx: &mut MonsterContext<'_>, id: u8, w0: i32) {
        // During 147's pause, 81EC6EC2 sets the signed lifetime (+152)
        // of both aura shells to -1. Consume the pulse but retain no layers.
        if matches!(id, 61 | 68) && self.speed == crate::actions::RUSH_FREEZE {
            return;
        }
        self.send(ctx, id, ctx.simulation_position(), None, w0, 0.);
    }
    fn floor(&self, ctx: &mut MonsterContext<'_>, id: u8, bone: u16, offset: [f32; 3], w76: f32) {
        if let Some(p) = joint_world_offset(ctx, bone, offset) {
            let pos = ground_point(ctx, p, 200.);
            if self.clip == 146 && id == 76 && self.area {
                BASE.play_monster_at(ctx, if bone == 9 { 17 } else { 16 }, pos);
            }
            self.send(ctx, id, pos, None, 0, w76);
        }
    }
    fn wave(
        &self,
        ctx: &mut MonsterContext<'_>,
        id: u8,
        bone: u16,
        distance: f32,
        angle: i16,
        count: i32,
    ) {
        if let Some(mut p) = ctx.character().joint_position(bone) {
            // 109 uses the full ±30° for F before quantizing the shell yaw.
            let d = if self.clip == 109 && angle != 0 {
                let [x, _, z] = forward_vec(ctx.yaw(), distance);
                let sin = if angle < 0 { -0.5 } else { 0.5 };
                let cos = 0.8660254;
                [x * cos + z * sin, 0., z * cos - x * sin]
            } else {
                forward_vec(ctx.yaw().wrapping_add_signed(angle), distance)
            };
            p[0] += d[0];
            p[2] += d[2];
            self.send(
                ctx,
                id,
                ground_point(ctx, p, 200.),
                Some((0, angle)),
                count,
                0.,
            );
        }
    }
    fn fireball(&self, ctx: &mut MonsterContext<'_>, bone: u16, pitch: i16, yaw: i16) {
        if let Some(p) = ctx.character().joint_position(bone) {
            for id in [5, 6] {
                self.send(ctx, id, p, Some((pitch, yaw)), 0, 0.);
            }
        }
    }
    fn plume(&self, ctx: &MonsterContext<'_>, z: f32) {
        if let Some(p) = joint_world_offset(ctx, 31, [0., 0., z]) {
            let yaw = if self.clip == 139 {
                joint_forward_angles(ctx, 31).map_or(ctx.yaw(), |a| a[1])
            } else {
                0
            };
            emit_world(ctx, port::FX_1310_12, ground_point(ctx, p, 200.), yaw);
        }
    }

    fn continuous(&self, ctx: &mut MonsterContext<'_>, state: &mut CombatState, sample: f32) {
        for (i, counter) in state.flames.iter_mut().enumerate() {
            *counter = counter.saturating_sub(1);
            if *counter != 0 {
                continue;
            }
            if i == 0 {
                self.actor(ctx, 61, 0);
                self.actor(ctx, 61, 1);
                *counter = 5;
                continue;
            }
            let inside = match self.clip {
                134 => (40.0..300.).contains(&sample),
                138 => (53.0..180.).contains(&sample),
                145 if i == 1 => (84.0..180.).contains(&sample),
                144 if i == 2 => (84.0..180.).contains(&sample),
                _ => false,
            };
            if inside {
                self.actor(ctx, i as u8, 0);
                *counter = 5;
            } else {
                self.actor(ctx, 68, i as i32 - 1);
                *counter = 6;
            }
        }
        if state.sound == 0 {
            BASE.play_monster(ctx, 39);
            state.sound = 60;
        } else {
            state.sound -= 1;
        }
    }

    fn frame(&self, ctx: &mut MonsterContext<'_>, f: u16, prev: f32) {
        // The 10- and 12-frame branches deliberately overlap.
        if self.area
            && let Some((start, end)) = match self.clip {
                134 => Some((40, 292)),
                138 => Some((53, 173)),
                144 | 145 => Some((84, 174)),
                _ => None,
            }
            && (start..=end).contains(&f)
        {
            for (period, first) in [(10, 1), (12, 3)] {
                if (period == 10 && self.glow) || !(f - start).is_multiple_of(period) {
                    continue;
                }
                if self.clip != 144 {
                    self.actor(ctx, first, 0);
                }
                if self.clip != 145 {
                    self.actor(ctx, first + 1, 0);
                }
            }
        }
        if self.area {
            match (self.clip, f) {
                (86, 58) if self.rage => BASE.play_monster(ctx, 15),
                (137, 108 | 136) => self.plume(ctx, -200.),
                (139, 117) => self.plume(ctx, -300.),
                _ => {}
            }
        }
        match (self.clip, f) {
            (19, 4) => melee(ctx, 42),
            (40, 60) => melee(ctx, 31),
            (43, 16) => melee(ctx, 32),
            (43, 28) if self.extra => self.floor(ctx, 57, 14, [0.; 3], 0.),
            (43, 42) => melee(ctx, 33),
            (43, 52) if self.extra => self.floor(ctx, 57, 9, [0.; 3], 0.),
            (43, 70) => melee(ctx, 32),
            (43, 78) if self.extra => self.floor(ctx, 57, 14, [0.; 3], 0.),
            (44, 30) => self.floor(ctx, 76, 13, [0.; 3], 8.),
            (48, 30) => melee(ctx, 34),
            (80, 84) if self.area => {
                if let Some(p) = joint_world_offset(ctx, 18, [0., 0., 50.]) {
                    self.send(ctx, 59, p, Some((0, 0)), 0, 0.);
                }
            }
            (86, 50) => melee(ctx, if self.rage { 36 } else { 64 }),
            (86, 60 | 62) if self.rage => self.actor(ctx, 66, 0),
            (86, 64) if self.rage => self.actor(ctx, 65, 0),
            (88, 4) => melee(ctx, 35),
            (88, 30) => self.floor(ctx, 76, 1, [0.; 3], 8.),
            (91, 100) if self.area => {
                melee(ctx, 37);
                self.floor(ctx, 58, 14, [0.; 3], 0.);
            }
            (91, 110) if self.area && self.rage => {
                self.wave(ctx, 70, 14, 1000., 16384, 5);
                self.wave(ctx, 70, 14, 1000., -16384, 5);
            }
            (91, 114) if self.area => self.floor(ctx, 76, 12, [0.; 3], 15.),
            (92, 30) => melee(ctx, 67),
            (93, 36) if self.area => melee(ctx, 75),
            (93, 54) if self.area && self.rage => {
                self.wave(ctx, 70, 14, 700., 24576, 5);
                self.wave(ctx, 70, 14, 700., -32768, 5);
                self.wave(ctx, 70, 14, 700., -24576, 5);
            }
            (93, 56) if self.area => self.floor(ctx, 76, 1, [0.; 3], 8.),
            (107, 152) if self.area => self.floor(ctx, 60, 0, [0.; 3], 0.),
            (107, 158) if self.area => self.floor(ctx, 76, 1, [0.; 3], 15.),
            (108, 62) => {
                if let (Some(a), Some(b)) = (
                    ctx.character().joint_position(9),
                    ctx.character().joint_position(14),
                ) {
                    self.send(
                        ctx,
                        53,
                        core::array::from_fn(|j| (a[j] + b[j]) * 0.5),
                        None,
                        0,
                        0.,
                    );
                }
            }
            (109, 30) => melee(ctx, 38),
            (109, 46) => {
                if self.area && self.rage {
                    self.wave(ctx, 9, 9, 500., -5460, 5);
                }
                if self.area {
                    self.floor(ctx, 76, 8, [0.; 3], 6.);
                }
            }
            (109, 70) => melee(ctx, 39),
            (109, 92) => {
                if self.area && self.rage {
                    self.wave(ctx, 9, 14, 500., 5461, 5);
                }
                if self.area {
                    self.floor(ctx, 76, 12, [0.; 3], 6.);
                }
            }
            (109, 120) => melee(ctx, 40),
            (109, 134) => {
                if self.area && self.rage {
                    self.wave(ctx, 9, 14, 500., 0, 5);
                }
                if self.area {
                    self.floor(ctx, 76, 14, [0.; 3], 10.);
                }
            }
            (134, 80 | 140 | 200) if self.area => melee(ctx, 29),
            (134, 94) if self.area => self.fireball(ctx, 13, 910, 910),
            (134, 110 | 170) if self.area => melee(ctx, 30),
            (134, 126) if self.area => self.fireball(ctx, 8, 1638, -363),
            (134, 158) if self.area => self.fireball(ctx, 13, 1274, 364),
            (134, 190) if self.area => self.fireball(ctx, 8, 1092, 0),
            (134, 220) if self.area => self.fireball(ctx, 13, 910, 728),
            (134, 240) if self.area => melee(ctx, 50),
            (134, 258) if self.area => self.floor(ctx, 76, 15, [0.; 3], 8.),
            (135, 60) if self.area => {
                melee(ctx, 16);
                melee(ctx, 77);
            }
            (135, 82..=110) if self.area && self.extra && (f - 82) % 4 == 0 => {
                self.floor(ctx, 8, 31, [0., 0., -200.], 0.)
            }
            (135, 140) if self.area => melee(ctx, 41),
            (135, 184) if self.area => self.floor(ctx, 76, 0, [0.; 3], 8.),
            (136, 30) if self.area => melee(ctx, 17),
            (136, 116) if self.area => self.fireball(ctx, 18, 910, 1820),
            (136, 152) if self.area => self.fireball(ctx, 18, 910, -6371),
            (136, 186) if self.area => self.fireball(ctx, 18, 1274, 7282),
            (137, 60) if self.area => melee(ctx, 15),
            (137, 100 | 102 | 136)
                if self.area
                    && self.extra
                    && (f == 100 || (f == 102 && prev > 100.) || (f == 136 && prev > 102.)) =>
            {
                self.floor(ctx, 8, 31, [0., 0., -200.], 0.);
            }
            (137, 110) if self.area => melee(ctx, 69),
            (138, 100) if self.area => melee(ctx, 18),
            (138, 115) if self.area => {
                self.wave(ctx, 9, 14, 0., -10922, 10);
                self.wave(ctx, 9, 9, 0., 10923, 10);
            }
            (138, 116) if self.area => self.floor(ctx, 76, 19, [0.; 3], 8.),
            (139, 90) if self.area => melee(ctx, 51),
            (139, 117) if self.area => {
                if let Some(p) = joint_world_offset(ctx, 0, [0., 230., -300.]) {
                    self.send(ctx, 10, p, Some((0, 0)), 0, 0.);
                }
            }
            (139, 160) if self.area => melee(ctx, 19),
            (140, 122) if self.area => {
                if let Some(p) = joint_world_offset(ctx, 0, [100., 0., 200.]) {
                    self.send(ctx, 44, p, None, 0, 0.);
                }
                self.floor(ctx, 43, 0, [100., 0., 200.], 0.);
                self.floor(ctx, 76, 19, [0.; 3], 10.);
            }
            (141, 10) if self.area => melee(ctx, 48),
            (143, 14) if self.area => {
                self.floor(ctx, 49, 0, [0.; 3], 0.);
                self.floor(ctx, 76, 19, [0.; 3], 15.);
            }
            (144, 80) if self.area => melee(ctx, 20),
            (144, 100) if self.area => melee(ctx, 21),
            (144, 120..=136) if self.area && self.extra && (f - 120) % 4 == 0 => {
                self.floor(ctx, 8, 14, [0.; 3], 0.)
            }
            (145, 80) if self.area => melee(ctx, 22),
            (145, 100) if self.area => melee(ctx, 23),
            (145, 120..=136) if self.area && self.extra && (f - 120) % 4 == 0 => {
                self.floor(ctx, 8, 9, [0.; 3], 0.)
            }
            (146, 30) if self.area => melee(ctx, 24),
            (146, 46) if self.area => self.floor(ctx, 76, 9, [0.; 3], 12.),
            (146, 70) if self.area => melee(ctx, 25),
            (146, 86) if self.area => self.floor(ctx, 76, 12, [0.; 3], 12.),
            (146, 90) if self.area => self.actor(ctx, 13, 0),
            (148, 10) => melee(ctx, 27),
            (148, 90) => {
                melee(ctx, 72);
                self.floor(ctx, 76, 19, [0.; 3], 8.);
            }
            (150, 80) => melee(ctx, 28),
            (150, 168) => {
                self.actor(ctx, 62, 0);
                self.actor(ctx, 63, 0);
            }
            _ => {}
        }
    }
}

fn motion_fx(ctx: &MonsterContext<'_>, clip: u16, hit: impl Fn(u16) -> bool) {
    if !ctx.in_active_area() {
        return;
    }
    for row in port::motion_effects(clip).iter().filter(|r| hit(r.frame)) {
        if row.flags & 2 != 0 {
            emit_joint(ctx, row.route, row.joint as i16, Some(row.offset));
        } else if let Some(p) = joint_world_offset(ctx, row.joint, row.offset) {
            if row.flags & 8 != 0 {
                if let Some(angles) = joint_forward_angles(ctx, row.joint) {
                    emit_rotated(ctx, row.route, ground_point(ctx, p, 0.), angles);
                }
            } else {
                emit_world(ctx, row.route, p, 0);
            }
        }
    }
}

pub fn update(
    ctx: &mut MonsterContext<'_>,
    action: ActionId,
    clip: u16,
    sample: f32,
    frames: f32,
    speed: f32,
) {
    let (mut state, rage, glow, suppressed) = with_state(ctx, |s| {
        (
            core::mem::take(&mut s.combat),
            s.enraged,
            s.rage_visual_active(ctx, clip, sample),
            s.vanished || s.flame_loop_suppressed(ctx, action),
        )
    });
    let events = Events {
        clip,
        speed,
        area: ctx.in_active_area(),
        rage,
        // 8109205C: this Origin configuration always passes the species gate.
        extra: rage,
        glow,
    };
    let prev = state.cursor;
    if clip == 81 && prev < 32. && sample >= 32. {
        shells::stop_beam(ctx);
    }
    let entry = state.entry;
    state.entry = false;
    state.cursor = sample.max(prev);
    if !glow || suppressed {
        state.sound = 0;
    }
    state.fraction += frames * 0.5;
    while state.fraction >= 1. {
        state.fraction -= 1.;
        if glow && !suppressed {
            events.continuous(ctx, &mut state, sample);
        }
    }
    with_state(ctx, |s| s.combat = state);
    turn(ctx, clip, prev, sample);
    let hit = |f: u16| {
        let t = f as f32;
        prev <= t && (t < sample || (entry && t == prev))
    };
    // An event exactly at a nonzero cut belongs to this clip, once.
    if entry && prev >= sample && prev == prev as u16 as f32 {
        with_state(ctx, |s| s.combat.cursor = prev.next_up());
    }
    motion_fx(ctx, clip, hit);
    for f in (prev as u16)..=(sample.max(prev) as u16).min(292) {
        if hit(f) {
            events.frame(ctx, f, prev);
        }
    }
    tick_melee(ctx, frames);
    maintain(ctx, clip, sample);
    shells::update(ctx, clip, sample, frames);
}
