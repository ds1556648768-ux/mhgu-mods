//! Port-kit release inputs, not a client plugin or a gameplay entry point.
//! Retain the native task layout boundary: 53/day and 54/night are source
//! identities, not destination GU map IDs. Each new encounter owns fresh state.
#[path = "../build/t126-inputs/pair/53/encounter.rs"]
mod day;
#[path = "../build/t126-inputs/pair/54/encounter.rs"]
mod night;

#[derive(Clone, Copy)]
pub enum SourceLayout {
    Day53,
    Night54,
    /// Official #55917, separately mapped to the existing day-only GU m70 provider.
    Ruins97Daylight,
}

pub struct PairState {
    inner: LayoutState,
}

enum LayoutState { Day(day::Progress), Night(night::Progress) }

impl PairState {
    pub(crate) fn supplemental_goals(layout: SourceLayout) -> Option<Self> {
        let inner = match layout {
            SourceLayout::Day53 => LayoutState::Day(day::Progress::default()),
            SourceLayout::Night54 => LayoutState::Night(night::Progress::default()),
            // #55917 is an independent native Slay2, with no #54849 supplemental goals.
            SourceLayout::Ruins97Daylight => return None,
        };
        Some(Self { inner })
    }
    /// Call from confirmed host spawn with its actual unique nonzero generation.
    pub fn spawn_receipt(&mut self, set: &str, species: u16, generation: u64) -> bool {
        match &mut self.inner {
            LayoutState::Day(p) => p.spawn(set, species, generation),
            LayoutState::Night(p) => p.spawn(set, species, generation),
        }
    }
    /// Slayed only; no route from capture, unload or generic death.
    pub fn slay_receipt(&mut self, generation: u64) -> bool {
        match &mut self.inner {
            LayoutState::Day(p) => p.slay(generation),
            LayoutState::Night(p) => p.slay(generation),
        }
    }
    pub fn original_damage_verdict(&mut self, generation: u64, target: u16) {
        match &mut self.inner {
            LayoutState::Day(p) => p.damage_verdict(generation, target),
            LayoutState::Night(p) => p.damage_verdict(generation, target),
        }
    }
    pub fn complete(&self) -> bool {
        match &self.inner {
            LayoutState::Day(p) => p.complete(),
            LayoutState::Night(p) => p.complete(),
        }
    }
    pub fn subgoal_conditions(&self) -> [bool; 2] {
        match &self.inner {
            LayoutState::Day(p) => p.conditions(),
            LayoutState::Night(p) => p.conditions(),
        }
    }
    // Do not export a payout method before a verified payout entry and the
    // registered material IDs exist. All lanes are currently disabled.
}

pub struct State {
    pub table: u16,
    pub key: u8,
    pub main: Option<u8>,
    pub tickets: &'static [u8],
}
// Consume only the native em155 source-controlled selector and query generation.
include!("../build/t126-inputs/em155-true-selectors/generated/generated.rs");
include!("../build/t126-inputs/em155-true-selectors/generated/families.rs");
pub mod host_readback {
    include!("../build/t126-inputs/host-readback.rs");
}

/// Decode a committed band and a single original 5-bit ticket, never reroll
/// missing leaves. The actual GU interpreter owns the draw in the mounted image.
pub fn source_choice(table: u16, band: u8, ticket: u8) -> Option<u8> {
    if ticket >= 32 || band >= 5 { return None; }
    let state = STATES.iter().find(|s| s.table == table && s.key == 0)?;
    state.tickets.get(usize::from(band)*32 + usize::from(ticket)).copied()
}

/// Require the selector emitted by the shared compiler and its matching
/// source-selected readback. Unselected paired candidates never unlock play.
pub fn combat_inputs_ready() -> bool {
    // Source routing is compiled, but the full vslot phase/flag producer
    // has not yet been attached to the native controller.
    const ORIGINAL_EM155_CONTROLLER_VERIFIED: bool = false;
    ORIGINAL_EM155_CONTROLLER_VERIFIED && crate::source_meter::SOURCE_METER_RUNTIME_BOUND
        && [245, 246, 247, 248, 249, 250, 383].iter().copied().eq(STATES.iter().map(|state| state.table))
        && STATES.iter().all(|state| state.main.is_some())
        && host_readback::STATE3_ENTRY.is_some()
        && host_readback::READBACK_MAIN_COUNT == STATES.len()
        && host_readback::READBACK_DTT_GROUP.is_some()
}

#[cfg(all(feature = "actor-edge", target_arch = "arm", target_endian = "little"))]
pub(crate) fn native_generation(spawn: mhgu_sdk::entity::MonsterSpawn) -> Option<u64> {
    if spawn.kind != day::SPECIES || spawn.set_id == u16::MAX {
        return None;
    }
    // A quest-scoped GU identity; the outer run owns a new PairState each hunt.
    Some(1 + (u64::from(spawn.set_id) << 8) + u64::from(spawn.revision))
}

#[cfg(all(feature = "actor-edge", target_arch = "arm", target_endian = "little"))]
impl PairState {
    pub(crate) fn observe_host_spawn(&mut self, slot: usize, spawn: mhgu_sdk::entity::MonsterSpawn) -> bool {
        let names = match &self.inner {
            LayoutState::Day(_) => day::SETS,
            LayoutState::Night(_) => night::SETS,
        };
        if let (Some(name), Some(id)) = (names.get(slot), native_generation(spawn)) {
            self.spawn_receipt(name, spawn.kind, id)
        } else {
            false
        }
    }
    pub(crate) fn observe_native_damage_success(&mut self, spawn: mhgu_sdk::entity::MonsterSpawn, target: u16) {
        if let Some(id) = native_generation(spawn) {
            self.original_damage_verdict(id, target);
        }
    }
    pub(crate) fn observe_committed_slay(&mut self, spawn: mhgu_sdk::entity::MonsterSpawn) -> bool {
        native_generation(spawn).is_some_and(|id| self.slay_receipt(id))
    }
}
