//! Original em155 rage state, sampled separately from GU's native rage.

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct SourceRage {
    active_aa6: bool,
    remaining_aa4: i16,
    // Only needed when the original 100-tick refresh condition actually diverged.
    possible_timer: u128,
    pending_aa8: bool,
    // None denotes the configured threshold, written by a committed begin or
    // forced pending request. The next accumulation supplies its exact value.
    accumulated_aa2: Option<i16>,
    /// Only present for a genuinely committed ordinary multi-input debit that crosses
    /// *different* Frontier health bands. The stored pair encloses every original
    /// accumulator. It is never returned as a purported actual damage/accumulator.
    upper_aa2_27: Option<i16>,upper_pending27:bool,
}

/// Committed source-equivalent events from the owning em155 instance.
#[derive(Clone, Copy, PartialEq)]
pub enum SourceRageCommit {
    /// 81B49660, once per original controller update after 81B49300.
    Tick { source_flags_cc4: u8 },
    /// 81B48D1E, using the source's signed input and matching health band gain.
    Accumulate {
        signed_input: i16,
        threshold: i16,
        gain: f32,
        source_flags_cc4: u8,
    },
    /// 816A1288, after the source request selected the configured threshold.
    Pending,
    /// 8169B0D6, after the configured parameters and entry gates were resolved.
    Begin { configured_duration: i16, variant3: bool },
    /// 816A12B0 or an equivalent source exit has actually cleared the active flag.
    End,
}

impl SourceRage {
    /// 8169E57A at accepted birth.
    pub const INITIAL: Self = Self {
        active_aa6: false,
        remaining_aa4: 0,possible_timer:0,
        pending_aa8: false,
        accumulated_aa2: Some(0),upper_aa2_27:None,upper_pending27:false,
    };

    pub fn flag_2726(self) -> u8 {
        u8::from(self.active_aa6)
    }

    pub fn remaining_exact(self)->Option<i16>{(self.possible_timer==0).then_some(self.remaining_aa4)}
    pub fn positive_timer(self)->Option<bool>{
        if self.possible_timer==0{return Some(self.remaining_aa4>0)}
        if self.possible_timer&1==0{Some(true)}else{None}
    }
    /// 81B49660. Only at a real expiration can an unresolved CC4.2
    /// split the original duration into 0 versus 100. On subsequent
    /// ticks propagate BOTH possibilities, then collapse when identical.
    pub fn tick_observed(mut self, flags:u8, bit:Option<bool>)->Self{
        if !self.active_aa6{return self}
        let renew=if flags&0x40!=0{Some(true)}else{bit};
        if self.possible_timer==0 {
           if self.remaining_aa4>1||renew.is_some(){
              return self.apply(SourceRageCommit::Tick{source_flags_cc4:(flags&!4)|if renew==Some(true){4}else{0}})
           }
           self.possible_timer=1u128|(1u128<<100);
        }else{
           let s=self.possible_timer;let mut next=(s>>1)&!1u128;
           if s&3!=0 {
             if renew!=Some(false){next|=1u128<<100;}
             if renew!=Some(true){next|=1;}
           }
           if next.is_power_of_two(){self.remaining_aa4=next.trailing_zeros() as i16;self.possible_timer=0;}
           else{self.possible_timer=next;}
        }
        self
    }
    pub fn remaining_aa4(self) -> i16 {
        self.remaining_aa4
    }

    /// Return None only if some allowed originals would request rage and others would not.
    #[inline(never)]
    pub(crate) fn pending_exact27(self)->Option<bool>{
        if self.pending_aa8 {Some(true)}else if self.upper_pending27{None}else{Some(false)}
    }
    pub(crate) fn pending_aa8(self)->bool{self.pending_exact27()==Some(true)}
    // Current R26 admission did not have a batch endpoint. No HP, hit, or predicted
    // timing is published here: only a certifiably invariant Frontier priority bit.
    fn add_range27(mut self,lo:i32,hi:i32,threshold:i16)->Self{
        let base=self.accumulated_aa2.unwrap_or(threshold);
        let ceiling=self.upper_aa2_27.unwrap_or(base);
        let value=|v:i16,d:i32| ((i32::from(v)+d).min(i32::from(threshold)) as i16).max(0);
        let a=value(base,lo);let b=value(ceiling,hi);
        self.accumulated_aa2=Some(a);self.upper_aa2_27=(a!=b).then_some(b);self.upper_pending27=a<threshold&&b>=threshold;
        if a>=threshold&&!self.pending_aa8{self.accumulated_aa2=None;self.pending_aa8=true;self.upper_aa2_27=None;self.upper_pending27=false;}
        self
    }
    /// Caller supplies only paid input and the *one* committed native before/after HP.
    /// Output uses the verified source gain of every reachable HP band. Equal-gain rows
    /// (including across band boundaries) collapse exactly; threshold disagreement is retained.
    #[inline(never)]
    pub(crate) fn ordinary_batch27(self,before:u32,after:u32,maximum:u32,amount:i32,source_flags:u8,threshold:i16,gains:&[f32;11])->Option<Self>{
        if threshold<=0{return None}
        if amount<=0||after==0||before>maximum||before.checked_sub(after)!=Some(amount as u32){return None}
        if self.active_aa6||source_flags&8!=0{return Some(self)}
        if self.pending_aa8{return Some(self.add_range27(0,0,threshold))}
        let band=|hp:u32|10-(10*u64::from(hp)/u64::from(maximum)) as usize;
        // Original 8168A908 consumes pre-debit HP for a normal contribution. The last
        // still-positive pre-debit value is >=after+1; it need not equal any hypothetical
        // GU intermediate HP. Inspect *all* bands; the source gain array is not monotonic.
        let (first,last)=(band(before),band(after.checked_add(1)?));
        let mut lo=i32::MAX;let mut hi=0;
        for &x in gains.get(first..=last)? {
            let v=x as i32;
            // Integer gains make the total invariant under subdividing a sole weapon attack
            // into multiple native part submissions at the same gain; never round a guessed hit.
            if v<0||v>16||v as f32!=x{return None}
            lo=lo.min(v);hi=hi.max(v);
        }
        // Saturated original positive contributions clip at 1200 before any i16 conversion;
        // reducing a (possibly large) total to its threshold before addition preserves this.
        let delta=|g:i32|i32::try_from((i64::from(g)*i64::from(amount)).min(i64::from(threshold))).ok();
        Some(self.add_range27(delta(lo)?,delta(hi)?,threshold))
    }

