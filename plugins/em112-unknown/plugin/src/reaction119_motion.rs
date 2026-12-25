//! Black 23605 delayed source class98:19 reaction119 motion mapping.
//! Read-only native observation. No action dispatch, protection emulation, HDE
//! replacement, or hook registration. The caller owns a uniquely qualified
//! world-hit ticket; this module alone cannot establish hit attribution.
use mhgu_sdk::{hunter::Hunter, weapon::style::action};

/// Vita 8174804A, ordinary humanoid branch only. Names are original group2 slots.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ordinary { S0, S6, S9, S13 }
impl Ordinary {
    /// Only pass original proven source values, never GU damage or guessed yaw.
    pub const fn from_source(ordinary: bool, protected: bool, first_half: bool, strength: u16) -> Option<Self> {
        if !ordinary || protected { return None; }
        Some(match (first_half,strength<=10) {
            (true,true)=>Self::S13,(false,true)=>Self::S9,
            (true,false)=>Self::S6,(false,false)=>Self::S0,
        })
    }
    pub const fn native(self) -> (u16,u16) {
        (64,match self {Self::S9=>0,Self::S13=>1,Self::S0=>2,Self::S6=>3})
    }
    const fn expected(self,phase:u8)->Option<(u16,u16,bool)> {
        // Packed bank1 requests (27C6A0), stock co_1. The second member is
        // physical samples in the original clip, not an artificial clock.
        match (self,phase) {
            (Self::S9|Self::S13,1)=>Some((0x101,27,true)),
            (Self::S0,1)=>Some((0x102,41,false)),
            (Self::S6,1)=>Some((0x104,57,false)),
            (Self::S0,2)=>Some((0x110,77,true)),
            (Self::S6,2)=>Some((0x107,93,true)),
            _=>None,
        }
    }
}

#[derive(Clone,Copy,Debug)]
pub struct NativeMotion {
    pub action: (u16,u16),
    pub phase:u8,
    pub packed:u16,
    pub sample:f32,
    pub end:f32,
    pub ended:bool,
    /// A terminal flag is meaningful for final motion phase only; an action
    /// change without this observation is not a fabricated completion receipt.
    pub final_clip:bool,
}

/// Observe only a live ordinary local quest hunter. Caller must already have
/// matched class98:19, a real non-guard hit, and exact original eligibility.
/// A phase0 request is not started. The drawn/weapon-specific branch is excluded.
/// This reads the native GU terminal flag and motion sample rather than a timeout.
pub fn observe(hunter: Hunter<'_>, expected: Ordinary) -> Option<NativeMotion> {
    let addr=hunter.actor_address();
    if !hunter.is_quest() || !unsafe{hunter.is_alive()} ||
        unsafe{action::weapon_drawn(addr)} ||
        unsafe{Hunter::local()}.map(|h|h.actor_address())!=Some(addr) ||
        hunter.current_action()!=expected.native() { return None; }
    let phase=unsafe{action::phase(addr)};
    let (packed,samples,final_clip)=expected.expected(phase)?;
    let chr=hunter.character();
    if chr.packed_motion()!=packed{return None;}
    let f=chr.motion_frame();
    // Native GU readback is finite and within an actual source-length envelope;
    // do not infer hit, acceptance or end from the clip length itself.
    if !f.frame.is_finite()||!f.end.is_finite()||f.frame<0.||f.end<=0.||
        f.end>f32::from(samples)||f.frame>f32::from(samples) {return None;}
    Some(NativeMotion{action:expected.native(),phase,packed,sample:f.frame,end:f.end,ended:f.ended,final_clip})
}
