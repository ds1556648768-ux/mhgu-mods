//! Original em128 reaction57: per-real-contact attraction, not Crystal/Magnetism.
use super::garuba_dust_field::Identity;
pub const REACTION:u16=57;
pub const ROWS:[u16;4]=[19,20,23,24];
pub const CONTACT_RADIUS:f32=2500.0; // immutable SDT shape group19, not a replacement for native collision.
pub const WRITE_OWNER:u32=0x816f6f34;
pub const SOURCE_MOVEMENT:u32=0x8180e78a;
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum ContactOutcome { Unknown, Rejected, Guarded, Evaded, AcceptedNonDamage }
#[derive(Clone,Copy,Debug)]
pub struct PullContact {pub id:Identity,pub owner_area:u8,pub source_row:u16,pub source_generation:u32,pub native_ticket:u64,pub source_tick:u64,pub outcome:ContactOutcome}
#[derive(Clone,Copy,Debug)]
pub struct PullFrame {pub id:Identity,pub source_tick:u64,pub boss_state_byte:u8,pub boss_pose:[f32;3],pub hunter_pose:[f32;3],pub local_live:bool,pub boss_live:bool,pub actual_source_lock_1260_zero:Option<bool>}
#[derive(Clone,Copy,Debug,Default)]
pub struct PullOnce { pending:Option<PullContact>, last:Option<(Identity,u64)>, last_ticket:Option<(Identity,u64)> }
impl PullOnce {
    pub fn clear(&mut self){ self.pending=None;self.last=None;self.last_ticket=None; }
    /// This must be the actual native class2 non-damage acceptance, not an overlap or
    /// generic hit acknowledgement. Only the native callback may order competing contacts.
    /// Original 816F4D6A excludes reaction57 from the hit serial ring; new genuine tickets can renew.
    pub fn accept(&mut self,c:PullContact)->bool {
        if !c.id.valid()||c.owner_area!=c.id.area||c.source_generation==0||c.native_ticket==0||!ROWS.contains(&c.source_row)||c.outcome!=ContactOutcome::AcceptedNonDamage {return false;}
        if self.last==Some((c.id,c.source_tick))||self.last_ticket==Some((c.id,c.native_ticket)){return false;}
        // Do not replay old contacts at a newer pose. Same-step repeated real tickets update
        // the pending write rather than adding forces. Exactly one subsequent movement consume.
        if let Some(p)=self.pending{if c.source_tick<p.source_tick{return false;}}
        self.last_ticket=Some((c.id,c.native_ticket));self.pending=Some(c);true
    }
    /// Consume once on the actual post-contact source movement step. 8180E422 clears the source
    /// pointer even when the 1260 lock blocks motion. No sticky movement across misses/area breaks.
    pub fn consume(&mut self,s:PullFrame)->Option<[f32;3]> {
        let c=self.pending.take()?;
        if c.id!=s.id||c.source_tick!=s.source_tick||!s.local_live||!s.boss_live||self.last==Some((s.id,s.source_tick)){return None;}
        self.last=Some((s.id,s.source_tick));
        if s.actual_source_lock_1260_zero!=Some(true){return None;}
        delta(s.boss_state_byte,s.boss_pose,s.hunter_pose)
    }
}
/// Source 8180E78A/8180EBB0: speed and stop radius from actor byte+20,
/// direction is normalized 3D, cutoff uses actual XZ distance (8171B126), upward motion forbidden.
/// Apply the returned displacement through existing collision-safe shared movement, never teleport.
pub fn delta(state:u8,boss:[f32;3],hunter:[f32;3])->Option<[f32;3]> {
    if !boss.iter().chain(hunter.iter()).all(|x|x.is_finite()){return None;}
    let (speed,radius)=match state{4=>(40.0,500.0),5=>(40.0,1000.0),_=>(60.0,0.0)};
    let v=[boss[0]-hunter[0],boss[1]-hunter[1],boss[2]-hunter[2]];
    let len2=v.iter().map(|x|x*x).sum::<f32>();
    if !len2.is_finite(){return None;} if len2==0.0{return Some([0.0;3]);}
    let k=speed/libm::sqrtf(len2);let xz=v[0]*v[0]+v[2]*v[2];
    let cutoff=(radius+50.0)*(radius+50.0);
    Some([if xz<=cutoff{0.0}else{v[0]*k},(v[1]*k).min(0.0),if xz<=cutoff{0.0}else{v[2]*k}])
}
