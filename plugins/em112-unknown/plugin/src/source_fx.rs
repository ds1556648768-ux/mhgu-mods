//! Source attack callbacks that create separate world-space effects and contacts.
use alloc::vec::Vec;
use mhgu_sdk::{
    geometry::{Angle, Bearing},
    monster::{context::MonsterContext, world::WorldAttack},
    particle::Anchor,
};

use crate::{motion_speed, particle::{Effect,SourceVisual}, port, routes, with_state};

/// Source 819B8382 and 819BAEEC submit the same unrotated 132:6
/// before rows 147 and 149 at a single grounded position.
pub(super) fn placed_effect(clip: u16, sample: u32, phase: u8) -> Option<usize> {
    match (clip, sample, phase) {
        (116, 50, 6..=8) | (154, 128, _) => Some(port::FX_132_6),
        _ => None,
    }
}

/// Fixed-origin contacts which the source clears when the parent motion
/// changes. Their native HDE rows own delay, duration and hunter reaction.
pub(super) fn motion_world_row(clip: u16, stamp: u32) -> Option<u16> {
    match (clip, stamp) {
        // 819BAC72: class 63 row 23 at owner origin; zero damage.
        (155, 108) => Some(port::ATTACK_CLASS63_ROW23.0),
        _ => None,
    }
}

fn emit(effect: usize, point: [f32; 3], yaw: u16) {
    unsafe { crate::particle::burst(effect, Anchor::World(point, yaw)) };
}

fn impact(ctx: &mut MonsterContext<'_>, row: u16, point: [f32; 3], elapsed: f32,key:Option<crate::world_ledger::SourceKey>,window:u32) {
    if ctx.health().0 > 0 {
        crate::hde_events::spawn(ctx,&WorldAttack{row,yaw:0,position:point,scale:1.,delay:0.,elapsed,damage_flags:0},key,window);
    }
}

fn forward_ground(ctx: &MonsterContext<'_>) -> Option<[f32; 3]> {
    let [x, y, z] = ctx.character().joint_position(port::JOINT_0 as u16)?;
    let (sin, cos) = Angle::from_units(ctx.yaw()).sin_cos();
    let distance = 400. * ctx.character().scale()[0];
    let x = x + distance * sin;
    let z = z + distance * cos;
    let floor = ctx.character().floor_at([x, y + 5000., z])?;
    Some([x, floor, z])
}

/// Source class 98 row 40 follows an 84-step, zero-forward ballistic arc.
/// Its child attacks use the controller location, including its elevation.
struct Arc {
    origin: [f32; 3],
    speed: f32,
    effect: Option<Effect>,
}

impl Arc {
    fn position(&self, sample: f32) -> [f32; 3] {
        let steps = ((sample - 156.) * 0.5 / self.speed).max(0.);
        let half = 42. / self.speed;
        let velocity = 4000. / half;
        let acceleration = -velocity / half;
        let mut point = self.origin;
        point[1] += velocity * steps + acceleration * steps * (steps - 1.) * 0.5;
        point
    }

    pub(super) fn update(&mut self, sample: f32, yaw: u16, frames: f32) {
        let point = self.position(sample);
        if let Some(effect) = &mut self.effect {
            effect.follow(point, [0, yaw, 0], frames);
        }
    }
}


#[derive(Default)]
pub(super) struct State {
    arc: Option<Arc>,
    aura: Option<ChargeVisual>,
    crown: Vec<Crown>,
    crown_hits: Vec<(u32,f32)>,
    missiles: Vec<Missile>,
    lanes: Vec<Lane>,
    burst: Option<Burst>,
}

struct Missile {
    key:Option<crate::world_ledger::SourceKey>,window:u32,
    origin: [f32; 3],
    yaw: u16,
    velocity: [f32; 2],
    acceleration_y: f32,
    age: f32,
    attack: Option<u32>,
    effect: Option<Effect>,
}

