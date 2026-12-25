//! Runtime slots written by the original em155 vslot693 (8108CD06).

use crate::emc_link::STATE3_TABLES;

#[derive(Clone, Copy, Default)]
pub struct TableSlots {
    tables: [Option<u16>; 3],
    counter: Option<i32>,
    target: Option<u32>,
    target_bit4: bool,
    pending_bit: bool,
    pending_target: bool,
    last_scan_epoch: Option<u64>,
    last_crossing_epoch: Option<u64>,
}

impl TableSlots {
    /// The installed images for original slots 2, 3 and 4, in that order.
    pub fn tables(&self) -> [Option<u16>; 3] {
        self.tables
    }

    /// Apply a committed vslot693 write on this actor. Variant 12 has
    /// priority and updates only slot 2; 81D9758A writes one slot at a time.
    /// Use the effective 816B0A9E variant predicate and this actor's +3268
    /// mask 0x04 at the write. Merely qualifying a target does not commit it.
    pub fn publish(&mut self, variant12: bool, target_bit4: bool) {
        if variant12 {
            self.tables[0] = STATE3_TABLES[2][0];
        } else {
            self.tables = STATE3_TABLES[usize::from(target_bit4)];
        }
    }

    /// Birth 81B49882 and the counter resets of 3:6, 3:13 and 3:76.
    pub fn start_target_action(&mut self) {
        self.counter = Some(0);
        self.last_scan_epoch = None;
        self.last_crossing_epoch = None;
    }

    /// The acquisition callback has already applied 81B4A632 and committed
    /// its source target tuple. The original stores a null result but only
    /// sets bit 4 on success. Table publication is a separate step.
    pub fn establish_target(&mut self, qualified_target: Option<u32>) {
        self.pending_target=false;
        self.target = qualified_target.filter(|&hunter| hunter != 0);
        if self.target.is_some(){self.pending_bit=false;}
        self.target_bit4 |= self.target.is_some();
    }

    /// v157/v227 call 81B4A54E(2). Only the second, non-null lock
    /// invokes v693. A null result replaces +520 without clearing CC4.
    pub fn commit_target_lock(&mut self, hunter:Option<u32>) {
        self.establish_target(hunter);
        if self.target.is_some() {self.publish(false,self.target_bit4);}
    }

    /// The original acquisition callback may have committed +520 and set
    /// CC4.2, even when 2:158 is ruled out. No address, source flag or
    /// table is published on the basis of this partial observation.
    pub fn unobserved_selection24(&mut self){
        self.pending_target=true;
        if !self.target_bit4{self.pending_bit=true;}
    }
    pub fn target_observed(&self)->bool{!self.pending_target}
    pub fn known_bit4(&self)->Option<bool>{(!self.pending_bit).then_some(self.target_bit4)}
    pub fn selected_target(&self)->Option<u32> {self.target}
    pub fn target_bit4(&self) -> bool {
        self.target_bit4
    }

    pub fn target_count(&self)->Option<i32> {self.counter}

    /// 81B4980C -> 81B490E0, once per eligible v653 update, independent of v160.
    pub fn scan_targets(&mut self, action:(u8,u8), hunters:&[(u8,u8)], tick:u16,
                        period:u16, epoch:u64)->Option<()> {
        let count=self.counter.as_mut()?;
        if hunters.len()>8 || period==0 {return None;}
        if self.pending_bit&&!matches!(action,(3,6|76))&&tick%period==0
           && self.last_scan_epoch.is_none_or(|last|epoch>last)
           && hunters.iter().any(|&s|matches!(s,(2,158)|(0,235))) {
           self.counter=None;return None
        }
        if (self.target_bit4 || matches!(action,(3,6|76))) && tick%period==0
            && self.last_scan_epoch.is_none_or(|prev|epoch>prev)
            && hunters.iter().any(|&v|matches!(v,(2,158)|(0,235))) {
            *count=count.wrapping_add(1);
            self.last_scan_epoch=Some(epoch);
        }
        Some(())
    }

    /// 81B4E8C6 phase 2 after the original held-target eligibility checks.
    /// `crossed` is the 81733142 result using EMD group 0 row 50 +34.
    pub fn target_phase_two(
        &mut self,
        hunter: u32,
        source_species: u8,
        token: u16,
        crossed: bool,
        epoch: u64,
        limit: i16,
    ) -> Option<bool> {
        if !self.target_observed()||self.target != Some(hunter) {
            return None;
        }
        let count = self.counter.as_mut()?;
        if matches!(source_species, 147 | 155)
            && token == 1050
            && crossed
            && self.last_crossing_epoch.is_none_or(|last| epoch > last)
        {
            *count = count.wrapping_add(1);
            self.last_crossing_epoch = Some(epoch);
        }
        Some(*count >= i32::from(limit))
    }

