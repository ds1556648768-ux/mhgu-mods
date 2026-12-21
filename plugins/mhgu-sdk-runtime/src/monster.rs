use crate::monster_native::NativeTables;
use alloc::rc::Rc;
use alloc::{boxed::Box, collections::BTreeMap, ffi::CString, format, string::String, vec::Vec};
use core::{
    cell::UnsafeCell,
    ffi::c_char,
    sync::atomic::{AtomicBool, Ordering},
};
use mhgu_monster_dsl::{Error, em};
use mhgu_sdk::{
    monster::{
        ActionDecision, ActionId, BehaviorEvent, MonsterKind, MonsterSelector, TransitionMode,
        behavior::{
            BehaviorHooks, DestroyServiceV1, EffectFn, EmcQueryFn, EngineMiddleware,
            MonsterDestroyFn, PredicateFn, QueryServiceV1, ServiceV1,
        },
        context::MonsterContext,
        emc::{EXT_EFFECT_OP, EXT_PRED_OP, EmcOverlay, skip_ext_pred_branch},
        hit::{self, AttackRateBonusFn, DamageCreditFn, DamageQueuedFn, HunterHit, HunterHitFn},
        policy::{
            BehaviorProfile, EffectId, PredicateId, RuleOutcome, evaluate_indexed_outcome,
            validate_rules,
        },
        program::{
            BehaviorProgram, ProgramEntry, TriggerKind, VmContext, execute_entry, validate_program,
        },
    },
    service::on_game_thread,
    sync::Shared,
};

pub(crate) mod damage;
pub(crate) mod network;

struct HookEntry {
    selector: &'static MonsterSelector,
    hooks: &'static BehaviorHooks,
}

struct ProfileRecord {
    profile: &'static BehaviorProfile,
    /// Rule indices bucketed by `trigger.group` for fast dispatch.
    by_group: BTreeMap<u8, Vec<usize>>,
}

impl ProfileRecord {
    fn build(profile: &'static BehaviorProfile) -> Self {
        let rules = unsafe { profile.rules() };
        let mut by_group: BTreeMap<u8, Vec<usize>> = BTreeMap::new();
        for (idx, rule) in rules.iter().enumerate() {
            by_group.entry(rule.trigger.group).or_default().push(idx);
        }
        Self { profile, by_group }
    }
}

type ActionIndex = BTreeMap<(u8, u8), Vec<ProgramEntry>>;

fn action_index(entries: impl IntoIterator<Item = ProgramEntry>) -> ActionIndex {
    let mut index = ActionIndex::new();
    for entry in entries {
        index
            .entry((entry.trigger.group, entry.trigger.slot))
            .or_default()
            .push(entry);
    }
    for bucket in index.values_mut() {
        bucket.sort_by_key(|entry| core::cmp::Reverse(entry.priority));
    }
    index
}

struct ProgramRecord {
    program: &'static BehaviorProgram,
    on_action: ActionIndex,
    after_action: ActionIndex,
    think_entries: Vec<ProgramEntry>,
}

impl ProgramRecord {
    fn build(program: &'static BehaviorProgram) -> Self {
        let (entries, _, _) = unsafe { program.slices() };
        let matching = |kind| {
            entries
                .iter()
                .copied()
                .filter(move |entry| entry.kind == kind)
        };
        let mut think_entries: Vec<_> = matching(TriggerKind::Think).collect();
        think_entries.sort_by_key(|entry| core::cmp::Reverse(entry.priority));
        Self {
            program,
            on_action: action_index(matching(TriggerKind::ActionRequest)),
            after_action: action_index(matching(TriggerKind::AfterAction)),
            think_entries,
        }
    }
}

struct PredicateEntry {
    id: PredicateId,
    eval: PredicateFn,
}

struct EffectEntry {
    id: EffectId,
    apply: EffectFn,
}

struct MiddlewareEntry {
    priority: u8,
    middleware: &'static EngineMiddleware,
}

struct ActorEmcBinding {
    actor: u32,
    orig_tables: u32,
    kind: MonsterKind,
    _tables: Box<[*const *const u8; 21]>,
    _table_vecs: Vec<Vec<*const u8>>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum BehaviorFormat {
    Em,
    Emc,
}

impl BehaviorFormat {
    fn extension(self) -> &'static str {
        match self {
            Self::Em => "em",
            Self::Emc => "emc",
        }
    }

    fn decode(self, kind: u16, bytes: Vec<u8>) -> Result<NativeTables, Error> {
        let image = match self {
            Self::Emc => bytes,
            Self::Em => {
                let source =
                    core::str::from_utf8(&bytes).map_err(|_| Error::new("invalid UTF-8"))?;
                let program = em::compile(source)?;
                if program.kind != kind {
                    return Err(Error::new("species ID mismatch"));
                }
                program.image
            }
        };
        NativeTables::build(image)
    }
}

struct CachedBehavior {
    kind: u16,
    format: BehaviorFormat,
    hash: u64,
    tables: Rc<NativeTables>,
}

struct RegistryState {
    hooks: Vec<HookEntry>,
    profiles: Vec<ProfileRecord>,
    programs: Vec<ProgramRecord>,
    resources: BTreeMap<String, CachedBehavior>,
    native_actors: BTreeMap<u32, Rc<NativeTables>>,
    emc_overlays: Vec<&'static EmcOverlay>,
    actor_emc_bindings: Vec<ActorEmcBinding>,
    predicates: Vec<PredicateEntry>,
    effects: Vec<EffectEntry>,
    middlewares: Vec<MiddlewareEntry>,
    seen_actors: Vec<(u32, u8)>,
    rng_state: u32,
}

