//! UNKNOWN's 23605 phase-eight tower debris controller.
use alloc::vec::Vec;
use mhgu_sdk::{
    geometry::Angle,
    monster::{
        context::MonsterContext,
        world::WorldAttack,
    },
    particle::Anchor,
};

use crate::{particle::Effect, port, projectile::SweepContact, routes, with_state};

const WARNING_START: f32 = 330.;
const ROW62_SAMPLE: f32 = 360.;
// 81EBC134: the row35 parent is constructed at M190 F10 with the
// source world vector (10000,0,10000). F330 is the first visible event;
// the local counter starts there and submits 135:21 every 8 samples <=270.
const SOURCE_ROW35_ANCHOR: [f32; 3] = [10000., 0., 10000.];
const PLUME_PERIOD: u16 = 8;
const PLUME_LAST_CHECK: u16 = 270;
const DROP_HEIGHT: f32 = 8000.;
const OUTSIDE_DISAPPEAR_DROP: f32 = 13_000.;
const WARNING_INTERVAL: f32 = 30.;

#[derive(Default)]
pub(super) struct State {
    pub(super) source_fx: crate::source_fx::State,
    timer: Option<f32>,
    cursor: usize,
    next_plume: u16,
    row35_fx: Vec<(Effect, f32)>,
    waited: f32,
    previous_clip: Option<u16>,
    previous_sample: f32,
    wave_anchor: Option<[f32; 3]>,
    wave: Option<ExpandingWave>,
    ring: Option<GroundRing>,
    falls: Vec<Fall>,
    impacts: Vec<(u32, f32)>,
}

struct Fall {
    key:Option<crate::world_ledger::SourceKey>,window:u32,
    origin: [f32; 3],
    floor: Option<f32>,
    age: f32,
    next_warning: f32,
    variant: usize,
    effect: Option<Effect>,
}

fn emit(route: usize, position: [f32; 3], yaw: u16) {
    unsafe { crate::particle::burst(route, Anchor::World(position, yaw)) };
}

fn floor_point(ctx: &MonsterContext<'_>, position: [f32; 3]) -> Option<[f32; 3]> {
    let [x, y, z] = position;
    let lower_limit = with_state(ctx, |s| s.flight.arena_center)
        .map_or(y - 500., |origin| origin[1] - 500.);
    let floor = ctx.character().floor_at([x, y + 500., z])?;
    (floor >= lower_limit).then_some([x, floor, z])
}

fn ground_contact(
    ctx: &mut MonsterContext<'_>, state: &mut State, attack: (u16, u32),
    point: [f32; 3], scale: f32, windup: f32,
) {
    if let Some(id) = crate::hde_events::spawn(ctx,&WorldAttack {
        row: attack.0, yaw: 0, position: point, scale,
        delay: 0., elapsed: 0., damage_flags: 0,
    },crate::world_ledger::marker_key(ctx,195,attack.0),858<<8) {
        state.impacts.push((id, 2. * attack.1 as f32 + windup));
    }
}

struct ExpandingWave {
    contact: SweepContact,
    point: [f32; 3],
    start: f32,
    end: f32,
    initial: f32,
    step: f32,
    cap: f32,
}

impl ExpandingWave {
    fn new(
        ctx: &MonsterContext<'_>, attack: (u16, u32), point: [f32; 3], sample: f32,
        initial: f32, step: f32, cap: f32,
    ) -> Option<Self> {
        let contact = SweepContact::spawn(ctx, attack.0,crate::world_ledger::marker_key(ctx,195,attack.0))?;
        let start = sample + contact.delay;
        Some(Self {
            contact, point, start, end: start + 2. * attack.1 as f32,
            initial, step, cap,
        })
    }

