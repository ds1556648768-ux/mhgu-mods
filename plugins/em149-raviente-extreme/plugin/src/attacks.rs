//! Class 58 is clip-owned. Frontier 62/98 objects continue on a 30 Hz clock.
use alloc::{vec::Vec,collections::BTreeMap};
use mhgu_sdk::monster::network::Words;
use crate::ds_sdk::{runtime,world};
use crate::{ds_sdk::media::Units,fx};
use mhgu_sdk::particle::Anchor;
use core::ops::Range;
use mhgu_sdk::{
    combat::collision::{scene_frames,HitShape},
    geometry::{world_offset, Angle},
    monster::{context::{AttackChannel, MonsterContext},
              world::{WorldAttack, WorldCapsuleSweep, WorldShellAttack}},
};

include!("../../attacks/windows.rs");

type Point = [f32; 3];

// Secondary still carries MOT53 F108. At rage speed F8 has already
// elapsed 130 / 0.8 scene frames at F138, past its 150-frame life.
fn rage_channel(mot:u16)->AttackChannel {
    if mot==53 {AttackChannel::Primary} else {AttackChannel::Secondary}
}

fn turn(mot:u16)->bool { matches!(mot,3|4|5|6|8|9) }

#[derive(Clone,Copy)]
struct Wave {
    key: u16,
    source: u16,
    tick: u16,
    yaw: Angle,
}

struct Object {
    key:u16,
    target:u8, // 0..3 locked roster slot, 4 public point; never a live pointer
    bound_clip:Option<u16>,
    yaw:u16,
    revision:u8,
    row: u16,
    id: u32,
    pos: Point,
    floor: f32,
    age: u16,
    landed: Option<u16>,
    shell: bool,
    visual: Option<Units>,
    warning: Option<(u16,Units)>,

    last_contact:Option<u8>,
    retry_contact:bool,
}

#[derive(Clone,Copy)]
struct WorldStamp {
    key:u16, row:u16, age:u16, pos:Point, floor:f32,
    yaw:u16, target:u8, landed:Option<u16>,bound_clip:Option<u16>,
}

fn rank(row:u16)->u8 {
    match row {BURST|BURST48|ROW77|ROW80|ROW81|ROW117=>1, ROW78|ROW118=>2, LAUNCH=>3, _=>0}
}
fn active(row:u16,age:u16,landed:Option<u16>)->bool {
    match row {
        // Clip-owned visual persists until end_clip; native collision itself
        // ends at HDE delay+duration, enforced below.
        BURST|BURST48=>age<2048,
        ROW77=>age<255,ROW80=>age<500 && landed.is_none_or(|t|age.saturating_sub(t)<202),
        ROW81=>age<65,ROW117=>age<120,ROW78=>age<5,ROW118=>age<9,LAUNCH=>age<98,_=>false,
    }
}

// Phase zero is unavailable to the R21 main codec. Independent position
// and metadata packets have a matching per-object revision. Never use
// coordinates from a fragment belonging to another sender or revision.
const POS:u32=0x04000000;
const META:u32=0x05000000;
const WAVE:u32=0x06000000;
const END:u32=0x07000000;
const MAGIC:u32=0x30325752;
pub fn is_world(w:&Words)->bool {matches!(w[0]&0xff000000,POS|META|WAVE|END)}
#[derive(Default)]
struct Fragment {pos:Option<Point>,meta:Option<[u32;3]>}


// FRT1 tracks generator reuse and release. Only claim units emitted here.
fn rock_fx(ctx:&MonsterContext<'_>,selector:u16,pos:Point)->Option<Units>{
    let route=fx::route(376,selector)?;
    unsafe {
        Units::track_for(ctx.actor_address(),|claim|
            fx::EFFECTS.emit_tracked(route,Anchor::World(pos,0),claim))
    }
}

// 376/7 has one 376/8 child, delay 0, interval 6, offset [0,0,0].
fn trail(ctx:&MonsterContext<'_>,pos:Point){
    // Original detached child may finish after its rock is retired.
    // The shared visual owner tracks and clears it at the scene boundary.
    if let Some(route)=fx::route(376,8){
        crate::visual_units::emit(ctx.actor_address(),route,Anchor::World(pos,0));
    }
}

// Vita 81EB9DBC -> 81EBF01C. The timer advances by 2 per source update.
// At 18 the source renews its serial exactly once and promotes reaction to 156.
fn eruption_scale(timer: u16) -> f32 {
    match timer {
        0..=11 => 4.,
        12..=17 => 6.5,
        18..=69 => 4. + f32::from((timer-18)/2)*0.1,
        _ => (4. + f32::from((timer-70)/2)*0.1).min(8.),
    }
}

