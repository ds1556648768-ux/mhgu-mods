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
// Direct FHL1 Probe callback for an active Zenith venom at a genuine FHT step.
// NOT emitted to generic listeners. Raw/HDE/HTS/result are zero (historical
// contact data must not be dereferenced). See the protection contract below.
pub const ZENITH_VENOM_TICK:u32=8;
pub const ZENITH_VENOM:u32=u32::from_le_bytes(*b"ZNTP");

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
/// For ZNTP only, confirmed means live proof of the specific Zenith source and
/// its real original tier: environment is an actual b'@', b'A', b'B' or b'C',
/// resistance 0 or 1 is the verified current enhanced poison resistance branch,
/// protection_owner is the actual status owner, and effect_timer is the actual
/// dedicated ward remaining (zero only when absence is confirmed).
/// BEFORE checks actual hit eligibility; ZENITH_VENOM_TICK reads current ward
/// and skill for the same life, without probing an expired attack object.
pub type Probe=extern "C" fn(&Life,&Event,&Rule)->Protection;
pub type Review=extern "C" fn(&Receipt,&Protection)->bool;
pub type Verdict=extern "C" fn(&Receipt,&Protection);
#[repr(C)]
pub struct NativeRules{
    pub bind:extern "C" fn(u32,u32,&Rule)->bool,
}
pub const NATIVE_RULE_NAME:&core::ffi::CStr=c"dongshu::FrontierNativeRulesV1";
pub const NATIVE_RULE_MAGIC:u32=u32::from_le_bytes(*b"FHN1");
pub fn native_rules()->Option<&'static NativeRules>{
    unsafe{service::find_on_game_thread(NATIVE_RULE_NAME,NATIVE_RULE_MAGIC)}
}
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
            0x2dbce0|0x2dd438|0x2dd4a0|0x2de044|0x2fb098)}


// Additional service on the existing FHR provider; no existing ABI is resized.
pub const EFFECT_NAME:&core::ffi::CStr=c"dongshu::FrontierHunterEffectV1";
pub const EFFECT_MAGIC:u32=u32::from_le_bytes(*b"FHE1");
pub const EFFECT_NATIVE_HIT:u32=1;
pub const EFFECT_SOURCE_CONTACT:u32=2;
pub const EFFECT_WARD_RECEIPT:u32=3;
pub const EFFECT_TICK:u32=4;
pub const EFFECT_NO_DRIVER:u32=0;
pub const EFFECT_REJECTED:u32=1;
pub const EFFECT_STARTED:u32=2;
pub const EFFECT_REFRESHED:u32=3;
pub const EFFECT_CLEARED:u32=4;

#[repr(C)]
#[derive(Clone,Copy,PartialEq,Eq)]
pub struct EffectRequest{
    pub life:Life,pub owner:u32,pub effect:u32,pub origin:u32,pub sequence:u32,
}
#[repr(C)]
#[derive(Clone,Copy)]
pub struct EffectFact{
    pub life:Life,pub phase:u32,pub event:Event,pub hp_before:i16,pub hp_after:i16,
}
impl EffectFact {
    /// Apply one effect synchronously in the native hit listener.
    pub fn apply(&self, effect: u32) -> u32 {
        if self.phase != EFFECT_NATIVE_HIT {
            return EFFECT_REJECTED;
        }
        effects().map_or(EFFECT_NO_DRIVER, |bus| (bus.request)(&self.request(effect)))
    }

    /// Valid only synchronously inside the native listener which received this fact.
    pub fn request(&self,effect:u32)->EffectRequest{
        EffectRequest{life:self.life,owner:self.event.owner,effect,
            origin:EFFECT_NATIVE_HIT,sequence:self.event.generation}
    }
}
/// Read-only live proof for the requested effect, not an apply callback. For a
/// non-HDE contact it must authenticate the event sequence against the actual
/// source contact producer; for a ward it must authenticate the actual award.
/// During EFFECT_TICK no historical engine fields or owner addresses may be dereferenced.
pub type EffectProbe=extern "C" fn(&EffectRequest,&EffectFact)->Protection;
pub type NativeEffectHit=extern "C" fn(&EffectFact);
#[repr(C)]
pub struct EffectApi{
    pub bind_source:extern "C" fn(u32,u32,EffectProbe,Option<NativeEffectHit>)->bool,
    pub track_hit:extern "C" fn(u32,u32,u32)->bool,
    pub request:extern "C" fn(&EffectRequest)->u32,
    pub bind_residual:extern "C" fn(&Life,&ResidualDriver)->bool,
    pub last_residual:extern "C" fn(&Life,&mut ResidualPlayback)->bool,
}
pub fn effects()->Option<&'static EffectApi>{unsafe{service::find_on_game_thread(EFFECT_NAME,EFFECT_MAGIC)}}