impl Missile {
    fn spawn(
        ctx: &mut MonsterContext<'_>,
        point: [f32; 3],
        bearing: f32,
        distance: f32,
        ticks: f32,
        elapsed: f32,key:Option<crate::world_ledger::SourceKey>,window:u32,
    ) -> Option<Self> {
        crate::hde_local::remember_origin(ctx,key);
        let [x, y, z] = point;
        let ground = crate::flight::surface(ctx,[x,y,z])?;
        let yaw = (f32::from(ctx.yaw()) + bearing * (65536. / 360.) + 0.5) as i32 as u16;
        let (sin, cos) = Angle::from_units(yaw).sin_cos();
        let speed = distance / ticks;
        let effect = Effect::new(port::FX_134_17, Anchor::World(point, yaw));
        let attack = crate::hde_events::spawn(ctx,&WorldAttack {
            row: port::ATTACK_WAVE_60.0,
            yaw,
            position: point,
            scale: 1.,
            delay: 0.,
            elapsed,
            damage_flags: 0,
        },key,window);
        Some(Self {
            key,window,origin: point,
            yaw,
            velocity: [speed * sin, speed * cos],
            acceleration_y: -2. * (y - ground) / (ticks * ticks),
            age: elapsed * 0.5,
            attack,
            effect,
        })
    }

    fn update(&mut self, ctx: &mut MonsterContext<'_>, frames: f32, max_ground: f32) -> bool {
        self.age += frames * 0.5;
        let t = self.age;
        let [x, y, z] = self.origin;
        let point = [
            x + self.velocity[0] * t,
            y + 0.5 * self.acceleration_y * t * (t - 1.),
            z + self.velocity[1] * t,
        ];
        if let Some(floor) = crate::flight::surface(ctx,point)
            && point[1] <= floor
        {
            if let Some(id) = self.attack {
                crate::hde_local::retire(ctx,id);
            }
            if floor < max_ground {
                let landing = [point[0], floor, point[2]];
                emit(port::FX_134_19, landing, self.yaw);
                crate::play_visible_monster_at(ctx, 66, landing);
                impact(ctx, port::ATTACK_WAVE_61.0, landing, 0.,self.key,self.window|0x10000);
            }
            return false;
        }
        if t >= 150. {
            if let Some(id) = self.attack {
                crate::hde_local::retire(ctx,id);
            }
            return false;
        }
        if let Some(id) = self.attack {
            ctx.sustain_world_attack(id, point);
        }
        if let Some(effect) = &mut self.effect {
            effect.follow(point, [0, self.yaw, 0], frames);
        }
        true
    }
}

struct Lane {
    point: [f32; 3],
    yaw: u16,
    start: u32,
    age: f32,
    warning: usize,
    attack: Option<u32>,
    routes:[usize;2],
    visual: [Option<Effect>; 2],
}

impl Lane {
    fn spawn(ctx: &mut MonsterContext<'_>, stamp: u32, elapsed: f32) -> Option<Self> {
        let (distance, lift, row, warning, effects) = if stamp == 90 {
            (2300., -200., port::ATTACK_WAVE_23.0, port::FX_133_36, [port::FX_133_28, port::FX_133_30])
        } else {
            (2800., 0., port::ATTACK_WAVE_24.0, port::FX_133_37, [port::FX_133_29, port::FX_133_31])
        };
        let yaw = ctx.yaw();
        let (sin, cos) = Angle::from_units(yaw).sin_cos();
        let [x, y, z] = ctx.simulation_position();
        let x = x + distance * sin;
        let z = z + distance * cos;
        let Some(floor)=crate::flight::surface(ctx,[x,y+lift,z]) else {
            forge::log::prelude::info!("23605 R12 lane {stamp} no surface x={x} z={z}");
            return None;
        };
        let reference = with_state(ctx, |state| state.flight.arena_center).map_or(0., |p| p[1]);
        if floor >= reference + 2000. {
            return None;
        }
        let relative_floor = floor - reference;
        let point = [
            x,
            if (-500. < relative_floor) && (relative_floor < -50.) { y } else { floor },
            z,
        ];
        let visual = effects.map(|effect| Effect::new(effect, Anchor::World(point, yaw)));
        forge::log::prelude::info!("23605 R12 lane {stamp} point={point:?} fx={effects:?}");
        let attack = crate::hde_events::spawn(ctx,&WorldAttack {
            row, yaw, position: point, scale: 1., delay: 0., elapsed, damage_flags: 0,
        },crate::world_ledger::marker_key(ctx,176,row),stamp<<8);
        Some(Self { point, yaw, start: stamp, age: elapsed, warning, attack, routes:effects, visual })
    }

