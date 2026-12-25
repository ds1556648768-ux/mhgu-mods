//! Garuba species128 source field and attached-dust production, independent of CRYS.
//! Inputs are native/source receipts, not guessed GU animation-slot equivalences.
#![allow(dead_code)]
pub const FIELD_SOURCE: u32 = 0x81aac8ce;
pub const FIELD_MACRO: u8 = 43;
pub const FIELD_FRAME: f32 = 62.0;
pub const FIELD_WINDOW_TICKS: u16 = 90;
pub const OUTSIDE_RADIUS: f32 = 700.0;
pub const OUTSIDE_THRESHOLD: u8 = 30;
pub const FIELD_VISUAL_TICKS: u16 = 600;
pub const FIELD_FADE_DIVISOR: f32 = 60.0;
pub const FIELD_ALPHA_STEP: f32 = 8.5; // 81EC1A62 override
pub const FIELD_ALPHA_MAX: f32 = 255.0; // SDT 999:4 preset +12
pub const FIELD_DAMAGE: i32 = 10; // 817D14DC environmental type6, 8183F288
pub const FIELD_PRESET_MODEL_SELECT: i32 = -1; // source resolver, not mesh ID
pub const FIELD_PRESET_EFFECT: i32 = 84;
pub const FIELD_FX: (u16,u16) = (1133,1); // source event 81AAC89A

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Identity { pub quest:u32,pub owner:u32,pub owner_generation:u32,pub hunter:u32,pub hunter_generation:u32,pub area:u8 }
impl Identity { pub fn valid(self)->bool { self.quest!=0 && self.owner!=0 && self.owner_generation!=0 && self.hunter!=0 && self.hunter_generation!=0 } }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EnvAdmission { Unknown, Rejected, OtherEnvironment, OriginalType6 }
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FieldTick { pub id:Identity,pub source_tick:u64,pub boss_area:u8,pub boss_alive:bool,pub boss_scene_visible:bool,pub hunter_live:bool,pub hunter_pose:[f32;3],pub boss_pose:[f32;3],pub source_gate:bool,pub original_env_admission:EnvAdmission }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VisualPhase { Hold, Fade, Retired }
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FieldOutput { pub protection_bypass:bool,pub damage:i32,pub alpha:f32,pub visual:VisualPhase }
#[derive(Clone, Copy, Debug)]
pub struct Field { id:Identity, last_tick:u64, threshold:u8, field_left:u16, visual_left:u16, alpha:f32,phase:VisualPhase }
impl Field {
    /// Source M43 stage1 real event crossing62. Caller must supply confirmed source macro/stage/clock
    /// and the local-player admission: no need to fake a hit or wait for effect model allocation.
    pub fn begin(id:Identity, tick:u64, source_macro:u8, source_stage:u8, clock_crossed:bool, local_owner_confirmed:bool)->Option<Self> {
        if !id.valid() || source_macro!=FIELD_MACRO || source_stage!=1 || !clock_crossed || !local_owner_confirmed { return None; }
        Some(Self{id,last_tick:tick,threshold:0,field_left:FIELD_WINDOW_TICKS,visual_left:FIELD_VISUAL_TICKS,alpha:0.0,phase:VisualPhase::Hold})
    }
    pub fn id(&self)->Identity { self.id }
    pub fn counter(&self)->u8 { self.threshold }
    pub fn clear(&mut self) { self.threshold=0;self.field_left=0;self.visual_left=0;self.alpha=0.0;self.phase=VisualPhase::Retired; }
    #[inline] fn output(&self,bypass:bool,amount:i32)->FieldOutput {FieldOutput{protection_bypass:bypass,damage:amount,alpha:self.alpha,visual:self.phase}}
    /// One real 30Hz source-state or hunter clock step per invocation. A missing native step is
    /// not replayed with the latest actor position; no stale damage is charged at a new pose.
    pub fn advance(&mut self,s:FieldTick)->FieldOutput {
        if s.id!=self.id || !s.boss_alive || !s.hunter_live || s.boss_area!=s.id.area || !s.boss_pose.iter().chain(s.hunter_pose.iter()).all(|v|v.is_finite()) { self.clear();return self.output(false,0); }
        if self.phase==VisualPhase::Retired || s.source_tick<=self.last_tick { return self.output(false,0); }
        if s.source_tick!=self.last_tick.saturating_add(1){self.clear();return self.output(false,0);}
        self.last_tick=s.source_tick;
        if self.phase==VisualPhase::Hold {
            // 81EC279A calculates alpha from the prior count, then updates the actual actor+1472.
            self.alpha=(FIELD_ALPHA_STEP*f32::from(self.threshold)).min(FIELD_ALPHA_MAX);
            let d=[s.hunter_pose[0]-s.boss_pose[0],s.hunter_pose[1]-s.boss_pose[1],s.hunter_pose[2]-s.boss_pose[2]];
            let outside=d.iter().map(|x|x*x).sum::<f32>()>=OUTSIDE_RADIUS*OUTSIDE_RADIUS;
            let eligible=s.source_gate && self.field_left>0;
            if eligible && outside { self.threshold=self.threshold.saturating_add(1).min(OUTSIDE_THRESHOLD); }
            else { self.threshold=self.threshold.saturating_sub(1);if !s.boss_scene_visible {self.threshold=0;} }
            self.field_left=self.field_left.saturating_sub(1);
            self.visual_left=self.visual_left.saturating_sub(1);
            // Corresponds to 81847A42; type6 admission includes the original environment branch
            // precedence, native action vetoes & local-health gate. Unknown never infers damage.
            let bypass=eligible && outside && self.threshold>=OUTSIDE_THRESHOLD;
            let amount=if bypass && s.original_env_admission==EnvAdmission::OriginalType6 {FIELD_DAMAGE}else{0};
            if self.visual_left==0 {self.phase=VisualPhase::Fade;}
            self.output(bypass,amount)
        } else {
            self.alpha-=FIELD_ALPHA_MAX/FIELD_FADE_DIVISOR;
            if self.alpha<0.0 {self.clear();}
            self.output(false,0)
        }
    }
}

