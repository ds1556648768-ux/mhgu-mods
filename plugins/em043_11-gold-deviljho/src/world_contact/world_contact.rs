//! em155 SDT147 world objects; no engine offsets, hooks or inferred hits.
//! One state per admitted pair member. Calls from confirmed native motion sample plus independent
//! 30Hz world update. Asset indices generated from exactly the combined ARC, never added to BODY_ROWS.
extern crate alloc;
use alloc::vec::Vec;
use core::num::NonZeroU64;
use mhgu_sdk::{entity::MonsterSpawn,geometry::{Angle,world_offset},monster::{ActionId,context::MonsterContext,world::WorldAttack}};
use crate::ds_sdk;
mod rows {include!("world_contact_assets.rs");}
mod src {include!("world_contact_gates.rs");}

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
struct Owner{actor:u32,spawn:MonsterSpawn,attempt:NonZeroU64,area:u8}
impl Owner {
    fn get(c:&MonsterContext<'_>)->Option<Self>{
        Some(Self{actor:c.actor_address(),spawn:c.spawn(),attempt:crate::pair_spawn_host::admitted_attempt(c)?,area:c.character().area()})
    }
    fn same_actor(self,c:&MonsterContext<'_>)->bool{self.actor==c.actor_address()&&self.spawn==c.spawn()}
}
#[derive(Clone,Copy)]
pub struct ArcIdentity{pub hde:[u8;32],pub hts:[u8;32]}
impl ArcIdentity{pub fn admitted(self)->bool{self.hde==rows::HDE_SHA&&self.hts==rows::HTS_SHA}}
/// R61 startup shape gate, corresponding to sealed source-main HDE 162-row table.
/// Native 0..97; body 98..136 plus 150..157; world 137..149 plus 158..161.
/// No overlapping rows, no permission to accept a different mounted archive.
pub(crate) fn linked_partition61(body:&[u16])->bool {
    const HDE_COUNT:usize=162;
    if body.len()!=47 || rows::ROWS.len()!=17 {return false;}
    let expected_body=|i:usize| if i<39 {98+i} else {150+i-39};
    let expected_world=|i:usize| if i<13 {137+i} else {158+i-13};
    body.iter().enumerate().all(|(i,&row)| usize::from(row)==expected_body(i) && usize::from(row)<HDE_COUNT) &&
        rows::ROWS.iter().enumerate().all(|(i,&(_,row))| usize::from(row)==expected_world(i) && usize::from(row)<HDE_COUNT)
}

/// Only owner-authenticated source facts, never substitute GU ground height for a material ID
/// or the actor's elapsed timer for the original global scene tick.
pub struct Inputs {
    pub actual_row_pair:ArcIdentity,
    pub native_action:ActionId,
    pub source_action:ActionId,
    pub action_generation:NonZeroU64,
    pub clip:u16,
    pub controls_open:bool,
    pub source_global_tick:Option<u16>,
    pub fan_predicate:Option<bool>,
    pub source_owner_is_local:Option<bool>,
    pub original_owner_floor_708:Option<f32>,
}
pub type Probe = fn(&MonsterContext<'_>,[f32;3])->Option<u16>;
/// Returns true only after an original-specific row85 producer actually accepted it; zero/None
/// is never mapped to generic damage. Receives its exact original world point and owner.
pub type Special = fn(&mut MonsterContext<'_>,u16,[f32;3],u16,NonZeroU64)->bool;
#[derive(Default)]
pub struct Providers{pub source_material:Option<Probe>,pub special:Option<Special>}
#[derive(Clone,Copy,Debug,Default)]
pub struct Counts{
    pub native_alloc:u32,pub native_missed:u32,pub missing_input:u32,pub controllers:u32,
    pub special_delivered:u32,pub special_missing:u32,pub original_zero_window:u32,pub stale:u32,
}
#[derive(Clone,Copy)]
struct Ball{child:u16,at:[f32;3],v:[f32;3],g:f32,ttl:i16,handle:Option<u32>,born:u64}
#[derive(Clone,Copy)]
struct Wave{stage:u8,at:[f32;3],generation:NonZeroU64}
#[derive(Clone,Copy)]
struct Fixed{handle:u32,until:u64}
#[derive(Clone,Copy)]
struct Root7 { generation:NonZeroU64,fired:bool }
#[derive(Clone,Copy)]
struct Follow83 {due:u64,at:[f32;3],yaw:u16,scale:f32}
mod floor83 {include!("ground83_profile.rs");}
pub struct Lane{
    owner:Option<Owner>,clock:Option<u64>,last:Option<(NonZeroU64,u16,f32,f32)>,
    range_clock:Option<(NonZeroU64,u16,u64)>,balls:Vec<Ball>,waves:Vec<Wave>,seven:Option<Root7>,fixed:Vec<Fixed>,after83:Vec<Follow83>,pub counts:Counts,
}
impl Default for Lane{
    fn default()->Self{Self::new()}
}
impl Lane{
    pub const fn new()->Self{Self{owner:None,clock:None,last:None,range_clock:None,balls:Vec::new(),waves:Vec::new(),seven:None,fixed:Vec::new(),after83:Vec::new(),counts:Counts{native_alloc:0,native_missed:0,missing_input:0,controllers:0,special_delivered:0,special_missing:0,original_zero_window:0,stale:0}}}
    /// Call before releasing the actor/area; never cancel a handle on a different incarnation.
    pub fn detach(&mut self,c:&MonsterContext<'_>){
        if self.owner.is_some_and(|o|o.same_actor(c)){
            for h in self.balls.iter().filter_map(|x|x.handle).chain(self.fixed.iter().map(|x|x.handle)){crate::world_net44::cancel(c,h);}
        }
        self.balls.clear();self.waves.clear();self.seven=None;self.fixed.clear();self.after83.clear();self.owner=None;self.clock=None;self.last=None;self.range_clock=None;
    }
    fn scope(&mut self,c:&MonsterContext<'_>,ids:ArcIdentity)->Option<u64>{
        let o=Owner::get(c);
        if o!=self.owner||!ids.admitted()||c.health().0==0||!c.in_active_area(){self.detach(c);}
        let o=o?;if !ids.admitted()||c.health().0==0||!c.in_active_area(){return None;}
        self.owner=Some(o);crate::pair_spawn_host::source_clock_epoch(c)
    }
    fn native(&mut self,c:&mut MonsterContext<'_>,s:u16,at:[f32;3],yaw:u16,scale:f32,late:f32,moving:bool)->Option<u32>{
        // Some existing main-body resources are also used by independently positioned original
        // object controllers. Never equate their SDT number with a GU HDE index.
        let row=if matches!(s,73|83) {crate::species::ACTIVE_BODY_ROWS.iter().find_map(|&(k,row,_)|
              (u16::from(k)==s).then_some(crate::species::attack(row)))}
            else{rows::ROWS.iter().find_map(|&(k,n)|(k==s).then_some(n))};
        let Some(row)=row else{self.counts.native_missed+=1;return None};
        // Native damage carrier is admitted only after the real FLA1 owner,
        // FNH1 watch and exact paired bank are prepared. No generic fallback.
        if matches!(s,10|78|79|85)&&!crate::pair_spawn_host::receipts::launch_ready(c,s){self.counts.special_missing+=1;return None}
        if !finite(at)||!scale.is_finite()||scale<=0.||!late.is_finite()||late<0.{self.counts.native_missed+=1;return None}
        let h=crate::world_net44::spawn(c,&WorldAttack{row,yaw,position:at,scale,delay:0.,elapsed:late,damage_flags:0},moving);
        if h.is_some(){self.counts.native_alloc+=1}else{self.counts.native_missed+=1}h
    }
    fn fixed(&mut self,c:&mut MonsterContext<'_>,s:u16,p:[f32;3],now:u64,late:f32){
        let Some(ttl)=rows::NATIVE_SOURCE_TICKS.iter().find_map(|&(k,t)|(k==s).then_some(t)) else{return};
        let scale=if s==8 {src::SOURCE_FAMILY_SCALE_ZERO} else {src::BALLISTICS.iter().find_map(|&(_,child,_,k)|(child==s).then_some(k)).unwrap_or(1.)};
        if let Some(h)=self.native(c,s,p,c.yaw(),scale,late,false){
            // The engine owns the HDE expiry; keep handle only for explicit scoped cleanup.
            self.fixed.push(Fixed{handle:h,until:now.saturating_add(ttl as u64+1)});
        }
    }
    fn ball(&mut self,c:&mut MonsterContext<'_>,s:u16,at:[f32;3],yaw:u16,up:f32,fwd:f32,now:u64,late:f32){
        let Some(&(_,child,g,scale))=src::BALLISTICS.iter().find(|b|b.0==s)else{return};
        if !finite(at){self.counts.missing_input+=1;return;}
        let v=world_offset([0.;3],Angle::from_units(yaw),[0.,up,fwd]);
        let handle=self.native(c,s,at,yaw,scale,late,true);
        // Allocation failure cannot suppress a child that the source spawns later from its own object.
        self.balls.push(Ball{child,at,v,g,ttl:150,handle,born:now});
    }
    /// Call on source-clock advance, also while the actor is playing some *other* animation.
    /// Does not back-fill unknown past poses on a missed epoch.
    pub fn world_step(&mut self,c:&mut MonsterContext<'_>,identity:ArcIdentity,providers:&Providers){
        let Some(now)=self.scope(c,identity)else{return};
        let old=self.clock.replace(now);
        if old==Some(now){return}
        if let Some(prev)=old && prev.checked_add(1)!=Some(now){
            for b in &self.balls{if let Some(h)=b.handle{crate::world_net44::cancel(c,h);}}
            self.balls.clear();self.waves.clear();self.seven=None;self.last=None;self.range_clock=None;self.after83.clear();self.counts.stale+=1;
        }
        self.fixed.retain(|f|now<f.until);
        // These are children of an already accepted world object, not pieces of the calling animation.
        // Original +94 expires after two real source updates. No catch-up emission from a later epoch.
        for flight in core::mem::take(&mut self.after83) {
           if flight.due>now {self.after83.push(flight);continue;}
           if flight.due!=now {self.counts.stale+=1;continue;}
           let p=world_offset(flight.at,Angle::from_units(flight.yaw),[0.,0.,floor83::FOLLOW*flight.scale]);
           if let Some(land)=original_floor83(c,p) {self.impact83(c,land,flight.yaw,flight.scale,0.,now);}
           else {self.counts.missing_input+=1;}
        }
        // Moving objects retain their own source clock even when their creator changes clip.
        let mut old=core::mem::take(&mut self.balls);
        for mut b in old.drain(..){
            if b.born==now{self.balls.push(b);continue;}
            b.ttl-=1;
            let floor=c.character().floor_at(b.at).filter(|y|y.is_finite());
            let stepped=[b.at[0]+b.v[0],b.at[1]+b.v[1],b.at[2]+b.v[2]];
            b.v[1]+=b.g;
            if let Some(y)=floor && finite(stepped) && b.ttl>0 && y-stepped[1]<=500.{
                b.at=stepped;
                if b.at[1]<=y {
                    match providers.source_material.and_then(|f|f(c,b.at)){
                        Some(code) if code!=0 && code&0x8000==0=>{
                            b.at[1]=y;self.fixed(c,b.child,b.at,now,0.);
                        }
                        Some(_)=>{
                            // Original invalid material: no impact; original shell keeps travelling.
                            if let Some(h)=b.handle{crate::world_net44::move_owner(c,h,b.at);}
                            self.balls.push(b);continue;
                        }
                        None=>{self.counts.missing_input+=1;} // retire rather than grant an unproven ground impact
                    }
                }else{
                    // Original 126 shapes have coincident stored endpoints. Move the same native
                    // instance; no guessed swept capsule or per-tick reallocation/duplicate damage.
                    if let Some(h)=b.handle{crate::world_net44::move_owner(c,h,b.at);}
                    self.balls.push(b);continue;
                }
            }else if floor.is_none(){self.counts.missing_input+=1;}
            if let Some(h)=b.handle{crate::world_net44::cancel(c,h);}
        }
    }
    fn impact83(&mut self,c:&mut MonsterContext<'_>,at:[f32;3],yaw:u16,scale:f32,late:f32,now:u64)->bool{
        let Some(h)=self.native(c,83,at,yaw,scale,late,false)else{return false};
        self.fixed.push(Fixed{handle:h,until:now.saturating_add(floor83::RETAIN)});true
    }
    /// Original v588 81090690, SDT147:66, single position constructor at F150.
    /// Four actor-joint volumes, not five independent world spheres. The fourth
    /// uses the packed HTS part-mask bit; one native object shares one hit serial.
    /// Original M165 F168: bone20 X/Z and the source owner's ground Y,
    /// then a 500-unit yaw-rotated world offset (81E1B6A8 at 81091092).
    /// This ordinary reaction76 row has an existing exact team mapping.
    #[inline(never)]
    pub(crate) fn emit_target77(&mut self,c:&mut MonsterContext<'_>,id:ArcIdentity,late:f32){
        if !late.is_finite()||!(0. ..22.).contains(&late)||c.character().packed_motion()!=crate::species::motion(165){return}
        let Some(now)=self.scope(c,id)else{return};
        let Some(bone)=joint(c,20)else{self.counts.missing_input+=1;return};
        let Some(owner_floor)=ground(c,c.simulation_position())else{self.counts.missing_input+=1;return};
        let at=world_offset([bone[0],owner_floor[1],bone[2]],Angle::from_units(c.yaw()),[0.,0.,500.]);
        self.fixed(c,77,at,now,late);
        let base=[bone[0],owner_floor[1],bone[2]];let yaw=c.yaw();
        // 81091096..81091154 and 81091156..81091212: 3 at radius1000
        // every 30deg, then 5 at radius1500 every 12deg, start owner-0x1555.
        for (row,n,step,radius,ttl) in [(78,3,30,1000.,11),(79,5,12,1500.,11)]{
            for k in 0..n {
               let angle=yaw.wrapping_sub(0x1555).wrapping_add(deg(k*step));
               let at=world_offset(base,Angle::from_units(angle),[0.,0.,radius]);
               if let Some(handle)=self.native(c,row,at,yaw,1.,late,false){self.fixed.push(Fixed{handle,until:now.saturating_add(ttl+1)});}
            }
        }
    }
    #[inline(never)]
    pub(crate) fn emit_bound66(&mut self,c:&mut MonsterContext<'_>,id:ArcIdentity,late:f32){
       if !late.is_finite()||!(0. ..30.).contains(&late)||c.character().packed_motion()!=crate::species::motion(137){return}
       let Some(now)=self.scope(c,id)else{return};
       let Some((_,row,life))=crate::species::ACTIVE_BODY_ROWS.iter().find(|x|x.0==66)else{return};
       if let Some(handle)=crate::world_net44::attach(c,crate::species::attack(*row),late){
          self.counts.native_alloc+=1;
          self.fixed.push(Fixed{handle,until:now.saturating_add(u64::from(*life)+1)});
       }else{self.counts.native_missed+=1;}
       // 810905CC..8109067E: bone28 sampled, original floor probe Y500,
       // EMD group0 M137 offsets (+250,0) rotated by owner's yaw; default
       // position constructor has zero object yaw, not target tracking.
       if let Some(b)=joint(c,28).and_then(|p|ground(c,[p[0],500.,p[2]])){
          let p=world_offset(b,Angle::from_units(c.yaw()),[250.,0.,0.]);
          if let Some(handle)=self.native(c,10,p,0,1.,late,false){self.fixed.push(Fixed{handle,until:now.saturating_add(9)});}
       }else{self.counts.missing_input+=1;}
    }
    /// Original em155 v600/v615, F124: AC world origin, A4+0x8000 yaw, mode4.
    /// This is a real native volume, not an attachment. Never infer a hunter reaction from allocation.
    #[inline(never)]
    pub(crate) fn emit_origin73(&mut self,c:&mut MonsterContext<'_>,id:ArcIdentity,late:f32){
       let Some(now)=self.scope(c,id)else{return};
       let Some(owner)=self.owner else{return};
       if crate::fan55917::form11_ordinary(c,owner.attempt)!=Some(true) {return}
       let size=floor83::QUEST_SCALE;
       if c.character().scale().into_iter().any(|v|!v.is_finite()||(v-size).abs()>1.0e-5){return}
       let pos=c.simulation_position();let yaw=c.yaw().wrapping_add(0x8000);
       let Some((_,_,life))=crate::species::ACTIVE_BODY_ROWS.iter().find(|r|r.0==73)else{return};
       if let Some(handle)=self.native(c,73,pos,yaw,size,late,false){
          self.fixed.push(Fixed{handle,until:now.saturating_add(u64::from(*life)+1)});
       }
    }
    /// M57/M29 strict F124 at the mounted original source joint35. The caller already owns the
    /// same action, sequence generation and native frame edge. An existing generic effect is not a hit receipt.
    #[inline(never)]
    pub(crate) fn emit_ground83(&mut self,c:&mut MonsterContext<'_>,id:ArcIdentity,late:f32){
       let Some(now)=self.scope(c,id)else{return};
       let Some(owner)=self.owner else{return};
       if crate::fan55917::form11_ordinary(c,owner.attempt)!=Some(true){self.counts.missing_input+=1;return}
       let scale=floor83::QUEST_SCALE;
       // The six original quest files all specify 100%, range 0; additionally reject a target
       // instance whose actual GU size does not match the native mapped quest size.
       if c.character().scale().into_iter().any(|v|!v.is_finite()||(v-scale).abs()>1.0e-5){
           self.counts.missing_input+=1;return
       }
       let Some(pos)=joint(c,35)else{self.counts.missing_input+=1;return};
       let Some(at)=original_floor83(c,pos)else{self.counts.missing_input+=1;return};
       let yaw=c.yaw();if !self.impact83(c,at,yaw,scale,late,now){return}
       let heading=yaw.wrapping_sub(0x4000);
       let first=world_offset(pos,Angle::from_units(heading),[0.,0.,floor83::FIRST*scale]);
       let Some(first)=original_floor83(c,first)else{self.counts.missing_input+=1;return};
       if self.impact83(c,first,heading,scale,late,now)&&let Some(due)=now.checked_add(floor83::WAIT) {
         self.after83.push(Follow83{due,at:first,yaw:heading,scale});
       }
    }
    /// Exactly one call at an admitted native motion observation, after the normal per-member source tick.
    pub fn motion(&mut self,c:&mut MonsterContext<'_>,input:&Inputs,providers:&Providers){
        let Some(now)=self.scope(c,input.actual_row_pair)else{return};
        let packed=crate::species::motion(input.clip);
        if c.current_action()!=input.native_action||c.character().packed_motion()!=packed {
            self.waves.clear();self.seven=None;return;
        }
        if input.clip!=132||self.seven.is_some_and(|v|v.generation!=input.action_generation){self.seven=None;}
        self.waves.retain(|w|input.clip==147 && w.generation==input.action_generation);
        let m=c.character().motion_frame();
        if !input.controls_open||!m.frame.is_finite()||!m.next.is_finite()||!m.end.is_finite()||m.next<m.frame||m.frame<0.||m.ended{return;}
        let next=m.next.min(m.end);if next<m.frame{return}
        let same=self.last.is_some_and(|(g,p,l,n)|g==input.action_generation&&p==packed&&m.frame<=l&&next<=n);
        let range=src::FLOOR_RANGE;
        if input.clip==130&&m.frame>=range[0] as f32&&m.frame<(range[1] as f32){
            if let Some(t)=input.source_global_tick {
                let key=(input.action_generation,t,now);
                if t%3==0&&self.range_clock!=Some(key){
                    self.range_clock=Some(key);
                    if let Some(p)=joint(c,41).and_then(|a|ground(c,a)){self.fixed(c,1,p,now,0.)}else{self.counts.missing_input+=1;}
                }
            }else{self.counts.missing_input+=1;}
        }
        if same||next==m.frame{return;}
        self.last=Some((input.action_generation,packed,m.frame,next));
        let crossed=|f:u16|m.frame<=f as f32&&next>f as f32;
        // Residual GU logic frames after the event (not a Frontier timer, not the whole clip advance).
        let frame_dt=c.character().scene_frames();
        if !frame_dt.is_finite()||frame_dt<0.{return;}
        let late=|f:u16|((next-f as f32)/(m.next-m.frame)*frame_dt).max(0.);
        let yaw=c.yaw();
        match input.clip{
            41|52 if crossed(src::FAN_FRAME)=>{
                let(up,fwd,n,spread)=src::LAUNCH_41;
                let actor=c.simulation_position();let l=late(src::FAN_FRAME);
                if input.source_action.group==3 && input.source_action.slot==if input.clip==41{0x51}else{0x50}{
                    self.ball(c,81,actor,yaw,up,fwd,now,l);
                }else if let Some(fan)=input.fan_predicate {
                    let Some(p)=(if input.clip==41{Some(actor)}else{joint(c,19)})else{self.counts.missing_input+=1;return};
                    if fan && n>0 {for i in 0..n{
                        let h=yaw.wrapping_sub(deg(spread/2)).wrapping_add(deg((spread/n)*i));
                        self.ball(c,31,p,h,up,fwd,now,l);
                    }}else if !fan{self.ball(c,31,p,yaw,up,fwd,now,l);}
                }else{self.counts.missing_input+=1;}
            }
            130=>{
                let(up,fwd,start,spacing,n,signed)=src::LAUNCH_130;
                for i in 0..n{let mark=(start+i*spacing) as u16;if crossed(mark){
                    if let Some(p)=joint(c,41){self.ball(c,2,p,yaw.wrapping_add(deg(signed)).wrapping_add(0x8000),up,fwd,now,late(mark));}else{self.counts.missing_input+=1;}
                }}
            }
            132=>{
                // Row63 mode4 has a zero attack window and both init/tick are bx lr; do
                // not manufacture a strike after its five source ticks of windup.
                if crossed(100){self.counts.original_zero_window+=1;}
                if crossed(src::TOUCH_132){
                    self.seven=Some(Root7{generation:input.action_generation,fired:false});
                    self.counts.controllers+=1;
                    if input.source_owner_is_local==Some(true){
                        let p=joint(c,20).and_then(|seed|{
                            let dir=Angle::from_units(yaw);let first=ground(c,world_offset(seed,dir,[0.,0.,100.]))?;
                            let second=world_offset(first,dir,[0.,0.,400.]);
                            ground(c,[second[0],500.,second[2]])
                        });
                        if let Some(p)=p{let l=late(src::TOUCH_132);self.fixed(c,62,p,now,l);
                            match providers.source_material.and_then(|f|f(c,p)){
                                Some(mask) if mask!=0 && mask&0x8000==0=>self.fixed(c,68,p,now,l),
                                None=>self.counts.missing_input+=1,_=>{}
                            }
                        }else{self.counts.missing_input+=1;}
                    }else if input.source_owner_is_local.is_none(){self.counts.missing_input+=1;}
                }
                if crossed(src::ROOT7_FIRE)&&self.seven.is_some_and(|s|s.generation==input.action_generation&&!s.fired){
                    if let Some(s)=&mut self.seven{s.fired=true;}
                    // F490 re-samples bone20, not the F176 controller's cached position.
                    if let Some(at)=joint(c,20).and_then(|p|ground(c,world_offset(p,Angle::from_units(yaw),[0.,0.,src::ROOT7_OFFSET]))){
                        let l=late(src::ROOT7_FIRE);self.fixed(c,8,at,now,l);
                        let (up,fwd,n,spread)=src::LAUNCH_132;
                        if n>0 {let step=spread/n;for i in 0..n{
                            self.ball(c,5,at,yaw.wrapping_add(deg(i*step)),up,fwd,now,l);
                        }}
                    }else{self.counts.missing_input+=1;}
                }
                if crossed(src::ROOT7_STOP){self.seven=None;} // native src +0x15c|0x2000, not a countdown
            }
            147=>{
                for &(joint_id,offset,flip,marks) in src::WAVES{for(i,f)in marks.into_iter().enumerate(){
                    if !crossed(f){continue}
                    let Some(base)=joint(c,joint_id)else{self.counts.missing_input+=1;continue};
                    let Some(floor)=input.original_owner_floor_708.filter(|y|y.is_finite())else{self.counts.missing_input+=1;continue};
                    let base_yaw=yaw.wrapping_add(offset as u16);
                    let delta=deg(src::WAVE_DEG*i as i16);
                    let h=if (i%2==0)^flip{base_yaw.wrapping_add(delta)}else{base_yaw.wrapping_sub(delta)};
                    let mut at=world_offset(base,Angle::from_units(h),[0.,0.,src::WAVE_STEP*i as f32]);at[1]=floor;
                    self.waves.push(Wave{stage:75,at,generation:input.action_generation});self.counts.controllers+=1;
                }}
                let mut launch_points=Vec::new();
                for w in &mut self.waves{
                    if w.stage==75 && crossed(src::WAVE_STAGES[0]){w.stage=84;self.counts.controllers+=1}
                    if w.stage==84 && crossed(src::WAVE_STAGES[1]){
                        // Hard dependency: original reaction144, non-generic. Leave closed if unavailable.
                        w.stage=85;launch_points.push(w.at);
                    }
                }
                for at in launch_points{
                    if let Some(handle)=self.native(c,85,at,yaw,1.,late(src::WAVE_STAGES[1]),false){
                        self.fixed.push(Fixed{handle,until:now.saturating_add(31)});self.counts.special_delivered+=1;
                    }else{self.counts.special_missing+=1;}
                }
                if crossed(src::WAVE_STAGES[2]){self.waves.clear();}
            }_=>{}
        }
    }
}
// Source object init always resets probe Y to 500 even when the originating bone is high.
fn original_floor83(c:&MonsterContext<'_>,p:[f32;3])->Option<[f32;3]>{
 if !finite(p){return None}ground(c,[p[0],500.,p[2]])
}
fn finite(p:[f32;3])->bool{p.into_iter().all(f32::is_finite)}
fn deg(x:i16)->u16{((f32::from(x)*65536./360.+0.5) as i32) as u16}
fn joint(c:&MonsterContext<'_>,id:u16)->Option<[f32;3]>{c.character().joint_position(crate::species::joint(id)).filter(|p|finite(*p))}
fn ground(c:&MonsterContext<'_>,p:[f32;3])->Option<[f32;3]>{let y=c.character().floor_at(p).filter(|y|y.is_finite())?;Some([p[0],y,p[2]])}

/// Identity must come from a genuine world pending producer. A plugin attempt, set ID or
/// local frame number is not the producer's epoch. When no producer exposes that identity
/// leave this registration disabled; a native allocation is never a confirmed hunter impact.
pub struct ReceiptOwner {
    pub actor:u32,pub spawn:MonsterSpawn,pub attempt:NonZeroU64,pub area:u8,pub owner_epoch:NonZeroU64,
    pub original_asset:ArcIdentity,
}
impl Lane {
    pub fn bind_receipts(&mut self,c:&MonsterContext<'_>,r:&ReceiptOwner,observe:ds_sdk::hunter::WorldObserve)->u16{
        let Some(native)=Owner::get(c)else{return 0};
        if native.actor!=r.actor||native.spawn!=r.spawn||native.attempt!=r.attempt||native.area!=r.area||
          !r.original_asset.admitted()||!ds_sdk::hunter::world_settlement_ready(){return 0;}
        let Ok(epoch)=u32::try_from(r.owner_epoch.get())else{return 0};
        let Some(mhgu_sdk::scene::Scene::Quest(quest))=mhgu_sdk::scene::Scene::current()else{return 0};
        let Some(api)=ds_sdk::hunter::world_settlement()else{return 0};
        let mut accepted=0;
        for &(source,hts) in rows::HTS{
            let rule=ds_sdk::hunter::WorldSourceRule{quest:quest.number(),owner:r.actor,owner_epoch:epoch,
              family:147,row:source,hts_group:hts, ..Default::default()};
            if (api.bind)(&rule,Some(observe)){accepted+=1;}
        }
        accepted
    }
}


impl Lane{pub(crate) fn stable48(&self)->bool{self.fixed.is_empty()&&self.balls.is_empty()&&self.waves.is_empty()&&self.seven.is_none()&&self.after83.is_empty()}}