impl Life {
    /// Submit an outcome confirmed by the bound monster's probe. The host
    /// supplies a nonzero increasing sequence for each accepted event.
    pub fn apply_effect(&self, owner: u32, sequence: u32, effect: u32) -> u32 {
        let Some(bus) = effects() else { return EFFECT_NO_DRIVER };
        (bus.request)(&EffectRequest {
            life: *self, owner, sequence, effect, origin: EFFECT_SOURCE_CONTACT,
        })
    }

    pub fn effect_active(&self, effect: u32) -> bool {
        states().is_some_and(|bus| (bus.active)(self, effect))
    }

    /// Use after an actual cure or a scripted state reset.
    pub fn remove_effect(&self, effect: u32) -> bool {
        states().is_some_and(|bus| (bus.remove)(self, effect))
    }
}

// New submissions use monster-confirmed events and shared protection.
// FHE1 and its per-source probe remain available to existing callers.
pub const STATUS_APPLICATION_NAME:&core::ffi::CStr=c"dongshu::FrontierStatusApplicationV1";
pub const STATUS_APPLICATION_MAGIC:u32=u32::from_le_bytes(*b"FHA1");
pub const STATUS_PROTECTION_NAME:&core::ffi::CStr=c"dongshu::FrontierStatusProtectionV1";
pub const STATUS_PROTECTION_MAGIC:u32=u32::from_le_bytes(*b"FHP2");

#[repr(C)]
#[derive(Clone,Copy)]
pub struct StatusApplication {
    pub life:Life,pub owner:u32,pub sequence:u32,pub effect:u32,
    /// Source effect parameter, such as the original darkness duration or venom
    /// tier. Leave zero for effects whose shared rule has no source parameter.
    pub parameter:u32,
}
#[repr(C)]
pub struct StatusApplicationApi {
    pub apply:extern "C" fn(&StatusApplication)->u32,
}
#[repr(C)]
pub struct StatusProtectionApi {
    /// One shared game-thread provider reads live hunter protection for the
    /// requested effect. It does not supply monster contact or attack data.
    /// Unresolved resistance or original protection leaves confirmed at zero.
    pub read:extern "C" fn(&Life,u32)->Protection,
}
impl Life {
    /// Call once for an actual accepted source event and the same live target.
    /// The shared runtime reads protection and executes the effect.
    pub fn apply_confirmed_effect(&self,owner:u32,sequence:u32,effect:u32,parameter:u32)->u32{
        let Some(api)=(unsafe{service::find_on_game_thread::<StatusApplicationApi>(
            STATUS_APPLICATION_NAME,STATUS_APPLICATION_MAGIC)}) else{return EFFECT_NO_DRIVER};
        (api.apply)(&StatusApplication{life:*self,owner,sequence,effect,parameter})
    }
}

pub const ZENITH_CRYSTAL_PARALYSIS:u32=u32::from_le_bytes(*b"ZCPA");
pub const EFFECT_QUEUED:u32=5;
pub const RESIDUAL_INITIAL:u32=1;
pub const RESIDUAL_RELEASED:u32=2;
pub const RESIDUAL_STARTED:u32=1;
pub const RESIDUAL_FINISHED:u32=2;
pub const RESIDUAL_ABORTED:u32=3;
/// The host identifies the actual native initial state and its true release.
/// phase_valid confirms source_tick is the real shared source phase, not an
/// elapsed timer substituted for the original periodic opportunity.
#[repr(C)]
#[derive(Clone,Copy,Default)]
pub struct ResidualFact{
    pub life:Life,pub initial_token:u32,pub initial_phase:u32,
    pub eligible:u32,pub phase_valid:u32,pub source_tick:u32,
}
#[repr(C)]
#[derive(Clone,Copy)]
pub struct ResidualDriver{
    pub poll:extern "C" fn(&Life,u32)->ResidualFact,
    pub draw:extern "C" fn(&Life,u32,u32)->u32,
}
#[repr(C)]
#[derive(Clone,Copy,Default)]
pub struct ResidualPlayback{
    pub life:Life,pub source_tick:u32,pub phase:u32,pub packed:u16,
}