    fn submit(&self, ctx: &MonsterContext<'_>, sample: f32) -> bool {
        if sample < self.start {
            return true;
        }
        if sample >= self.end {
            return false;
        }
        // 81EBC64E/C7C2/C7F6 advance the radius once per active Vita tick.
        // Retain one native contact serial across all four radius samples.
        let tick = 1. + ((sample - self.start) * 0.5) as u8 as f32;
        let radius = (self.initial + self.step * tick).min(self.cap);
        // Preserve the sphere's nearest point with the SDK's minimum
        // non-degenerate sweep segment.
        let [x, y, z] = self.point;
        self.contact.submit(ctx, [x, y - 0.03125, z], [x, y + 0.03125, z], radius)
    }
}

struct GroundRing {
    _fx: [Option<Effect>;2],
    contacts: Vec<(u32, [f32; 3])>,
    end: f32,
}

impl GroundRing {
    fn new(ctx: &mut MonsterContext<'_>, point: [f32; 3], sample: f32, stamp: f32, end: f32) -> Self {
        // 81EB8240 creates class-98 row54 at 36 points 1950 units from the
        // shared centre, each with an independent native hit sequence.
        let mut contacts = Vec::with_capacity(36);
        for i in 0..36 {
            let angle = Angle::from_units((i * 65536 / 36) as u16);
            let (sin, cos) = angle.sin_cos();
            let p = [point[0] + 1950. * sin, point[1], point[2] + 1950. * cos];
            if let Some(position) = floor_point(ctx, p)
                && let Some(id) = crate::hde_events::spawn(ctx,&WorldAttack {
                    row: port::ATTACK_WAVE_54.0, yaw: 0, position, scale: 1.,
                    delay: 0., elapsed: sample - stamp, damage_flags: 0,
                },crate::world_ledger::marker_key(ctx,195,port::ATTACK_WAVE_54.0),((stamp as u32)<<8)|i as u32)
            {
                contacts.push((id, position));
            }
        }
        let anchor=Anchor::World(point,ctx.yaw());
        let dust=if stamp==106. {Effect::new(port::FX_135_30,anchor)} else {None};
        let ring=Effect::new(port::FX_135_36,Anchor::World(point,ctx.yaw()));
        forge::log::prelude::info!("23605 R12 ring {stamp}..{end} contacts={}",contacts.len());
        Self { contacts, end, _fx:[dust,ring] }
    }

    fn cancel(self, ctx: &MonsterContext<'_>) {
        for (id, _) in self.contacts {
            crate::hde_local::retire(ctx,id);
        }
    }
}

impl State {
    fn emit_row35(&mut self, route: usize) {
        if let Some(effect) = Effect::new(route, Anchor::World(SOURCE_ROW35_ANCHOR, 0)) {
            self.row35_fx.push((effect, port::ROUTE_LIFE[route] as f32));
        }
    }

    fn cancel_wave(&mut self, ctx: &MonsterContext<'_>) {
        if let Some(wave) = self.wave.take() {
            crate::projectile::cancel_world_contact(ctx,wave.contact.id);
        }
    }

    fn cancel_ring(&mut self, ctx: &MonsterContext<'_>) {
        if let Some(ring) = self.ring.take() {
            forge::log::prelude::info!("23605 R12 ring release end={}",ring.end);
            ring.cancel(ctx);
        }
    }
}