    /// Only the target-counter branch at 81B4A890 after earlier recovery
    /// branches. The caller still owes 816A444C and the native action request.
    pub fn recover_target(&mut self, variant12: bool, limit: i16) -> Option<(u8, u8, u8)> {
        if !target_recovery_due(self.known_bit4()?, self.counter?, limit) {
            return None;
        }
        self.publish(variant12, self.target_bit4);
        Some((3, 12, 4))
    }

    /// Apply the publish after a real vslot158 phase-zero (81B4E61A)
    /// or vslot162 completion (81B4EC04) cleared this actor's target bit.
    pub fn clear_target_and_publish(&mut self, variant12: bool) {
        self.target = None;
        self.pending_bit=false;self.pending_target=false;
        self.target_bit4 = false;
        self.publish(variant12, false);
    }
}

/// The vslot666 branch that requests source action 3:12 after publishing.
/// Evaluate at the original target-counter branch, after priority recovery
/// and the +2739 inhibition check. The threshold is signed EMD group 0,
/// row 3 +36 (5 in the verified em155 source). Other branches can publish too.
pub fn target_recovery_due(target_bit4: bool, target_counter: i32, source_threshold: i16) -> bool {
    target_bit4 && target_counter >= i32::from(source_threshold)
}


use crate::emc_link::{SOURCE_35_FLAG_ZERO_SLOT, SOURCE_35_FLAG_SET_SLOTS,
    SOURCE_SLOT_ORDER, SOURCE_METER_CASES};
use crate::source_meter::SourceCombatMeter;

impl TableSlots {
    /// State 3: 0x35 short-circuits 0x9a. Resolve only the slot actually read.
    pub fn state3_table(&self, flag_2726: u8, meter: Option<SourceCombatMeter>) -> Option<u16> {
        let slot = if flag_2726 == 0 {
            SOURCE_35_FLAG_ZERO_SLOT
        } else {
            let case = meter?.condition_9a(crate::source_meter::SOURCE_METER_PERCENT);
            SOURCE_35_FLAG_SET_SLOTS[SOURCE_METER_CASES.iter().position(|&v| i32::from(v)==case)?]
        };
        self.tables[SOURCE_SLOT_ORDER.iter().position(|&s| s==slot)?]
    }
}

#[cfg(feature="source-main")]impl TableSlots{
 pub(crate) fn checkpoint48(self)->[u32;8]{
 let mut v=[u32::MAX;8];for(i,t)in self.tables.into_iter().enumerate(){v[i]=t.map_or(u32::MAX,u32::from)}v[3]=self.counter.map_or(u32::MAX,|v|v as u32);
 // No cross-machine hunter raw address. The existence/pending flags are not a
 // substitute for the actual roster target if a takeover requires it.
 v[4]=u32::from(self.target.is_some())|(u32::from(self.target_bit4)<<1)|(u32::from(self.pending_bit)<<2)|(u32::from(self.pending_target)<<3);
 v[5]=self.last_scan_epoch.and_then(|t|u32::try_from(t).ok()).unwrap_or(u32::MAX);
 v[6]=self.last_crossing_epoch.and_then(|t|u32::try_from(t).ok()).unwrap_or(u32::MAX);v[7]=0;v
 }
}
#[cfg(feature="source-main")]impl TableSlots{pub(crate) fn resume48(w:[u32;8])->Option<Self>{
 if w[4]&!2!=0||w[7]!=0{return None} // no selected raw hunter and no unresolved pending flag
 let opt=|v:u32|if v==u32::MAX{Some(None)}else{u16::try_from(v).ok().map(Some)};
 let tables=[opt(w[0])?,opt(w[1])?,opt(w[2])?];
 if !STATE3_TABLES.contains(&tables){return None}
 Some(Self{tables,counter:(w[3]!=u32::MAX).then_some(w[3]as i32),target:None,target_bit4:w[4]&2!=0,pending_bit:false,pending_target:false,last_scan_epoch:(w[5]!=u32::MAX).then_some(u64::from(w[5])),last_crossing_epoch:(w[6]!=u32::MAX).then_some(u64::from(w[6]))})
}}
