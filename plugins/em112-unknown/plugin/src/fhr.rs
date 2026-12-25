//! GU 1.4 only. All callbacks synchronous on the game thread. No retained engine pointers.
#![allow(dead_code)]
use mhgu_sdk::service;
pub const NAME:&core::ffi::CStr=c"dongshu::FrontierHunterV1";
pub const MAGIC:u32=u32::from_le_bytes(*b"FHR1");
pub const INIT:u32=1;
pub const BEFORE:u32=2;
pub const AFTER:u32=3;
pub const CANDIDATE:u32=4;
pub const GUARD:u32=1;
pub const THROWN:u32=2;
pub const SKILL_WINDOW:u32=4;
pub const UNKNOWN:u32=u32::MAX;
#[repr(C)]
#[derive(Clone,Copy,Default)]
pub struct Event {
    pub phase:u32,pub hunter:u32,pub owner:u32,pub serial:u32,
    pub result:u32,pub flags:u32,pub group:u32,pub slot:u32,
    pub raw:u32,pub hde:u32,pub hts:u32,
    pub row:u32,pub generation:u32,pub effect:u32,pub input:u32,
}
pub type Listener=extern "C" fn(&Event);
#[repr(C)]
pub struct Api {
    pub subscribe:extern "C" fn(Listener),
    pub register:extern "C" fn(u32,u32,u32,u32)->bool,
    pub attach:extern "C" fn(u32,u32,&'static Status)->bool,
    pub clear:extern "C" fn(u32,u32,u32),
    pub clear_hunter:extern "C" fn(u32),
    pub accepted:extern "C" fn(u32,u32,u32),
    pub retire:extern "C" fn(u32),
    pub matches:extern "C" fn(u32,u32,u32,u32)->bool,
    pub dose:extern "C" fn(u32,u32,u32)->u32,
    pub reduce:extern "C" fn(u32,u32,u32,u32)->u32,
    pub candidate:extern "C" fn(&Event),
}
// Source player state provider. Returns the confirmed effective dose or UNKNOWN.
// Must never infer a source action ID from an unrelated GU slot.
#[repr(C)]
pub struct Status {
    pub settle:extern "C" fn(&Event,u32)->u32,
    pub applied:extern "C" fn(&Event,u32),
    // owner, GU hunter slot -> packed source action or UNKNOWN.
    pub action:extern "C" fn(u32,u32)->u32,
    pub clear:extern "C" fn(u32,u32),
}
pub fn api()->Option<&'static Api>{unsafe{service::find_on_game_thread(NAME,MAGIC)}}


// Optional extension in the SAME provider. The original FHR1 ABI stays unchanged.
pub const STATE_NAME:&core::ffi::CStr=c"dongshu::FrontierHunterStateV1";
pub const STATE_MAGIC:u32=u32::from_le_bytes(*b"FHS1");
pub const BODY:u32=1;
pub const GROUND:u32=2;
pub const PROJECTILE:u32=3;
pub const APPLIED:u32=5;
pub const RETAINED:u32=6;
pub const REJECTED:u32=7;

#[repr(C)]
#[derive(Clone,Copy,Default,PartialEq,Eq)]
pub struct Life {
    pub quest:u32, // monotone quest generation, not quest number
    pub actor:u32, // monotone hunter generation within quest, not player slot
    pub hunter:u32,
}
#[repr(C)]
#[derive(Clone,Copy,PartialEq,Eq)]
pub struct Rule {
    pub row:u32, pub source:u32, pub kind:u32, pub effect:u32, pub mask:u32,
}
#[repr(C)]
#[derive(Clone,Copy)]
pub struct Receipt {
    pub life:Life, pub rule:Rule, pub event:Event,
    pub hp_before:i16, pub hp_after:i16,
}
// Called synchronously after physical damage. Require confirmed eligibility,
// including any effect-specific immunity. No mutations or re-entry.
pub type Eligible=extern "C" fn(&Receipt)->bool;
pub type Report=extern "C" fn(&Receipt);
#[repr(C)]
pub struct StateApi {
    pub bind:extern "C" fn(u32,u32,&Rule,Eligible,Report)->bool,
    pub hit:extern "C" fn(&Life,u32,u32),
    pub active:extern "C" fn(&Life,u32)->bool,
    pub remove:extern "C" fn(&Life,u32)->bool,
    pub leave:extern "C" fn(&Life),
    pub end:extern "C" fn(u32),
}
pub fn states()->Option<&'static StateApi>{unsafe{service::find_on_game_thread(STATE_NAME,STATE_MAGIC)}}
pub fn settled_hit(life:Life,ctx:&mhgu_sdk::monster::context::MonsterContext<'_>,hit:&mhgu_sdk::monster::hit::HunterHit<'_>){
    if life.hunter==hit.hunter().actor_address(){
        if let Some(bus)=states(){(bus.hit)(&life,ctx.actor_address(),hit.hit_serial().into());}
    }
}


// One call per actor, before creating any attack object. An empty export is not a binding.
pub fn bind_states(quest:u32, owner:u32, rules:&[Rule], eligible:Eligible, report:Report)->bool {
    let Some(bus)=states() else{return false};
    !rules.is_empty() && rules.iter().all(|r|(bus.bind)(quest,owner,r,eligible,report))
}

// Optional lifecycle authority. Only the single quest host calls begin/born.
// Probe returns contemporaneous evidence, never a loadout approximation.
pub const LIFE_NAME:&core::ffi::CStr=c"dongshu::FrontierLifeV1";
pub const LIFE_MAGIC:u32=u32::from_le_bytes(*b"FHL1");
#[repr(C)]
#[derive(Clone,Copy,Default)]
pub struct Protection{
 pub life:Life,pub confirmed:u32,pub blocked:u32,pub slot_available:u32,
 pub resistance:i32,pub environment:u32,pub protection_owner:u32,
 pub effect_timer:u32,pub effect_stacks:u32,
}
pub type Probe=extern "C" fn(&Life,&Event,&Rule)->Protection;
pub type Review=extern "C" fn(&Receipt,&Protection)->bool;
pub type Verdict=extern "C" fn(&Receipt,&Protection);
#[repr(C)]
pub struct LifeApi{
 pub begin:extern "C" fn()->u32,
 pub born:extern "C" fn(u32,u32)->Life,
 pub current:extern "C" fn(u32,u32)->Life,
 pub bind:extern "C" fn(u32,u32,&Rule,Probe,Review,Verdict)->bool,
}
pub fn lifecycle()->Option<&'static LifeApi>{unsafe{service::find_on_game_thread(LIFE_NAME,LIFE_MAGIC)}}


// Per-life status updates. A callback observes native action values, never source IDs.
pub const CLOCK_NAME:&core::ffi::CStr=c"dongshu::FrontierHunterClockV1";
pub const CLOCK_MAGIC:u32=u32::from_le_bytes(*b"FHT1");
#[repr(C)]
pub struct HunterStep{
    pub life:Life,pub tick:u64,pub group:u16,pub slot:u16,
    pub area:u8,pub phase:u8,pub forced:u8,pub restrained:u8,
}
#[repr(C)]
#[derive(Clone,Copy,Default)]
pub struct HealthReceipt{
    pub life:Life,pub effect:u32,pub owner:u32,pub serial:u32,pub generation:u32,
    pub step:u32,pub before:i16,pub after:i16,pub native:u32,pub paid:u32,
}
pub type HunterListener=extern "C" fn(&HunterStep);
#[repr(C)]
#[derive(Clone,Copy,PartialEq,Eq)]
pub struct CureRoute{
    pub effect:u32,pub return_pc:u32,pub item:u16,pub group:u16,pub slot:u16,
}
#[repr(C)]
pub struct HunterClock{
    pub bind_cure:extern "C" fn(&Life,&CureRoute)->bool,
    pub bind:extern "C" fn(&Life,HunterListener)->bool,
    pub last:extern "C" fn(&Life,&mut HealthReceipt)->bool,
}
pub fn hunter_clock()->Option<&'static HunterClock>{unsafe{service::find_on_game_thread(CLOCK_NAME,CLOCK_MAGIC)}}
pub const BIND_NAME:&core::ffi::CStr=c"dongshu::FrontierCrystalBindingV1";
pub const BIND_MAGIC:u32=u32::from_le_bytes(*b"FCB1");
pub const CRYSTAL_KNOWN:u32=1;
pub const CRYSTAL_IMMUNE:u32=2;
pub const CRYSTAL_BLOCK:u32=4;
pub const CRYSTAL_SLOW:u32=8;
/// Explicit content opt-in for the current zero-resistance preview only.
/// This does not claim original protection is known. Real native hits,
/// guards, alive/scene checks and exclusive action ownership still apply.
pub const CRYSTAL_DEFER_FRONTIER_PROTECTION:u32=16;
#[repr(C)]
#[derive(Clone,Copy)]
pub struct CrystalSpec{
    pub enter:u32,pub escape:u32,pub timeout:u32,pub grace:u32,
    pub buttons:u16,pub gates:extern "C" fn(&Life)->u32,
}
#[repr(C)]
#[derive(Clone,Copy,Default)]
pub struct CrystalCompletion{pub life:Life,pub token:u32,pub action:u32,pub packed:u16}
#[repr(C)]
pub struct CrystalBinding{
    pub configure:extern "C" fn(&Life,&CrystalSpec)->bool,
    pub completed:extern "C" fn(&Life,&mut CrystalCompletion)->bool,
}
pub fn crystal_binding()->Option<&'static CrystalBinding>{unsafe{service::find_on_game_thread(BIND_NAME,BIND_MAGIC)}}

/// Only the verified original crystal pose bank. The content owner supplies
/// the live native input mask and opts into the desired protection policy.
pub const ORIGINAL_CRYSTAL_NAME:&core::ffi::CStr=c"dongshu::FrontierOriginalCrystalV1";
pub const ORIGINAL_CRYSTAL_MAGIC:u32=u32::from_le_bytes(*b"FCO1");
#[repr(C)]
pub struct OriginalCrystalBinding{
    pub configure:extern "C" fn(&Life,u16,u32,extern "C" fn(&Life)->u32)->bool,
    pub terminal_packed:extern "C" fn(&Life,bool)->u16,
}
pub fn original_crystal()->Option<&'static OriginalCrystalBinding>{
    unsafe{service::find_on_game_thread(ORIGINAL_CRYSTAL_NAME,ORIGINAL_CRYSTAL_MAGIC)}
}