impl RegistryState {
    const fn new() -> Self {
        Self {
            hooks: Vec::new(),
            profiles: Vec::new(),
            programs: Vec::new(),
            resources: BTreeMap::new(),
            native_actors: BTreeMap::new(),
            emc_overlays: Vec::new(),
            actor_emc_bindings: Vec::new(),
            predicates: Vec::new(),
            effects: Vec::new(),
            middlewares: Vec::new(),
            seen_actors: Vec::new(),
            rng_state: 0x1357_9bdf,
        }
    }

    fn next_roll(&mut self) -> u8 {
        self.rng_state ^= self.rng_state << 13;
        self.rng_state ^= self.rng_state >> 17;
        self.rng_state ^= self.rng_state << 5;
        (self.rng_state % 100) as u8
    }

    fn is_empty(&self) -> bool {
        self.hooks.is_empty()
            && self.profiles.is_empty()
            && self.programs.is_empty()
            && self.emc_overlays.is_empty()
            && self.middlewares.is_empty()
    }

    fn match_hooks(&self, ctx: &MonsterContext<'_>) -> Option<&'static BehaviorHooks> {
        let kind = ctx.kind();
        let sub_kind = ctx.sub_kind();
        self.hooks
            .iter()
            .find(|entry| entry.selector.matches(kind, sub_kind, None, None))
            .map(|entry| entry.hooks)
    }

    fn match_profile(&self, ctx: &MonsterContext<'_>) -> Option<&ProfileRecord> {
        let kind = ctx.kind();
        let sub_kind = ctx.sub_kind();
        self.profiles
            .iter()
            .find(|record| record.profile.selector.matches(kind, sub_kind, None, None))
    }

    fn match_program(&self, ctx: &MonsterContext<'_>) -> Option<&ProgramRecord> {
        let kind = ctx.kind();
        self.programs.iter().find(|r| r.program.kind == kind)
    }

    fn match_emc_overlay(&self, kind: MonsterKind) -> Option<&'static EmcOverlay> {
        self.emc_overlays.iter().copied().find(|o| o.kind == kind)
    }

    fn eval_predicate(&self, ctx: &MonsterContext<'_>, id: PredicateId, arg: u32) -> bool {
        self.predicates
            .iter()
            .find(|entry| entry.id == id)
            .is_some_and(|entry| unsafe { (entry.eval)(ctx, arg) })
    }

    fn apply_effect(&self, ctx: &mut MonsterContext<'_>, id: EffectId, arg: u32) -> ActionDecision {
        self.effects
            .iter()
            .find(|entry| entry.id == id)
            .map_or(ActionDecision::Native, |entry| unsafe {
                (entry.apply)(ctx, arg)
            })
    }
}

struct GlobalState(UnsafeCell<RegistryState>);

unsafe impl Sync for GlobalState {}

static STATE: GlobalState = GlobalState(UnsafeCell::new(RegistryState::new()));

#[inline]
unsafe fn state_mut() -> &'static mut RegistryState {
    unsafe { &mut *STATE.0.get() }
}

unsafe fn set_hooks(
    selector: *const MonsterSelector,
    hooks: *const BehaviorHooks,
    allow_replace: bool,
) -> u32 {
    if !on_game_thread() || selector.is_null() || hooks.is_null() {
        return 1;
    }
    let selector = unsafe { &*selector };
    let hooks = unsafe { &*hooks };
    let state = unsafe { state_mut() };
    if let Some(existing) = state.hooks.iter_mut().find(|e| e.selector == selector) {
        if !allow_replace {
            return 2;
        }
        existing.hooks = hooks;
        return 0;
    }
    state.hooks.push(HookEntry { selector, hooks });
    state
        .hooks
        .sort_by(|a, b| b.selector.specificity().cmp(&a.selector.specificity()));
    0
}

unsafe fn set_profile(profile: *const BehaviorProfile, allow_replace: bool) -> u32 {
    if !on_game_thread() || profile.is_null() {
        return 1;
    }
    let profile = unsafe { &*profile };
    if profile.rule_count > 0 && profile.rules.is_null() {
        return 1;
    }
    let rules = unsafe { profile.rules() };
    if validate_rules(rules).is_err() {
        return 1;
    }
    let state = unsafe { state_mut() };
    if let Some(existing) = state
        .profiles
        .iter_mut()
        .find(|r| r.profile.selector == profile.selector)
    {
        if !allow_replace {
            return 2;
        }
        *existing = ProfileRecord::build(profile);
        return 0;
    }
    state.profiles.push(ProfileRecord::build(profile));
    state.profiles.sort_by(|a, b| {
        b.profile
            .selector
            .specificity()
            .cmp(&a.profile.selector.specificity())
    });
    0
}

unsafe fn set_program(program: *const BehaviorProgram, allow_replace: bool) -> u32 {
    if !on_game_thread() || program.is_null() {
        return 1;
    }
    let program = unsafe { &*program };
    let (entries, code, consts) = unsafe { program.slices() };
    if validate_program(entries, code, consts).is_err() {
        return 1;
    }
    let state = unsafe { state_mut() };
    if let Some(existing) = state
        .programs
        .iter_mut()
        .find(|r| r.program.kind == program.kind)
    {
        if !allow_replace {
            return 2;
        }
        *existing = ProgramRecord::build(program);
        return 0;
    }
    state.programs.push(ProgramRecord::build(program));
    0
}

unsafe fn set_predicate(
    id: PredicateId,
    name: *const c_char,
    eval: PredicateFn,
    allow_replace: bool,
) -> u32 {
    if !on_game_thread() || name.is_null() {
        return 1;
    }
    let state = unsafe { state_mut() };
    if let Some(existing) = state.predicates.iter_mut().find(|e| e.id == id) {
        if !allow_replace {
            return 2;
        }
        existing.eval = eval;
        return 0;
    }
    state.predicates.push(PredicateEntry { id, eval });
    0
}