    fn update(&mut self, ctx: &MonsterContext<'_>, clip: Option<u16>, sample: f32, frames: f32) -> bool {
        if clip != Some(176) || sample < self.start as f32 {
            if let Some(id) = self.attack {
                crate::hde_local::retire(ctx,id);
            }
            return false;
        }
        let before = self.age;
        self.age += frames;
        for (e,route) in self.visual.iter_mut().zip(self.routes) {
            if !e.as_ref().is_some_and(Effect::live) && self.age<52. { *e=Effect::new(route,Anchor::World(self.point,self.yaw)); }
        }
        if before < 52. && self.age >= 52. {
            emit(self.warning, self.point, self.yaw);
            crate::play_visible_monster_at(ctx, 37, self.point);
            // 818DDC94 passes cue 0 in r1 and selector 245 in r2.
            crate::play_visible_monster_at(ctx, 0, self.point);
        }
        if self.age>=68. {
            if let Some(id)=self.attack.take(){crate::hde_local::retire(ctx,id);}
            return false;
        }
        true
    }
}

// The visual carrier and initial row17 contact have different source timers.
// Class98 row19 at parent F260 is a distinct late object; its reaction119
// has no proven GU world-receipt mapping and stays disabled.
struct Crown {
    point: [f32; 3],
    yaw: u16,
    base: Option<Effect>,
    second: Option<Effect>,
    left_frames:f32,
}

// 81EB7D4A sets the row56 owner's pitch field (+0x2c).
// Its vtable (82C7DCAC +8 -> 81EC51B8) returns all three angles;
// 81F48C3A/81F48D02 consume that vector. Only yaw is updated at 81EBCB48.
const CHARGE_PITCH:u16=0x238e;

fn charge_pose(ctx: &MonsterContext<'_>) -> Option<([f32; 3],u16)> {
    let joint=port::JOINT_34 as u16;
    let point=ctx.character().joint_position(joint)?;
    let matrix=ctx.character().joint_transform(joint)?;
    let yaw=Bearing::between_xz((0.,0.),(matrix[8],matrix[10])).yaw.units();
    Some((point,yaw))
}

struct ChargeVisual{
    segment:(u8,u8),seed:u16,action:mhgu_sdk::monster::ActionId,
    key:Option<crate::world_ledger::SourceKey>,age:f32,fx:[SourceVisual;3],
}
impl ChargeVisual{
    fn same(&self,ctx:&MonsterContext<'_>)->bool{
        self.action==ctx.current_action()&&self.seed==ctx.action_seed()&&
        with_state(ctx,|s|s.playback.source_segment(177))==Some(self.segment)&&
        self.key.is_none_or(|k|crate::world_ledger::motion_key(ctx,177)==Some(k))
    }
    fn tick(&mut self,ctx:&MonsterContext<'_>,frames:f32){
        if !frames.is_finite()||frames<0.{return}
        self.age+=frames;
        let anchor=charge_pose(ctx).map(|(point,yaw)|Anchor::RotatedWorld(point,[CHARGE_PITCH,yaw,0]));
        for fx in &mut self.fx{fx.tick(self.age,anchor,anchor);}
    }
}

struct Burst {
    key:Option<crate::world_ledger::SourceKey>,
    point: [f32; 3],
    yaw: u16,
    countdown: f32,
    warned: bool,
}

impl State {
    pub(super) fn clear(&self, ctx: &MonsterContext<'_>) {
        for handle in self.missiles.iter().filter_map(|missile| missile.attack)
            .chain(self.lanes.iter().filter_map(|lane| lane.attack))
            .chain(self.crown_hits.iter().map(|&(id,_)|id))
        {
            crate::hde_local::retire(ctx,handle);
        }
    }

