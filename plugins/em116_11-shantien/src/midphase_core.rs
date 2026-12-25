//! Original source 3:53 -> 3:40. Host must provide native animation, root,
//! collision and continuation leases; no partial port is armed by this file.
#![allow(dead_code)]
use crate::original_turn::{self, Turn};

pub(super) fn target_phase(hp:u32,total:u32)->Option<u8> {
    if total==0||hp==0{return None}
    Some(match u64::from(hp)*100/u64::from(total) {
        0..=40=>3,41..=60=>2,61..=80=>1,_=>0,
    })
}
include!("midphase_ground_motion.rs");
include!("midphase_cruise_motion.rs");
include!("midphase_raw_root.rs");
#[cfg(feature="original-collapse-development")]
include!("volcano_carriers.rs");
pub(super) const TAKEOFF_CLIP:u16=151;
pub(super) const ORIGINAL_TARGET:[f32;3]=[-1015.,0.,9000.0009765625];
pub(super) const SOURCE_Z_MAX:f32=10_000.;
#[derive(Clone,Copy)]
enum Leg { Ground, BeginAir, Turn(Turn), StartCruise, Cruise(f32), Orbit, Finished }
#[derive(Clone,Copy)]
pub(super) struct Path{leg:Leg,last:f32,lifted:bool,target:u16,yaw:u16,distance:f32}
pub(super) enum Cue {
    None,
    // GU BC8B0 when original visual frame reaches F74. This is distinct
    // from entering 3:40, which requires the genuine F134 terminal.
    Lift,
    AirEntry,
    Play(u16),
    Facing(u16),
    NextSourceAction,
    AwaitOriginalCurve,
    Reject,
}
impl Path{
    pub(super) fn new(airborne:bool, target:u16, yaw:u16, distance:f32)->Option<(Self,Cue)> {
        if !distance.is_finite()||distance<0.{return None}
        let p=Self{leg:if airborne{Leg::BeginAir}else{Leg::Ground},last:0.,
                   lifted:airborne,target,yaw,distance};
        Some((p,if airborne{Cue::AirEntry}else{Cue::Play(TAKEOFF_CLIP)}))
    }

    // The guarded turn receives actual phase-1 B20/B71 proven at arm time.
    // The FZ handler additionally clamps base Y to zero, and Z at 10000;
    // host applies those only after the authentic phase2 deck context is set.
    pub(super) fn set_air_target(&mut self,target:u16,yaw:u16,distance:f32)->bool {
        if !matches!(self.leg,Leg::BeginAir)||!distance.is_finite()||distance<0.{return false}
        self.target=target;self.yaw=yaw;self.distance=distance;true
    }
    pub(super) fn air_enter(&mut self,speed:f32,bonus:u8)->Cue{
        if !matches!(self.leg,Leg::BeginAir){return Cue::Reject}
        let turn=Turn::new(self.target,self.yaw,speed,bonus);
        self.leg=Leg::Turn(turn);self.last=0.;
        Cue::Play(turn.clip)
    }

