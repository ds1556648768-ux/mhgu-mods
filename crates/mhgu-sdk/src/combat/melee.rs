//! GU blade contacts, independent strikes, and the deflection / impact services.
use crate::{
    combat::{
        collision::{HitShape, hurt::MonsterSpawn},
        hitstop,
    },
    memory::{Field, Object},
    service,
};

/// Offsets from the GU hunter to the primary and secondary blade contacts.
pub const BLADE_CONTACT_OFFSETS: [u32; 2] = [12320, 12504];

const FULL_HITSTOP: u32 = 10156;
const SLOW_HITSTOP: u32 = 10160;

#[repr(u8)]
#[derive(Clone, Copy)]
pub enum DamageKind {
    Slash = 2,
    Impact = 1,
}

/// Base percentages passed to GU before the hunter's active status modifiers.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct HitzoneWeights {
    pub cut: u8,
    pub blunt: u8,
}

/// The style action that submitted a blade contact, or a separately owned world contact.
#[repr(C)]
#[derive(Clone, Copy)]
pub enum StrikeSource {
    Action(u8),
    World,
}

/// Select physical hitzone weights independently of the part-break flags.
/// Keep this a pure lookup. GU can query the same contact several times.
pub type StrikeWeights = extern "C" fn(StrikeSource, DamageKind) -> HitzoneWeights;

const WEIGHTS: service::Endpoint<StrikeWeightsService> =
    service::Endpoint::new(c"mhgu::StrikeWeightsV1", *b"SWG1");

#[doc(hidden)]
#[repr(C)]
pub struct StrikeWeightsService(pub extern "C" fn(u32, StrikeWeights) -> bool);

/// Opt a style's Attack and Strike submissions into per-contact weights.
/// The legacy interface requires a separate world power lookup.
#[deprecated(note = "use combat::hit::HitHooks::weights")]
pub fn bind_strike_weights(id: u32, rule: StrikeWeights) -> bool {
    unsafe { WEIGHTS.find_on_game_thread() }.is_some_and(|api| (api.0)(id, rule))
}

/// # Safety
/// Publish once at registry initialization on GU's game thread.
#[doc(hidden)]
pub unsafe fn publish_strike_weights(api: &'static StrikeWeightsService) -> bool {
    unsafe { WEIGHTS.publish(api) }
}

/// Authored motion power and the bonus percentage captured when the strike starts.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct StrikePower {
    pub motion: u16,
    pub bonus: u8,
}

impl StrikePower {
    /// Truncate motion power after applying affinity, then apply the bonus.
    pub fn adjusted(self, affinity: f32) -> u16 {
        let power = (f32::from(self.motion) * affinity) as u16;
        let percent = 100 + u32::from(self.bonus);
        (u32::from(power) * percent / 100).min(u16::MAX.into()) as u16
    }
}

/// Optional reaction requested during GU's monster damage settlement.
#[repr(u8)]
#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum MonsterReaction {
    #[default]
    Native,
    /// Topple a living ground monster when its stronger native reactions permit.
    Topple,
}

/// A melee strike authored for an independent weapon.
#[repr(C)]
pub struct Strike {
    pub delay: f32,
    pub duration: f32,
    pub power: StrikePower,
    pub damage: DamageKind,
    pub stun: u8,
    pub hitstop: u8,
    /// Let the registered style's deflection rule classify the first contact.
    pub deflectable: bool,
    pub reaction: MonsterReaction,
}

impl Strike {
    /// Submit a compound shape through GU's hit constructor.
    /// The game-thread service validates the hunter identity and current weapon action.
    #[deprecated(note = "use combat::hit::HitPolicy::strike")]
    pub fn submit(&self, actor: u32, shape: &HitShape) -> bool {
        self.submit_contact(actor, shape, false)
    }

    /// Submit a sphere with this style's registered target selection rule.
    /// A repeated peer packet for the active action preserves this contact's hit ID and lifetime.
    #[deprecated(note = "use combat::hit::HitPolicy::targeted and strike")]
    pub fn submit_targeted(&self, actor: u32, shape: &HitShape) -> bool {
        self.submit_contact(actor, shape, true)
    }

    fn submit_contact(&self, actor: u32, shape: &HitShape, targeted: bool) -> bool {
        unsafe { STRIKE_SERVICE.find_on_game_thread() }
            .is_some_and(|api| unsafe { (api.submit)(actor, self, shape.as_raw(), targeted) != 0 })
    }

