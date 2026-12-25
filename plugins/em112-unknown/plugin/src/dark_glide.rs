//! Original M192@230 parallel scene objects. 98:50 is not 999:6 or the eye trail.
use alloc::vec::Vec;
use mhgu_sdk::{hunter::Hunter, monster::context::MonsterContext, particle::Anchor};
use crate::{with_state, port, particle::Effect, ai::SourceAction};

// Readable SDT row 999:6 0xce0: (-280,0,180,255,-1,113,30,1800).
// 81EC46C0 reads the source model-table record (raw first MAIN child 113), not GU model m113.
// R36 actual original decoded bank raw113: fog_carrier owns CRM1 draw and lifecycle.
#[derive(Clone,Copy)]
struct Fog {
    alpha_times_two: i16,
    fading: bool,
    armed: bool,
    area: u8,
}
#[derive(Clone,Copy)]
pub(super) struct FogDraw {
    pub model_record: u16,
    // 81EC47F4..4832 multiplies (0,0,-280) by the active camera basis.
    // Constructor metadata [100;3] is not consumed by 81EC46C0 render.
    pub camera_local_z: f32,
    pub rgba: [u8;4],
    pub uv: [f32;2],
}
impl Fog {
    fn draw(self, area: u8, actual_source_equivalent_tick: u16) -> Option<FogDraw> {
        if self.area != area { return None; }
        Some(FogDraw { model_record:113, camera_local_z:-280.,
            rgba:[200,200,200,((self.alpha_times_two.max(0)/2) as u8).min(200)],
            uv:[0.,f32::from(actual_source_equivalent_tick%180)/180.] })
    }
    fn update(&mut self, original_stop: bool) -> bool {
        // Native state0 with cleared source delay admits state1, alpha begins next update.
        if !self.armed {self.armed=true;return true;}
        if self.fading {
            self.alpha_times_two -= 17;
            // Source 81EC2A52 terminates below zero, not at exactly zero.
            self.alpha_times_two >= 0
        } else {
            self.alpha_times_two = (self.alpha_times_two+17).min(510);
            self.fading = original_stop; // 81EC29E6 reverses after this update.
            true
        }
    }
}

#[derive(Default)]
pub(super) struct State {
    fog: Option<Fog>,
    // Class98:50 source counter and actual resource-owned GU handles.
    companion: bool,
    counter: u8,
    fractional: f32,
    emitted: u32,
    pulses: Vec<Effect>,
}

fn local_hunter<'a>(ctx: &'a MonsterContext<'_>) -> Option<Hunter<'a>> {
    let hunter=unsafe { Hunter::local()? };
    (hunter.in_displayed_area() && hunter.area() == ctx.character().area()).then_some(hunter)
}

pub(super) fn start(ctx: &MonsterContext<'_>,clip:u16,stamp:u32,phase:u8) {
    if clip!=192 || stamp!=230 || phase!=8 || ctx.health().0==0 {return;}
    if ctx.network_controller().is_some() && !ctx.locally_owned(){return;}
    let eligible = local_hunter(ctx).is_some_and(|hunter| unsafe {hunter.is_alive()});
    let area = ctx.character().area();
    with_state(ctx,|s| {
        let state=&mut s.dark_glide;
        if !state.companion {
            state.companion=true;
            state.counter=0;
            state.emitted=0;
            state.fractional=0.;
            forge::log::prelude::info!("23605 R34 class98:50 admitted owner={} M192@230",ctx.actor_address());
        }
        if (eligible || ctx.network_controller().is_some() && ctx.locally_owned()) && state.fog.is_none() {
            state.fog=Some(Fog{alpha_times_two:0,fading:false,armed:false,area});
            forge::log::prelude::info!("23605 R34 999:6 admitted owner={} model_record=113 render=CRM1_required",ctx.actor_address());
        }
    });
}

// 81EBC8BA table 114..125: 114,115,122,123 skip; 124,125 require actual sample >=154.
fn counts(source: Option<SourceAction>, clip: Option<u16>, sample:f32) -> bool {
    let Some(source)=source else{return false};
    if clip.is_none() || !sample.is_finite() {return false;}
    match source.slot {
        114|115|122|123 => false,
        124|125 => sample>=154.,
        _ => true,
    }
}