unsafe fn set_effect(
    id: EffectId,
    name: *const c_char,
    apply: EffectFn,
    allow_replace: bool,
) -> u32 {
    if !on_game_thread() || name.is_null() {
        return 1;
    }
    let state = unsafe { state_mut() };
    if let Some(existing) = state.effects.iter_mut().find(|e| e.id == id) {
        if !allow_replace {
            return 2;
        }
        existing.apply = apply;
        return 0;
    }
    state.effects.push(EffectEntry { id, apply });
    0
}

unsafe extern "C" fn register_hooks(s: *const MonsterSelector, h: *const BehaviorHooks) -> u32 {
    unsafe { set_hooks(s, h, false) }
}
unsafe extern "C" fn upsert_hooks(s: *const MonsterSelector, h: *const BehaviorHooks) -> u32 {
    unsafe { set_hooks(s, h, true) }
}
unsafe extern "C" fn register_profile(p: *const BehaviorProfile) -> u32 {
    unsafe { set_profile(p, false) }
}
unsafe extern "C" fn upsert_profile(p: *const BehaviorProfile) -> u32 {
    unsafe { set_profile(p, true) }
}
unsafe extern "C" fn register_program(p: *const BehaviorProgram) -> u32 {
    unsafe { set_program(p, false) }
}
unsafe extern "C" fn upsert_program(p: *const BehaviorProgram) -> u32 {
    unsafe { set_program(p, true) }
}
unsafe extern "C" fn register_predicate(
    id: PredicateId,
    name: *const c_char,
    f: PredicateFn,
) -> u32 {
    unsafe { set_predicate(id, name, f, false) }
}
unsafe extern "C" fn upsert_predicate(id: PredicateId, name: *const c_char, f: PredicateFn) -> u32 {
    unsafe { set_predicate(id, name, f, true) }
}
unsafe extern "C" fn register_effect(id: EffectId, name: *const c_char, f: EffectFn) -> u32 {
    unsafe { set_effect(id, name, f, false) }
}
unsafe extern "C" fn upsert_effect(id: EffectId, name: *const c_char, f: EffectFn) -> u32 {
    unsafe { set_effect(id, name, f, true) }
}

unsafe extern "C" fn register_middleware(priority: u8, middleware: *const EngineMiddleware) -> u32 {
    if !on_game_thread() || middleware.is_null() {
        return 1;
    }
    let middleware = unsafe { &*middleware };
    let state = unsafe { state_mut() };
    state.middlewares.push(MiddlewareEntry {
        priority,
        middleware,
    });
    state
        .middlewares
        .sort_by(|a, b| b.priority.cmp(&a.priority));
    0
}

unsafe extern "C" fn unregister_hooks(selector: *const MonsterSelector) -> bool {
    if !on_game_thread() || selector.is_null() {
        return false;
    }
    let selector = unsafe { &*selector };
    let state = unsafe { state_mut() };
    let before = state.hooks.len();
    state.hooks.retain(|e| e.selector != selector);
    state.hooks.len() != before
}

unsafe extern "C" fn unregister_profile(selector: *const MonsterSelector) -> bool {
    if !on_game_thread() || selector.is_null() {
        return false;
    }
    let selector = unsafe { &*selector };
    let state = unsafe { state_mut() };
    let before = state.profiles.len();
    state.profiles.retain(|r| &r.profile.selector != selector);
    state.profiles.len() != before
}

unsafe extern "C" fn unregister_program(kind: MonsterKind) -> bool {
    if !on_game_thread() {
        return false;
    }
    let state = unsafe { state_mut() };
    let before = state.programs.len();
    state.programs.retain(|r| r.program.kind != kind);
    state.programs.len() != before
}

unsafe fn set_emc_overlay(overlay: *const EmcOverlay, upsert: bool) -> u32 {
    if !on_game_thread() || overlay.is_null() {
        return 1;
    }
    let overlay = unsafe { &*overlay };
    let state = unsafe { state_mut() };
    if let Some(pos) = state
        .emc_overlays
        .iter()
        .position(|o| o.kind == overlay.kind)
    {
        if !upsert {
            return 2;
        }
        state.emc_overlays[pos] = overlay;
    } else {
        state.emc_overlays.push(overlay);
    }
    // Rebind any active actors of this kind on next sub_82F80 tick.
    for b in &mut state.actor_emc_bindings {
        if b.kind == overlay.kind {
            unsafe { *(b.actor.wrapping_add(29428) as *mut u32) = b.orig_tables };
        }
    }
    state.actor_emc_bindings.retain(|b| b.kind != overlay.kind);
    0
}

unsafe extern "C" fn register_emc_overlay(o: *const EmcOverlay) -> u32 {
    unsafe { set_emc_overlay(o, false) }
}

unsafe extern "C" fn upsert_emc_overlay(o: *const EmcOverlay) -> u32 {
    unsafe { set_emc_overlay(o, true) }
}

unsafe extern "C" fn unregister_emc_overlay(kind: MonsterKind) -> bool {
    if !on_game_thread() {
        return false;
    }
    let state = unsafe { state_mut() };
    let before = state.emc_overlays.len();
    state.emc_overlays.retain(|o| o.kind != kind);
    for b in &mut state.actor_emc_bindings {
        if b.kind == kind {
            unsafe { *(b.actor.wrapping_add(29428) as *mut u32) = b.orig_tables };
        }
    }
    state.actor_emc_bindings.retain(|b| b.kind != kind);
    state.emc_overlays.len() != before
}

