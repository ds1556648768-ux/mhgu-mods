//! A released GU particle slot can be reused before its owner stops moving.
use crate::port::{self, EFFECTS};
use mhfz_sdk::effects::ChildClock;
use alloc::{collections::BTreeMap, vec::Vec};
use core::sync::atomic::{AtomicU32, Ordering};
use mhgu_sdk::{
    particle::{self, Anchor},
    sync::Shared,
};

fn presentation_active()->bool {
    crate::battle_quest() && mhgu_sdk::scene::Scene::active_area()==Some(1)
}

static LIVE: Shared<BTreeMap<u32, u32>> = Shared::new(BTreeMap::new());
static NEXT: AtomicU32 = AtomicU32::new(1);

#[derive(Clone, Copy)]
struct BeamLayer { owner:u32, route:usize, layer:usize, born:u32, requested_stop:bool }
static BEAM_LAYERS: Shared<BTreeMap<u32, BeamLayer>> = Shared::new(BTreeMap::new());

fn beam_admitted(unit:u32, owner:u32, route:usize, layer:usize) {
    BEAM_LAYERS.with(|m|m.insert(unit,BeamLayer{owner,route,layer,born:TICK.load(Ordering::Relaxed),requested_stop:false}));
}
fn beam_retiring(unit:u32) {
    BEAM_LAYERS.with(|m|if let Some(trace)=m.get_mut(&unit) {trace.requested_stop=true;});
}

extern "C" fn release(unit: u32) {
    LIVE.with(|live| live.remove(&unit));
    if let Some(trace)=BEAM_LAYERS.with(|m|m.remove(&unit)) {
        let age=TICK.load(Ordering::Relaxed).wrapping_sub(trace.born);
        forge::log::prelude::info!("23605 R32 beam layer release owner={} route={} layer={} ticks={} requested_stop={}",trace.owner,trace.route,trace.layer,age,trace.requested_stop);
    }
}

// The SDK clock owns the inclusive zero beat. Resolve the child offset at
// the current parent pose, never at a previous projectile or actor position.
pub fn pulse(clock: &mut ChildClock, route: usize, dt: f32, anchor: Anchor) {
    let tracks = port::child_tracks(route);
    if tracks.is_empty() { return; }
    let cutoff = port::ROUTE_LIFE[route] as f32;
    clock.advance(dt, tracks, cutoff, |child| {
        let at = match anchor {
            Anchor::World(p, yaw) => Anchor::World(child.world_position(p), yaw),
            Anchor::RotatedWorld(p, angles) => Anchor::RotatedWorld(child.world_position(p), angles),
            Anchor::ScaledWorld {position, angles, scale} => Anchor::ScaledWorld {
                position: child.world_position(position), angles, scale
            },
            _ => return, // No parent track in 23605 is joint anchored.
        };
        unsafe { burst(child.route, at) };
    });
}

// Record one success and one rejection for each important route per session.
static FX_TRACE: Shared<[u8; 192]> = Shared::new([0; 192]);
fn trace_route(route: usize, units: usize, observer: bool) {
    let (bank, local) = crate::banks::ROUTES[route];
    let expected=crate::banks::BANKS[bank].layer_count(local).unwrap_or(0);
    let flag = if units==0 {2} else if units==usize::from(expected){1} else {16};
    if FX_TRACE.with(|trace| {
        let old = trace[route];
        trace[route] |= flag;
        old & flag == 0
    }) {
        forge::log::prelude::info!("23605 R12 fx route={route} units={units} expected={expected} observer={observer} bank={bank}/{local} pel={:x}", unsafe { crate::banks::BANKS[bank].resource() });
    }
}

pub struct Effect {
    route: usize,
    clock: ChildClock,
    units: Vec<u32>,
    core: Option<u32>,
    beam_pending: u32,
    id: u32,
    born: u32,
}

impl Effect {
    pub fn new(route: usize, anchor: Anchor) -> Option<Self> {
        let mut effect = Self::visual(route, anchor)?;
        pulse(&mut effect.clock, route, 0., anchor);
        Some(effect)
    }