    pub(super) fn step(&mut self, clip:u16, frame:f32, terminal:bool, yaw:u16,
                       local_forward_step:f32,native_root_wrapped:bool)->Cue{
        let wrapped=matches!(self.leg,Leg::Cruise(_))&&clip==166&&native_root_wrapped;
        if !frame.is_finite()||(!wrapped&&frame<self.last)||!local_forward_step.is_finite(){
            return Cue::Reject
        }
        let prev=self.last; self.last=frame;
        match self.leg {
            Leg::Ground if clip==TAKEOFF_CLIP&&frame<=134.=>{
                if !self.lifted&&frame>=74. {
                    self.lifted=true;return Cue::Lift
                }
                if terminal&&frame==134.&&self.lifted {
                    self.leg=Leg::BeginAir;self.last=0.;return Cue::AirEntry
                }
                Cue::None
            }
            Leg::Turn(mut t) if clip==t.clip=>{
                let d=t.step(yaw,frame,terminal);
                self.leg=Leg::Turn(t);
                match d {
                    original_turn::Delta::Facing(a)=>Cue::Facing(a),
                    original_turn::Delta::Play(c)=>{self.last=0.;Cue::Play(c)},
                    original_turn::Delta::Complete=>{self.leg=Leg::StartCruise;self.last=0.;Cue::Play(165)},
                    original_turn::Delta::Wait=>Cue::None,
                    original_turn::Delta::Reject=>Cue::Reject,
                }
            }
            Leg::StartCruise if clip==165&&frame<=58.=>{
                if terminal&&frame==58. {
                    self.leg=Leg::Cruise(self.distance);self.last=0.;Cue::Play(166)
                }else{Cue::None}
            }
            Leg::Cruise(mut remaining) if clip==166&&frame<=60.=>{
                // 10D11D41 subtracts original scaled, signed local Z delta,
                // not world-space distance. The handler never reissues 166:
                // only consume an authentic source root wrap if evidenced.
                if frame>prev||wrapped {remaining-=local_forward_step;}
                if remaining<0. {
                    self.leg=Leg::Orbit;self.last=0.;Cue::Play(171)
                }else{
                    self.leg=Leg::Cruise(remaining);
                    if terminal&&frame==60. {Cue::AwaitOriginalCurve}
                    else{Cue::None}
                }
            }
            Leg::Orbit if clip==171&&frame<=160.=>{
                if terminal&&frame==160.{
                    self.leg=Leg::Finished;Cue::NextSourceAction
                }else{
                    let ticks=original_turn::source_window_ticks(prev,frame,40.,80.);
                    if ticks>0{Cue::Facing(yaw.wrapping_add(0x666u16.wrapping_mul(ticks)))}
                    else{Cue::None}
                }
            }
            _=>Cue::Reject,
        }
    }
}
/// Original 10D11B50 + 10B703D0. The rare coin advances the *same* state
/// at index 1 a second time, not an unrelated random generator. Higher
/// priority branches consume no random step. The caller owns the isolated
/// source-equivalent state; there is no production GU RNG write here.
pub(super) fn continuation(last:u8, grade_source_byte:i8, state:&mut u16)->u8{
    if grade_source_byte>30 {return 54}
    if matches!(last,41|42) {return 43}
    if selection_step(state)%6!=0 {return 52}
    if selection_step(state)&1==0 {42} else {41}
}
pub(super) fn selection_step(s:&mut u16)->u16 {
    *s=((u32::from((*s).max(1))*176)%0xff53) as u16;
    *s
}
/// Use the independently recorded original X/Z route, including the extra
/// movement at native completion tick 135. Do not call GU root integration
/// as well for this flight takeoff, or that delta is applied twice.
pub(super) fn recorded_151_root(start:[f32;3], yaw:u16, visible:f32, terminal:bool)->Option<[f32;3]> {
    if !start.into_iter().all(f32::is_finite)||!visible.is_finite()||!(0. ..=134.).contains(&visible)||
       (terminal&&visible!=134.){return None}
    let f=if terminal{135.}else{visible};
    let i=f as usize;
    let a=GROUND_151_XZ[i];let b=GROUND_151_XZ[(i+1).min(135)];
    let w=f-i as f32;
    let x=a[0]+w*(b[0]-a[0]);let z=a[1]+w*(b[1]-a[1]);
    let theta=f32::from(yaw)*core::f32::consts::TAU/65536.;
    let (s,c)=(libm::sinf(theta),libm::cosf(theta));
    Some([start[0]+c*x+s*z,start[1],start[2]+c*z-s*x])
}
pub(super) fn root166(keys:&[[u32;4]],frame:f32)->f32 {
    let key=|raw:[u32;4]| raw.map(f32::from_bits);
    let [first,start,_,_]=key(keys[0]);
    if frame<=start{return first}
    let [last,end,_,_]=key(keys[keys.len()-1]);
    if frame>=end{return last}
    let j=keys.partition_point(|r|f32::from_bits(r[1])<frame);
    let [x,a,_,tx]=key(keys[j-1]);
    let [y,b,ty,_]=key(keys[j]);
    if frame==b{return y}
    let span=b-a;
    let u=(frame-a)/span;
    let v=1.-u;
    // Same Hermite source curve as team's 810027EE decoder.
    x*(1.+2.*u)*v*v + y*(3.-2.*u)*u*u + span*(tx*u*v*v-ty*u*u*v)
}
/// Source 166 rises through a 60-frame root curve whose native loop point
/// is exactly 0. Do not integrate a negative 8000-unit teleport across
/// the splice; the original clocks consume the outgoing and incoming sides.
pub(super) fn original_166_local_delta(previous:f32,now:f32,native_wrap:bool,scale:f32)->Option<[f32;3]> {
    if !(0. ..=60.).contains(&previous)||!(0. ..=60.).contains(&now)||!scale.is_finite()||scale<=0.||
        (now<previous)!=native_wrap {return None}
    let step=|c:&[[u32;4]]| {
        let y=root166(c,now);
        let x=root166(c,previous);
        if native_wrap {root166(c,60.)-x+y-root166(c,0.)} else {y-x}
    };
    Some([step(&CARRIER_166_X)*scale,0.,step(&CARRIER_166_Z)*scale])
}
/// Original primary MOT (carrier coordinates) evaluated by the team's Hermes
/// source interpolation. Caller owns the authoritative actor translation.
pub(super) fn source_local_delta(clip:u16,old:f32,now:f32,wrap:bool)->Option<[f32;3]> {
    if clip==166{return original_166_local_delta(old,now,wrap,1.)}
    if clip==106{
        if !(0. ..=60.).contains(&old)||!(0. ..=60.).contains(&now)||(now<old)!=wrap{return None}
        let step=|curve:&[[u32;4]]| {
            let diff=root166(curve,now)-root166(curve,old);
            if wrap{diff+root166(curve,60.)-root166(curve,0.)}else{diff}
        };
        return Some([step(&CARRIER_106_X),0.,step(&CARRIER_106_Z)])
    }
    if wrap||!old.is_finite()||!now.is_finite()||old<0.||now<old{return None}
    let (x,z):(&[[u32;4]],&[[u32;4]])=match clip {
        49=>(&CARRIER_49_X,&CARRIER_49_Z),50=>(&CARRIER_50_X,&CARRIER_50_Z),
        56=>(&CARRIER_56_X,&CARRIER_56_Z),165=>(&CARRIER_165_X,&CARRIER_165_Z),168=>(&CARRIER_168_X,&CARRIER_168_Z),
        171=>(&CARRIER_171_X,&CARRIER_171_Z),
        53=>(&CARRIER_53_X,&CARRIER_53_Z),105=>(&CARRIER_105_X,&CARRIER_105_Z),
        107=>(&CARRIER_107_X,&CARRIER_107_Z),_=>return None,
    };
    Some([root166(x,now)-root166(x,old),0.,root166(z,now)-root166(z,old)])
}