    pub(super) fn tick(&mut self, ctx: &mut MonsterContext<'_>, clip: Option<u16>, sample: f32, frames: f32) {
        if clip == Some(194) && sample.is_finite() {
            if let Some(arc) = &mut self.arc {
                arc.update(sample, ctx.yaw(), frames);
            }
        } else {
            self.arc = None;
        }
        // Original class98 row56 init 81EB7D08 registers 133:0/4/17;
        // row56 update 81EBCAD2 copies joint34 world position and yaw
        // until source action 1177 reaches sample154.
        if clip==Some(177)&&(100. ..154.).contains(&sample)&&self.aura.as_ref().is_some_and(|a|a.same(ctx)){
            if let Some(aura)=&mut self.aura{aura.tick(ctx,frames);}
        }else if let Some(aura)=self.aura.take(){
            forge::log::prelude::info!("23605 R55 charge retire clip={clip:?} sample={sample:.2} beam={:?}",aura.fx[0].status());
        }
        // Only native finite HDE owns the 8 GU frame contact window. Keep
        // live identities just for cleanup; never refresh/recreate a contact.
        self.crown_hits.retain_mut(|(_,left)| { *left -= frames; *left > 0. });
        if clip != Some(177) {
            self.crown.clear();
        } else {
            self.crown.retain_mut(|crown| {
                crown.left_frames -= frames;
                if crown.left_frames <= 0. { return false; }
                for effect in [&mut crown.base, &mut crown.second].into_iter().flatten() {
                    effect.follow(crown.point, [0,crown.yaw,0], frames);
                }
                true
            });
        }
        let max_ground = with_state(ctx, |state| state.flight.arena_center).map_or(2000., |point| point[1] + 2000.);
        self.missiles.retain_mut(|missile| missile.update(ctx, frames, max_ground));
        self.lanes.retain_mut(|lane| lane.update(ctx, clip, sample, frames));
        if let Some(burst) = &mut self.burst {
            burst.countdown -= frames;
            if !burst.warned && (burst.countdown <= 8. || (clip == Some(177) && sample >= 452.)) {
                burst.countdown = burst.countdown.min(8.);
                burst.warned = true;
                emit(port::FX_133_14, burst.point, burst.yaw);
            }
            if burst.countdown <= 0. {
                impact(ctx, port::ATTACK_WAVE_20.0, burst.point, -burst.countdown,burst.key,0x10000|20);
                self.burst = None;
            }
        }
    }
}