fn eval_program_entries(
    state: &RegistryState,
    ctx: &mut MonsterContext<'_>,
    entries: &[ProgramEntry],
    code: &[u32],
    consts: &[u32],
    vm_ctx: &VmContext,
) -> ActionDecision {
    for &entry in entries {
        if entry.kind == TriggerKind::Think
            && !entry.matches_think(vm_ctx.eval.emc_table, vm_ctx.eval.emc_state)
        {
            continue;
        }
        let outcome = execute_entry(entry, code, consts, vm_ctx, |id, arg| {
            state.eval_predicate(ctx, id, arg)
        });
        let decision = outcome.into_decision(|id, arg| state.apply_effect(ctx, id, arg));
        if decision != ActionDecision::Native {
            return decision;
        }
    }
    ActionDecision::Native
}

#[forge::hook(offset = 0x76154)]
unsafe fn action_dispatch(actor: u32, group: u32, slot: i32, mode: i32, extra: i32) -> i32 {
    if !on_game_thread() {
        return original!(actor, group, slot, mode, extra);
    }
    let state = unsafe { state_mut() };
    if state.is_empty() {
        return original!(actor, group, slot, mode, extra);
    }
    let Some(mut ctx) = (unsafe { MonsterContext::from_raw(actor) }) else {
        return original!(actor, group, slot, mode, extra);
    };
    if !ctx.locally_owned() {
        return original!(actor, group, slot, mode, extra);
    }

    let requested = ActionId::new(group as u8, slot as u8);
    let transition = TransitionMode::from_raw(mode as u8).unwrap_or(TransitionMode::Normal);
    let mut decision = ActionDecision::Native;

    for mw in &state.middlewares {
        if let Some(before) = mw.middleware.before_evaluate {
            match unsafe { before(&mut ctx, requested, transition) } {
                ActionDecision::Native => {}
                other => {
                    decision = other;
                    break;
                }
            }
        }
    }

    if decision == ActionDecision::Native {
        if let Some(record) = state.match_profile(&ctx)
            && let Some(indices) = record.by_group.get(&requested.group)
        {
            let rules = unsafe { record.profile.rules() };
            let eval_state = ctx.rule_state();
            let outcome =
                evaluate_indexed_outcome(rules, indices, requested, &eval_state, |id, arg| {
                    state.eval_predicate(&ctx, id, arg)
                });
            decision = match outcome {
                RuleOutcome::Native => ActionDecision::Native,
                RuleOutcome::Replace { action, mode } => ActionDecision::Replace { action, mode },
                RuleOutcome::Block => ActionDecision::Block,
                RuleOutcome::Custom { id, arg } => state.apply_effect(&mut ctx, id, arg),
            };
        }

        if decision == ActionDecision::Native && state.match_program(&ctx).is_some() {
            let roll = state.next_roll();
            let record = state.match_program(&ctx).unwrap();
            let (_, code, consts) = unsafe { record.program.slices() };
            let vm_ctx = VmContext {
                eval: ctx.rule_state(),
                current_action: ctx.current_action(),
                rng_roll: roll,
            };
            for key in [
                (requested.group, requested.slot),
                (requested.group, ActionId::ANY_SLOT),
                (ActionId::ANY_GROUP, ActionId::ANY_SLOT),
            ] {
                if decision == ActionDecision::Native
                    && let Some(entries) = record.on_action.get(&key)
                {
                    decision =
                        eval_program_entries(state, &mut ctx, entries, code, consts, &vm_ctx);
                }
            }
            if decision == ActionDecision::Native
                && let Some(entries) = record.after_action.get(&(
                    vm_ctx.eval.previous_action.group,
                    vm_ctx.eval.previous_action.slot,
                ))
            {
                decision = eval_program_entries(state, &mut ctx, entries, code, consts, &vm_ctx);
            }
        }

        let (hook_action, hook_mode) = match decision {
            ActionDecision::Replace { action, mode } => (action, mode),
            _ => (requested, transition),
        };
        if decision != ActionDecision::Block
            && let Some(hooks) = state.match_hooks(&ctx)
            && let Some(on_request) = hooks.on_action_request
        {
            match unsafe { on_request(&mut ctx, hook_action, hook_mode) } {
                ActionDecision::Native => {}
                other => decision = other,
            }
        }
    }

    for mw in &state.middlewares {
        if let Some(after) = mw.middleware.after_evaluate {
            decision = unsafe { after(&mut ctx, requested, decision) };
        }
    }

    match decision {
        ActionDecision::Native => original!(actor, group, slot, mode, extra),
        ActionDecision::Replace { action, mode } => original!(
            actor,
            u32::from(action.group),
            i32::from(action.slot),
            mode as i32,
            extra
        ),
        ActionDecision::Block => 0,
    }
}