pub const BAD_POISON:u32=u32::from_le_bytes(*b"BRKP");
pub const FROSTBITE:u32=u32::from_le_bytes(*b"DURF");
/// FHA1 only. The content owner submits a confirmed Absolute Freeze contact
/// and uses parameter 0. A genuine FHP2 resistance is the learned 0–3 tier.
pub const ABSOLUTE_FREEZE:u32=u32::from_le_bytes(*b"ABFZ");

pub const ABSOLUTE_FREEZE_REKINDLE_NAME:&core::ffi::CStr=c"dongshu::FrontierAbsoluteFreezeRekindleV1";
pub const ABSOLUTE_FREEZE_REKINDLE_MAGIC:u32=u32::from_le_bytes(*b"FRK1");

#[repr(C)]
pub struct AbsoluteFreezeRekindleApi {
    /// Called just before an otherwise lethal ABFZ shatter on the game thread.
    /// Return true only after atomically consuming the real, eligible quest
    /// charge. Quest and equipped skill eligibility belong to the skill owner.
    /// The shared runtime restores the exact native effective HP cap.
    pub claim: extern "C" fn(&Receipt) -> bool,
}
pub fn absolute_freeze_rekindle()->Option<&'static AbsoluteFreezeRekindleApi>{
    unsafe { service::find_on_game_thread(ABSOLUTE_FREEZE_REKINDLE_NAME, ABSOLUTE_FREEZE_REKINDLE_MAGIC) }
}
pub const ENHANCED_BLAST:u32=u32::from_le_bytes(*b"EBLS");
pub const DARKNESS:u32=u32::from_le_bytes(*b"DARK");
/// For ZWTR, confirm a real Zenith water hit and the ordinary protection route.
/// resistance is the actual water resistance. environment must be WATER_STANDARD,
/// which also affirms that no unported special stamina-waiver route is needed.
pub const ZENITH_WATER:u32=u32::from_le_bytes(*b"ZWTR");
/// Ice XL. FHA1 takes parameter 0 after the host confirms a real source hit.
pub const ZENITH_ICE:u32=u32::from_le_bytes(*b"ZICE");
/// Thunder XL. FHA1 takes 0 for an actual qualifying XL hit.
pub const THUNDER_XL_HIT: u32 = 0;
/// A genuine lightning hit that can only continue an existing Thunder XL.
pub const THUNDER_FOLLOWUP_HIT: u32 = 1;
pub const ZENITH_THUNDER:u32=u32::from_le_bytes(*b"ZTHR");

/// MAGN uses FHA1 parameter 64 or 81 for the actual mark contact.
pub const MAGNETISM:u32=u32::from_le_bytes(*b"MAGN");
pub const MAGNETISM_RED_BLOOD_SOURCE:u16=4_398;
pub const MAGNETISM_RED_BLOOD:u16=20_000+MAGNETISM_RED_BLOOD_SOURCE;
pub const MAGNETIC_PULSE_NAME:&core::ffi::CStr=c"dongshu::FrontierMagneticPulseV1";
pub const MAGNETIC_PULSE_MAGIC:u32=u32::from_le_bytes(*b"FMP1");
pub const MAGNETIC_REPEL_BONUS:u16=1;

#[repr(C)]
#[derive(Clone,Copy)]
pub struct MagneticPulse {
    pub life:Life,
    pub owner:u32,
    /// Monotone sequence of confirmed magnetic pulse contacts for this owner.
    pub sequence:u32,
    pub selector:u16,
    /// Original confirmed source capability, valid only for selector 66.
    pub flags:u16,
    /// The two real world coordinates of the original collision anchor, in GU space.
    pub anchor:[f32;2],
}

#[repr(C)]
pub struct MagneticPulseApi {
    pub pulse:extern "C" fn(&MagneticPulse)->u32,
}