fn eruption_shell(ctx:&MonsterContext<'_>,index:u16)->Option<u32>{
    // Elzelion R31 TowerFire + GU 168E98. The shell's authored fields are the
    // HDE prefix. The SDK retains the live HTS and copies the HDS during init.
    let hde = include_bytes!("../../attacks/attack.hde");
    let offset = 16 + 32*usize::from(index);
    let mut row = [0;56];
    row[..32].copy_from_slice(&hde[offset..offset+32]);
    let group = row[25];
    row[25]=0;
    // Only called on the active game thread with the owner's ARC loaded.
    let hts = unsafe { HitShape::load(cr"enemy\hit_data\em149_00_hitsize") }?;
    let attack = WorldShellAttack {row,hts:hts.as_raw(),group,targets:23,monster_reaction:255};
    unsafe {ctx.spawn_world_shell_attack(&attack)}
}

pub struct Attacks {
    clip: Option<u16>,
    last: f32,
    scanned:f32,
    phase: u8,
    remainder: f32,
    burst_group:Option<u16>,
    burst_cursor:u16,
    // Guest shadow of authoritative class62 source cursor; only controller
    // advances emissions. A wave key contains origin seat and local counter;
    // its child key appends the source ordinal (0..17 / 18..21 locked slots).
    wave_counter:[u16;4],
    rx_sender:Option<u8>,
    fragments:BTreeMap<(u16,u8),Fragment>,
    rx_revision:BTreeMap<u16,u8>,
    pending:BTreeMap<u16,WorldStamp>,
    pending_end:Vec<u16>,
    seen:BTreeMap<u16,u8>,
    admitted:BTreeMap<u16,u8>,
    tx_clock:u16,
    tx_new:Vec<u16>,
    tx_end:Vec<u16>,
    finished:BTreeMap<u16,u8>,
    tx_wave_end:Vec<Words>,
    tx_cursor:usize,
    tx_wave:usize,
    waves: Vec<Wave>,
    objects: Vec<Object>,
    overlay: Option<crate::camera::Overlay>,
    directions:crate::directional::Pair,
}

impl Attacks {
    pub const EMPTY: Self = Self {
        clip: None, last: 0., scanned:0., phase: 0, remainder: 0.,
        burst_group:None,burst_cursor:0, waves: Vec::new(), objects: Vec::new(),overlay:None,
        wave_counter:[0;4],rx_sender:None,fragments:BTreeMap::new(),rx_revision:BTreeMap::new(),pending:BTreeMap::new(),pending_end:Vec::new(),
        seen:BTreeMap::new(),admitted:BTreeMap::new(),tx_clock:0,tx_new:Vec::new(),tx_end:Vec::new(),finished:BTreeMap::new(),tx_wave_end:Vec::new(),tx_cursor:0,tx_wave:0,
        directions:crate::directional::Pair::EMPTY,
    };
    pub fn born(&mut self){self.directions.born();}

    pub fn end_clip(&mut self, ctx: &mut MonsterContext<'_>) {
        self.scanned=0.;
        self.directions.end_clip(ctx);
        if self.clip.take().is_some() {
            ctx.close_attack_channel(AttackChannel::Primary);
            ctx.close_attack_channel(AttackChannel::Secondary);
        }
        self.burst_group=None;self.burst_cursor=0;
        let mut ended=Vec::new();
        self.objects.retain(|o|{
            if o.bound_clip.is_none(){return true}
            if o.id!=0{world::cancel_world_attack(ctx,o.id);}
            ended.push(o.key);false
        });
        for key in ended{
            if ctx.locally_owned(){self.seen.insert(key,255);self.tx_end.push(key);}
            else{self.finished.insert(key,1);}
        }
    }

    pub fn clear(&mut self, ctx: &mut MonsterContext<'_>) {
        self.end_clip(ctx);
        self.waves.clear();
        self.pending.clear();
        self.pending_end.clear();
        self.fragments.clear();
        self.tx_new.clear();
        self.tx_end.clear();
        self.tx_wave_end.clear();
        self.overlay=None;
        self.directions.clear(ctx);
        for o in self.objects.drain(..) {
            // Retain the highest local contact stage within a phase after
            // leaving the area. Re-entry may recover visuals, but never
            // allocate a second serial for an already admitted stage.
            if o.id!=0{world::cancel_world_attack(ctx,o.id);}
        }
        self.remainder = 0.;
    }