    /// Basic GU HDP row shared by the blade and independent world constructors.
    #[doc(hidden)]
    pub fn hdp(&self) -> [u32; 14] {
        let mut row = [0; 14];
        row[0] = 1 << 16;
        row[1] = u32::from(self.power.adjusted(1.));
        row[2] = 1 | (30 << 16);
        row[3] = self.damage as u32;
        row[4] = 2;
        row[8] = (255 << 24) | (u32::from(self.stun.min(127)) << 16);
        row[9] = 255 | (u32::from(hitstop::native_factor(self.hitstop)) << 8);
        row[10] = 1f32.to_bits();
        row[11] = 1f32.to_bits();
        row[12] = row[1];
        row
    }
}

const STRIKE_SERVICE: service::Endpoint<StrikeService> =
    service::Endpoint::new(c"mhgu::IndependentMelee", *b"IMEL");

/// Called for a player or simulated hunter's registered strike during native monster damage calculation.
/// `power` contains the authored motion power and its per-strike bonus.
/// `affinity` is GU's resolved damage multiplier (1.0 for a noncritical hit).
/// `target` identifies a living monster in this hunter's area when available.
pub type StrikeContact =
    extern "C" fn(actor: u32, power: StrikePower, affinity: f32, target: Option<&MonsterSpawn>);

/// Select how a targeted sphere intersects this candidate monster.
#[repr(C)]
pub enum TargetContact {
    Reject,
    /// Move the sphere to an eligible hurt volume and use GU's part selection.
    AnyPart,
    /// Move the sphere to a specific GU hurt row and test only that row.
    Row(u8),
}

pub type StrikeTarget = extern "C" fn(actor: u32, target: &MonsterSpawn) -> TargetContact;

/// Observe both local and peer contacts on this monster's simulation owner.
/// The style must belong to the attacker. The local hunter may use any weapon.
#[repr(C)]
pub struct MonsterStrikes {
    /// Called when GU initializes the local quest hunter, before combat.
    pub begin_hunt: extern "C" fn(),
    /// Called in native damage calculation for a living, locally owned monster.
    pub contact:
        extern "C" fn(actor: u32, target: &MonsterSpawn, power: StrikePower, affinity: f32),
}

/// Look up a live world contact in the style's own stable contact storage.
/// The contact address is an identity. Copy its authored power to `power`
/// only if the contact belongs to this hunter and is still active.
pub type WorldStrikePower =
    extern "C" fn(actor: u32, contact: u32, power: &mut StrikePower) -> bool;