    // A beam changes its model scale independently of its endpoint clock.
    pub fn visual(route: usize, anchor: Anchor) -> Option<Self> {
        if !presentation_active(){return None;}
        if !particle::observe_release(release) {
            trace_route(route, 0, false);
            return None;
        }
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let mut units = Vec::new();
        unsafe {
            let (index,local)=crate::banks::ROUTES[route];
            let bank=&crate::banks::BANKS[index];
            let (bank,key)=if bank.resource()!=0 {(bank,local)} else {(&EFFECTS,route)};
            if matches!(route,port::FX_133_0|port::FX_133_27|port::FX_132_2) {
                let mut core=None;
                let pending=bank.emit_layers(key,anchor,u32::MAX,|idx,unit|{
                    if idx==0 {core=Some(unit);}
                    LIVE.with(|live| live.insert(unit,id));
                    if route==port::FX_133_0 {beam_admitted(unit,id,route,idx);}
                    units.push(unit);
                });
                trace_route(route,units.len(),true);
                let accepted=!units.is_empty();
                let fx=Self{units,id,route,core,beam_pending:if route==port::FX_133_0 {pending}else{0},born:TICK.load(Ordering::Relaxed),clock:ChildClock::default()};
                // Keep all successfully admitted beam layers even if layer 0
                // was denied. Retry only missing admissions on this owner.
                return if route==port::FX_133_0 {accepted.then_some(fx)} else {core.map(|_|fx)};
            }
            bank.emit_tracked(key, anchor, |unit| {
                LIVE.with(|live| live.insert(unit, id));
                units.push(unit);
            });
        }
        trace_route(route, units.len(), true);
        if units.is_empty() { return None; }
        Some(Self { units, id, route, core:None, beam_pending:0, born: TICK.load(Ordering::Relaxed), clock: ChildClock::default() })
    }

    // First layer of 132:2 is m1, a red, 14-frame sphere. Submit only
    // that layer for eye traces. Never launch the shell child clock here.
    pub fn ember(position:[f32;3],scale:f32)->Option<Self>{
        if !presentation_active(){return None;}
        if !particle::observe_release(release){return None;}
        let route=port::FX_132_2;
        let (idx,key)=crate::banks::ROUTES[route];
        let bank=&crate::banks::BANKS[idx];
        let (bank,key)=if unsafe{bank.resource()}!=0 {(bank,key)} else {(&EFFECTS,route)};
        let id=NEXT.fetch_add(1,Ordering::Relaxed);
        let mut units=Vec::new();
        unsafe {bank.emit_layers(key,Anchor::ScaledWorld{position,angles:[0;3],scale},1,|_,u|{
            LIVE.with(|m|m.insert(u,id)); units.push(u);
        });}
        if units.is_empty(){return None;}
        Some(Self{route,clock:Default::default(),core:None,beam_pending:0,units,id,born:TICK.load(Ordering::Relaxed)})
    }
    pub fn beam_status(&self)->(u32,u32,u32) {
        let mask=BEAM_LAYERS.with(|m|self.units.iter().filter_map(|u|m.get(u))
            .filter(|tr|tr.owner==self.id).fold(0u32,|mask,tr|mask|(1u32<<tr.layer)));
        (self.id,mask,self.beam_pending)
    }

    pub fn live(&self) -> bool {
        if let Some(core)=self.core {return LIVE.with(|live| live.get(&core)==Some(&self.id));}
        LIVE.with(|live| self.units.iter().any(|u| live.get(u) == Some(&self.id)))
    }

    pub fn follow(&mut self, position: [f32;3], angles: [u16;3], dt: f32) {
        if !self.live() { return; }
        self.move_to(position, angles);
        pulse(&mut self.clock, self.route, dt, Anchor::RotatedWorld(position, angles));
    }

    pub fn move_to(&self, position: [f32; 3], angles: [u16; 3]) {
        for &unit in &self.units {
            if LIVE.with(|live| live.get(&unit).copied()) == Some(self.id) {
                unsafe { particle::pose_world_unit(unit, position, angles) };
            }
        }
    }
}