    pub fn advance(&mut self, ctx: &mut MonsterContext<'_>, mot: u16, window: Range<f32>,
                   phase: u8, action: (u8,u8)) {
        if !crate::visual_units::active(ctx) {
            self.clear(ctx);
            return;
        }
        if self.phase != phase {
            self.clear(ctx);
            self.phase = phase;
            self.seen.clear();
            self.admitted.clear();
            self.finished.clear();
            // Do not reuse a wire identity across phases; late POS
            // fragments cannot match a new event's metadata.
        } else if self.clip != Some(mot) || window.start < self.last {
            self.end_clip(ctx);
        }
        self.clip = Some(mot);
        self.last = window.start;
        self.consume_world(ctx);
        let steps = runtime::get().map_or(0,|api| (api.steps)(&mut self.remainder,scene_frames()));
        let mut contacts=window.clone();
        let mut overlay_steps=steps;
        if !window.is_empty(){
            if self.scanned<window.start{
                let skipped=self.scanned..window.start;
                let speed=if super::encounter::angry(ctx){0.8}else{1.};
                Self::resume_channels(ctx,mot,skipped.clone(),speed);
                if mot==48 && skipped.contains(&200.){
                    overlay_steps+=((window.start-200.)/(2.*speed)) as u32;
                }
                contacts.start=skipped.start;
            }
            self.scanned=window.end;
        }
        if mot==48 && contacts.contains(&200.0) {
            self.overlay=crate::camera::Overlay::start(ctx);
        }
        if self.overlay.as_mut().is_some_and(|fx|!fx.advance(ctx,overlay_steps)){
            self.overlay=None;
        }
        // MOT48 F200 locks the actual local hunter position at birth. A
        // skipped historical marker cannot be reconstructed from a current
        // hunter pose. Only a real sampled crossing admits this independent
        // direction contact. Attached MOT52 can recover its current bone.
        let directional=if mot==48{&window}else{&contacts};
        self.directions.tick(ctx,mot,directional,self.overlay.is_some());
        for _ in 0..steps {
            self.update_objects(ctx);
            if ctx.locally_owned(){self.update_waves(ctx);}
        }
        // GU consumes the pending geometry once per collision pass. Re-submit
        // on every scene tick, including ticks between two FZ updates.
        for o in &self.objects {
            if o.shell && o.id!=0 {
                let timer = 2*o.age + if o.row == LAUNCH {18} else {0};
                if timer >= 4 {
                    ctx.sweep_world_attack(o.id,&WorldCapsuleSweep {
                        previous:o.pos,current:o.pos,radius:100.*eruption_scale(timer),
                        duration:2.,power:60,amount:0,status_flags:0,
                    });
                }
            }
        }
        if window.is_empty() { return; }
        // GU 16B15C evaluates hunter contact locally, regardless of AI ownership.
        for &(clip, at, row, channel) in EVENTS {
            if clip == mot && window.contains(&f32::from(at)) {
                // 81B7AC3E..54 and five siblings sample the local hunter Y.
                if turn(mot) && !unsafe{mhgu_sdk::hunter::Hunter::local()}.is_some_and(|h|
                    h.is_quest() && h.area()==ctx.character().area() && h.character().position()[1]<900.) {
                    continue;
                }
                ctx.open_attack_channel_scene_clock(channel, row, 0, 0.0);
            }
        }
        // 81B73AA4. Clip 20 reuses Secondary at 1150, after the rage hit at 370.
        if super::encounter::angry(ctx) {
            for &(clip, at, row) in RAGE {
                if clip == mot && window.contains(&f32::from(at)) {
                    ctx.open_attack_channel_scene_clock(rage_channel(mot), row, 0, 0.);
                }
            }
        }
        self.bursts(ctx, mot, action, &window);
        if ctx.locally_owned(){
            for &(clip, at, source) in SPAWNS {
                if mot == clip && window.contains(&f32::from(at)) {
                    if let Some(key)=self.allocate_group(ctx){
                        self.waves.push(Wave {key,source,tick:0,yaw:Angle::from_units(ctx.yaw())});
                    }
                }
            }
        }
    }

    // Restore only the last marker per channel. GU trims delay and lifetime
    // by elapsed scene frames. World spawns never replay on a forward seek.
    fn resume_channels(ctx:&mut MonsterContext<'_>,mot:u16,gap:Range<f32>,speed:f32){
        let mut latest=[None::<(u16,u16)>;2];
        let mut consider=|clip:u16,at:u16,row,channel:AttackChannel|{
            let slot=&mut latest[channel as usize];
            if clip==mot && gap.contains(&f32::from(at)) && slot.is_none_or(|(old,_)|at>=old){
                *slot=Some((at,row));
            }
        };
        // Late snapshots have no historical local height for turn contacts.
        if turn(mot){return;}
        for &(clip,at,row,channel) in EVENTS{consider(clip,at,row,channel);}
        if super::encounter::angry(ctx){
            for &(clip,at,row) in RAGE{consider(clip,at,row,rage_channel(clip));}
        }
        for channel in [AttackChannel::Primary,AttackChannel::Secondary]{
            if let Some((at,row))=latest[channel as usize]{
                let elapsed=(gap.end-f32::from(at))/speed;
                ctx.open_attack_channel_scene_clock(channel,row,0,elapsed);
            }
        }
    }

    fn allocate_group(&mut self,ctx:&MonsterContext<'_>)->Option<u16>{
        let seat=usize::from(ctx.network_controller().unwrap_or(0));
        if seat>=4 || self.wave_counter[seat]>=511{
            forge::log::prelude::warn!("em149 R22 world identity budget exhausted seat={seat}");
            return None
        }
        self.wave_counter[seat]+=1;
        Some(((seat as u16)<<9)|self.wave_counter[seat])
    }
    fn burst_key(&mut self,ctx:&MonsterContext<'_>)->Option<u16>{
        if self.burst_group.is_none() || self.burst_cursor>=31{
            self.burst_group=self.allocate_group(ctx);self.burst_cursor=0;
        }
        let key=(self.burst_group?<<5)|self.burst_cursor;
        self.burst_cursor+=1;
        Some(key)
    }