    // 81699694 -> 81699828, integer health bands as in em110/111.
    pub(crate) fn hit(self, signed_input:i16, hp:u32, max:u32, source_flags_cc4:u8,
               threshold:i16, gains:&[f32;11]) -> Self {
        if max==0 || hp>max {return self;}
        let band=10-(10*u64::from(hp)/u64::from(max)) as usize;
        self.apply(SourceRageCommit::Accumulate {
            signed_input, threshold, gain:gains[band], source_flags_cc4,
        })
    }

    pub fn can_begin(self, group:u8, blocked_2733:bool, status8:bool, flags:u8)->bool {
        !self.active_aa6 && self.pending_aa8 && group!=4 && !blocked_2733 && !status8 && flags&8==0
    }

    pub fn apply(mut self, commit: SourceRageCommit) -> Self {
        match commit {
            SourceRageCommit::Tick { source_flags_cc4 } if self.active_aa6 => {
                if self.remaining_aa4 > 0 {
                    self.remaining_aa4 -= 1;
                }
                if self.remaining_aa4 <= 0 && source_flags_cc4 & 0x44 != 0 {
                    self.remaining_aa4 = 100;
                }
            }
            SourceRageCommit::Tick { .. } => {}
            SourceRageCommit::Accumulate { signed_input, threshold, gain, source_flags_cc4 }
                if source_flags_cc4 & 8 == 0 =>
            {
                let delta = (f32::from(signed_input) * gain) as i32;
                // A source single signed negative value is not used by either released
                // genuine ordinary-hit consumer. This bound propagation has the same clamp.
                self=self.add_range27(delta,delta,threshold);
            }
            SourceRageCommit::Accumulate { .. } => {}
            SourceRageCommit::Pending => {
                self.accumulated_aa2 = None;self.upper_aa2_27=None;self.upper_pending27=false;
                self.pending_aa8 = true;
            }
            SourceRageCommit::Begin { configured_duration, variant3 } => {
                self.possible_timer=0;
                self.active_aa6 = true;
                self.pending_aa8 = false;
                self.accumulated_aa2 = None;self.upper_aa2_27=None;self.upper_pending27=false;
                self.remaining_aa4 = if variant3 {
                    (f32::from(configured_duration) * 0.8) as i16
                } else {
                    configured_duration
                };
            }
            SourceRageCommit::End => self = Self::INITIAL,
        }
        self
    }
}

#[cfg(feature="source-main")]impl SourceRage{
 pub(crate) fn checkpoint48(self)->[u32;8]{let p=self.possible_timer;let v=|n:Option<i16>|n.map_or(u32::MAX,|x|u32::from(x as u16));
 [u32::from(self.active_aa6)|(u32::from(self.pending_aa8)<<1)|(u32::from(self.upper_pending27)<<2),u32::from(self.remaining_aa4 as u16),p as u32,(p>>32) as u32,(p>>64) as u32,(p>>96) as u32,v(self.accumulated_aa2),v(self.upper_aa2_27)]}
}
#[cfg(feature="source-main")]impl SourceRage{pub(crate) fn resume48(w:[u32;8])->Option<Self>{
 if w[0]&!7!=0||w[1]>u32::from(u16::MAX){return None}
 let read=|v:u32|if v==u32::MAX{Some(None)}else{u16::try_from(v).ok().map(|x|Some(x as i16))};
 let p=u128::from(w[2])|(u128::from(w[3])<<32)|(u128::from(w[4])<<64)|(u128::from(w[5])<<96);
 Some(Self{active_aa6:w[0]&1!=0,pending_aa8:w[0]&2!=0,upper_pending27:w[0]&4!=0,remaining_aa4:w[1]as u16 as i16,possible_timer:p,accumulated_aa2:read(w[6])?,upper_aa2_27:read(w[7])?})
}}
