//! Ordinary em155 combat/recovery meter, distinct from quest HP.
//! Nothing here attaches to the native HP field or invents a damage publisher.
include!("../build/t126-inputs/em155-true-selectors/em155-health-query.rs");

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct SourceCombatMeter {
    pub current_a8c:i32,
    pub limit_a98:i32,
}

impl SourceCombatMeter {
    /// Use only after a source-equivalent ordinary em155 spawn init has
    /// completed, never when resuming/claiming an already live actor.
    pub const ORDINARY_INIT:Self=Self{current_a8c:1600,limit_a98:1600};

    /// 81B4AB00's ordinary (bit8 clear) update; delta is the
    /// committed source meter's actual signed input, NOT raw HP damage.
    pub fn apply_committed_ordinary_delta(self, delta:i32)->Option<Self> {
        let value=self.current_a8c.checked_add(delta)?;
        Some(Self{current_a8c:value.min(self.limit_a98),limit_a98:self.limit_a98})
    }

    /// 816AB3AA signed binary32 ratio. Unknown is an absent meter, not 0 HP.
    pub fn condition_9a(self, percent:u8)->i32 {
        if (self.current_a8c as f32) <= (self.limit_a98 as f32)*((percent as f32)/100.) {1}else{2}
    }

    /// 81B4A9F2 (signed integer divide by two toward zero), not 0x9a's f32.
    pub fn ordinary_recovery_above_half(self)->bool {
        self.current_a8c>self.limit_a98/2
    }
}

/// Readback from em155 vslot687 ahead of vslot665 in its own update.
/// GU's accepted action can prove identity, but not this source ordering.
#[derive(Clone,Copy,PartialEq,Eq)]
pub enum SourceEntryOrder {
    PreludeSawActionPhaseZero,
    PostPreludeRepeatDispatch,
}

/// Ordinary base prelude 81B4AB5C followed by the actual em155
/// extra prelude 8108CEDC. No source event is inferred from GU HP or
/// from a frame-number reset. The owning controller supplies the
/// accepted original action and the source prelude's own phase.
impl SourceCombatMeter {
    pub fn apply_ordinary_prelude(self,action:(u8,u8),order:SourceEntryOrder)->Option<Self> {
        let phase_zero=order==SourceEntryOrder::PreludeSawActionPhaseZero;
        let base=if phase_zero {
            match action {
                (1,16)=>-20,
                (3,0|3|6|9|31|32|35|36|37|40|41|42|47|50|55|57)=>-20,
                (3,1)=>-75,
                (3,2|33|45|46)=>-50,
                (3,53|54|56)=>-30,
                (4,21..=28|30)=>-15,
                (4,29)=>-50,
                _=>0,
            }
        }else{0};
        let extra=if phase_zero {
            match action {
                (3,71|72|74|75)=>-30,
                (3,73|86)=>-80,
                (3,76..=78)=>-60,
                (3,79..=81)=>-20,
                (3,82)=>-40,
                _=>0,
            }
        }else{0};
        // Two genuine signed, upper-clamped operations in source order.
        self.apply_committed_ordinary_delta(base)?.apply_committed_ordinary_delta(extra)
    }

    pub fn apply_short_lane_m20(self,order:SourceEntryOrder)->Option<Self>{
        self.apply_ordinary_prelude((3,31),order)
    }

    /// Source 81B4AB00 while CC4.8: signed delta with low/high clamp.
    pub fn apply_committed_mode8_delta(self,delta:i32,upper:i16)->Option<Self>{
        if upper<0{return None}
        let current=self.current_a8c.checked_add(delta)?.max(0).min(i32::from(upper));
        Some(Self{current_a8c:current,limit_a98:self.limit_a98})
    }

    /// Source 81B4AB5C while bit8 is set, once per observed 16-bit
    /// source tick. This is a separate clamp, not ordinary meter updates.
    pub fn apply_mode8_source_tick(self,source_tick:u16,step:i16,upper:i16)->Option<Self>{
        if !source_tick.is_multiple_of(30) {return Some(self);}
        let current=self.current_a8c.checked_add(i32::from(step))?.max(0).min(i32::from(upper));
        Some(Self{current_a8c:current,limit_a98:self.limit_a98})
    }
}

/// Arithmetic of the actual monster action 81B488EC, *before* its hunter HP
/// call. This is not 81B4AB00 and does not use the ordinary maximum A98.
/// When bit8 is set the read-only owner provides both samples of +1324 so
/// an unobserved increment cannot be mistaken for a settled feed.
impl SourceCombatMeter {
    pub fn apply_confirmed_feeding(self,mode8:bool,counter:Option<(i16,i16)>,
            gain:i16,threshold:i16,floor:i16)->Option<Self> {
        let mut value=self.current_a8c.wrapping_add(i32::from(gain));
        if mode8 {
            let (before,after)=counter?;
            if before.wrapping_add(1)!=after{return None;}
            if after>=threshold {value=value.max(i32::from(floor));}
        } else if counter.is_some() {return None;}
        Some(Self{current_a8c:value,limit_a98:self.limit_a98})
    }
}

#[path="hunger_window.rs"] mod hunger_window;
pub use hunger_window::{Mode8Meter,WorldFrame};