pub fn magnetic_pulse()->Option<&'static MagneticPulseApi>{
    unsafe { service::find_on_game_thread(MAGNETIC_PULSE_NAME,MAGNETIC_PULSE_MAGIC) }
}
pub const MAGNETIC_PULSE_3D_NAME: &core::ffi::CStr = c"dongshu::FrontierMagneticPulseV2";
pub const MAGNETIC_PULSE_3D_MAGIC: u32 = u32::from_le_bytes(*b"FMP2");

#[repr(C)]
pub struct MagneticPulse3d {
    pub contact: MagneticPulse,
    /// GU world height corresponding to the source area's Y=0 plane.
    pub source_plane_y: f32,
}

/// Report whether the live owner currently exposes the original eligible em099
/// field phase, including variant, rage and source action exclusions.
pub type MagneticFieldPhase = extern "C" fn(owner: u32) -> bool;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct MagneticSource {
    pub life: Life,
    pub owner: u32,
    pub source_family: u16,
    pub field_phase: Option<MagneticFieldPhase>,
}

#[repr(C)]
pub struct MagneticPulse3dApi {
    pub pulse: extern "C" fn(&MagneticPulse3d) -> u32,
    pub source: extern "C" fn(&MagneticSource) -> bool,
}

pub fn magnetic_pulse_3d() -> Option<&'static MagneticPulse3dApi> {
    unsafe { service::find_on_game_thread(MAGNETIC_PULSE_3D_NAME, MAGNETIC_PULSE_3D_MAGIC) }
}

pub const MAGNETIC_MAP_NAME: &core::ffi::CStr = c"dongshu::FrontierMagneticMapAppearanceV1";
pub const MAGNETIC_MAP_MAGIC: u32 = u32::from_le_bytes(*b"FMC1");

#[repr(C)]
#[derive(Clone, Copy)]
pub struct MagneticMapAppearance {
    pub life: Life,
    pub source_stage: u16,
    pub source_room: u16,
    /// Confirmed original material class. Nonzero only on original stage 64/65.
    pub source_material: u8,
    /// Original room palette 26 nighttime variant. One only when confirmed.
    pub alt_lighting: u8,
}

pub fn magnetic_map_appearance() -> Option<&'static extern "C" fn(&MagneticMapAppearance) -> bool> {
    unsafe { service::find_on_game_thread(MAGNETIC_MAP_NAME, MAGNETIC_MAP_MAGIC) }
}

pub const WATER_STANDARD:u32=1;
pub const EFFECT_RETAINED:u32=6;

// Presentation backend for the two original 999:1/2 layers. The renderer
// must have both original meshes/texture and an actual game viewport sink.
// This is NOT a monster-specific driver or a substitute full black rectangle.
pub const DARK_PRESENT_NAME:&core::ffi::CStr=c"dongshu::FrontierDarkPresentationV1";
pub const DARK_PRESENT_MAGIC:u32=u32::from_le_bytes(*b"FDP1");
pub const DARK_BEGIN:u32=1;
pub const DARK_FRAME:u32=2;
pub const DARK_END:u32=3;
#[repr(C)]
pub struct DarkFrame{
    pub phase:u32,
    pub remaining:u32,
    pub black_alpha:u8,
    pub white_alpha:u8,
}
#[repr(C)]
pub struct DarkPresentation{
    pub present:extern "C" fn(&Life,&DarkFrame)->bool,
}


// True controller phase, principally for original monster follow-up eligibility.
pub const HEAVY_SLEEP:u32=u32::from_le_bytes(*b"ZSLP");
pub const HEAVY_SLEEP_NAME:&core::ffi::CStr=c"dongshu::FrontierHeavySleepV1";
pub const HEAVY_SLEEP_MAGIC:u32=u32::from_le_bytes(*b"FSL1");
pub const HEAVY_SLEEP_DOZE:u32=1;
pub const HEAVY_SLEEP_ASLEEP:u32=2;
pub const HEAVY_SLEEP_WAKING:u32=3;
#[repr(C)]
#[derive(Clone,Copy,Default)]
pub struct HeavySleepView{pub life:Life,pub phase:u32,pub remaining:u16,pub packed:u16}
#[repr(C)]
pub struct HeavySleepState{pub view:extern "C" fn(&Life,&mut HeavySleepView)->bool}
pub fn heavy_sleep_state()->Option<&'static HeavySleepState>{
    unsafe{service::find_on_game_thread(HEAVY_SLEEP_NAME,HEAVY_SLEEP_MAGIC)}
}