include!("sustained_lifetimes.rs");
/// Source-owned EFL set. Gameplay caller owns the real authored window;
/// the renderer accepting or releasing any layer does not own the clock.
/// Both beam projectiles and class98:56 charge share this exact mechanism.
pub struct SourceVisual {
    effect:Effect, age:f32, retry_at:f32, initial:bool, clock:ChildClock,
}
impl SourceVisual {
    pub fn new(route:usize,age:f32)->Self {
        let mut clock=ChildClock::default();
        if age>0.&&age.is_finite(){clock.advance(age,port::child_tracks(route),port::ROUTE_LIFE[route]as f32, |_|{});}
        Self{effect:Effect{route,clock:Default::default(),units:Vec::new(),core:None,beam_pending:0,
            id:NEXT.fetch_add(1,Ordering::Relaxed),born:TICK.load(Ordering::Relaxed)},
            age,retry_at:age,initial:true,clock}
    }
    pub fn status(&self)->(u32,u32,u32){self.effect.beam_status()}
    /// Consume the current source age even if a pose or presentation is
    /// unavailable. Never backfill missed child emissions from old positions.
    #[inline(never)]
    pub fn tick(&mut self, age:f32, parent:Option<Anchor>, child:Option<Anchor>){
        if !age.is_finite()||age<self.age||age<0.{return}
        let route=self.effect.route;
        let Some(lives)=sustained_lives(route)else{return};
        let delta=age-self.age;
        self.age=age;
        // Expire finite native layers at the original owner-relative EFL age
        // even if the admission itself was delayed. Long layers last only
        // within this exact source owner's real window, never past its end.
        let alive_mask=lives.iter().enumerate().fold(0u32,|m,(i,&life)|if age<life as f32{m|1<<i}else{m});
        let expired:Vec<u32>=self.effect.units.iter().copied().filter(|u|BEAM_LAYERS.with(|m|m.get(u).is_some_and(|l|l.owner==self.effect.id&&alive_mask&(1<<l.layer)==0))).collect();
        stop_owned(self.effect.id,&expired);
        self.effect.units.retain(|u|LIVE.with(|m|m.get(u)==Some(&self.effect.id)));
        // Only the proven sustained 500-frame definitions can re-acquire an
        // early native loss. The short 16-frame pulse is offered on genuine
        // first real marker only, with source-relative expiry; never replay its flash due to a missed pose.
        let sustained=lives.iter().enumerate().fold(0u32,|m,(i,&life)|if life==500{m|1<<i}else{m});
        let desired=alive_mask&(sustained|if self.initial{u32::MAX}else{0});
        let live=self.effect.beam_status().1;
        self.effect.beam_pending=desired&!live;
        if presentation_active()&&let Some(anchor)=parent{
            if self.effect.beam_pending!=0&&age>=self.retry_at&&particle::observe_release(release){
                let(index,local)=crate::banks::ROUTES[route];let bank=&crate::banks::BANKS[index];
                let(bank,key)=if unsafe{bank.resource()}!=0{(bank,local)}else{(&EFFECTS,route)};
                // Exact selector count from the actual R54/EFL source table.
                if bank.layer_count(key)==Some(lives.len()as u16){
                    self.retry_at=age+2.;
                    let mut admitted=0u32;
                    self.effect.beam_pending=unsafe{bank.emit_layers(key,anchor,self.effect.beam_pending,|index,unit|{
                        LIVE.with(|m|m.insert(unit,self.effect.id));beam_admitted(unit,self.effect.id,route,index);
                        self.effect.units.push(unit);if index==0{self.effect.core=Some(unit);}admitted|=1<<index;
                    })};
                    if admitted!=0{forge::log::prelude::info!("23605 R55 source visual owner={} route={} age={age:.2} admitted={admitted:02x} pending={:02x}",self.effect.id,route,self.effect.beam_pending);}
                }
            }
            match anchor{
                Anchor::World(pos,yaw)=>self.effect.move_to(pos,[0,yaw,0]),
                Anchor::RotatedWorld(pos,ang)=>self.effect.move_to(pos,ang),
                Anchor::ScaledWorld{position,angles,..}=>self.effect.move_to(position,angles),
                _=>{},
            }
        }
        self.initial=false;
        if let Some(anchor)=child{
            pulse(&mut self.clock,route,delta,anchor);
        }else{
            self.clock.advance(delta,port::child_tracks(route),port::ROUTE_LIFE[route]as f32, |_|{});
        }
    }
}

