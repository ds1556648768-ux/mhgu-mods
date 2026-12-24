//! Hunter attack lifecycle. A policy belongs to one submitted contact. Hooks
//! belong to a style and are driven by GU, never by a plugin calling "next".
use super::{
    collision::{
        Contact, FixedDamage, HitShape,
        hurt::{Monster, MonsterSpawn},
    },
    damage::{self, DamageSource, HunterDamage},
    hitstop,
    melee::{
        BladeImpact, HitzoneWeights, MonsterReaction, PartImpact, Strike, StrikeContact,
        StrikePower, StrikeTarget, StrikeWeights,
    },
};
use crate::{
    hunter::{
        self,
        party::{self, Member},
    },
    monster::MonsterKind,
    service,
    weapon::style::{action::Attack, physical, rules, world_contact as world},
};
use core::sync::atomic::{AtomicPtr, Ordering};

#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum PartPriority {
    /// Allow the optional style selector, then use GU's native row order.
    #[default]
    Native,
    /// Highest current slashing hitzone among overlapping volumes.
    BestCut,
    /// Highest current blunt hitzone. Does not change the damage channel.
    BestBlunt,
    /// Highest positive KO coefficient. All zero keeps GU's native order.
    BestStun,
}

/// The same contact can visit several targets. Addresses are borrowed
/// identities, valid only inside this callback. A reused slot gets a new serial.
/// Direct damage has no contact address or serial (both zero).
#[repr(C)]
#[derive(Clone, Copy)]
pub struct HitContext {
    pub actor: u32,
    pub hit: u32,
    pub target: u32,
    pub serial: u16,
    pub tag: u16,
}

impl HitContext {
    pub fn is_direct(&self) -> bool {
        self.hit == 0
    }

    pub fn hand(&self) -> Option<usize> {
        super::melee::BLADE_CONTACT_OFFSETS
            .iter()
            .position(|&offset| self.hit.wrapping_sub(self.actor) == offset)
    }
}

/// A single descriptor per style. Scene callbacks run once per pass or hunter.
/// Unless noted otherwise, target callbacks require a submitted contact. A blocked or missed hit
/// can skip stages. Matching a part or rolling affinity does not commit damage.
#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct HitHooks {
    pub begin_hunt: Option<extern "C" fn()>,
    pub enqueue: Option<world::CollisionPass>,
    pub expand: Option<world::Expand>,
    pub attack_pass: Option<world::AttackPass>,
    pub hurt_pass: Option<world::HurtPass>,
    pub observe_hurt: Option<world::HurtObserver>,
    pub finish_pass: Option<world::HurtObserver>,
    /// Targeted spheres only. These may relocate the sphere, unlike part priority.
    pub target: Option<StrikeTarget>,
    /// Dynamic fallback for contacts without an explicit part preference.
    pub select_part: Option<extern "C" fn(&HitContext) -> PartPriority>,
    /// Sampled at preparation, independently of GU's part-break flags.
    pub weights: Option<StrikeWeights>,
    /// Adjust equipped weapon power at GU 169548, including native weapon moves.
    pub physical: Option<&'static physical::Rule>,
    pub deflection: Option<rules::DeflectionPolicy>,
    /// GU 169D44 recorded a monster target. Also covers unsubmitted native
    /// follow-ups (tag zero). Coordinates and damage are not yet resolved.
    pub on_mark: Option<unsafe extern "C" fn(&HitContext)>,
    pub hitstop: Option<hitstop::Rule>,
    /// Physical resolution, with the effective hitzone. May precede hitstop.
    pub on_contact: Option<unsafe extern "C" fn(&HitContext, f32)>,
    /// Affinity resolved, with world position and final affinity multiplier.
    pub on_resolved: Option<unsafe extern "C" fn(&HitContext, &[f32; 3], f32)>,
    /// Specialized resolution observers retain their respective authority rules.
    pub on_monster: Option<extern "C" fn(u32, &MonsterSpawn, StrikePower, f32)>,
    pub on_part: Option<PartImpact>,
    pub on_strike: Option<StrikeContact>,
    /// Only positive damage accepted by GU, before remaining HP clipping.
    pub on_damage: Option<extern "C" fn(&HitContext, &HunterDamage)>,
    /// End of this candidate test, including misses.
    pub on_finish: Option<extern "C" fn(&HitContext)>,
}

/// A delayed or scripted hit with a known GU stagger part. No HTS, hitzone
/// selection, affinity roll or hitstop. Only the simulation owner queues HP.
#[repr(C)]
pub struct DirectHit {
    pub position: [f32; 3],
    pub amount: u16,
    pub part: u8,
    pub hunter_slot: u8,
    pub tag: u16,
    pub mark_hit: bool,
    pub source: DamageSource,
}