    fn bursts(&mut self, ctx: &mut MonsterContext<'_>, mot:u16, action:(u8,u8), w:&Range<f32>) {
        // Vita bone/distance arrays 82C58ECC, 82C58F44, 82C58FBC, 82C59034.
        const BONES: [u16;20] = [26,28,30,32,34,36,38,40,42,44,46,48,50,52,54,56,58,60,61,62];
        const FAR: [f32;10] = [1500.,1500.,1500.,1000.,600.,600.,500.,400.,300.,300.];
        const SHORT: [f32;10] = [750.,750.,750.,750.,600.,600.,500.,400.,300.,300.];
        // 81B6CA5E/CDE0/D154 dispatch 81FE8938 case13 before
        // 81E58386. Use the separately converted native case13 pair.
        // Actual authoritative impact re-samples the bone at its marker.
        let fire = |this:&mut Self,ctx:&mut MonsterContext<'_>,i:usize, distance:f32, raised:bool| {
            if !ctx.locally_owned(){return}
            let ch = ctx.character();
            let Some(mut pt) = ch.joint_position(BONES[i]) else {return};
            let root = ch.position();
            let d = [root[0]-pt[0], root[1]-pt[1], root[2]-pt[2]];
            let length = libm::sqrtf(d[0]*d[0]+d[1]*d[1]+d[2]*d[2]);
            if length > 0. {
                for j in 0..3 { pt[j] += d[j] * distance / length; }
            }
            if !raised || mot != 76 {
                let Some(y) = ch.floor_at(pt).filter(|y|y.is_finite()) else {return};
                pt[1] = y;
            }
            if raised {pt[1] += 1000.;}
            let Some(key)=this.burst_key(ctx) else{return};
            this.install_world(ctx,WorldStamp{
                key,row:if mot==48{BURST48}else{BURST},pos:pt,floor:pt[1],
                age:0,landed:None,target:4,yaw:ctx.yaw(),bound_clip:Some(mot),
            });
            this.tx_new.push(key);
        };
        let starts: &[u16] = match mot {
            24 if action != (3,25) => &[270],
            25 => &[200],
            34 => &[1120],
            48 => &[186],
            76 => &[200,500,800],
            _ => return,
        };
        for &start in starts {
            if w.contains(&f32::from(start)){
                forge::log::prelude::info!("em149 burst mot={} at={} delay=10",mot,start);
            }
            for i in 0..10 {
                let stride = match mot {48=>2, 76=>8, _=>12};
                let at=f32::from(start + stride*i as u16);
                let lead=match mot {48=>0.,76=>96.,_=>160.};
                if !w.contains(&at){
                    if lead>0. && w.contains(&(at-lead)){
                        let j=if mot==25{i+10}else{i};let k=19-j;
                        let offset=|idx:usize|if idx<10{2200.}else{FAR[idx-10]};
                        crate::visual_units::preview_burst(ctx,mot,BONES[j],BONES[k],offset(j),offset(k));
                    }
                    continue
                }
                // A sufficiently large skipped/native tick can cross both
                // preview and impact. Do not issue a stale preview after hit.
                if mot == 48 {
                    for j in [2*i,2*i+1] {
                        fire(self,ctx,j,if j<10 {1100.} else {SHORT[j-10]},false);
                    }
                } else {
                    let j = if mot==25 {i+10} else {i};
                    let k = 19-j;
                    let offset = |idx:usize| if idx<10 {2200.} else {FAR[idx-10]};
                    fire(self,ctx,j,offset(j),false);
                    fire(self,ctx,k,offset(k),false);
                    fire(self,ctx,if mot==25{k}else{i},1100.,true);
                }
            }
        }
    }

    fn update_waves(&mut self, ctx:&mut MonsterContext<'_>) {
        let late=self.phase>=4;
        // Only authority samples world points and hunter positions. Guests
        // retain the wave cursor received from the native checked stream.
        let mut births=Vec::new();
        let mut done=Vec::new();
        self.waves.retain_mut(|wave| {
            let table=match wave.source {76=>SEQ76,79=>SEQ79,_=>SEQ83};
            if wave.tick>table.last().unwrap().0 {
                if wave.source==76 {
                    let air=ctx.airborne_hunters();
                    for (slot,p) in ctx.hunters_in_area().into_iter().enumerate(){
                        let Some(p)=p else{continue};
                        let (row,pos,floor)=if !late && air[slot].is_some(){
                            // 81E5F0E8 / 81E5F1A2: source airborne path
                            // directly creates 78 at locked hunter position.
                            (ROW78,p,p[1])
                        }else if let Some(y)=ctx.character().floor_at(p){
                            // Grounded early path creates 77 at ground, then
                            // native integration transforms to 78 next step.
                            // Late original 117 immediately advances to118.
                            (if late{ROW118}else{ROW77},[p[0],y,p[2]],y)
                        }else{continue};
                        let key=(wave.key<<5)|(18+slot as u16);
                        births.push(WorldStamp{key,row,pos,floor,age:0,landed:None,target:slot as u8,yaw:ctx.yaw(),bound_clip:None});
                        forge::log::prelude::info!("em149 R22 lock key={key} slot={slot} row={row} pos={pos:?}");
                    }
                }
                done.push(*wave);
                return false
            }
            for (i,&(tick,x,z)) in table.iter().enumerate(){
                if tick!=wave.tick{continue}
                let (row,h)=match wave.source{
                    76=>(if late{ROW117}else{ROW77},17000.),
                    79=>(ROW80,5000.),_=>(ROW81,0.),
                };
                let mut p=world_offset(ctx.character().position(),wave.yaw,[x,h,z]);
                if let Some(y)=ctx.character().floor_at([p[0],p[1]+5000.,p[2]]){
                    if row==ROW81{p[1]=y;}
                    births.push(WorldStamp{key:(wave.key<<5)|i as u16,row,pos:p,floor:y,age:0,landed:None,target:4,yaw:ctx.yaw(),bound_clip:None});
                }
            }
            wave.tick+=1;
            true
        });
        // A handoff can receive a stale wave cursor. Already admitted
        // children (including expired ones) must never be spawned again.
        for stamp in births{
            if self.seen.contains_key(&stamp.key) || self.objects.iter().any(|o|o.key==stamp.key){continue}
            self.install_world(ctx,stamp);
            self.tx_new.push(stamp.key);
        }
        // Mark the terminal wave cursor, not a second emission.
        for w in done{
            self.seen.insert((w.key<<5)|31,255);
            let words=[WAVE|u32::from(w.key),u32::from(self.phase)|(u32::from(w.source)<<8)|(u32::from(w.tick+1)<<16),u32::from(w.yaw.units()),MAGIC];
            self.tx_wave_end.push(words);
            self.tx_wave_end.push(words);
        }
    }

    fn install_world(&mut self,ctx:&mut MonsterContext<'_>,s:WorldStamp){
        if !active(s.row,s.age,s.landed) || s.bound_clip.is_some_and(|clip|self.clip!=Some(clip)){return}
        let stage=rank(s.row);
        if self.finished.get(&s.key).is_some_and(|v|*v>=stage){return}
        let prior=self.seen.get(&s.key).copied().unwrap_or(0);
        if prior>stage{return}
        // Observation is only an identity receipt, never a successful
        // HDE/HDS admission. Preserve the successful stage independently
        // across area loss and duplicate snapshots.
        let allow=self.admitted.get(&s.key).is_none_or(|v|*v<stage);
        self.seen.insert(s.key,stage);
        let object=Object::start(ctx,s,allow);
        if object.id!=0{self.admitted.insert(s.key,stage);}
        self.objects.push(object);
    }

    fn consume_world(&mut self,ctx:&mut MonsterContext<'_>){
        for key in core::mem::take(&mut self.pending_end){
            self.seen.insert(key,255);
            if let Some(i)=self.objects.iter().position(|o|o.key==key){
                let o=self.objects.swap_remove(i);if o.id!=0{world::cancel_world_attack(ctx,o.id);}
            }
        }
        for (_,s) in core::mem::take(&mut self.pending){
            if let Some(i)=self.objects.iter().position(|o|o.key==s.key){
                let o=&mut self.objects[i];
                if rank(s.row)<rank(o.row) || (s.row==o.row && s.age<o.age){continue}
                if s.row!=o.row && !matches!((o.row,s.row),(ROW77,ROW78)|(ROW117,ROW118)|(ROW117,LAUNCH)|(ROW118,LAUNCH)){continue}
                if s.row==o.row{
                    // Advance only. Preserve the native contact ID and its
                    // own hit serial, even during correction or handoff.
                    o.pos=s.pos;o.floor=s.floor;o.age=s.age;o.landed=s.landed;
                    if let Some(v)=&o.visual{v.move_to(o.pos,[0;3]);}
                    continue
                }
                let o=self.objects.swap_remove(i);if o.id!=0{world::cancel_world_attack(ctx,o.id);}
            }
            self.install_world(ctx,s);
        }
    }

    pub fn receive_world(&mut self,ctx:&MonsterContext<'_>,phase:u8,w:&Words){
        if ctx.locally_owned() || !crate::visual_units::active(ctx){return}
        let Some(sender)=ctx.network_controller() else{return};
        if self.rx_sender!=Some(sender){
            self.rx_sender=Some(sender);self.fragments.clear();self.rx_revision.clear();self.pending.clear();self.pending_end.clear();
        }
        let [tag,b,c,d]=*w;
        let key=tag as u16;
        match tag&0xff000000{
            WAVE=>{
                if d!=MAGIC || b as u8!=phase || c>65535 || key>=2048 || key&511==0{return}
                let source=((b>>8)&255) as u16;let tick=(b>>16) as u16;
                let end=match source {76=>171,79=>111,83=>101,_=>return};
                if tick>end+1{return}
                let seat=usize::from(key>>9);self.wave_counter[seat]=self.wave_counter[seat].max(key&511);
                if tick==end+1{
                    self.seen.insert((key<<5)|31,255);
                    self.waves.retain(|w|w.key!=key);
                    return
                }
                if self.seen.get(&((key<<5)|31))==Some(&255){return}
                if let Some(w)=self.waves.iter_mut().find(|w|w.key==key){
                    if tick>w.tick{w.tick=tick;}
                }else{self.waves.push(Wave{key,source,tick,yaw:Angle::from_units(c as u16)});}
            }
            END=>{
                if d!=MAGIC || b!=u32::from(phase){return}
                self.pending_end.push(key);
            }
            POS|META=>{
                if self.fragments.len()>=64{self.fragments.pop_first();}
                let rev=((tag>>16)&255) as u8;
                if self.rx_revision.get(&key).is_some_and(|old|rev.wrapping_sub(*old) as i8<=0){return}
                let f=self.fragments.entry((key,rev)).or_default();
                if tag&0xff000000==POS{
                    let p=[f32::from_bits(b),f32::from_bits(c),f32::from_bits(d)];
                    if !p.iter().all(|x|x.is_finite()){return}
                    f.pos=Some(p);
                }else{
                    let p=(c&255) as u8;let row=((c>>8)&255) as u16;
                    if p!=phase || rank(row)==0 || !f32::from_bits(b).is_finite(){return}
                    f.meta=Some([b,c,d]);
                }
                let (Some(pos),Some([floor,c,d]))=(f.pos,f.meta) else{return};
                self.fragments.remove(&(key,rev));
                let row=((c>>8)&255) as u16;let age=(c>>16) as u16;
                let target=((d>>16)&7) as u8;let raw_land=(d>>19) as u16;
                if target>4 || raw_land>8191{return}
                let bound_clip=if matches!(row,BURST|BURST48){
                    if !matches!(raw_land,24|25|34|48|76) || (row==BURST48)!=(raw_land==48){return}
                    Some(raw_land)
                }else{None};
                let landed=if bound_clip.is_some(){None}else{(raw_land!=8191).then_some(raw_land)};
                if landed.is_some_and(|v|v>age) || !active(row,age,landed){return}
                let stamp=WorldStamp{key,row,age,pos,floor:f32::from_bits(floor),yaw:d as u16,target,landed,bound_clip};
                let wave=key>>5;
                if wave&511==0{return}
                self.wave_counter[usize::from(wave>>9)]=self.wave_counter[usize::from(wave>>9)].max(wave&511);
                if self.seen.get(&key)==Some(&255){return}
                self.rx_revision.insert(key,rev);
                if self.pending.get(&key).is_none_or(|old|(rank(row),age)>(rank(old.row),old.age)){
                    self.pending.insert(key,stamp);
                }
            }
            _=>{}
        }
    }

    // One object snapshot (two same-revision fragments) and at most one
    // wave cursor per publish. New births and row transitions take priority.
    // A periodic round-robin refresh recovers packet loss without replaying
    // expired contacts. Transport failure puts the object back at the front.
    pub fn world_packets(&mut self,phase:u8)->(Option<[Words;2]>,Option<Words>,Option<Words>){
        self.tx_clock=self.tx_clock.wrapping_add(1);
        let mut key=None;
        while let Some(k)=self.tx_new.first().copied(){
            self.tx_new.remove(0);
            if self.objects.iter().any(|o|o.key==k && (o.bound_clip.is_none() || Object::contact_window(o.row,o.age))){key=Some(k);break}
        }
        if key.is_none() && !self.objects.is_empty() && self.tx_clock%6==0{
            for _ in 0..self.objects.len(){
                self.tx_cursor=(self.tx_cursor+1)%self.objects.len();
                let o=&self.objects[self.tx_cursor];
                // Never request a missed, already expired short burst from
                // a refreshed snapshot. It is a live-contact event only.
                if o.bound_clip.is_none() || o.age<if o.row==BURST48{8}else{7}{key=Some(o.key);break}
            }
        }
        let obj=key.and_then(|k|self.objects.iter_mut().find(|o|o.key==k)).map(|o|{
            o.revision=o.revision.wrapping_add(1);
            let head=(u32::from(o.revision)<<16)|u32::from(o.key);
            [[POS|head,o.pos[0].to_bits(),o.pos[1].to_bits(),o.pos[2].to_bits()],
            [META|head,o.floor.to_bits(),u32::from(phase)|(u32::from(o.row)<<8)|(u32::from(o.age)<<16),
             u32::from(o.yaw)|(u32::from(o.target)<<16)|(u32::from(o.bound_clip.or(o.landed).unwrap_or(8191))<<19)]]
        });
        let wave=if let Some(w)=self.tx_wave_end.pop(){Some(w)}else if self.waves.is_empty() || self.tx_clock%6!=0{None}else{
            self.tx_wave=(self.tx_wave+1)%self.waves.len();
            let w=self.waves[self.tx_wave];
            Some([WAVE|u32::from(w.key),u32::from(phase)|(u32::from(w.source)<<8)|(u32::from(w.tick)<<16),u32::from(w.yaw.units()),MAGIC])
        };
        let end=self.tx_end.pop().map(|k|[END|u32::from(k),u32::from(phase),0,MAGIC]);
        (obj,wave,end)
    }
    pub fn retry_world(&mut self,key:u16){if !self.tx_new.contains(&key){self.tx_new.push(key);}}
    pub fn retry_end(&mut self,key:u16){if !self.tx_end.contains(&key){self.tx_end.push(key);}}
    pub fn retry_wave(&mut self,words:Words){
        let source=((words[1]>>8)&255) as u16;
        let end=match source{76=>172,79=>112,83=>102,_=>return};
        if (words[1]>>16) as u16==end{self.tx_wave_end.push(words);}
    }

    fn update_objects(&mut self,ctx:&mut MonsterContext<'_>) {
        let local=ctx.locally_owned();
        let mut retired=Vec::new();
        let mut ended=Vec::new();
        let mut changed=Vec::new();
        let mut admitted=Vec::new();
        self.objects.retain_mut(|o|{
            // Retry only an explicitly refused native admission while
            // its original hit window remains. Successful native serials
            // are never reallocated in the same source stage.
            if o.retry_contact{
                if Object::contact_window(o.row,o.age){
                    let (id,shell)=Object::make_contact(ctx,o.row,o.pos,o.yaw,o.age,true);
                    if id!=0{
                        o.id=id;o.shell=shell;o.retry_contact=false;
                        admitted.push((o.key,rank(o.row)));
                        forge::log::prelude::info!("em149 R22 native retry admitted key={} row={} age={} id={id}",o.key,o.row,o.age);
                    }
                }else{o.retry_contact=false;}
            }
            o.age+=1;
            let previous=o.row;
            let keep=o.tick(ctx,local);
            if !keep{
                if o.id!=0{world::cancel_world_attack(ctx,o.id);}
                if local{retired.push(o.key);}else{ended.push((o.key,rank(o.row)));}
            }else if local && previous!=o.row{
                changed.push((o.key,o.row));
                if o.id!=0{admitted.push((o.key,rank(o.row)));}
            }
            keep
        });
        for (key,stage) in admitted{self.admitted.insert(key,stage);}
        for (key,row) in changed{
            self.seen.insert(key,rank(row));self.tx_new.push(key);
        }
        for (key,stage) in ended{self.finished.insert(key,stage);}
        for key in retired{
            self.seen.insert(key,255);self.tx_end.push(key);
        }
    }
}