fn final_wave(ctx: &mut MonsterContext<'_>, state: &mut State, sample: f32) {
    // 819B7CDC starts class-98 controllers 44 and 52 at 106, plus 53
    // at 340. 81EBC64E/C91E/C9C2 schedule their floor contacts.
    if state.previous_clip==Some(195) && sample < state.previous_sample {
        state.cancel_ring(ctx); state.cancel_wave(ctx); state.wave_anchor=None;
    }
    let previous = if state.previous_clip == Some(195) && sample>=state.previous_sample { state.previous_sample } else { -1. };
    let crossed = |stamp| previous < stamp && sample >= stamp;
    if state.ring.as_ref().is_some_and(|ring| sample >= ring.end) {
        state.cancel_ring(ctx);
    }
    for stamp in [106., 340.] {
        if crossed(stamp)
            && let Some(joint) = ctx.character().joint_position(port::JOINT_26 as u16)
        {
            // Controllers 52 and 53 retain the unprojected joint position.
            emit(port::FX_135_31, joint, ctx.yaw());
            if stamp == 106. {
                state.wave_anchor = floor_point(ctx, joint);
                if let Some(point) = state.wave_anchor {

                    state.cancel_wave(ctx);
                    state.wave = ExpandingWave::new(
                        ctx, port::ATTACK_WAVE_44, point, stamp, 600., 300., f32::INFINITY,
                    );
                }
            }
        }
    }
    for (stamp, attack, initial, step, cap, fx_scale) in [
        (326., port::ATTACK_WAVE_45, 1000., 150., 1350., 1.),
        (552., port::ATTACK_WAVE_46, 1200., 168., 1620., 1.2),
    ] {
        if crossed(stamp)
            && let Some(position) = ctx.character().joint_position(port::JOINT_32 as u16)
        {
            unsafe { crate::particle::burst(port::FX_162_20, Anchor::ScaledWorld {
                position, angles: [0; 3], scale: fx_scale,
            }) };
            state.cancel_wave(ctx);
            state.wave = ExpandingWave::new(ctx, attack, position, stamp, initial, step, cap);
        }
    }
    if let Some(point) = state.wave_anchor {
        for (stamp, end) in [(106., 346.), (440., 576.), (734., 882.)] {
            if crossed(stamp) && sample < end {

                state.cancel_ring(ctx);
                state.ring = Some(GroundRing::new(ctx, point, sample, stamp, end));
            }
        }
        if crossed(858.) {
            emit(port::FX_135_33, point, ctx.yaw());
            emit(port::FX_162_22, point, ctx.yaw());
            ground_contact(ctx, state, port::ATTACK_WAVE_48, point, 1., 8.);
        }
    }
    if state.wave.as_ref().is_some_and(|wave| !wave.submit(ctx, sample)) {
        state.cancel_wave(ctx);
    }
    if let Some(ring) = &state.ring {
        for &(id, position) in &ring.contacts {
            ctx.sustain_world_attack(id, position);
        }
    }
}

impl Fall {
    fn new(ctx: &MonsterContext<'_>, center: [f32; 3], x: f32, z: f32, variant: u8, impact: bool,key:Option<crate::world_ledger::SourceKey>,window:u32) -> Self {
        let position = [center[0] + x, center[1], center[2] + z];
        let floor = impact.then(|| crate::flight::surface(ctx,position).unwrap_or(center[1]));
        let origin = [position[0], center[1] + DROP_HEIGHT, position[2]];
        let variant = usize::from(variant);
        // Defer allocation while far above the summit. Use a live world pose
        // inside the camera volume, not the initial offscreen emitter at +8000.
        let effect = None;
        Self { key,window,origin, floor, age: 0., next_warning: 0., variant, effect }
    }

    fn update(&mut self, ctx: &mut MonsterContext<'_>, frames: f32, impacts: &mut Vec<(u32, f32)>) -> bool {
        self.age += frames;
        // 81EB5230/533E/544C free-fall at 30 Hz: v starts at zero, a=-5
        // per tick. The source caps the velocity at -400 after integration.
        let ticks = self.age * 0.5;
        let accelerated_ticks = ticks.min(80.);
        let drop = 2.5 * accelerated_ticks * (accelerated_ticks + 1.)
            + 400. * (ticks - accelerated_ticks);
        let [x, start_y, z] = self.origin;
        let position = [x, start_y - drop, z];
        if let Some(floor) = self.floor {
            if position[1] <= floor {
                let ground = [x, floor, z];
                let attack = [port::ATTACK_ROCK_IMPACT_29, port::ATTACK_ROCK_IMPACT_31, port::ATTACK_ROCK_IMPACT_33][self.variant];
                let hit = WorldAttack {
                    row: attack.0,
                    yaw: 0,
                    position: ground,
                    scale: 1.,
                    delay: 0.,
                    elapsed: 0.,
                    damage_flags: 0,
                };
                let handle=crate::hde_events::spawn(ctx,&hit,self.key,self.window);
                forge::log::prelude::info!("23605 R12 debris impact at={ground:?} row={} handle={handle:?}",attack.0);
                if let Some(handle) = handle {
                    impacts.push((handle, 2. * attack.1 as f32 + 4.));
                }
                emit(port::ROCK_IMPACT_EFFECTS[self.variant], ground, 0);
                ctx.shake_camera_at(3, ground);
                return false;
            }
            if self.age >= self.next_warning {
                emit(port::FX_134_20, [x, floor + 50., z], 0);
                self.next_warning += WARNING_INTERVAL;
            }
        } else if drop >= OUTSIDE_DISAPPEAR_DROP {
            // The twelve outer pieces have no impact callback in the source.
            return false;
        }
        if drop >= DROP_HEIGHT-4000. && drop < DROP_HEIGHT && !self.effect.as_ref().is_some_and(Effect::live) {
            self.effect = Effect::new(port::ROCK_FALL_EFFECTS[self.variant], Anchor::World(position, 0));
            if self.effect.is_some() {
                forge::log::prelude::info!("23605 R12 falling variant={} pos={position:?}",self.variant);
            }
        }
        if let Some(effect) = &self.effect {
            effect.move_to(position, [0; 3]);
        }
        true
    }
}