impl DirectHit {
    pub fn new(hunter_slot: u8, part: u8, amount: u16, position: [f32; 3]) -> Self {
        Self {
            position,
            amount,
            part,
            hunter_slot,
            tag: 0,
            mark_hit: false,
            source: DamageSource::NONE,
        }
    }

    /// Set GU's hit flag as well as queuing part damage.
    pub fn mark_hit(mut self) -> Self {
        self.mark_hit = true;
        self
    }

    /// Enter at damage application. A retired or unknown issuer can no longer
    /// receive style callbacks. The delayed damage still belongs to its slot.
    pub fn apply(&self, monster: &Monster<'_>, issuer: Option<&Member>) -> u32 {
        api().map_or(0, |s| (s.direct)(monster, issuer, self))
    }

    /// Explicit display-only estimate for a replicated target. Never enters
    /// the queue or invokes the style's accepted-damage hook.
    pub fn preview(&self, monster: &Monster<'_>, amount: u32) -> bool {
        !monster.locally_owned()
            && monster.in_displayed_area()
            && amount > 0
            && damage::report_hunter_damage(&self.event(monster, amount))
    }

    #[doc(hidden)]
    pub fn event(&self, monster: &Monster<'_>, amount: u32) -> HunterDamage {
        let player = unsafe { hunter::local() }.and_then(party::member);
        HunterDamage {
            position: self.position,
            affinity: 1.,
            amount,
            kind: MonsterKind(monster.spawn().kind),
            part: self.part,
            hunter_slot: self.hunter_slot,
            local: player.is_some_and(|p| p.slot == self.hunter_slot),
            hitzone: 0,
            elemental_crit: false,
            status_crit: false,
            source: self.source,
        }
    }
}

/// Explicit C representation. Inherit differs from setting zero (e.g. no KO).
#[derive(Clone, Copy)]
#[repr(C)]
pub enum Setting<T> {
    Inherit,
    Set(T),
}

impl<T> Setting<T> {
    pub fn or(self, default: T) -> T {
        match self {
            Self::Inherit => default,
            Self::Set(value) => value,
        }
    }
}

#[derive(Clone, Copy)]
#[repr(C)]
pub struct HitPolicy {
    pub part_priority: PartPriority,
    pub hitzone_weights: Setting<HitzoneWeights>,
    pub hitstop: Setting<u8>,
    pub stun: Setting<u8>,
    pub reaction: Setting<MonsterReaction>,
    pub first_impact: Option<BladeImpact>,
    pub tag: u16,
    pub group: u8,
    pub targeted: bool,
}

impl HitPolicy {
    pub const DEFAULT: Self = Self {
        part_priority: PartPriority::Native,
        hitzone_weights: Setting::Inherit,
        hitstop: Setting::Inherit,
        stun: Setting::Inherit,
        reaction: Setting::Inherit,
        first_impact: None,
        tag: 0,
        group: 0,
        targeted: false,
    };

    pub const fn prioritize(mut self, priority: PartPriority) -> Self {
        self.part_priority = priority;
        self
    }

    pub const fn weights(mut self, value: HitzoneWeights) -> Self {
        self.hitzone_weights = Setting::Set(value);
        self
    }

    pub const fn reaction(mut self, value: MonsterReaction) -> Self {
        self.reaction = Setting::Set(value);
        self
    }

    pub const fn hitstop(mut self, value: u8) -> Self {
        self.hitstop = Setting::Set(value);
        self
    }

    pub const fn stun(mut self, value: u8) -> Self {
        self.stun = Setting::Set(value);
        self
    }

    pub const fn group(mut self, group: u8, tag: u16) -> Self {
        self.group = group;
        self.tag = tag;
        self
    }

    pub const fn targeted(mut self) -> Self {
        self.targeted = true;
        self
    }

    /// First physical contact on this controlled hunter's submitted blade.
    pub const fn first_impact(mut self, callback: BladeImpact) -> Self {
        self.first_impact = Some(callback);
        self
    }

    /// Submit an equipped HDP template on its selected hand.
    /// # Safety
    /// The actor, template and optional shape must be live on the game thread.
    pub unsafe fn submit(self, actor: u32, attack: &Attack) -> bool {
        api().is_some_and(|s| unsafe { (s.submit)(actor, attack, &self) })
    }

    /// Submit an independent strike on GU's next available hand.
    pub fn strike(self, actor: u32, strike: &Strike, shape: &HitShape) -> bool {
        api().is_some_and(|s| unsafe { (s.strike)(actor, strike, shape.as_raw(), &self) })
    }