// AD7B4 calls this once per enabled simulation frame after the actor is initialized.
#[forge::hook(offset = 0xadb3c)]
unsafe fn enemy_update(actor: u32) {
    original!(actor);
    if !on_game_thread() {
        return;
    }
    let state = unsafe { state_mut() };
    let Some(mut ctx) = (unsafe { MonsterContext::from_raw(actor) }) else {
        return;
    };

    let area = ctx.character().area();
    let mut is_new_actor = false;
    let mut area_changed_from = None;
    if let Some((_, prev_area)) = state
        .seen_actors
        .iter_mut()
        .find(|(seen, _)| *seen == actor)
    {
        if *prev_area != area {
            area_changed_from = Some(*prev_area);
            *prev_area = area;
        }
    } else {
        state.seen_actors.push((actor, area));
        is_new_actor = true;
    }

    if let Some(hooks) = state.match_hooks(&ctx) {
        if let Some(from) = area_changed_from {
            if let Some(on_event) = hooks.on_event {
                unsafe { on_event(&mut ctx, BehaviorEvent::AreaChanged { from, to: area }) };
            }
        } else if is_new_actor {
            if let Some(on_spawn) = hooks.on_spawn {
                unsafe { on_spawn(&mut ctx) };
            }
            if let Some(on_event) = hooks.on_event {
                unsafe { on_event(&mut ctx, BehaviorEvent::Spawned) };
            }
        }

        if ctx.locally_owned()
            && let Some(on_think) = hooks.on_think
            && let ActionDecision::Replace { action, mode } = unsafe { on_think(&mut ctx) }
        {
            ctx.request_action(action, mode);
        }

        if let Some(on_tick) = hooks.on_action_tick {
            let current = ctx.current_action();
            unsafe { on_tick(&mut ctx, current) };
        }
    }

    if ctx.locally_owned() && state.match_program(&ctx).is_some() {
        let roll = state.next_roll();
        let record = state.match_program(&ctx).unwrap();
        if !record.think_entries.is_empty() {
            let (_, code, consts) = unsafe { record.program.slices() };
            let vm_ctx = VmContext {
                eval: ctx.rule_state(),
                current_action: ctx.current_action(),
                rng_roll: roll,
            };
            if let ActionDecision::Replace { action, mode } = eval_program_entries(
                state,
                &mut ctx,
                &record.think_entries,
                code,
                consts,
                &vm_ctx,
            ) {
                ctx.request_action(action, mode);
            }
        }
    }
}

const MAX_RESOURCE_BYTES: usize = 512 * 1024;

fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

fn read_behavior_file(stem: &str) -> Result<Option<(BehaviorFormat, Vec<u8>)>, String> {
    let mount = crate::save::fs::romfs_mount();
    for format in [BehaviorFormat::Em, BehaviorFormat::Emc] {
        let extension = format.extension();
        let path = CString::new(format!("{mount}:/nativeNX/enemy/{stem}/main.{extension}"))
            .map_err(|_| format!("invalid class name {stem}"))?;
        if let Some(bytes) = crate::save::fs::read(
            &path,
            if format == BehaviorFormat::Em {
                2 * 1024 * 1024
            } else {
                MAX_RESOURCE_BYTES
            },
        )? {
            return Ok(Some((format, bytes)));
        }
    }
    Ok(None)
}

unsafe fn load_behavior(
    state: &mut RegistryState,
    stem: String,
    kind: u16,
    original: u32,
) -> Option<Rc<NativeTables>> {
    let covers_original = |tables: &NativeTables| {
        original != 0 && unsafe { tables.covers(original as *const *const *const u8) }
    };
    let cached = state
        .resources
        .get(&stem)
        .filter(|entry| entry.kind == kind && covers_original(&entry.tables));
    let (format, bytes) = match read_behavior_file(&stem) {
        Ok(Some(file)) => file,
        Ok(None) => {
            state.resources.remove(&stem);
            return None;
        }
        Err(err) => {
            forge::log::prelude::error!("[mhgu-sdk] {stem}: {err}");
            return cached.map(|entry| Rc::clone(&entry.tables));
        }
    };
    let hash = fnv1a64(&bytes);
    if let Some(entry) = cached
        && entry.hash == hash
        && entry.format == format
    {
        return Some(Rc::clone(&entry.tables));
    }
    let tables = match format.decode(kind, bytes) {
        Ok(native) if covers_original(&native) => Rc::new(native),
        Ok(_) => {
            forge::log::prelude::error!("[mhgu-sdk] {stem}: native EMC omits original slots");
            return cached.map(|entry| Rc::clone(&entry.tables));
        }
        Err(err) => {
            forge::log::prelude::error!("[mhgu-sdk] {stem}: {err}");
            return cached.map(|entry| Rc::clone(&entry.tables));
        }
    };
    forge::log::prelude::info!(
        "[mhgu-sdk] loaded monster behavior for {stem} ({})",
        format.extension()
    );
    state.resources.insert(
        stem,
        CachedBehavior {
            format,
            hash,
            kind,
            tables: Rc::clone(&tables),
        },
    );
    Some(tables)
}

// sub_826B4 obtains the tables here before it sets the first PC and
// invokes the species initializer. Keep each image alive through destruction:
// GU saves script PCs in several continuation stacks.
#[forge::hook(offset = 0x7109c)]
unsafe fn enemy_cmd_tables(actor: u32) -> u32 {
    let original = original!(actor);
    if !on_game_thread() {
        return original;
    }
    let Some(ctx) = (unsafe { MonsterContext::from_raw(actor) }) else {
        return original;
    };
    // Registered species can receive simulation ownership after 826B4.
    // Bind their commands now. GU 82538 still gates execution on ownership.
    let registered = crate::species::registered(ctx.kind());
    if !ctx.locally_owned() && !registered {
        return original;
    }
    let state = unsafe { state_mut() };
    if let Some(tables) = state.native_actors.get(&actor) {
        return tables.as_ptr();
    }
    let stem = if registered {
        format!("em{:03}_{:02}", ctx.kind().base_id(), ctx.kind().sub_id())
    } else if let Some(stem) = ctx.character().class_name().and_then(|name| name.strip_prefix('u')) {
        stem.to_ascii_lowercase()
    } else {
        return original;
    };
    let Some(tables) =
        (unsafe { load_behavior(state, stem, ctx.kind().get(), original) })
    else {
        return original;
    };
    let ptr = tables.as_ptr();
    state.native_actors.insert(actor, tables);
    ptr
}

