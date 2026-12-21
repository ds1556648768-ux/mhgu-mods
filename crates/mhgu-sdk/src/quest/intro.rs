//! Opt-in quest introductions for custom quests. Use GU's rScheduler
//! and sEventCtrl transition. All paths are MT resource names without suffixes.
use core::ffi::CStr;

/// Replace an individual SRQR only on a preview matching this voice.
/// Unmatched actors retain their own GU bank.
#[repr(C)]
pub struct VoiceBank {
    pub original: &'static CStr,
    pub scene: &'static CStr,
}

#[repr(C)]
pub struct Intro {
    pub quest_id: u32,
    pub map: u8,
    pub area: u8,
    /// Destination rMotionList slot referenced by uPlayerActor.
    pub player_slot: u8,
    pub archive: &'static CStr,
    pub scheduler: &'static CStr,
    /// rMotionList for each uPlayerActor target 60 (IDs 0 through 3).
    pub player_motions: [&'static CStr; 4],
    /// Optional per-player MSS for GU's event motion bank 15. Preview
    /// actors use their hunter's sound banks and equipment selectors.
    pub player_sounds: Option<&'static [&'static CStr; 4]>,
    /// Scene-only alternatives for specific player voice banks (slot 1).
    pub voices: &'static [VoiceBank],
    /// Optional PEL with group 2 selectors for uPlayerActor.EffectUniqueID.
    pub player_effects: Option<&'static CStr>,
    /// Use the GU group departure and camp return for network hunts.
    pub multiplayer: bool,
    pub stream: &'static CStr,
    /// First type-10 request, followed by one per additional actor.
    pub cue: u16,
}