    /// Initialize a detached HDP contact with the equipped weapon's modifiers.
    /// # Safety
    /// Call on the game thread with a live hunter, owned contact and retained shape.
    pub unsafe fn world(
        self,
        actor: u32,
        contact: Contact<'_>,
        row: &[u32; 14],
        shape: u32,
    ) -> bool {
        let power = StrikePower {
            motion: row[1] as u16,
            bonus: 0,
        };
        unsafe { contact.init_template(actor, row, shape) };
        self.record(actor, contact, Some(&power))
    }

    /// # Safety
    /// Same lifetime and ownership requirements as [Self::world].
    pub unsafe fn world_strike(
        self,
        actor: u32,
        contact: Contact<'_>,
        strike: &Strike,
        shape: &HitShape,
    ) -> bool {
        unsafe { contact.init_strike(actor, strike, shape) };
        Self {
            reaction: Setting::Set(self.reaction.or(strike.reaction)),
            ..self
        }
        .record(actor, contact, Some(&strike.power))
    }

    /// Prepare a fixed contact in an owned world slot or a hunter blade slot.
    /// # Safety
    /// Same lifetime and ownership requirements as [Self::world].
    pub unsafe fn fixed(
        self,
        actor: u32,
        contact: Contact<'_>,
        damage: FixedDamage,
        shape: &HitShape,
    ) -> bool {
        unsafe { contact.init_fixed(actor, damage, shape) };
        self.record(actor, contact, None)
    }

    fn record(self, actor: u32, contact: Contact<'_>, power: Option<&StrikePower>) -> bool {
        if self.group != 0 {
            let Some(group) = contact
                .shape_groups()
                .and_then(|groups| groups.get(self.group))
            else {
                contact.disable();
                return false;
            };
            contact.set_shape_group(group);
        }
        let recorded =
            api().is_some_and(|s| unsafe { (s.record)(actor, contact.as_raw(), &self, power) });
        if !recorded {
            contact.disable();
        }
        recorded
    }
}

impl Default for HitPolicy {
    fn default() -> Self {
        Self::DEFAULT
    }
}

#[repr(C)]
#[doc(hidden)]
pub struct Service {
    pub bind: extern "C" fn(u32, &HitHooks) -> bool,
    pub submit: unsafe extern "C" fn(u32, &Attack, &HitPolicy) -> bool,
    pub strike: unsafe extern "C" fn(u32, &Strike, u32, &HitPolicy) -> bool,
    pub record: unsafe extern "C" fn(u32, u32, &HitPolicy, Option<&StrikePower>) -> bool,
    pub renew: unsafe extern "C" fn(u32, u32, u16),
    pub direct: extern "C" fn(&Monster<'_>, Option<&Member>, &DirectHit) -> u32,
    pub take_deflection: unsafe extern "C" fn(u32) -> bool,
}

const SERVICE: service::Endpoint<Service> = service::Endpoint::new(c"mhgu::HunterHitV1", *b"HIT1");

fn api() -> Option<&'static Service> {
    // Controllers poll deflection on every tick. Only cache a successful
    // lookup, since a provider can be loaded after the consumer.
    static API: AtomicPtr<Service> = AtomicPtr::new(core::ptr::null_mut());
    if !service::on_game_thread() {
        return None;
    }
    if let Some(api) = unsafe { API.load(Ordering::Acquire).as_ref() } {
        return Some(api);
    }
    let api = unsafe { SERVICE.find() }?;
    API.store(core::ptr::from_ref(api).cast_mut(), Ordering::Release);
    Some(api)
}

/// Register after the style. The runtime copies the descriptor and retains
/// the function pointers. All participating NROs must remain resident.
pub fn bind(style: u32, hooks: &HitHooks) -> bool {
    api().is_some_and(|s| (s.bind)(style, hooks))
}

/// Consume this action's pending deflection once, during its controller tick.
///
/// # Safety
/// The actor must be a live controlled hunter on the game thread.
pub unsafe fn take_deflection(actor: u32) -> bool {
    api().is_some_and(|s| unsafe { (s.take_deflection)(actor) })
}

pub(crate) fn renew(contact: Contact<'_>, previous: u16) {
    if let Some(api) = api() {
        unsafe { (api.renew)(contact.owner_address(), contact.as_raw(), previous) };
    }
}

/// # Safety
/// Publish once from the registry on the game thread.
#[doc(hidden)]
pub unsafe fn publish(api: &'static Service) -> bool {
    unsafe { SERVICE.publish(api) }
}