unsafe fn ensure_actor_emc_bound(state: &mut RegistryState, actor: u32, kind: MonsterKind) {
    let Some(overlay) = state.match_emc_overlay(kind) else {
        return;
    };
    if state.actor_emc_bindings.iter().any(|b| b.actor == actor) {
        return;
    }
    let cur_tables_ptr = unsafe { *(actor.wrapping_add(29428) as *const u32) };
    if cur_tables_ptr == 0 {
        return;
    }
    let orig_tables = unsafe { *(cur_tables_ptr as *const [*const *const u8; 21]) };
    let mut new_tables = orig_tables;
    let mut table_vecs: Vec<Vec<*const u8>> = Vec::new();
    let entries = unsafe { overlay.entries() };

    for table_id in 0..21u8 {
        let max_override = entries
            .iter()
            .filter(|e| e.table == table_id && !e.bytes.is_null() && e.len > 0)
            .map(|e| usize::from(e.index) + 1)
            .max();
        let Some(min_len) = max_override else {
            continue;
        };
        let orig_arr = orig_tables[usize::from(table_id)];
        let mut orig_len = 0usize;
        if !orig_arr.is_null() {
            while orig_len < 256 && unsafe { !(*orig_arr.add(orig_len)).is_null() } {
                orig_len += 1;
            }
        }
        let total = orig_len.max(min_len);
        let mut vec = Vec::with_capacity(total + 1);
        for idx in 0..total {
            let ptr = if idx < orig_len && !orig_arr.is_null() {
                unsafe { *orig_arr.add(idx) }
            } else {
                core::ptr::null()
            };
            vec.push(ptr);
        }
        vec.push(core::ptr::null());
        for e in entries {
            if e.table == table_id && !e.bytes.is_null() && e.len > 0 {
                vec[usize::from(e.index)] = e.bytes;
            }
        }
        new_tables[usize::from(table_id)] = vec.as_ptr();
        table_vecs.push(vec);
    }

    let boxed_tables = Box::new(new_tables);
    let new_ptr = (&*boxed_tables) as *const [*const *const u8; 21] as u32;
    unsafe {
        *(actor.wrapping_add(29428) as *mut u32) = new_ptr;
    }
    state.actor_emc_bindings.push(ActorEmcBinding {
        actor,
        orig_tables: cur_tables_ptr,
        kind,
        _tables: boxed_tables,
        _table_vecs: table_vecs,
    });
}

#[forge::hook(offset = 0x82f80)]
unsafe fn emc_interpret(actor: u32, mode: u32, out_status: *mut u32) -> u32 {
    if !on_game_thread() {
        return original!(actor, mode, out_status);
    }
    let state = unsafe { state_mut() };
    if state.emc_overlays.is_empty() && state.predicates.is_empty() && state.effects.is_empty() {
        return original!(actor, mode, out_status);
    }
    let Some(mut ctx) = (unsafe { MonsterContext::from_raw(actor) }) else {
        return original!(actor, mode, out_status);
    };
    if ctx.locally_owned() {
        unsafe { ensure_actor_emc_bound(state, actor, ctx.kind()) };
    }

    let pc_slot = actor.wrapping_add(29432) as *mut u32;
    for _ in 0..256 {
        let pc = unsafe { *pc_slot } as *const u8;
        if !pc.is_null() {
            let op = unsafe { *pc };
            if op == EXT_PRED_OP {
                let sub = unsafe { *pc.add(1) };
                let next = match sub {
                    0x00 => {
                        let pred_id = u32::from_le_bytes(unsafe {
                            [*pc.add(2), *pc.add(3), *pc.add(4), *pc.add(5)]
                        });
                        let arg = u32::from_le_bytes(unsafe {
                            [*pc.add(6), *pc.add(7), *pc.add(8), *pc.add(9)]
                        });
                        if state.eval_predicate(&ctx, PredicateId(pred_id), arg) {
                            Some(unsafe { pc.add(10) })
                        } else {
                            unsafe { skip_ext_pred_branch(pc.add(10), true) }
                        }
                    }
                    0x02 => unsafe { skip_ext_pred_branch(pc.add(2), false) },
                    0xFF => Some(unsafe { pc.add(2) }),
                    _ => Some(unsafe { pc.add(2) }),
                };
                if let Some(n) = next {
                    unsafe { *pc_slot = n as u32 };
                    if !out_status.is_null() {
                        unsafe { *out_status = 1 };
                    }
                    continue;
                }
            } else if op == EXT_EFFECT_OP {
                let eff_id =
                    u32::from_le_bytes(unsafe { [*pc.add(1), *pc.add(2), *pc.add(3), *pc.add(4)] });
                let arg =
                    u32::from_le_bytes(unsafe { [*pc.add(5), *pc.add(6), *pc.add(7), *pc.add(8)] });
                let _ = state.apply_effect(&mut ctx, EffectId(eff_id), arg);
                unsafe { *pc_slot = pc.add(9) as u32 };
                if !out_status.is_null() {
                    unsafe { *out_status = 1 };
                }
                continue;
            }
        }

        let ret = original!(actor, mode, out_status);
        let after = ret as *const u8;
        if !after.is_null() {
            let op_after = unsafe { *after };
            if op_after == EXT_PRED_OP || op_after == EXT_EFFECT_OP {
                unsafe { *pc_slot = ret };
                if !out_status.is_null() {
                    unsafe { *out_status = 1 };
                }
                continue;
            }
        }
        return ret;
    }
    unsafe { *pc_slot }
}

#[forge::hook(offset = 0xc9d98)]
unsafe fn enemy_dtor(actor: u32) -> i32 {
    if on_game_thread() {
        let observers = DESTROY_OBSERVERS.with(|list| list.clone());
        for cb in observers {
            cb(actor);
        }
        unsafe { mhgu_sdk::monster::world::retire(actor) };
    }
    let result = original!(actor);
    if on_game_thread() {
        let state = unsafe { state_mut() };
        state.seen_actors.retain(|(seen, _)| *seen != actor);
        state.actor_emc_bindings.retain(|b| b.actor != actor);
        state.native_actors.remove(&actor);
    }
    result
}