fn class98(ctx: &mut MonsterContext<'_>, clip: u16, stamp: u32, elapsed: f32) {
    use port::{ATTACK_WAVE_34, ATTACK_WAVE_39, ATTACK_WAVE_43, ATTACK_WAVE_51, ATTACK_WAVE_57};

    let (row, point) = match (clip, stamp) {

        (176, 90 | 170) => {
            if let Some(lane) = Lane::spawn(ctx, stamp, elapsed) {
                with_state(ctx, |state| state.branches.source_fx.lanes.push(lane));
            }
            return;
        }
        (177, 100) => {
            // This ownership is created by the actually admitted source
            // marker, even when joint34 or the local renderer is unavailable.
            // Never synthesize the marker on a later unrelated pose.
            if (100. ..154.).contains(&ctx.character().motion_sample())&&let Some(segment)=with_state(ctx,|s|s.playback.source_segment(177)){
                let key=crate::world_ledger::motion_key(ctx,177);let age=elapsed.max(0.);
                let mut aura=ChargeVisual{segment,seed:ctx.action_seed(),action:ctx.current_action(),key,age,
                    fx:[port::FX_133_0,port::FX_133_4,port::FX_133_17].map(|route|SourceVisual::new(route,age))};
                aura.tick(ctx,0.);
                with_state(ctx,|state|{state.branches.source_fx.aura=Some(aura);state.branches.source_fx.crown.clear();});
                forge::log::prelude::info!("23605 R55 M177 class98:56 source visual owner F100 age={age:.2} segment={segment:?}");
            }
            return;
        }
        // 819B8552..862E: eleven independent source ground probes at
        // 108+3*i, yaw+15*i-8 degrees, forward distance1100. The
        // wrapper 81EB4E74 creates class98 row17 variant4; native
        // initializer 81EB6CF0 attaches 133:5, update 81EBB790 adds 133:7.
        (177, 108..=138) if (stamp-108)%3==0 => {
            let [x,y,z]=ctx.simulation_position();
            let angle=15.*((stamp-108)/3) as f32-8.;
            let yaw=ctx.yaw().wrapping_add((angle*65536./360.) as i32 as u16);
            let (sin,cos)=Angle::from_units(yaw).sin_cos();
            let x=x+1100.*sin;
            let z=z+1100.*cos;
            let Some(floor)=ctx.character().floor_at([x,y+5000.,z]) else {return};
            let roof=with_state(ctx,|s|s.flight.arena_center).map_or(2000.,|p|p[1]+2000.);
            if floor>=roof {return;}
            let point=[x,floor,z];
            let base=Effect::new(port::FX_133_5,Anchor::World(point,ctx.yaw()));
            // Source common attack setup 8183F534 enters pending state1.
            // The custom initializer 81EB6D20 sets active=4 (30 Hz), while
            // its variant4 lifetime +98 is 90. The shared tick 817006CE
            // decrements +6A and clears active state on zero; 816FED36 gates
            // actual hit processing on state2. The long-lived state8 visual
            // does not refresh that contact. Row17 (reaction2,125,world R300)
            // uses the team native finite row, not the unresolved row19.
            let attack=if ctx.health().0>0 && elapsed<8. {
                crate::hde_events::spawn(ctx,&WorldAttack {
                    row:port::ATTACK_CLASS98_ROW17.0, yaw:ctx.yaw(), position:point,
                    scale:1.,delay:0.,elapsed,damage_flags:0,
                },crate::world_ledger::marker_key(ctx,clip,port::ATTACK_CLASS98_ROW17.0),stamp<<8)
            }else{None};
            let bearing=ctx.yaw();
            with_state(ctx,|s|{
                s.branches.source_fx.crown.push(Crown {
                    point,yaw:bearing,base,second:None,left_frames:180.-elapsed,
                });
                if let Some(id)=attack { s.branches.source_fx.crown_hits.push((id,8.-elapsed)); }
            });
            forge::log::prelude::info!("23605 R33 M177 row17 sample={stamp} point={point:?} handle={attack:?} elapsed={elapsed}");
            return;
        }
        (177,150) => {
            with_state(ctx,|s| {
                for crown in &mut s.branches.source_fx.crown {
                    crown.second=Effect::new(port::FX_133_7,Anchor::World(crown.point,crown.yaw));
                }
            });
            return;
        }
        // Native row17 variant4 resets +98 to four 30Hz updates at
        // parent sample260 (81EBB7BE). Retire by wall ticks, not motion rate.
        // Missing real row19 hit/guard mapping is kept independent.
        (177,260) => {
            with_state(ctx,|s| {
                for crown in &mut s.branches.source_fx.crown {
                    crown.left_frames=8.-elapsed;
                }
            });
            return;
        }
        (177, 264) => {
            let point = ctx.simulation_position();
            let yaw = ctx.yaw();
            emit(port::FX_133_11, point, yaw);
            emit(port::FX_133_35, point, yaw);
            let burst_key=crate::world_ledger::marker_key(ctx,clip,port::ATTACK_WAVE_20.0);crate::hde_local::remember_origin(ctx,burst_key);
            with_state(ctx, |state| {
                state.branches.source_fx.burst = Some(Burst {
                    key:burst_key, point, yaw, countdown: 236. - elapsed, warned: false,
                });
            });
            return;
        }
        (191, 40) | (196, 8) => {
            let Some(point) = ctx.character().joint_position(port::JOINT_0 as u16) else {
                return;
            };
            emit(port::FX_162_21, point, ctx.yaw());
            ctx.shake_camera_at(2, point);
            (ATTACK_WAVE_34.0, point)
        }
        (193, 248) => (ATTACK_WAVE_51.0, ctx.simulation_position()),
        (194, 86) => {
            let Some(point) = ctx.character().joint_position(port::JOINT_42 as u16) else {
                return;
            };
            (ATTACK_WAVE_39.0, point)
        }
        (194, 154) => {
            let Some(point) = forward_ground(ctx) else {
                return;
            };
            emit(port::FX_134_6, point, ctx.yaw());
            impact(ctx, port::ATTACK_WAVE_55.0, point, elapsed,crate::world_ledger::marker_key(ctx,clip,port::ATTACK_WAVE_55.0),stamp<<8);
            return;
        }
        (194, 156) => {
            let Some(origin) = forward_ground(ctx) else {
                return;
            };
            let phase = with_state(ctx, |state| state.phase);
            let speed = motion_speed(ctx, phase, clip);
            let effect = Effect::new(port::FX_134_14, Anchor::World(origin, ctx.yaw()));
            with_state(ctx, |state| state.branches.source_fx.arc = Some(Arc { origin, speed, effect }));
            return;
        }
        (194, 268) => {
            let point = with_state(ctx, |state| {
                state.branches.source_fx.arc.as_ref().map(|arc| arc.position(stamp as f32))
            });
            let Some(point) = point else {
                return;
            };
            emit(port::FX_134_16, point, ctx.yaw());
            (ATTACK_WAVE_57.0, point)
        }

        (194, 272) => {
            // The split retires the parent. Its children must not follow a
            // spent arc below the arena until clip 194 ends.
            let arc = with_state(ctx, |state| state.branches.source_fx.arc.take());
            if let Some(point) = arc.map(|arc| arc.position(stamp as f32)) {
                for (i,&(distance, bearing, ticks)) in routes::CLASS98_MISSILE_TRAVEL.iter().enumerate() {
                    if let Some(missile) = Missile::spawn(ctx, point, bearing, distance, ticks, elapsed,crate::world_ledger::marker_key(ctx,clip,port::ATTACK_WAVE_60.0),(stamp<<8)|i as u32) {
                        with_state(ctx, |state| state.branches.source_fx.missiles.push(missile));
                    }
                }
            }
            return;
        }
        (194, 364) => {
            let Some(point) = ctx.character().joint_position(port::JOINT_0 as u16) else {
                return;
            };
            (ATTACK_WAVE_43.0, point)
        }
        _ => return,
    };
    impact(ctx, row, point, elapsed,crate::world_ledger::marker_key(ctx,clip,row),stamp<<8);
}