#[cfg(feature="original-collapse-development")]
pub(super) fn volcano_root(k:u16,old:f32,now:f32,wrap:bool)->Option<[f32;3]> {
 if k==53{return source_local_delta(k,old,now,wrap)}
 let (x,z,loop_start,end):(&[[u32;4]],&[[u32;4]],f32,f32)=match k{
  175=>(&HIGH_175_X,&HIGH_175_Z,56.,188.),176=>(&HIGH_176_X,&HIGH_176_Z,0.,368.),
  179=>(&HIGH_179_X,&HIGH_179_Z,0.,494.),182=>(&HIGH_182_X,&HIGH_182_Z,0.,96.),
  183=>(&HIGH_183_X,&HIGH_183_Z,0.,238.),184=>(&HIGH_184_X,&HIGH_184_Z,100.,276.),
  185=>(&HIGH_185_X,&HIGH_185_Z,0.,230.),186=>(&HIGH_186_X,&HIGH_186_Z,296.,414.),
  187=>(&HIGH_187_X,&HIGH_187_Z,0.,326.),188=>(&HIGH_188_X,&HIGH_188_Z,450.,516.),
  189=>(&HIGH_189_X,&HIGH_189_Z,0.,170.),_=>return None};
 if !(0. ..=end).contains(&old)||!(0. ..=end).contains(&now)||(now<old)!=wrap||
    (wrap&&(loop_start==0.||now<loop_start||old<loop_start)){return None}
 let step=|curve:&[[u32;4]]|root166(curve,now)-root166(curve,old)+
    if wrap{root166(curve,end)-root166(curve,loop_start)}else{0.};
 Some([step(x),0.,step(z)])
}


#[cfg(feature="formal-original-deck")]
impl Path{
 pub(super) fn checkpoint(self)->Option<[u32;8]>{
  let (leg,t,remaining)=match self.leg{
   Leg::Ground=>(0,[0;3],0.),Leg::BeginAir=>return None,Leg::Turn(t)=>(2,t.formation_checkpoint()?,0.),Leg::StartCruise=>(3,[0;3],0.),
   Leg::Cruise(v)=>(4,[0;3],v),Leg::Orbit=>(5,[0;3],0.),Leg::Finished=>return None
  };
  if !self.last.is_finite()||!self.distance.is_finite()||!remaining.is_finite(){return None}
  Some([leg|((self.lifted as u32)<<8),self.last.to_bits(),u32::from(self.target)|(u32::from(self.yaw)<<16),self.distance.to_bits(),remaining.to_bits(),t[0],t[1],t[2]])
 }
 pub(super) fn restore(w:[u32;8],clip:u16)->Option<Self>{
  let last=f32::from_bits(w[1]);let distance=f32::from_bits(w[3]);let remaining=f32::from_bits(w[4]);
  if w[0]&!0x1ff!=0||!last.is_finite()||last<0.||!distance.is_finite()||distance<0.||!remaining.is_finite(){return None}
  let leg=match w[0]&255{
   0 if clip==151=>Leg::Ground,2=>{let t=Turn::formation_restore([w[5],w[6],w[7]])?;if t.clip!=clip{return None}Leg::Turn(t)},
   3 if clip==165=>Leg::StartCruise,4 if clip==166=>Leg::Cruise(remaining),5 if clip==171=>Leg::Orbit,_=>return None,
  };
  Some(Self{leg,last,lifted:w[0]&256!=0,target:w[2]as u16,yaw:(w[2]>>16)as u16,distance})
 }
}