// Content owner keeps this handle after item::when_ready, then binds per FHL1 life.
pub struct RegisteredCure(CureRoute);
impl RegisteredCure {
    pub fn register(def:&mhgu_sdk::item::ItemDefinition,route:CureRoute)->Result<Self,mhgu_sdk::item::Error>{
        use mhgu_sdk::item::{Error,ItemRegistry,is_valid_custom_item_id};
        if route.item!=def.data.id || !is_valid_custom_item_id(route.item) || route.effect==0 ||
            !def.data.eatable || !def.data.show_window || def.data.infinity || def.data.account ||
            def.data.appraise || !use_site(route.return_pc){return Err(Error::InvalidDefinition)}
        let registry=ItemRegistry::current().ok_or(Error::ServiceUnavailable)?;
        registry.register(def)?;
        if !registry.is_registered(route.item){return Err(Error::ServiceUnavailable)}
        Ok(Self(route))
    }
    pub fn bind(&self,l:&Life)->bool{
        hunter_clock().is_some_and(|clock|(clock.bind_cure)(l,&self.0))
    }
}
pub fn use_site(pc:u32)->bool{matches!(pc,0x2d38c4|0x2d3c38|0x2d44cc|0x2d4f80|0x2d65cc|
            0x2d67d4|0x2d8788|0x2d8800|0x2d8bbc|0x2d9364|0x2d964c|0x2d9d60|
            0x2dbce0|0x2dd438|0x2dd4a0|0x2de044)}