#[doc(hidden)]
#[repr(C)]
pub struct StrikeService {
    pub submit: unsafe extern "C" fn(u32, *const Strike, u32, bool) -> u32,
    pub bind: extern "C" fn(u32, StrikeContact) -> bool,
    pub bind_world: extern "C" fn(u32, WorldStrikePower) -> bool,
    pub bind_monster: extern "C" fn(u32, &'static MonsterStrikes) -> bool,
    pub bind_target: extern "C" fn(u32, StrikeTarget) -> bool,
}

/// Set the target selection rule used only by this style's targeted spheres.
#[deprecated(note = "use combat::hit::HitHooks::target")]
pub fn bind_strike_target(id: u32, select: StrikeTarget) -> bool {
    unsafe { STRIKE_SERVICE.find_on_game_thread() }.is_some_and(|api| (api.bind_target)(id, select))
}

/// Observe monster contacts from this style's independent strikes.
#[deprecated(note = "use combat::hit::HitHooks::on_strike")]
pub fn bind_strike_contact(id: u32, callback: StrikeContact) -> bool {
    unsafe { STRIKE_SERVICE.find_on_game_thread() }.is_some_and(|api| (api.bind)(id, callback))
}

/// Observe an independently registered weapon's hits on GU-owned monsters.
#[deprecated(note = "use combat::hit::HitHooks::begin_hunt and on_monster")]
pub fn bind_monster_strikes(id: u32, observer: &'static MonsterStrikes) -> bool {
    unsafe { STRIKE_SERVICE.find_on_game_thread() }
        .is_some_and(|api| (api.bind_monster)(id, observer))
}

/// Include independently timed world hits in this style's local strike notifications.
#[deprecated(note = "use combat::hit::HitPolicy::world or world_strike")]
pub fn bind_world_strike_power(id: u32, lookup: WorldStrikePower) -> bool {
    unsafe { STRIKE_SERVICE.find_on_game_thread() }.is_some_and(|api| (api.bind_world)(id, lookup))
}

/// # Safety
/// Publish once at registry initialization on GU's game thread.
#[doc(hidden)]
pub unsafe fn publish_strike(api: &'static StrikeService) -> bool {
    unsafe { STRIKE_SERVICE.publish(api) }
}

/// Whether GU's full-stop or slow-hit timer is active (`29BEF4`).
///
/// # Safety
/// The actor must be a live GU hunter on the game thread.
pub unsafe fn hitstop_active(actor: u32) -> bool {
    unsafe {
        ((actor + FULL_HITSTOP) as *const f32).read() > 0.
            || ((actor + SLOW_HITSTOP) as *const f32).read() > 0.
    }
}

/// Add GU scene frames to the full-stop clock and return its remaining time.
///
/// # Safety
/// The actor must be the live controlled hunter on the game thread.
pub unsafe fn extend_full_hitstop(actor: u32, frames: f32) -> f32 {
    let timer = (actor + FULL_HITSTOP) as *mut f32;
    unsafe {
        let remaining = timer.read().max(0.) + frames;
        timer.write(remaining);
        remaining
    }
}

/// Reset GU's full-stop and slow-hit timers on an accepted recoil transition.
///
/// # Safety
/// The actor must be the live controlled hunter on the game thread.
pub unsafe fn clear_hitstop(actor: u32) {
    unsafe {
        ((actor + FULL_HITSTOP) as *mut f32).write(0.);
        ((actor + SLOW_HITSTOP) as *mut f32).write(0.);
    }
}

const DEFLECTION_SERVICE: service::Endpoint<DeflectionService> =
    service::Endpoint::new(c"mhgu::BladeDeflectionV1", *b"BDF1");

#[doc(hidden)]
#[repr(C)]
pub struct DeflectionService(pub unsafe extern "C" fn(u32) -> bool);

/// # Safety
/// Publish only at registry initialization on GU's game thread.
pub unsafe fn publish_deflection(api: &'static DeflectionService) -> bool {
    unsafe { DEFLECTION_SERVICE.publish(api) }
}

/// Consume the first hard contact of an opted-in style strike.
///
/// # Safety
/// The actor must be the live controlled hunter during its style controller tick.
#[deprecated(note = "use combat::hit::take_deflection")]
pub unsafe fn take_deflection(actor: u32) -> bool {
    use core::sync::atomic::{AtomicPtr, Ordering};
    // Published service descriptors remain live until process exit.
    static API: AtomicPtr<DeflectionService> = AtomicPtr::new(core::ptr::null_mut());
    let api = match unsafe { API.load(Ordering::Acquire).as_ref() } {
        Some(api) => api,
        None => {
            let Some(api) = (unsafe { DEFLECTION_SERVICE.find() }) else {
                return false;
            };
            API.store(core::ptr::from_ref(api).cast_mut(), Ordering::Release);
            api
        }
    };
    unsafe { (api.0)(actor) }
}

/// Read the equipped blade's tip along the drawn joint's local Z axis.
///
/// # Safety
/// The caller selects a live weapon part (hand 0 or 1). The actor and its equipped weapon parts must be live GU objects.
pub unsafe fn equipped_tip(actor: u32, hand: usize, joint: u8) -> Option<f32> {
    unsafe {
        // GU 288248/3084C4 bind parts 7 and 8 to their drawn joints.
        let weapon = Object::at(actor)?.get::<u32>(Field::at(9120 + 4 * hand));
        let weapon = Object::at(weapon)?;
        let model = Object::at(weapon.get(Field::at(240)))?;
        // B490CC loads the equipped MOD's local max Z at rModel + 216.
        let mut tip_z = model.get::<f32>(Field::at(216));
        if weapon.get::<u32>(Field::at(5068)) == u32::from(joint) {
            tip_z = tip_z * weapon.get::<f32>(Field::at(104)) + weapon.get::<f32>(Field::at(72));
        }
        (tip_z.is_finite() && tip_z > 0.).then_some(tip_z)
    }
}

pub type ContactCallback = unsafe extern "C" fn(actor: u32);
#[doc(hidden)]
#[repr(C)]
pub struct ContactService(pub unsafe extern "C" fn(u32, ContactCallback));
const CONTACT_SERVICE: service::Endpoint<ContactService> =
    service::Endpoint::new(c"mhgu::StyleBladeContactV1", *b"BCT1");

/// # Safety
/// The registry publishes this resident service once on the game thread.
pub unsafe fn publish_contact(api: &'static ContactService) -> bool {
    unsafe { CONTACT_SERVICE.publish(api) }
}

/// # Safety
/// The callback must remain valid for the lifetime of the registered style.
#[deprecated(note = "use combat::hit::HitHooks::on_contact")]
pub unsafe fn bind_contact(id: u32, callback: ContactCallback) -> bool {
    if let Some(api) = unsafe { CONTACT_SERVICE.find_on_game_thread() } {
        unsafe { (api.0)(id, callback) };
        return true;
    }
    false
}

/// First monster contact of an opted-in blade, with GU's effective hitzone.
pub type BladeImpact = unsafe extern "C" fn(actor: u32, hitzone: f32);
#[doc(hidden)]
#[repr(C)]
pub struct ImpactService(pub unsafe extern "C" fn(u32, u32, BladeImpact));
const IMPACT_SERVICE: service::Endpoint<ImpactService> =
    service::Endpoint::new(c"mhgu::BladeImpactV1", *b"BIM1");

/// # Safety
/// Publish on the game thread with a resident descriptor.
pub unsafe fn publish_impact(api: &'static ImpactService) -> bool {
    unsafe { IMPACT_SERVICE.publish(api) }
}

/// # Safety
/// Call immediately after submitting the controlled hunter's attack on hand 0 or 1. The
/// callback must remain resident and must not retain the actor.
#[deprecated(note = "use combat::hit::HitPolicy::first_impact")]
pub unsafe fn first_impact(actor: u32, hand: usize, callback: BladeImpact) {
    use core::sync::atomic::{AtomicPtr, Ordering};
    static API: AtomicPtr<ImpactService> = AtomicPtr::new(core::ptr::null_mut());
    unsafe {
        let api = match API.load(Ordering::Acquire).as_ref() {
            Some(api) => api,
            None => {
                let Some(api) = IMPACT_SERVICE.find() else {
                    return;
                };
                API.store(core::ptr::from_ref(api).cast_mut(), Ordering::Release);
                api
            }
        };
        (api.0)(actor, hand as u32, callback);
    }
}

/// GU's active physical hitzones on the attacking hunter or monster simulation owner.
#[repr(C)]
pub struct PartContact {
    pub monster: MonsterSpawn,
    /// Native BDD hitzone index. GU uses a default hitzone at indices outside `zones`.
    pub zone: u8,
    pub part: u8,
    /// Content-defined identifier captured when the strike was submitted.
    pub tag: u16,
    pub zones: [[u8; 3]; 8],
    pub power: StrikePower,
    pub affinity: f32,
    pub joint: u16,
    /// The attacker is controlled here (player or simulation).
    pub local: bool,
    /// GU granted this instance authority over the monster.
    pub owned: bool,
    /// World position selected by GU's hit resolver.
    pub position: [f32; 3],
}
pub type PartImpact = extern "C" fn(u32, &PartContact);
const PART_SERVICE: service::Endpoint<PartService> =
    service::Endpoint::new(c"mhgu::StrikePart", *b"SPRT");
#[repr(C)]
#[doc(hidden)]
pub struct PartService {
    pub bind: extern "C" fn(u32, PartImpact) -> bool,
    pub submit: unsafe extern "C" fn(u32, *const Strike, u32, u8, u16) -> u32,
}
impl Strike {
    /// Select a group in a compound HTS and preserve a content tag through settlement.
    #[deprecated(note = "use combat::hit::HitPolicy::group and strike")]
    pub fn submit_group(&self, actor: u32, shape: &HitShape, group: u8, tag: u16) -> bool {
        unsafe { PART_SERVICE.find_on_game_thread() }
            .is_some_and(|api| unsafe { (api.submit)(actor, self, shape.as_raw(), group, tag) != 0 })
    }
}
#[doc(hidden)]
pub unsafe fn publish_part(api: &'static PartService) -> bool {
    unsafe { PART_SERVICE.publish(api) }
}
#[deprecated(note = "use combat::hit::HitHooks::on_part")]
pub fn bind_part_impact(id: u32, callback: PartImpact) -> bool {
    unsafe { PART_SERVICE.find_on_game_thread() }.is_some_and(|api| (api.bind)(id, callback))
}