impl Object {
    fn start(ctx:&mut MonsterContext<'_>,s:WorldStamp,allow:bool)->Self {
        let WorldStamp{key,row,pos,floor,age,landed,target,yaw,bound_clip}=s;
        let (id,shell)=Self::make_contact(ctx,row,pos,yaw,age,allow);
        let visual=match row {
            ROW77|ROW80|ROW117=>{let rock=rock_fx(ctx,7,pos);trail(ctx,pos);rock},
            ROW78|ROW118=>rock_fx(ctx,9,pos),
            ROW81|BURST|BURST48=>rock_fx(ctx,10,pos),
            _=>None,
        };
        let warning=if matches!(row,ROW77|ROW80|ROW117|ROW118) && floor<=pos[1]{
            let steps=if matches!(row,ROW77|ROW80){254u16.saturating_sub(age)}
                else if row==ROW118{2u16.saturating_sub(age)}
                else{((pos[1]-floor)/200.+2.) as u16};
            if steps>0{rock_fx(ctx,10,[pos[0],floor,pos[2]]).map(|units|(steps,units))}else{None}
        }else{None};
        forge::log::prelude::info!("em149 R22 world key={key} row={row} age={age} target={target} native={id} shell={shell}");
        let retry_contact=allow && id==0 && Self::contact_window(row,age);
        Self{key,target,yaw,bound_clip,revision:0,row,id,pos,floor,age,landed,shell,visual,warning,last_contact:None,retry_contact}
    }
    fn contact_window(row:u16,age:u16)->bool{
        // Native HDE row delay + duration (GU frames), or the explicit
        // source owner's rotating shell stage. No retries beyond expiry.
        match row{
            BURST=>age<7,BURST48=>age<8,
            ROW77|ROW80=>age<127,ROW81=>age<65,ROW117=>age<120,
            ROW78=>age<5,ROW118=>age<9,LAUNCH=>age<98,_=>false,
        }
    }
    fn make_contact(ctx:&mut MonsterContext<'_>,row:u16,pos:Point,yaw:u16,age:u16,allow:bool)->(u32,bool){
        if !allow || !Self::contact_window(row,age){return(0,false)}
        if matches!(row,ROW118|LAUNCH){
            // The dynamic radius/serial mechanism is not equivalent to a
            // static ordinary world contact. No replacement guessed sphere.
            return eruption_shell(ctx,row).map_or((0,false),|id|(id,true))
        }
        let scale=if row==ROW117{3.}else{1.};
        let id=world::spawn_world_attack(ctx,&WorldAttack{
            row,yaw,position:pos,scale,delay:0.,elapsed:f32::from(age)*2.,damage_flags:0,
        }).unwrap_or(0);
        (id,false)
    }
    fn replace(&mut self,ctx:&mut MonsterContext<'_>,row:u16,_:f32)->bool{
        if self.id!=0{world::cancel_world_attack(ctx,self.id);}
        let (id,shell)=Self::make_contact(ctx,row,self.pos,self.yaw,0,true);
        self.id=id;self.shell=shell;self.last_contact=None;self.retry_contact=id==0 && Self::contact_window(row,0);
        if matches!(row,ROW78|ROW118){
            self.warning=None;self.visual=None;self.visual=rock_fx(ctx,9,self.pos);
        }
        self.row=row;self.age=0;
        true
    }