static HUNTER_HIT_HANDLERS: Shared<Vec<(MonsterKind, HunterHitFn)>> = Shared::new(Vec::new());
static HUNTER_HIT_INSTALLED: AtomicBool = AtomicBool::new(false);

// 97DDC calls 99DB8 with reset=1 when a part actually crosses its threshold.
#[forge::hook(offset = 0x99db8)]
unsafe fn reset_part(actor: u32, part: u32, reset: u32) -> u32 {
    let result = original!(actor, part, reset);
    if reset == 1
        && part < 8
        && let Some(mut ctx) = unsafe { MonsterContext::from_raw(actor) }
    {
        let state = unsafe { &*STATE.0.get() };
        if let Some(hooks) = state.match_hooks(&ctx)
            && let Some(on_event) = hooks.on_event
        {
            unsafe {
                on_event(
                    &mut ctx,
                    BehaviorEvent::PartThresholdCrossed { part: part as u8 },
                );
            }
        }
    }
    result
}

// GU 178B00 writes a per-hunter pending record after collision/guard checks.
#[forge::hook(offset = 0x178b00)]
unsafe fn hunter_hit(manager: u32, hit_raw: u32, hunter: u32, point: u32, from: u32, to: u32) -> u32 {
    // GU reaction 65 returns before initializing the pending record.
    let owner = unsafe {
        let monster_contact = *((hit_raw + 58) as *const u8) != 65
            && *((hit_raw + 16) as *const u8) == 1
            && *((hit_raw + 109) as *const u8) == 2;
        monster_contact
            .then(|| MonsterContext::from_raw(*((hit_raw + 12) as *const u32)))
            .flatten()
    };
    let result = original!(manager, hit_raw, hunter, point, from, to);
    if let Some(ctx) = owner {
        let kind = ctx.kind();
        let callback = HUNTER_HIT_HANDLERS.with(|handlers| {
            handlers
                .iter()
                .find(|&&(k, _)| k == kind)
                .map(|&(_, cb)| cb)
        });
        if let Some(cb) = callback {
            let mut hit = unsafe { HunterHit::new(hunter, hit_raw) };
            cb(&ctx, &mut hit);
        }
    }
    result
}

unsafe extern "C" fn register_hunter_hit(kind: MonsterKind, callback: HunterHitFn) -> bool {
    if !on_game_thread() {
        return false;
    }
    HUNTER_HIT_HANDLERS.with(|handlers| {
        if !handlers
            .iter()
            .any(|&(k, cb)| k == kind && cb as usize == callback as usize)
        {
            handlers.push((kind, callback));
        }
    });
    if !HUNTER_HIT_INSTALLED.swap(true, Ordering::AcqRel) {
        forge::install_hook!(forge::mem::text_addr(), hunter_hit);
    }
    true
}

static SERVICE: ServiceV1 = ServiceV1 {
    register_hooks,
    register_profile,
    register_program,
    register_predicate,
    register_effect,
    register_middleware,
    upsert_hooks,
    upsert_profile,
    upsert_program,
    upsert_predicate,
    upsert_effect,
    unregister_hooks,
    unregister_profile,
    unregister_program,
    register_emc_overlay,
    upsert_emc_overlay,
    unregister_emc_overlay,
};

static HIT_SERVICE: hit::Service = hit::Service {
    register: register_hunter_hit,
};

static DAMAGE_HANDLERS: Shared<BTreeMap<MonsterKind, DamageQueuedFn>> = Shared::new(BTreeMap::new());
static DAMAGE_INSTALLED: AtomicBool = AtomicBool::new(false);
static ATTACK_BONUSES: Shared<BTreeMap<MonsterKind, AttackRateBonusFn>> =
    Shared::new(BTreeMap::new());
static ATTACK_BONUS_INSTALLED: AtomicBool = AtomicBool::new(false);
static DAMAGE_CREDITS: Shared<BTreeMap<MonsterKind, DamageCreditFn>> = Shared::new(BTreeMap::new());
static DAMAGE_CREDIT_INSTALLED: AtomicBool = AtomicBool::new(false);

// GU queues aggro with the hit's attacker kind and roster slot, before merging damage.
#[forge::hook(offset = 0x9dd40)]
unsafe fn credit_damage(actor: u32, kind: u32, slot: u32, amount: i32, mode: i32) -> u32 {
    let result = original!(actor, kind, slot, amount, mode);
    if amount > 0
        && on_game_thread()
        && let Some(ctx) = unsafe { MonsterContext::from_raw(actor) }
        && ctx.locally_owned()
        && let Some(callback) = DAMAGE_CREDITS.with(|handlers| handlers.get(&ctx.kind()).copied())
    {
        callback(&ctx, if kind == 0 && slot < 4 { slot as u8 } else { u8::MAX });
    }
    result
}

unsafe extern "C" fn register_damage_credit(kind: MonsterKind, callback: DamageCreditFn) -> bool {
    if !on_game_thread() {
        return false;
    }
    let registered = DAMAGE_CREDITS.with(|handlers| match handlers.entry(kind) {
        alloc::collections::btree_map::Entry::Occupied(entry) => {
            *entry.get() as usize == callback as usize
        }
        alloc::collections::btree_map::Entry::Vacant(entry) => {
            entry.insert(callback);
            true
        }
    });
    if registered && !DAMAGE_CREDIT_INSTALLED.swap(true, Ordering::AcqRel) {
        forge::install_hook!(forge::mem::text_addr(), credit_damage);
    }
    registered
}

