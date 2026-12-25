//! Ranges represent what all possible ORIGINAL u16 engine phases agree on.
//! Never pick an arbitrary tick zero at monster spawn, or provide bounds as an exact meter.
use super::SourceCombatMeter;
#[derive(Clone,Copy,PartialEq,Eq)]
pub struct Bounds {pub low:SourceCombatMeter,pub high:SourceCombatMeter}
impl Bounds{
    fn new(m:SourceCombatMeter)->Self{Self{low:m,high:m}}
    pub fn exact(self)->Option<SourceCombatMeter>{(self.low==self.high).then_some(self.low)}
    pub fn half(self,pc:u8)->Option<i32>{let a=self.low.condition_9a(pc);(a==self.high.condition_9a(pc)).then_some(a)}
    pub fn threshold(self,upper:i32)->Option<bool>{let a=self.low.current_a8c>=upper;
        (a==(self.high.current_a8c>=upper)).then_some(a)}
    fn advance(self,tick:Option<u16>,step:i16,upper:i16)->Option<Self>{
        if step<0||upper<0{return None}
        let emit=|v:SourceCombatMeter|v.apply_mode8_source_tick(0,step,upper);
        let (a,b)=(emit(self.low)?,emit(self.high)?);
        Some(match tick.map(|t|t%30==0){
            Some(true)=>Self{low:a,high:b}, Some(false)=>self,
            None=>Self{low:if a.current_a8c<self.low.current_a8c{a}else{self.low},
                       high:if b.current_a8c>self.high.current_a8c{b}else{self.high}},
        })
    }
}
/// A relative GU native-simulation witness; never an absolute Frontier time.
#[derive(Clone,Copy,PartialEq,Eq)]
pub struct WorldFrame{pub scene:u32,pub owner:u32,pub attempt:u64,pub area:u8,pub serial:u32,pub step:u8}
impl WorldFrame{
    fn follows(self,p:Self)->bool{
        self.scene==p.scene && self.owner==p.owner && self.attempt==p.attempt&&self.area==p.area
          &&self.step==p.step && matches!(self.step,1|2)&&p.serial.checked_add(1)==Some(self.serial)
    }
}
#[derive(Clone,Copy,PartialEq,Eq)]
struct Run{anchor:Bounds, count:u32}
/// Only multiples of 30 in the original cyclic *u16*: 0..=65520, i.e. 2185 per full
/// cycle. Across overflow there is one gap of 16 instead of 30. The extrema are exact for
/// a run of n consecutive original controller updates without a confirmed external reset.
fn max_tail(r:u32)->u32{if r==0{0}else{1+(r+13)/30}}
#[inline(never)]
fn pulse_limits(n:u32)->(u32,u32){
    let full=(n/65536)*2185;
    let rest=n%65536;(full+2185-max_tail(65536-rest),full+max_tail(rest))
}
impl Bounds{
    fn intersection(self,o:Self)->Option<Self>{
        if self.low.limit_a98!=o.low.limit_a98||self.high.limit_a98!=o.high.limit_a98{return None}
        let low=if self.low.current_a8c>=o.low.current_a8c{self.low}else{o.low};
        let high=if self.high.current_a8c<=o.high.current_a8c{self.high}else{o.high};
        (low.current_a8c<=high.current_a8c).then_some(Self{low,high})
    }
    fn pulses(self,n:u32,step:i16,cap:i16)->Option<Self>{
        if step<0||cap<0{return None}
        let(app_min,app_max)=pulse_limits(n);
        let val=|m:SourceCombatMeter,k:u32|->Option<SourceCombatMeter>{
            if k==0{return Some(m)}
            // First event can **reduce** an above-cap feeding value, or bring a negative
            // value up to zero. Subsequent guaranteed positive events are monotone.
            let first=m.apply_mode8_source_tick(0,step,cap)?;
            let v=i64::from(first.current_a8c)+i64::from(k-1)*i64::from(step);
            Some(SourceCombatMeter{current_a8c:v.min(i64::from(cap)) as i32,limit_a98:first.limit_a98})
        };
        let mut low=val(self.low,app_min)?;
        let mut high=val(self.high,app_min)?;
        for k in [app_max,(app_min.max(1)).min(app_max)]{
            let l=val(self.low,k)?;let u=val(self.high,k)?;
            if l.current_a8c<low.current_a8c{low=l}
            if u.current_a8c>high.current_a8c{high=u}
        }
        Some(Self{low,high})
    }
}

