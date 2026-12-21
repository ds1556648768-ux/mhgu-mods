//! Optional monster behavior and rule-engine extension registration service.

use super::{
    ActionDecision, ActionId, BehaviorEvent, MonsterKind, MonsterSelector, TransitionMode,
    context::MonsterContext,
    emc::EmcOverlay,
    policy::{BehaviorProfile, EffectId, PredicateId},
    program::BehaviorProgram,
};
use crate::service;
use core::{
    ffi::{CStr, c_char},
    marker::PhantomData,
};

pub(in crate::monster) const SERVICE: service::Endpoint<ServiceV1> =
    service::Endpoint::new(c"mhgu::MonsterBehaviorV1", *b"MHB1");

/// Error returned when registering monster behavior hooks, profiles, or engine extensions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RegisterError {
    Conflict,
    Invalid,
}

/// Third-party custom condition predicate callback.
pub type PredicateFn = unsafe extern "C" fn(ctx: &MonsterContext<'_>, arg: u32) -> bool;

/// Third-party custom rule outcome callback.
pub type EffectFn = unsafe extern "C" fn(ctx: &mut MonsterContext<'_>, arg: u32) -> ActionDecision;

/// Global rule-evaluation middleware supplied by a third-party extension mod.
#[repr(C)]
pub struct EngineMiddleware {
    /// Runs before profile rules and `on_action_request`. Returning `Replace` or `Block`
    /// short-circuits evaluation (still passed to `after_evaluate`).
    pub before_evaluate: Option<
        unsafe extern "C" fn(
            ctx: &mut MonsterContext<'_>,
            requested: ActionId,
            mode: TransitionMode,
        ) -> ActionDecision,
    >,
    /// Runs after profile rules and `on_action_request` to observe or transform the decision.
    pub after_evaluate: Option<
        unsafe extern "C" fn(
            ctx: &mut MonsterContext<'_>,
            requested: ActionId,
            decision: ActionDecision,
        ) -> ActionDecision,
    >,
}

impl EngineMiddleware {
    pub const EMPTY: Self = Self {
        before_evaluate: None,
        after_evaluate: None,
    };
}

/// Resident callback table supplied by a content plugin.
///
/// Leaving a callback as `None` delegates that phase to GU's native implementation.
#[repr(C)]
pub struct BehaviorHooks {
    pub on_spawn: Option<unsafe extern "C" fn(ctx: &mut MonsterContext<'_>)>,
    pub on_think: Option<unsafe extern "C" fn(ctx: &mut MonsterContext<'_>) -> ActionDecision>,
    pub on_action_request: Option<
        unsafe extern "C" fn(
            ctx: &mut MonsterContext<'_>,
            requested: ActionId,
            mode: TransitionMode,
        ) -> ActionDecision,
    >,
    pub on_action_tick: Option<unsafe extern "C" fn(ctx: &mut MonsterContext<'_>, action: ActionId)>,
    pub on_event: Option<unsafe extern "C" fn(ctx: &mut MonsterContext<'_>, event: BehaviorEvent)>,
}

impl BehaviorHooks {
    pub const EMPTY: Self = Self {
        on_spawn: None,
        on_think: None,
        on_action_request: None,
        on_action_tick: None,
        on_event: None,
    };
}

#[derive(Clone, Copy)]
#[repr(C)]
pub enum Completion {
    Native,
    /// Reset GU's movement mode, dispatch this action in event mode, then
    /// ask the interpreter to continue on its next update.
    Resume(ActionId),
}

/// Per-species callbacks for CommonLarge actors. These are distinct from
/// the selector-based BehaviorHooks, whose ABI remains available unchanged.
#[repr(C)]
#[derive(Default)]
pub struct BehaviorExt {
    pub complete: Option<extern "C" fn(&MonsterContext<'_>) -> Completion>,
    /// Between the per-tick reset and native DTP look evaluation.
    pub before_look: Option<extern "C" fn(&mut MonsterContext<'_>)>,
    /// Supply the joint for the area map. GU's root is retained if invalid.
    pub map_joint: Option<extern "C" fn(&MonsterContext<'_>) -> u16>,
}

/// Return code private to the CommonLarge completion wrapper. GU's
/// normal slot returns the actor pointer after scheduling the interpreter.
#[doc(hidden)]
pub const RETRY: u32 = 0xffff_fffe;

/// Process-lifetime ABI published by `mhgu-sdk-runtime`.
#[doc(hidden)]
#[repr(C)]
pub struct ServiceV1 {
    pub register_hooks: unsafe extern "C" fn(*const MonsterSelector, *const BehaviorHooks) -> u32,
    pub register_profile: unsafe extern "C" fn(*const BehaviorProfile) -> u32,
    pub register_program: unsafe extern "C" fn(*const BehaviorProgram) -> u32,
    pub register_predicate: unsafe extern "C" fn(PredicateId, *const c_char, PredicateFn) -> u32,
    pub register_effect: unsafe extern "C" fn(EffectId, *const c_char, EffectFn) -> u32,
    pub register_middleware: unsafe extern "C" fn(u8, *const EngineMiddleware) -> u32,
    pub upsert_hooks: unsafe extern "C" fn(*const MonsterSelector, *const BehaviorHooks) -> u32,
    pub upsert_profile: unsafe extern "C" fn(*const BehaviorProfile) -> u32,
    pub upsert_program: unsafe extern "C" fn(*const BehaviorProgram) -> u32,
    pub upsert_predicate: unsafe extern "C" fn(PredicateId, *const c_char, PredicateFn) -> u32,
    pub upsert_effect: unsafe extern "C" fn(EffectId, *const c_char, EffectFn) -> u32,
    pub unregister_hooks: unsafe extern "C" fn(*const MonsterSelector) -> bool,
    pub unregister_profile: unsafe extern "C" fn(*const MonsterSelector) -> bool,
    pub unregister_program: unsafe extern "C" fn(MonsterKind) -> bool,
    pub register_emc_overlay: unsafe extern "C" fn(*const EmcOverlay) -> u32,
    pub upsert_emc_overlay: unsafe extern "C" fn(*const EmcOverlay) -> u32,
    pub unregister_emc_overlay: unsafe extern "C" fn(MonsterKind) -> bool,
}

/// # Safety
/// Provider only, on the serialized Forge init thread.
#[doc(hidden)]
#[deprecated(note = "publish monster::services::MonsterBehaviorV3 instead")]
pub unsafe fn publish(api: &'static ServiceV1) -> bool {
    unsafe { SERVICE.publish(api) }
}

#[deprecated(note = "use monster::when_ready")]
pub fn when_ready(init: extern "C" fn()) {
    super::when_ready(init);
}

/// # Safety
/// Runtime only, after all services have been published.
#[doc(hidden)]
#[deprecated(note = "use monster::finish_startup")]
pub unsafe fn finish_startup() {
    unsafe { super::finish_startup() };
}

/// Game-thread handle to the monster behavior registry and engine extension points.
pub struct BehaviorRegistry(&'static ServiceV1, PhantomData<*const ()>);

impl BehaviorRegistry {
    pub fn current() -> Option<Self> {
        Some(Self(
            crate::monster::services::MonsterBehaviorV2::behavior()?,
            PhantomData,
        ))
    }

    pub fn register_hooks(
        &self,
        selector: &'static MonsterSelector,
        hooks: &'static BehaviorHooks,
    ) -> Result<(), RegisterError> {
        map_status(unsafe { (self.0.register_hooks)(selector, hooks) })
    }

    pub fn register_profile(&self, profile: &'static BehaviorProfile) -> Result<(), RegisterError> {
        map_status(unsafe { (self.0.register_profile)(profile) })
    }

    pub fn register_program(&self, program: &'static BehaviorProgram) -> Result<(), RegisterError> {
        map_status(unsafe { (self.0.register_program)(program) })
    }

    /// Register a third-party custom condition predicate keyed by `name`.
    pub fn register_predicate(
        &self,
        name: &'static CStr,
        eval: PredicateFn,
    ) -> Result<PredicateId, RegisterError> {
        let id = PredicateId::from_name(name);
        map_status(unsafe { (self.0.register_predicate)(id, name.as_ptr(), eval) })?;
        Ok(id)
    }

    /// Register a third-party custom rule effect keyed by `name`.
    pub fn register_effect(
        &self,
        name: &'static CStr,
        apply: EffectFn,
    ) -> Result<EffectId, RegisterError> {
        let id = EffectId::from_name(name);
        map_status(unsafe { (self.0.register_effect)(id, name.as_ptr(), apply) })?;
        Ok(id)
    }

    /// Register a global rule-engine middleware (higher `priority` runs first).
    pub fn register_middleware(
        &self,
        priority: u8,
        middleware: &'static EngineMiddleware,
    ) -> Result<(), RegisterError> {
        map_status(unsafe { (self.0.register_middleware)(priority, middleware) })
    }

    /// Hot-swap or register hooks for `selector` (replaces existing entry if present).
    pub fn upsert_hooks(
        &self,
        selector: &'static MonsterSelector,
        hooks: &'static BehaviorHooks,
    ) -> Result<(), RegisterError> {
        map_status(unsafe { (self.0.upsert_hooks)(selector, hooks) })
    }

    /// Hot-swap or register a declarative profile (rebuilds its action-group index).
    pub fn upsert_profile(&self, profile: &'static BehaviorProfile) -> Result<(), RegisterError> {
        map_status(unsafe { (self.0.upsert_profile)(profile) })
    }

    /// Hot-swap or register a compiled bytecode program (rebuilds its trigger index).
    pub fn upsert_program(&self, program: &'static BehaviorProgram) -> Result<(), RegisterError> {
        map_status(unsafe { (self.0.upsert_program)(program) })
    }

    /// Hot-swap or register a third-party custom predicate.
    pub fn upsert_predicate(
        &self,
        name: &'static CStr,
        eval: PredicateFn,
    ) -> Result<PredicateId, RegisterError> {
        let id = PredicateId::from_name(name);
        map_status(unsafe { (self.0.upsert_predicate)(id, name.as_ptr(), eval) })?;
        Ok(id)
    }

    /// Hot-swap or register a third-party custom effect.
    pub fn upsert_effect(
        &self,
        name: &'static CStr,
        apply: EffectFn,
    ) -> Result<EffectId, RegisterError> {
        let id = EffectId::from_name(name);
        map_status(unsafe { (self.0.upsert_effect)(id, name.as_ptr(), apply) })?;
        Ok(id)
    }

    pub fn unregister_hooks(&self, selector: &MonsterSelector) -> bool {
        unsafe { (self.0.unregister_hooks)(selector) }
    }

    pub fn unregister_profile(&self, selector: &MonsterSelector) -> bool {
        unsafe { (self.0.unregister_profile)(selector) }
    }

    pub fn unregister_program(&self, kind: MonsterKind) -> bool {
        unsafe { (self.0.unregister_program)(kind) }
    }

    /// Register a compiled native `EMC` table overlay for `overlay.kind`.
    pub fn register_emc_overlay(&self, overlay: &'static EmcOverlay) -> Result<(), RegisterError> {
        map_status(unsafe { (self.0.register_emc_overlay)(overlay) })
    }

    /// Hot-swap or register a compiled native `EMC` table overlay.
    pub fn upsert_emc_overlay(&self, overlay: &'static EmcOverlay) -> Result<(), RegisterError> {
        map_status(unsafe { (self.0.upsert_emc_overlay)(overlay) })
    }

    /// Remove a registered `EMC` table overlay.
    pub fn unregister_emc_overlay(&self, kind: MonsterKind) -> bool {
        unsafe { (self.0.unregister_emc_overlay)(kind) }
    }
}

/// Callback invoked when GU's EMC interpreter evaluates opcode `0x6F` (`vtable[133]`)
/// on a registered custom monster species.
pub type EmcQueryFn = extern "C" fn(ctx: &MonsterContext<'_>, selector: u8) -> i32;

pub(in crate::monster) const QUERY_SERVICE: service::Endpoint<QueryServiceV1> =
    service::Endpoint::new(c"mhgu::MonsterQueryV1", *b"MHQ1");

#[doc(hidden)]
#[repr(C)]
pub struct QueryServiceV1 {
    pub register: unsafe extern "C" fn(MonsterKind, EmcQueryFn) -> bool,
}

/// # Safety
/// Provider only, published once during Forge initialization.
#[doc(hidden)]
#[deprecated(note = "publish monster::services::MonsterBehaviorV3 instead")]
pub unsafe fn publish_query(api: &'static QueryServiceV1) -> bool {
    unsafe { QUERY_SERVICE.publish(api) }
}

/// Register a species-specific EMC `0x6F` query handler (`vtable[133]`) on GU's game thread.
///
/// Re-registering the exact same `(kind, callback)` pair is idempotent.
#[deprecated(note = "use monster::MonsterEntity::emc_query with monster::register")]
pub fn register_emc_query(kind: MonsterKind, query: EmcQueryFn) -> bool {
    bind_emc_query(kind, query)
}

pub(in crate::monster) fn bind_emc_query(kind: MonsterKind, query: EmcQueryFn) -> bool {
    if !kind.is_valid_large() {
        return false;
    }
    crate::monster::services::MonsterBehaviorV2::query()
        .is_some_and(|api| unsafe { (api.register)(kind, query) })
}

/// Callback invoked on GU's game thread immediately before GU destroys a monster actor (`0xC9D98`).
pub type MonsterDestroyFn = extern "C" fn(actor: u32);

pub(in crate::monster) const DESTROY_SERVICE: service::Endpoint<DestroyServiceV1> =
    service::Endpoint::new(c"mhgu::MonsterDestroyV1", *b"MHD1");

#[doc(hidden)]
#[repr(C)]
pub struct DestroyServiceV1 {
    pub register: unsafe extern "C" fn(MonsterDestroyFn) -> bool,
}

/// # Safety
/// Provider only, published once during Forge initialization.
#[doc(hidden)]
#[deprecated(note = "publish monster::services::MonsterBehaviorV3 instead")]
pub unsafe fn publish_destroy(api: &'static DestroyServiceV1) -> bool {
    unsafe { DESTROY_SERVICE.publish(api) }
}

/// Subscribe a game-thread observer invoked immediately before GU destroys a monster actor.
///
/// Content plugins retaining dynamic collision, gather, or per-actor handles should subscribe
/// here to release native resources on quest exit, abandon, cart, or despawn.
/// Re-registering the same callback is idempotent.
#[deprecated(note = "use monster::MonsterDefinition::on_destroy with monster::register")]
pub fn observe_destroy(callback: MonsterDestroyFn) -> bool {
    bind_destroy(callback)
}

pub(in crate::monster) fn bind_destroy(callback: MonsterDestroyFn) -> bool {
    crate::monster::services::MonsterBehaviorV2::destroy()
        .is_some_and(|api| unsafe { (api.register)(callback) })
}

const fn map_status(code: u32) -> Result<(), RegisterError> {
    match code {
        0 => Ok(()),
        2 => Err(RegisterError::Conflict),
        _ => Err(RegisterError::Invalid),
    }
}