pub(super) fn advance(ctx:&MonsterContext<'_>,clip:Option<u16>,sample:f32,frames:f32) {
    if !frames.is_finite() || frames<=0. {return;}
    let (source,actor_alive)=with_state(ctx,|s|(s.source,ctx.health().0>0));
    // Actual normal playback receipt: clip and sample were validated by the plugin's admitted clip owner.
    let source_owner=ctx.network_controller().is_none()||ctx.locally_owned();
    let original_stop=source_owner && clip==Some(193)&&sample.is_finite()&&sample>=60.;
    let count=counts(source,clip,sample);
    let point=local_hunter(ctx).map(|h|h.character().position()).filter(|p|p.iter().all(|v|v.is_finite()));
    let due=with_state(ctx,|s| {
        let state=&mut s.dark_glide;
        state.pulses.retain(Effect::live);
        if !actor_alive { state.companion=false;state.pulses.clear(); }
        // GU scene frames are authored 60-Hz samples; source behavior updates at 30 Hz.
        state.fractional += frames*0.5;
        let ticks=state.fractional as u32;
        state.fractional-=ticks as f32;
        let mut due=0;
        for _ in 0..ticks {
            if let Some(fog)=&mut state.fog {
                let was=fog.fading;
                if !fog.update(original_stop || !actor_alive) {
                    state.fog=None;
                    forge::log::prelude::info!("23605 R34 999:6 retired below alpha zero owner={}",ctx.actor_address());
                } else if !was&&fog.fading {
                    forge::log::prelude::info!("23605 R34 999:6 fade owner={} alpha2={}",ctx.actor_address(),fog.alpha_times_two);
                }
            }
            if state.companion {
                if original_stop {state.companion=false;state.pulses.clear();
                    forge::log::prelude::info!("23605 R34 class98:50 retired owner={} emissions={}",ctx.actor_address(),state.emitted);
                } else if count {
                    // First 30 valid updates add 2; following qualifying update emits and resets.
                    if state.counter>=60 {state.counter=0;due+=1;}else{state.counter+=2;}
                }
            }
        }
        due
    });
    if !crate::battle_visible(ctx) {return;}
    let Some(point)=point else{return};
    for _ in 0..due {
        // Native source 81F4963A->81F49426 gets a snapshot from 81EB4F9A (class98:50 +38, local hunter position)
        // and lifetime-checks the originating scene object (81F4836C..92).
        // Do not synthesize eye trail, camera fog, damage, or a permanent emitter: use the original converted 135:23.
        if let Some(effect)=Effect::new(port::FX_135_23, Anchor::World(point,0)) {
            with_state(ctx,|s|{
                s.dark_glide.emitted=s.dark_glide.emitted.saturating_add(1);
                s.dark_glide.pulses.push(effect);
                if s.dark_glide.emitted==1 {
                    forge::log::prelude::info!("23605 R34 class98:50 emitted 135:23 world at {:?}; independent from 999:6 and eye trail",point);
                }
            });
        }
    }
}

// Area teardown of GU owned units only. The source controller/fade survives normal clip handoffs.
pub(super) fn area_changed(ctx:&MonsterContext<'_>) {crate::fog_carrier::retire(ctx.actor_address());with_state(ctx,|s|s.dark_glide.pulses.clear());}


/// Source-equivalent global logical clock must come from the actual scene clock,
/// never from the fog object's age. No model is emitted until verified content
/// has registered and the shared CRM1 draw service has accepted its owner.
pub(super) fn fog_draw_state(ctx:&MonsterContext<'_>,actual_source_global_tick:u16)->Option<FogDraw> {
    if !crate::battle_visible(ctx) || !local_hunter(ctx).is_some_and(|h| unsafe {h.is_alive()}){return None;}
    let area=ctx.character().area();
    with_state(ctx,|s|s.dark_glide.fog.and_then(|fog|fog.draw(area,actual_source_global_tick)))
}

impl State {
    pub(super) fn trail_gate(&self,source:Option<SourceAction>)->bool {
        // Original 819b731a retires companion state outside raw 114..127.
        self.companion&&source.is_some_and(|s|s.group==3&&(114..=127).contains(&s.slot))
    }
}

// 999:6 is per-camera visual presentation, class98:50 pulses use the locally
// displayed hunter. Never checkpoint collision, attack handles, or hit receipts.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Checkpoint { bits:u32, area:u8, pub(super) phase:u8 }
impl Checkpoint {
    pub(super) fn encode(self)->[u32;3] {[self.bits,u32::from(self.area)|(u32::from(self.phase)<<8),0]}
    pub(super) fn decode(words:[u32;3],area:u8)->Option<Self>{
        let [bits,a,reserved]=words;
        let phase=(a>>8) as u8;
        if a>>12!=0 || a as u8!=area || !(1..=8).contains(&phase) || reserved!=0 || bits>>19!=0 || phase<8&&bits!=0{return None;}
        let present=bits&(1<<11)!=0;
        let alpha=bits&511;
        let companion=bits&(1<<12)!=0;
        let count=(bits>>13)&63;
        if alpha>510||!present&&bits&0x7ff!=0||count>60||count%2!=0||!companion&&count!=0{return None;}
        if present && bits&(1<<10)==0 && (alpha!=0||bits&(1<<9)!=0){return None;}
        Some(Self{bits,area,phase})
    }
    pub(super) fn mode(self)->u32 {(self.bits&((1<<9)|(1<<11)|(1<<12)))|(u32::from(self.phase)<<24)}
}
impl State {
    pub(super) fn checkpoint(&self,area:u8,phase:u8)->Checkpoint{
        if phase<8{return Checkpoint{bits:0,area,phase};}
        let fog=self.fog.filter(|fog|fog.area==area);
        let bits=fog.map_or(0,|f|u32::from(f.alpha_times_two.max(0) as u16)
            | (u32::from(f.fading)<<9)|(u32::from(f.armed)<<10)|(1<<11));
        let count=if self.companion {self.counter}else{0};
        Checkpoint{bits:bits|(u32::from(self.companion)<<12)|(u32::from(count)<<13),area,phase}
    }
    pub(super) fn restore(&mut self,checkpoint:Checkpoint){
        let bits=checkpoint.bits;
        self.fog=(bits&(1<<11)!=0).then_some(Fog{
            alpha_times_two:(bits&511) as i16,
            fading:bits&(1<<9)!=0,armed:bits&(1<<10)!=0,area:checkpoint.area
        });
        let companion=bits&(1<<12)!=0;
        if self.companion!=companion{
            self.pulses.clear();
            self.counter=((bits>>13)&63) as u8;
        }
        // Do not replay missed emissions or rewind an active local pulse clock.
        self.companion=companion;
        if !companion{self.counter=0;}
    }
}
