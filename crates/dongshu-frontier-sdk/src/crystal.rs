//! Reusable Frontier crystal progression, driven only by an actual hunter-action owner.
use super::hunter as fhr;
use super::runtime::get;
pub const EFFECT: u32 = u32::from_le_bytes(*b"CRYS");
#[repr(C)]
pub struct Policy {
    pub effect: u32,
    pub hit_input: u32, // Applying hit parameter, never a duration.
    pub source_ticks: u32, // +3230 set by the acknowledged source entry.
    pub escape_threshold: u32, // Source progression, not number of raw button presses.
}
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Observation {
    pub life: fhr::Life,
    pub token: u32,
    pub phase: u32,
    pub action: u32, // Confirmed source equivalent, not a same-number GU action ID.
    pub evidence: u32,
    pub remaining: u32, // Owner's eligible source ticks, not guessed scene frames.
    pub progress: u32, // Owner-normalized applied source escape input.
    pub tie_action: u32, // Exact native priority if escape and expiry coincide; 0 unknown.
}

#[repr(C)]
pub struct Provider {
    // These callbacks sample confirmed effect-specific protection and then the
    // real settlement; neither is allowed to mutate an actor or re-enter FHR.
    pub probe: extern "C" fn(&fhr::Life, &fhr::Event, &fhr::Rule, &Policy) -> fhr::Protection,
    pub qualify: extern "C" fn(&fhr::Receipt, &fhr::Protection, &Policy) -> bool,
    // A nonzero token is issued only by the owner for that genuine submitted
    // transition. It is not arrival: observe confirms the applied restriction.
    pub enter: extern "C" fn(&fhr::Receipt, &Policy) -> u32,
    pub observe: extern "C" fn(&fhr::Life, u32) -> Observation,
    pub release: extern "C" fn(&fhr::Life, u32, u32) -> bool,
    // Idempotent even if the life ended: local owner validates the token and
    // must not touch freed actors or reverse unrelated statuses.
    pub clear: extern "C" fn(&fhr::Life, u32),
}

pub fn ready()->bool{get().is_some_and(|a|(a.ready)())}
pub fn probe(l:&fhr::Life,e:&fhr::Event,r:&fhr::Rule,p:&Policy)->fhr::Protection{
    get().map_or_else(Default::default,|a|(a.probe)(l,e,r,p))
}
pub fn review(r:&fhr::Receipt,s:&fhr::Protection,p:&Policy)->bool{
    get().is_some_and(|a|(a.review)(r,s,p))
}
pub extern "C" fn report(r:&fhr::Receipt,s:&fhr::Protection){if let Some(a)=get(){(a.report)(r,s)}}
pub fn clear(l:fhr::Life){if let Some(a)=get(){(a.clear)(l)}}
pub fn update(s:&fhr::HunterStep,p:&Policy,original:bool,complete:impl FnOnce(&fhr::CrystalCompletion)){
    let mut out=fhr::CrystalCompletion::default();
    if get().is_some_and(|a|(a.update)(s,p,original,&mut out)){complete(&out)}
}
