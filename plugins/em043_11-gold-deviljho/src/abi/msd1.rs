//! Read-only native per-monster HP settlement; values come from a single GU commit.
use super::context::MonsterContext;
use crate::service;

pub const MAGIC:u32 = u32::from_le_bytes(*b"MSD1");
#[repr(C)]
#[derive(Default, Debug, Copy, Clone, Eq, PartialEq)]
pub struct Scope {
    pub actor:u32,
    /// Owner's nonzero attempt identity used by pending::Instance.
    pub quest:u32,
    /// Owner's nonzero admitted-spawn generation (pending::Instance.epoch).
    pub generation:u32,
    /// Actual GU quest/QDL number; independently verified by the provider.
    pub quest_id:u32,
    /// Owner's full-width admitted hunt/source epoch (never an HP/sample clock).
    pub attempt:u64,
}
#[repr(C)]
#[derive(Default, Debug, Copy, Clone, Eq, PartialEq)]
pub struct Event {
    pub scope:Scope,
    pub sequence:u64,
    pub part:u32,
    /// Signed, native, adjusted hit input to this unambiguously attributable write.
    pub admitted:i32,
    /// HP actually removed after GU's own damage clamps. Never a frame delta.
    pub applied:i32,
    /// Native HP after that strike (and max at the same point); not current at poll time.
    pub hp:u32,
    pub maximum:u32,
}
#[repr(C)]
pub struct Api {
    pub watch:extern "C" fn(&MonsterContext<'_>, &Scope)->bool,
    pub pop:extern "C" fn(&MonsterContext<'_>, &Scope, &mut Event)->bool,
    pub forget:extern "C" fn(&Scope)->bool,
    /// Number of unattributable, suppressed or lost commits since watch; not a hit count.
    pub gaps:extern "C" fn(&MonsterContext<'_>, &Scope, &mut u32)->bool,
}
pub fn get()->Option<&'static Api>{
    unsafe{service::find_on_game_thread(c"mhgu::MonsterSettledDamageV1",MAGIC)}
}

const _:()=assert!(core::mem::size_of::<Scope>()==24 && core::mem::size_of::<Event>()==56 && core::mem::size_of::<Api>()==16);