pub(super) fn clear(ctx: &MonsterContext<'_>) {
    crate::particle::end_debris();
    let mut state = with_state(ctx, |s| core::mem::take(&mut s.branches));
    state.source_fx.clear(ctx);
    state.cancel_wave(ctx);
    state.cancel_ring(ctx);
    for (impact, _) in state.impacts {
        crate::hde_local::retire(ctx,impact);
    }
}

pub(super) fn tick(ctx: &mut MonsterContext<'_>, clip: Option<u16>, sample: f32, frames: f32) {
    if ctx.health().0 == 0 || !crate::battle_execute(ctx) {
        clear(ctx);
        return;
    }
    let (mut state, center, phase) = with_state(ctx, |s| {
        (core::mem::take(&mut s.branches), s.flight.arena_center, s.phase)
    });
    state.source_fx.tick(ctx, clip, sample, frames);
    for (_, ttl) in &mut state.impacts {
        *ttl -= frames;
    }
    state.impacts.retain(|&(_, ttl)| ttl > 0.);
    let mut timer = state.timer;
    let standard_summit = crate::battle_actor(ctx) && ctx.rule_state().area==1;
    // Row35 keeps its two attached visuals within their authored envelope
    // and the live M190 -> M191 ownership window. Row62 is a detached burst.
    let row35_owner = standard_summit && phase == 8 && sample.is_finite()
        && (clip == Some(190) || (clip == Some(191) && sample < 40.));
    if row35_owner {
        state.row35_fx.retain_mut(|(effect, remaining)| {
            *remaining -= frames;
            *remaining > 0. && effect.live()
        });
    } else {
        state.row35_fx.clear();
    }
    if phase == 8 {
        if clip == Some(190) && state.previous_clip != Some(190) {
            state.waited = 0.;
            state.cursor = 0;
            state.next_plume = 0;
            state.row35_fx.clear();
            timer = None;
        }
        if clip == Some(190) && (sample >= WARNING_START
            || (!standard_summit && sample.is_finite() && ctx.character().motion_ended()))
            && timer.is_none() && state.cursor == 0 {
            // 81EBC1C8 submits 135:18 on the row35 controller, not on the
            // hunter. The next source call separately targets area audio.
            if standard_summit {
                state.emit_row35(port::FX_135_18);
            } else if let Some(position) = ctx.primary_target_position() {
                emit(port::FX_135_18, position, ctx.yaw());
            }
            timer = Some((sample - WARNING_START).max(0.));
            forge::log::prelude::info!("23605 rock scene start {sample} center={center:?}");
        } else if matches!(clip,Some(190 | 191 | 195)) && state.cursor < routes::ROCK_PATTERN.len() {
            // Advance only once per scene tick, even on the held final pose.
            timer = timer.map(|t| t + frames);
        } else {
            timer = None;
        }
    }
    // 81EBC208 uses the live M190 motion crossing, not the plume clock.
    // The row62 child creates one detached visual, with no attack contact.
    if phase == 8 && standard_summit && clip == Some(190)
        && state.previous_clip == Some(190)
        && state.previous_sample <= ROW62_SAMPLE && sample > ROW62_SAMPLE
    {
        emit(port::FX_134_19, SOURCE_ROW35_ANCHOR, 0);
        crate::play_visible_monster_at(ctx, 66, SOURCE_ROW35_ANCHOR);
    }
    // Row35 rechecks live sample >=330. Its M191 continuation expires
    // at sample40; M191 and M195 can retain the unrelated rock clock only.
    if let Some(time) = timer
        && phase == 8 && standard_summit
        && clip == Some(190) && sample >= WARNING_START
    {
        while state.next_plume <= PLUME_LAST_CHECK && time >= f32::from(state.next_plume) {
            // Row35's source anchor does not depend on the GU arena lookup.
            state.emit_row35(port::FX_135_21);
            state.next_plume += PLUME_PERIOD;
        }
    }
    if let (Some(time), Some(center)) = (timer, center) {
        if !standard_summit && state.timer.unwrap_or(0.) < 360. && time >= 360. {
            // Preserve the old inspection-arena fallback outside #11023605.
            emit(port::FX_135_21, center, 0);
        }
        while let Some(&(spawn, x, z, variant, impact)) = routes::ROCK_PATTERN.get(state.cursor) {
            if time < f32::from(spawn) {
                break;
            }
            let row=[port::ATTACK_ROCK_IMPACT_29,port::ATTACK_ROCK_IMPACT_31,port::ATTACK_ROCK_IMPACT_33].get(variant as usize).map(|a|a.0);
            let key=clip.zip(row).and_then(|(clip,row)|crate::world_ledger::marker_key(ctx,clip,row));crate::hde_local::remember_origin(ctx,key);
            let rock = Fall::new(ctx, center, x, z, variant, impact,key,0x20000|state.cursor as u32);
            state.falls.push(rock);
            state.cursor += 1;
        }
    }
    if !matches!(clip,Some(190 | 191 | 195)) && matches!(state.previous_clip,Some(190 | 191 | 195)) {
        state.falls.clear();
        crate::particle::end_debris();
    }
    state.timer = timer;
    if clip == Some(195) && sample.is_finite() {
        final_wave(ctx, &mut state, sample);
    } else {
        state.wave_anchor = None;
        state.cancel_wave(ctx);
        state.cancel_ring(ctx);
    }
    state.previous_clip = clip;
    state.previous_sample = sample;
    let impacts = &mut state.impacts;
    let active_falls=state.falls.len();
    state.falls.retain_mut(|rock| rock.update(ctx, frames, impacts));
    if active_falls!=0 && state.falls.is_empty() && state.cursor==routes::ROCK_PATTERN.len() {
        forge::log::prelude::info!("23605 R12 debris done count={} live=0",state.cursor);
    }
    with_state(ctx, |s| s.branches = state);
}

pub(super) fn hold_motion(ctx: &MonsterContext<'_>, clip: Option<u16>, sample: f32, frames: f32) -> bool {
    if clip != Some(190) || !sample.is_finite() || !ctx.character().motion_ended() {
        return false;
    }
    with_state(ctx, |s| {
        if s.phase != 8 {
            return false;
        }
        // The warning clock and the post-animation hold run concurrently.
        s.branches.waited += frames;
        s.branches.waited < routes::ROCK_SCENE_WAIT
    })
}


pub(super) fn retire_collision(ctx:&MonsterContext){
 let mut state=with_state(ctx,|s|core::mem::take(&mut s.branches));
 state.source_fx.retire_collision(ctx);
 state.cancel_wave(ctx);
 if let Some(ring)=&mut state.ring{for (id,_) in core::mem::take(&mut ring.contacts){crate::hde_local::retire(ctx,id);}}
 for (id,_) in core::mem::take(&mut state.impacts){crate::hde_local::retire(ctx,id);}
 with_state(ctx,|s|s.branches=state);
}