// M42 start 81AAB722; 81AA8A18 uses global source phase exactly, not a per-action modulo.
pub const DUST_WINDOW_TICKS:u16=150;
pub const DUST_PERIOD:u16=120;
pub const DUST_BONE_TICK:u16=10;
pub const DUST_ANCHORS:&[(u16,[f32;3])]=&[
    (37,[180.0,160.0,-230.0]),(37,[-180.0,160.0,-230.0]),(46,[130.0,100.0,35.0]),(50,[-130.0,100.0,35.0]),
    (24,[60.0,35.0,-120.0]),(29,[-60.0,35.0,-120.0]),(6,[60.0,60.0,-60.0]),(11,[-60.0,60.0,-60.0]),
    (16,[0.0,0.0,-50.0]),(17,[0.0,0.0,-50.0]),(18,[0.0,0.0,-50.0]),
];
pub const BODY_DUST_JOINTS:&[u16]=&[33,24,29,37,14,6,11,16];
#[derive(Clone,Copy,Debug)]
pub struct DustEmitter { owner:Identity, remaining:u16, phase:u16,last_tick:u64 }
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct DustEmission { pub row:u16,pub route:(u16,u16),pub joint:u16,pub anchor_index:Option<u8>,pub delay:u16,pub lifetime:u16 }
impl DustEmitter {
    pub fn begin(owner:Identity,tick:u64,global_phase:u16,source_macro:u8,stage:u8)->Option<Self>{
        (owner.valid()&&source_macro==42&&stage==0).then_some(Self{owner,remaining:DUST_WINDOW_TICKS,phase:global_phase%DUST_PERIOD,last_tick:tick})
    }
    pub fn close(&mut self){ self.remaining=0; }
    pub fn tick(&mut self,id:Identity,tick:u64,global_phase:u16,owner_live:bool,source_bone_flag:bool,tail_cut:bool,mut out:impl FnMut(DustEmission)){
        if id!=self.owner || !owner_live {self.close();return;}
        if tick<=self.last_tick{return;}
        if tick!=self.last_tick.saturating_add(1){self.close();self.last_tick=tick;return;}self.last_tick=tick;
        if self.remaining>0 {
            if global_phase%DUST_PERIOD==self.phase {out(DustEmission{row:51,route:(1133,3),joint:1,anchor_index:None,delay:240,lifetime:250});}
            self.remaining-=1;
        }
        if source_bone_flag && global_phase%DUST_BONE_TICK==0 {
            for (i,(joint,_)) in DUST_ANCHORS.iter().enumerate(){if tail_cut&&matches!(*joint,17|18){continue;}out(DustEmission{row:52,route:(1133,7),joint:*joint,anchor_index:Some(i as u8),delay:10,lifetime:20});}
        }
    }
}