// GU queues each contact independently here, before actor update combines part damage.
#[forge::hook(offset = 0x9d6f8)]
unsafe fn queue_damage(actor: u32, part: u32, amount: i32, mode: i32) -> i32 {
    let accepted = original!(actor, part, amount, mode);
    if accepted <= 0 || part >= 8 || !on_game_thread() {
        return accepted;
    }
    let Some(ctx) = (unsafe { MonsterContext::from_raw(actor) }) else {
        return accepted;
    };
    damage::accepted(&ctx, part as u8, accepted as u32);
    if ctx.locally_owned()
        && let Some(callback) = DAMAGE_HANDLERS.with(|handlers| handlers.get(&ctx.kind()).copied())
    {
        callback(&ctx, part as u8, accepted);
    }
    accepted
}

unsafe extern "C" fn register_damage(kind: MonsterKind, callback: DamageQueuedFn) -> bool {
    if !on_game_thread() {
        return false;
    }
    let registered = DAMAGE_HANDLERS.with(|handlers| match handlers.get(&kind) {
        Some(existing) => *existing as usize == callback as usize,
        None => {
            handlers.insert(kind, callback);
            true
        }
    });
    if registered {
        install_damage_queue();
    }
    registered
}

fn install_damage_queue() {
    if !DAMAGE_INSTALLED.swap(true, Ordering::AcqRel) {
        forge::install_hook!(forge::mem::text_addr(), queue_damage);
    }
}

// 169548 reads status +900 for monster-owned contacts. C0528 rewrites it
// before this hook applies the registered bonus, so the bonus cannot stack.
#[forge::hook(offset = 0xc0528)]
unsafe fn refresh_attack_rate(actor: u32) -> u32 {
    let result = original!(actor);
    if on_game_thread()
        && let Some(ctx) = unsafe { MonsterContext::from_raw(actor) }
        && let Some(callback) = ATTACK_BONUSES.with(|handlers| handlers.get(&ctx.kind()).copied())
    {
        let bonus = callback(&ctx);
        if bonus.is_finite() && bonus != 0. {
            unsafe {
                let status = (actor.wrapping_add(5160) as *const u32).read();
                let rate = status.wrapping_add(900) as *mut f32;
                rate.write((rate.read() + bonus).max(0.));
            }
        }
    }
    result
}

unsafe extern "C" fn register_attack_bonus(kind: MonsterKind, callback: AttackRateBonusFn) -> bool {
    if !on_game_thread() {
        return false;
    }
    let registered = ATTACK_BONUSES.with(|handlers| match handlers.get(&kind) {
        Some(existing) => *existing as usize == callback as usize,
        None => {
            handlers.insert(kind, callback);
            true
        }
    });
    if registered && !ATTACK_BONUS_INSTALLED.swap(true, Ordering::AcqRel) {
        forge::install_hook!(forge::mem::text_addr(), refresh_attack_rate);
    }
    registered
}

static DAMAGE_SERVICE: hit::DamageService = hit::DamageService {
    register_queued: register_damage,
    register_credit: register_damage_credit,
    register_attack_bonus,
};

static EMC_QUERIES: Shared<BTreeMap<MonsterKind, EmcQueryFn>> = Shared::new(BTreeMap::new());

unsafe extern "C" fn register_emc_query_entry(kind: MonsterKind, query: EmcQueryFn) -> bool {
    if !on_game_thread() || !kind.is_valid_large() {
        return false;
    }
    EMC_QUERIES.with(|map| match map.get(&kind) {
        Some(existing) => *existing as usize == query as usize,
        None => {
            map.insert(kind, query);
            true
        }
    })
}

pub(crate) fn dispatch_emc_query(actor: u32, selector: u32) -> Option<i32> {
    if !on_game_thread() {
        return None;
    }
    let ctx = unsafe { MonsterContext::from_raw(actor) }?;
    let handler = EMC_QUERIES.with(|map| map.get(&ctx.kind()).copied())?;
    Some(handler(&ctx, selector as u8))
}

static QUERY_SERVICE: QueryServiceV1 = QueryServiceV1 {
    register: register_emc_query_entry,
};

static DESTROY_OBSERVERS: Shared<Vec<MonsterDestroyFn>> = Shared::new(Vec::new());

unsafe extern "C" fn register_destroy_observer(callback: MonsterDestroyFn) -> bool {
    if !on_game_thread() {
        return false;
    }
    DESTROY_OBSERVERS.with(|list| {
        if !list.iter().any(|existing| *existing as usize == callback as usize) {
            list.push(callback);
        }
    });
    true
}

static DESTROY_SERVICE: DestroyServiceV1 = DestroyServiceV1 {
    register: register_destroy_observer,
};

pub(super) fn install(base: u32) {
    use mhgu_sdk::monster::{
        direction,
        services::{MonsterBehaviorV2, MonsterBehaviorV3, MonsterCombatV1, MonsterCombatV2},
    };
    damage::publish();
    network::install();
    unsafe {
        static COMBAT: MonsterCombatV2 = MonsterCombatV2 {
            base: MonsterCombatV1 {
                hit: &HIT_SERVICE,
                damage: &DAMAGE_SERVICE,
                ailments: &crate::monster_ailments::SERVICE,
                directions: &direction::API,
            },
            register: crate::species::response::register_combat,
        };
        COMBAT.publish();
        static BEHAVIOR: MonsterBehaviorV3 = MonsterBehaviorV3 {
            base: MonsterBehaviorV2 {
                behavior: &SERVICE,
                query: &QUERY_SERVICE,
                destroy: &DESTROY_SERVICE,
            },
            register: crate::species::response::register_behavior,
        };
        BEHAVIOR.publish();
    }
    forge::install_hook!(base, action_dispatch);
    forge::install_hook!(base, enemy_update);
    forge::install_hook!(base, enemy_cmd_tables);
    forge::install_hook!(base, emc_interpret);
    forge::install_hook!(base, enemy_dtor);
    forge::install_hook!(base, reset_part);
}