    fn tick(&mut self,ctx:&mut MonsterContext<'_>,local:bool)->bool {
        if self.id!=0 && let Some(result)=ctx.world_attack_contact(self.id){
            if result!=255 && self.last_contact!=Some(result){
                forge::log::prelude::info!("em149 R22 native scan key={} row={} handle={} contact={result}",self.key,self.row,self.id);
            }
            self.last_contact=Some(result);
        }
        if let Some((left,_))=&mut self.warning {
            *left-=1;
            if *left==0 {self.warning=None;}
        }
        match self.row {
            BURST|BURST48=>{
                // HDE rows37/38: delay10, duration4/6 GU frames. Keep
                // the marker visual clip-owned exactly as in R21.
                if self.id!=0 && self.age>=if self.row==BURST48{8}else{7}{
                    world::cancel_world_attack(ctx,self.id);self.id=0;
                }
                true
            }
            ROW77 | ROW80 => {
                if self.row==ROW77 && self.age>=255{return false}
                if let Some(t) = self.landed {
                    if self.age-t >= 202 {return false;}
                    if self.id!=0{world::sustain_world_attack(ctx,self.id,self.pos);}
                    return true;
                }
                // 82774564: 77/80 accelerate by -3/-5 each FZ tick, zero initial velocity.
                self.pos[1] -= f32::from(self.age) * if self.row==ROW77 {3.} else {5.};
                if self.pos[1] <= self.floor {
                    self.pos[1] = self.floor;
                    if self.row == ROW77 {
                        // Only authority decides a new damage serial/stage.
                        if local{return self.replace(ctx,ROW78,1.)}
                        if self.id!=0{world::cancel_world_attack(ctx,self.id);self.id=0;}
                        self.retry_contact=false;
                        if let Some(v)=&self.visual{v.move_to(self.pos,[0;3]);}
                        return true;
                    }
                    self.warning=None;
                    self.landed=Some(self.age);
                }
                if let Some(rock)=&self.visual{rock.move_to(self.pos,[0;3]);}
                if self.id!=0 && !world::sustain_world_attack_swept(ctx,self.id,self.pos) {
                    world::sustain_world_attack(ctx,self.id,self.pos);
                }
                true
            }
            ROW78 => self.age<5,
            ROW81 => self.age<65,
            ROW117 => {
                // 81EB9C9E sets v=(0,-200,0). 81EBEEF8 requests exactly one
                // integration via 81EB50EA per FZ update. 60 delay + 60 live.
                if self.age >= 120 {return false;}
                self.pos[1] -= 200.;
                let [x,y,z] = self.pos;
                if local && let Some(ground) = ctx.character().floor_at([x,y+5000.,z]) {
                    self.floor = ground;
                }
                if y <= self.floor {
                    self.pos[1] = self.floor;
                    if local{return self.replace(ctx,ROW118,eruption_scale(0))}
                    if self.id!=0{world::cancel_world_attack(ctx,self.id);self.id=0;}
                    self.retry_contact=false;
                    if let Some(v)=&self.visual{v.move_to(self.pos,[0;3]);}
                    return true;
                }
                if let Some(rock)=&self.visual { rock.move_to(self.pos,[0;3]); }
                if self.age%3==0 {trail(ctx,self.pos);}
                if self.id!=0 && !world::sustain_world_attack_swept(ctx,self.id,self.pos) {
                    world::sustain_world_attack(ctx,self.id,self.pos);
                }
                true
            }
            ROW118 if self.age >= 9 => {
                if local{self.replace(ctx,LAUNCH,4.)}
                else{
                    if self.id!=0{world::cancel_world_attack(ctx,self.id);self.id=0;self.shell=false;}
                    self.retry_contact=false;
                    // Bounded local wait for the authoritative new serial.
                    self.age<107
                }
            },
            LAUNCH => self.age<98,
            _ => true,
        }
    }
}