// Optional class2 observation. A resident GU provider must read the actual
// ticket selected by the native pending lookup, not an overlap or spawn ACK.
// No monster hook or public caller may submit a finished damage receipt.
pub const WORLD_PENDING_NAME:&core::ffi::CStr=c"mhgu::WorldHunterPendingV1";
pub const WORLD_PENDING_MAGIC:u32=u32::from_le_bytes(*b"WHP1");
pub const WORLD_OUTCOME:&core::ffi::CStr=c"dongshu::FrontierWorldSettlementV1";
pub const WORLD_OUTCOME_MAGIC:u32=u32::from_le_bytes(*b"FWS1");
pub const WORLD_DAMAGE:u8=1;
pub const WORLD_GUARD:u8=2;
pub const WORLD_EVADE:u8=3;
pub const WORLD_NON_DAMAGE:u8=4;
pub const WORLD_REJECTED:u8=5;
#[repr(C)]
#[derive(Clone,Copy,Default,PartialEq,Eq)]
pub struct WorldTicket {
    pub life:Life,
    pub owner:u32,pub owner_epoch:u32,
    pub class:u8,pub source:u8,pub pending_slot:u8,pub area:u8,
    pub serial:u16,pub source_family:u16,pub source_row:u16,pub hts_group:u16,
    pub shell:u64,pub attack_epoch:u64,pub pending_epoch:u64,
}
#[repr(C)]
#[derive(Clone,Copy,Default)]
pub struct WorldResult {
    pub ticket:WorldTicket,
    pub outcome:u8,
    // Positive only when the engine really accepted a non-damaging effect.
    // No damage, zero power, invulnerability or a miss does not prove it.
    pub non_damage_reason:u16,
}
#[repr(C)]
pub struct WorldPendingProvider {
    pub capture:extern "C" fn(&Life,u8,u16,&mut WorldTicket)->bool,
    pub conclude:extern "C" fn(&WorldTicket,u32,&mut WorldResult)->bool,
}
#[repr(C)]
#[derive(Clone,Copy,Default,PartialEq,Eq)]
pub struct WorldSourceRule {
    pub quest:u32,pub owner:u32,pub owner_epoch:u32,
    pub family:u16,pub row:u16,pub hts_group:u16,
    pub non_damage_reason:u16,
    // Zero = receipt only. ELZF is the separately proven em166 rule.
    pub effect:u32,pub mask:u32,pub source_parameter:u32,
}
#[repr(C)]
#[derive(Clone,Copy)]
pub struct WorldReceipt {
    pub result:WorldResult,
    pub hp_before:i16,pub hp_after:i16,
    pub native_result:u32,
}
pub type WorldObserve=extern "C" fn(&WorldReceipt);
#[repr(C)]
pub struct WorldSettlementApi {
    pub bind:extern "C" fn(&WorldSourceRule,Option<WorldObserve>)->bool,
}
pub fn world_settlement()->Option<&'static WorldSettlementApi>{
    unsafe{service::find_on_game_thread(WORLD_OUTCOME,WORLD_OUTCOME_MAGIC)}
}

/// World rule registration can succeed before the native pending provider
/// loads. Query both services on the game thread before using world receipts.
pub fn world_settlement_ready() -> bool {
    world_settlement().is_some() && world_pending_provider().is_some()
}

pub(crate) fn world_pending_provider() -> Option<&'static WorldPendingProvider> {
    unsafe { service::find_on_game_thread(WORLD_PENDING_NAME, WORLD_PENDING_MAGIC) }
}