#[derive(Clone,Copy,PartialEq,Eq)]
pub struct Mode8Meter {
    pub bounds:Bounds, pub feed_count:i16, pub epoch:u64,
    before:Option<Bounds>, sampled:Option<u16>, run:Option<Run>, frame:Option<WorldFrame>, steps:u8,
}
impl Mode8Meter{
    /// Original 81B4B6B6 prev-bit-clear path: signed /2 toward zero, upper clamp only.
    pub fn enter(m:SourceCombatMeter,epoch:u64)->Option<Self>{
        let m=m.apply_committed_ordinary_delta(-(m.limit_a98/2))?;
        Some(Self{bounds:Bounds::new(m),feed_count:0,epoch,before:None,sampled:None,run:None,frame:None,steps:0})
    }
    /// Only consecutive real, unpaused GU ticks of the same scene/attempt/actor and
    /// unchanged native step are joined. Any gap, duplicate, wrap, pause or new scope
    /// discards that run, not its previously proved meter envelope.
    pub fn note_scene(&mut self,now:Option<WorldFrame>){
        let ok=self.frame.zip(now).is_some_and(|(p,n)|n.follows(p));
        if !ok {self.run=None;self.steps=0;}
        self.frame=now;
        if now.is_some(){self.steps=self.steps.saturating_add(1);}
    }
    #[inline(never)]
    pub fn advance(&mut self,at:u64,tick:Option<u16>,step:i16,upper:i16)->bool{
        if self.epoch.checked_add(1)!=Some(at){return false}
        let previous=self.bounds;let Some(mut n)=previous.advance(tick,step,upper)else{return false};
        let continuous=self.frame.is_some_and(|f| self.steps == 2 / f.step);
        self.steps=0;
        if tick.is_none() && self.frame.is_some(){
            let run=if continuous {self.run.and_then(|r|Some(Run{anchor:r.anchor,count:r.count.checked_add(1)?}))}
                    else{None}.unwrap_or(Run{anchor:previous,count:1});
            // A run is measured in actual original controller updates. Unknown phase
            // stays a set; only statements true for all 65,536 phases are published.
            let Some(b)=run.anchor.pulses(run.count,step,upper).and_then(|b|n.intersection(b))else{
                self.run=None;self.frame=None;return false};
            n=b;self.run=Some(run);
        }else{self.run=None;}
        self.before=Some(previous);self.sampled=tick;self.epoch=at;self.bounds=n;true
    }
    /// Independently observed global clock on THIS source prelude. May refine a current
    /// ambiguity, not substitute a late sample for a missed earlier update. After any feed
    /// the per-tick snapshot is invalid because the original event order must be preserved.
    pub fn observe(&mut self,at:u64,tick:u16,step:i16,upper:i16)->bool{
        if self.epoch!=at||self.sampled.is_some_and(|q|q!=tick){return false}
        let Some(pre)=self.before else{return false};
        let Some(n)=pre.advance(Some(tick),step,upper).and_then(|b|self.bounds.intersection(b))else{return false};
        self.bounds=n;self.sampled=Some(tick);self.run=None;self.frame=None;self.steps=0;true
    }
    pub fn feed(&mut self,count:Option<(i16,i16)>,gain:i16,threshold:i16,floor:i16)->bool{
        let Some((old,new))=count else{return false};if self.feed_count!=old||old.checked_add(1)!=Some(new){return false}
        if self.bounds.low.current_a8c.checked_add(i32::from(gain)).is_none()
           ||self.bounds.high.current_a8c.checked_add(i32::from(gain)).is_none(){return false}
        let Some(low)=self.bounds.low.apply_confirmed_feeding(true,count,gain,threshold,floor)else{return false};
        let Some(high)=self.bounds.high.apply_confirmed_feeding(true,count,gain,threshold,floor)else{return false};
        self.bounds=Bounds{low,high};self.feed_count=new;self.before=None;self.run=None;self.frame=None;self.steps=0;true
    }
    pub fn committed_delta(&mut self,at:u64,delta:i32,upper:i16)->bool{
        if self.epoch!=at{return false}
        let(Some(low),Some(high))=(self.bounds.low.apply_committed_mode8_delta(delta,upper),self.bounds.high.apply_committed_mode8_delta(delta,upper))else{return false};
        self.bounds=Bounds{low,high};self.before=None;self.sampled=None;self.run=None;self.frame=None;self.steps=0;true
    }
    pub fn leave(self)->Option<SourceCombatMeter>{let m=self.bounds.exact()?;
        m.apply_committed_ordinary_delta(m.limit_a98/2)}
}