impl Drop for Effect {
    fn drop(&mut self) {
        let age=TICK.load(Ordering::Relaxed).wrapping_sub(self.born);
        let flag=if self.live() {4} else {8};
        if FX_TRACE.with(|trace| {let old=trace[self.route]; trace[self.route]|=flag; old&flag==0}) {
            forge::log::prelude::info!("23605 R12 retire route={} ticks={age} owned={}",self.route,flag==4);
        }
        stop_owned(self.id, &self.units);
    }
}

fn stop_owned(id: u32, units: &[u32]) {
    for &unit in units {
        if LIVE.with(|live| live.get(&unit) == Some(&id) && live.remove(&unit).is_some()) {
            // The release observer can run inside this call.
            beam_retiring(unit);
            unsafe { particle::stop_unit(unit) };
        }
    }
}

struct TerrainSpin {
    position: [f32; 3],
    yaw: u16,
    velocity: i16,
    partial: f32,
}

struct Terrain {
    id: u32,
    units: Vec<u32>,
    remaining: f32,
    spin: Option<TerrainSpin>,
}

impl Drop for Terrain {
    fn drop(&mut self) { stop_owned(self.id, &self.units); }
}

static TERRAIN: Shared<Vec<Terrain>> = Shared::new(Vec::new());

pub fn terrain(bank: &particle::Bank, route: usize, life: f32, anchor: Anchor) {
    track_terrain(bank, route, life, anchor, None);
}

pub fn terrain_spin(
    bank: &particle::Bank, route: usize, life: f32, position: [f32; 3], scale: f32,
    yaw: u16, velocity: i16,
) {
    track_terrain(bank, route, life, Anchor::ScaledWorld {
        position, angles: [0, yaw, 0], scale,
    }, Some(TerrainSpin { position, yaw, velocity, partial: 0. }));
}

fn track_terrain(bank: &particle::Bank, route: usize, life: f32, anchor: Anchor, spin: Option<TerrainSpin>) {
    if !presentation_active(){return;}
    let Some(expected) = bank.layer_count(route) else { return; };
    if !particle::observe_release(release) { return; }
    let mut effect = Terrain {
        id: NEXT.fetch_add(1, Ordering::Relaxed), units: Vec::new(), remaining: life + 1., spin,
    };
    // Type 13 is world-owned; it is neither part of the hit state nor tied
    // to the next action. Native EFL expires each layer.
    unsafe { bank.emit_tracked(route, anchor, |unit| {
        LIVE.with(|live| live.insert(unit, effect.id));
        effect.units.push(unit);
    }); }
    if effect.units.len() == usize::from(expected) { TERRAIN.with(|v| v.push(effect)); }
}

pub fn advance_terrain(frames: f32, active: bool) {
    let mut live = TERRAIN.with(core::mem::take);
    if !active { return; }
    live.retain_mut(|e| {
        if frames.is_finite() && frames > 0. { e.remaining -= frames; }
        if e.remaining <= 0. || !LIVE.with(|v| e.units.iter().any(|u| v.get(u) == Some(&e.id))) {
            return false;
        }
        if let Some(spin) = &mut e.spin
            && frames.is_finite() && frames > 0. {
            spin.partial += frames;
            let beats = spin.partial as u16;
            if beats != 0 {
                spin.partial -= f32::from(beats);
                spin.yaw = spin.yaw.wrapping_add((spin.velocity as u16).wrapping_mul(beats));
                for &unit in &e.units {
                    if LIVE.with(|v| v.get(&unit) == Some(&e.id)) {
                        // Native rotation changes the tracked unit orientation
                        // without restarting its EFL clock/scale.
                        unsafe { particle::pose_world_unit(unit, spin.position, [0, spin.yaw, 0]); }
                    }
                }
            }
        }
        true
    });
    TERRAIN.with(|v| { live.append(v); *v = live; });
}

static BURSTS: Shared<Vec<(Effect, f32, bool, Anchor)>> = Shared::new(Vec::new());