pub const ELZ_FREEZE:u32=u32::from_le_bytes(*b"ELZF");
pub const ELZ_FREEZE_SOURCE_MASK:u32=0x0080_0000;
pub const FREEZE_QUAL_NAME:&core::ffi::CStr=c"dongshu::FrontierFreezeQualificationV1";
pub const FREEZE_QUAL_MAGIC:u32=u32::from_le_bytes(*b"FFQ1");
// For FHE1 ELZ_FREEZE, the source probe sets Protection.environment to this
// value after confirming the original ground route and protection eligibility.
pub const FREEZE_GROUND:u8=1;
pub const FREEZE_AIR:u8=2;
#[repr(C)]
#[derive(Clone,Copy,Default)]
pub struct FreezePermit {
    pub life:Life,
    pub confirmed:u8,pub blocked:u8,pub slot_available:u8,pub route:u8,
}
#[repr(C)]
pub struct FreezeQualification {
    pub before:extern "C" fn(&WorldTicket,&WorldSourceRule)->FreezePermit,
    pub review:extern "C" fn(&WorldReceipt,&WorldSourceRule,&FreezePermit)->bool,
    // Actual original-eligible input edges for this hunter and source step.
    // None/unknown is reported as zero. No input mutation or wall clock.
    pub qualified_inputs:extern "C" fn(&Life,u64)->u8,
}
pub const FREEZE_VIEW_NAME:&core::ffi::CStr=c"dongshu::FrontierFreezeViewV1";
pub const FREEZE_VIEW_MAGIC:u32=u32::from_le_bytes(*b"FFV1");
pub const FREEZE_ACTIVE:u32=1;
pub const FREEZE_RECOVERING:u32=2;
pub const FREEZE_FINISHED:u32=3;
pub const FREEZE_INTERRUPTED:u32=4;
#[repr(C)]
#[derive(Clone,Copy,Default)]
pub struct FreezeView {
    pub life:Life,pub owner:u32,pub owner_epoch:u32,
    // World observation provenance. All four world fields (including
    // owner_epoch) are zero for FHE1 direct applications.
    pub shell:u64,pub attack_epoch:u64,pub pending_epoch:u64,
    pub phase:u32,pub remaining:u16,pub packed:u16,
}
#[repr(C)]
pub struct FreezeApi{pub view:extern "C" fn(&Life,&mut FreezeView)->bool}
pub fn freeze_view()->Option<&'static FreezeApi>{
    unsafe{service::find_on_game_thread(FREEZE_VIEW_NAME,FREEZE_VIEW_MAGIC)}
}


// Read-only live GU facts to inform FFQ1's original protection decision.
// A snapshot is not an impact receipt or a confirmed resistance/protection.
pub const FREEZE_NATIVE_FACTS_NAME:&core::ffi::CStr=c"dongshu::FrontierFreezeNativeFactsV1";
pub const FREEZE_NATIVE_FACTS_MAGIC:u32=u32::from_le_bytes(*b"FFN1");
pub const FFN_AIRBORNE:u8=1;
pub const FFN_FORCED:u8=2;
pub const FFN_RESTRAINED:u8=4;
pub const FFN_COMMANDS:u8=8;
pub const FFN_ITEM_SELECTOR:u8=16;
pub const FFN_FLOOR_VALID:u8=32;
#[repr(C)]
#[derive(Clone,Copy,Default)]
pub struct FreezeNativeFacts{
    pub life:Life,
    pub native_group:u16,pub native_slot:u16,pub packed:u16,
    pub area:u8,pub flags:u8,
    pub source_tick:u64,
    pub evade_left:f32,
    // Nonzero only while this shared controller owns the actual clip.
    pub freeze_phase:u32,
}
#[repr(C)]
pub struct FreezeNativeFactsApi{
    pub view:extern "C" fn(&Life,&mut FreezeNativeFacts)->bool,
}
pub fn freeze_native_facts()->Option<&'static FreezeNativeFactsApi>{
    unsafe{service::find_on_game_thread(FREEZE_NATIVE_FACTS_NAME,FREEZE_NATIVE_FACTS_MAGIC)}
}


/// For ZFIR, confirmed proves the real Zenith fire contact and original
/// eligibility. Resistance is live fire resistance. FIRE_ZENITH identifies
/// the original 816AEDCC Zenith branch of the elemental slot.
pub const ZENITH_FIRE:u32=u32::from_le_bytes(*b"ZFIR");
pub const FIRE_ZENITH:u32=1;

pub const FIRE_HEALTH_NAME:&core::ffi::CStr=c"dongshu::FrontierFireHealthV1";
pub const FIRE_HEALTH_MAGIC:u32=u32::from_le_bytes(*b"FFH1");

#[repr(C)]
#[derive(Clone,Copy,Default)]
pub struct FireFrame {
    pub phase:u16,          // Hunt-global source phase, including real wraps/resets.
    pub action_lock:u16,    // Source equivalent of hunter +1262. Zero permits processing.
    pub strength:u8,        // Active source quest's raw strength byte, not GU difficulty.
    pub em166_qualified:u8, // 1 only for the active primary em166 meeting 810F00B2/DC.
}