pub(super) fn marker(ctx: &mut MonsterContext<'_>, clip: u16, stamp: u32, elapsed: f32) {
    if clip != 156 {
        class98(ctx, clip, stamp, elapsed);
        return;
    }
    let radius = match stamp {
        70 => 1000.,
        76 => 1200.,
        80 => 1400.,
        86 => 1600.,
        _ => return,
    };
    let (phase, source) = with_state(ctx, |state| (state.phase, state.source));
    if !source.is_some_and(|source| routes::is_slot_77(phase, source.group, source.slot, clip)) {
        return;
    }
    let Some([x, y, z]) = ctx.character().joint_position(port::JOINT_1 as u16) else {
        return;
    };
    let Some(floor) = ctx.character().floor_at([x, y + 500., z]) else {
        return;
    };
    // 819BA786/819BA926/819BAA46: five fixed world bearings, with
    // SE 61 on the two odd points. At 819BAC44 the next ring creates
    // five stationary Class66:13 contacts around the same floor probe.
    for index in 0..5 {
        let (sin, cos) = Angle::from_units(((index * 65_536 + 2) / 5) as u16).sin_cos();
        let position = [x + radius * sin, floor, z + radius * cos];
        if stamp == 86 {
            let _ = crate::hde_events::spawn(ctx,&WorldAttack {
                row: port::ATTACK_LEGACY_SHELL_13.0,
                yaw: 0,
                position,
                scale: 1.,
                delay: 0.,
                elapsed,
                damage_flags: 0,
            },crate::world_ledger::marker_key(ctx,clip,port::ATTACK_LEGACY_SHELL_13.0),(stamp<<8)|index as u32);
        } else {
            unsafe { crate::particle::burst(port::FX_132_5, Anchor::World(position, 0)) };
            if index % 2 == 1 {
                crate::play_visible_monster_at(ctx, 61, position);
            }
        }
    }
}



impl State{
 pub(super) fn retire_collision(&mut self,ctx:&MonsterContext){
  for id in self.missiles.iter_mut().filter_map(|x|x.attack.take()).chain(self.lanes.iter_mut().filter_map(|x|x.attack.take())).chain(core::mem::take(&mut self.crown_hits).into_iter().map(|(id,_)|id)){crate::hde_local::retire(ctx,id);}
 }
}