pub fn afterglow(p:[f32;3]){
    if let Some(e)=Effect::ember(p,0.72) {
        BURSTS.with(|v|v.push((e,5.,false,Anchor::World(p,0))));
    }
}
pub unsafe fn burst(route: usize, anchor: Anchor) {
    if let Some(effect) = Effect::new(route, anchor) {
        let life = port::ROUTE_LIFE[route];
        // Continuous scene emitters belong to their action. Finite trails may span clips.
        BURSTS.with(|v| v.push((effect, life as f32, life >= 3000 || route == port::FX_135_18, anchor)));
    }
}

pub fn advance(frames: f32, active: bool) {
    TICK.fetch_add(1, Ordering::Relaxed);
    if !active { stop_all(); return; }
    let mut bursts = BURSTS.with(core::mem::take);
    bursts.retain_mut(|(e,t,_,anchor)| {
        if !e.live() { return false; }
        if e.units.len()!=1 || e.route!=port::FX_132_2 {pulse(&mut e.clock, e.route, frames.min(*t), *anchor);}
        *t -= frames;
        *t > 0.
    });
    // Child spawns appended to BURSTS during the pass start aging next tick.
    BURSTS.with(|v| { bursts.append(v); *v = bursts; });
}

pub fn end_bursts() {
    let mut bursts = BURSTS.with(core::mem::take);
    bursts.retain(|(_,_,bound,_)| !bound);
    BURSTS.with(|v| *v = bursts);
}

pub fn stop_all() {
    drop(TERRAIN.with(core::mem::take));
    drop(BURSTS.with(core::mem::take));
    // Never hold LIVE across native calls. Release can synchronously retire other units.
    while let Some((unit, _)) = LIVE.with(|m| m.pop_first()) {
        beam_retiring(unit);
        unsafe { particle::stop_unit(unit) };
    }
}

static TICK:AtomicU32=AtomicU32::new(0);
static DRAW:AtomicU32=AtomicU32::new(0);
static REPORTED:AtomicU32=AtomicU32::new(0);
// Observe lookup only. Decline ownership so the team's normal Frontier renderer runs.
unsafe extern "C" fn observe(params:u32)->bool {
    const ROOT:&[u8]=b"effect\\frontier_em112_00\\m";
    let bit=if unsafe {particle::model_path_starts_with(params,ROOT)} {
        let digits=unsafe {core::slice::from_raw_parts((params+80+ROOT.len() as u32) as *const u8, 6)};
        match digits.split(|c| *c==0).next().unwrap_or(&[]) {
            b"0"|b"1"|b"2"|b"3"|b"4"|b"5"|b"9"=>1,
            b"20"|b"21"|b"22"=>2,
            b"60"|b"61"|b"62"|b"65"|b"95"|b"96"=>4,
            b"105"|b"107"|b"108"=>8,
            _=>16,
        }
    } else if unsafe {particle::model_path_starts_with(params,b"effect\\frontier_Rm")} {32} else {0};
    if bit!=0 && DRAW.load(Ordering::Relaxed)&bit==0 { DRAW.fetch_or(bit,Ordering::Relaxed); }
    false
}
unsafe extern "C" fn pass(native:particle::DrawModel,g:u32,_p:u32,c:u32,gain:u32)->u32 {
    unsafe { native(g,c,gain) }
}
pub fn observe_draws(){
    static PROBE:particle::ModelRenderer=particle::ModelRenderer{matches:observe,draw:pass};
    let bound=particle::bind_model(&PROBE);
    forge::log::prelude::info!("23605 R12 render probe={bound}");
}
pub fn report_draws(){
    let bits=DRAW.load(Ordering::Relaxed);
    if bits!=REPORTED.swap(bits,Ordering::Relaxed) {
        forge::log::prelude::info!("23605 R12 draw lookup mask={bits:x} fire=1 beam=2 lane=4 scene=8 other=10 rocks=20");
    }
}

pub fn end_debris(){
    let mut list=BURSTS.with(core::mem::take);
    list.retain(|(e,_,_,_)| !port::ROCK_IMPACT_EFFECTS.contains(&e.route)
        && !matches!(e.route,port::FX_135_18|port::FX_135_21|port::FX_134_20));
    BURSTS.with(|v| {list.append(v); *v=list;});
}