/// The shared quest host supplies the mapped source sample for the specified
/// FHT1 tick on the managed Life. Return false if its global phase, strength,
/// or action gate is unavailable. This is a read-only game-thread callback.
pub type FireFrameSource=extern "C" fn(&Life,u64,&mut FireFrame)->bool;

#[repr(C)]
pub struct FireHealthApi {
    pub bind:extern "C" fn(&Life,FireFrameSource)->bool,
}
pub fn fire_health()->Option<&'static FireHealthApi>{
    unsafe{service::find_on_game_thread(FIRE_HEALTH_NAME,FIRE_HEALTH_MAGIC)}
}

/// For ZDRG, confirm the real qualifying Zenith dragon route. The probe
/// supplies live dragon resistance and the original slot and protection gates.
pub const ZENITH_DRAGON: u32 = u32::from_le_bytes(*b"ZDRG");
pub const DRAGON_QUALIFIED: u32 = 1;

pub const DRAGON_RECOVERY_NAME: &core::ffi::CStr = c"dongshu::FrontierDragonRecoveryV1";
pub const DRAGON_RECOVERY_MAGIC: u32 = u32::from_le_bytes(*b"FDR1");
pub const DRAGON_SPECIAL_READY: u32 = 1;
pub const DRAGON_SPECIAL_PLAY: u32 = 2;
pub const DRAGON_SPECIAL_BLOCKED: u32 = 1;
pub const DRAGON_SPECIAL_HP_OK: u32 = 2;
pub const DRAGON_SPECIAL_PLAYED: u32 = 4;

/// The shared action owner checks readiness without mutation, and starts the
/// two actual supplied source motion layers in PLAY. Both phases are synchronous.
pub type DragonSpecialPlayback = extern "C" fn(&Life, u32, u16, u16) -> bool;

#[repr(C)]
pub struct DragonRecoveryApi {
    /// Register once per life after wiring the real original-mapped recovery
    /// boundaries. Supply playback only when the real special motion is available.
    pub bind: extern "C" fn(&Life, Option<DragonSpecialPlayback>) -> bool,
    /// Call before an original-mapped positive HP write. Respect a true result
    /// by skipping that write. Original recovery bypass paths keep their behavior.
    pub blocks_recovery: extern "C" fn(&Life, i32) -> bool,
    /// Separate 816AFA06 item predicate, taking a verified original item ID.
    pub special_item: extern "C" fn(&Life, u16) -> bool,
    /// Call once, on the game thread, in the actual source-equivalent 816AF988
    /// settlement. The monotone attempt serial belongs to this life and host.
    /// Returns zero when inactive, otherwise BLOCKED with actual HP/PLAY bits.
    pub commit_special: extern "C" fn(&Life, u32) -> u32,
}

pub fn dragon_recovery() -> Option<&'static DragonRecoveryApi> {
    unsafe { service::find_on_game_thread(DRAGON_RECOVERY_NAME, DRAGON_RECOVERY_MAGIC) }
}

/// Bind an actual live monster-owned MWS1 handle to a previously registered FWS1 rule.
/// The native slot's class, owner, area, serial and HTS group are independently verified.
pub const WORLD_SHELL_BIND:&core::ffi::CStr=c"dongshu::FrontierWorldShellBindingV1";
pub const WORLD_SHELL_MAGIC:u32=u32::from_le_bytes(*b"WSB1");
#[repr(C)]pub struct WorldShellBindingApi {pub bind:extern "C" fn(&WorldSourceRule,u32)->bool,pub unbind:extern "C" fn(u32,u32)}
pub fn world_shell_binding()->Option<&'static WorldShellBindingApi>{unsafe{service::find_on_game_thread(WORLD_SHELL_BIND,WORLD_SHELL_MAGIC)}}

/// Synchronous optional FWS1 action evidence, not a request or proof of a later clip start.
#[repr(C)]#[derive(Clone,Copy,Default)]pub struct WorldAction {pub group:u16,pub slot:u16,pub motion:u16,pub phase:u8,pub waiting:u8}
#[repr(C)]#[derive(Clone,Copy,Default)]pub struct WorldActionReceipt {pub ticket:WorldTicket,pub before:WorldAction,pub after:WorldAction,pub recoil_count:u32,pub recoil_kind:u32,pub recoil_yaw:u32,pub recoil_result:u32,pub incoming_yaw:u16,pub hunter_yaw:u16,pub airborne:u32}
pub const WORLD_ACTION_NAME:&core::ffi::CStr=c"dongshu::FrontierWorldActionReceiptV1";
pub const WORLD_ACTION_MAGIC:u32=u32::from_le_bytes(*b"WSA1");
#[repr(C)]pub struct WorldActionApi {pub view:extern "C" fn(&WorldTicket,&mut WorldActionReceipt)->bool}
pub fn world_action_receipt()->Option<&'static WorldActionApi>{unsafe{service::find_on_game_thread(WORLD_ACTION_NAME,WORLD_ACTION_MAGIC)}}

/// Read only the single authoritative FHL1 managed hunter. This does not
/// begin or respawn a life and is intentionally absent until the quest host does.
pub const WORLD_LIFE_NAME:&core::ffi::CStr=c"dongshu::FrontierWorldLifeV1";
pub const WORLD_LIFE_MAGIC:u32=u32::from_le_bytes(*b"WLC1");
#[repr(C)]pub struct WorldLifeApi {pub current:extern "C" fn(u32)->Life}
pub fn world_life()->Option<&'static WorldLifeApi>{unsafe{service::find_on_game_thread(WORLD_LIFE_NAME,WORLD_LIFE_MAGIC)}}

/// Opt one real custom quest number into shared FHL1 host; no monster-specific
/// begin/born/end calls. Unknown or loading scenes preserve current life.
pub const WORLD_LIFECYCLE_NAME:&core::ffi::CStr=c"dongshu::FrontierWorldLifecycleV1";
pub const WORLD_LIFECYCLE_MAGIC:u32=u32::from_le_bytes(*b"WLM1");
#[repr(C)]pub struct WorldLifecycleApi {pub register:extern "C" fn(u32)->bool,pub observe:extern "C" fn()}
pub fn world_lifecycle_host()->Option<&'static WorldLifecycleApi>{unsafe{service::find_on_game_thread(WORLD_LIFECYCLE_NAME,WORLD_LIFECYCLE_MAGIC)}}

/// Exact native high-roar (GU pending reaction43), ordinary grounded route.
/// Further zero-damage mechanisms require separately proven native acceptance.
pub const WORLD_REASON_HIGH_ROAR:u16=43;
pub const WORLD_REASON_HEAVY_TREMOR:u16=46;
pub const WORLD_NON_DAMAGE_NAME:&core::ffi::CStr=c"dongshu::FrontierWorldNonDamageV1";
pub const WORLD_NON_DAMAGE_MAGIC:u32=u32::from_le_bytes(*b"WNR1");
#[repr(C)]pub struct WorldNonDamageApi {pub supports:extern "C" fn(u16)->bool}
pub fn world_non_damage()->Option<&'static WorldNonDamageApi>{unsafe{service::find_on_game_thread(WORLD_NON_DAMAGE_NAME,WORLD_NON_DAMAGE_MAGIC)}}

// Existing resident WCP1 describe, read-only consumer. Listener registration
// remains owned by the one FHR provider; do not subscribe here.
#[repr(C)]#[derive(Clone,Copy,Default,PartialEq,Eq)]
pub struct NativeWorldSource{pub owner:u32,pub id:u32,pub shell:u32,pub group:u16,pub serial:u16,pub area:u8}
const _:()=assert!(core::mem::size_of::<NativeWorldSource>()==20);
#[repr(C)]pub struct NativeWorldCommit{_listen:usize,pub describe:extern "C" fn(u32,u32,&mut NativeWorldSource)->bool}
pub fn native_world_commit()->Option<&'static NativeWorldCommit>{unsafe{service::find_on_game_thread(c"mhgu::WorldContactCommitV1",u32::from_le_bytes(*b"WCP1"))}}
#[repr(C)]pub struct WorldLocalReceiverApi{pub ready:extern "C" fn()->bool,pub bind:extern "C" fn(&WorldSourceRule,u32,u16)->bool}
pub fn world_local_receiver()->Option<&'static WorldLocalReceiverApi>{unsafe{service::find_on_game_thread(c"dongshu::FrontierWorldLocalReceiverV1",u32::from_le_bytes(*b"WLR1"))}}
