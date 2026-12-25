//! GU owns all hunter, struggle, release and network state. This is only
//! the source monster's request identity and its observed retail edges.
use super::{ActionId,MonsterContext,receipts};
use crate::target_action::{TargetAction,TargetHunter};
use mhgu_sdk::monster::{MonsterKind,TransitionMode,species::{MonsterBase,ResourceSlot as R,ResourceSource,SpeciesDefinition}};

use crate::ds_sdk::archive_preload;
pub use crate::ds_sdk::archive_preload::{QuestError,Status};
pub const DONOR:&core::ffi::CStr=c"arc\\enemy\\em043_00";
#[cfg(not(feature="common-large"))]
pub const DONOR_SLOTS:[R;7]=[R::TailModel,R::OptionalMotion,R::Carve0,R::Carve1,R::Carve2,R::Carve3,R::Carve4];

#[cfg(feature="common-large")]
pub const DONOR_SLOTS:[R;2]=[R::TailModel,R::OptionalMotion];

/// One dependency for both anchors, owned by the quest loader, never by
/// either spawned actor. Drop on cancellation or exit on the game thread.
#[must_use]
pub struct TailArchive {
    epoch:u32,
    pin:archive_preload::QuestPin,
}
impl TailArchive {
    /// # Safety
    /// Only after species registration and before the first resource read.
    /// The caller owns a fresh quest generation and live GU 1.4 managers.
    pub unsafe fn begin(base:u32,epoch:u32)->Result<Self,QuestError> {
        let mut pin=archive_preload::QuestPin::new();
        unsafe {pin.begin(epoch,base,DONOR,crate::species::SPECIES,&DONOR_SLOTS)}?;
        Ok(Self{epoch,pin})
    }

    /// # Safety
    /// Poll outside resource hooks on the same thread. Only Ready allows
    /// the loader to release the first consumer, never WaitingKey/Pending.
    pub unsafe fn poll(&self,epoch:u32)->Result<Status,QuestError> {
        unsafe {self.pin.poll(epoch)}
    }
}
impl Drop for TailArchive {
    fn drop(&mut self) {self.pin.end(self.epoch);}
}

pub fn compatible(species:&SpeciesDefinition)->bool {
    #[cfg(feature="common-large")] if species.base!=MonsterBase::CommonLarge{return false}
    #[cfg(not(feature="common-large"))] {
        let MonsterBase::Native(base)=species.base else {return false};
        if base!=MonsterKind::large(43,0).unwrap(){return false}
    }
    let ResourceSource::Custom(resources)=species.resources else {return false};
    if species.id!=crate::species::SPECIES {return false;}
    let present=|slot:R|resources.iter().any(|r|r.slot as u8==slot as u8);
    // Do not accept inherited bank names as retargeting evidence.
    if ![R::Motion0,R::Motion2,R::Motion3,R::Motion4,R::Attack,R::HitSize,R::Commands,
        R::Body,R::Tuning,R::BaseParameters]
        .into_iter().chain(DONOR_SLOTS).all(present) {return false;}
    #[cfg(feature="common-large")]
    if ![R::Parts,R::Carve0,R::Carve1,R::Carve2,R::Carve3,R::Carve4].into_iter().all(present){return false;}
    #[cfg(feature="native43")]
    {
        use crate::species::*;
        // Retain GU logical 3 for both the native bite and the independent
        // C24D8 event. The linked Frontier table has a separate namespace.
        present(R::Motion1) && SPECIES_NATIVE43==species.id &&
        FRONTIER_JOINT[19]==3 && FRONTIER_JOINT[20]==4 &&
        {
            #[cfg(feature="source-main")]
            { crate::world_contact::linked_partition61(&FRONTIER_ROW) }
            #[cfg(not(feature="source-main"))]
            { FRONTIER_ROW.iter().enumerate().all(|(i,&v)|v as usize==98+i) && NATIVE43_HDE_COUNT==137 }
        } && ACTIVE_BODY_ROWS.len()==FRONTIER_ROW.len() && resources.len()==RESOURCES_NATIVE43.len() &&
        resources.iter().zip(RESOURCES_NATIVE43).all(|(a,b)|a.slot as u8==b.slot as u8 && a.path==b.path)
    }
    #[cfg(not(feature="native43"))]
    {false}
}

#[derive(Clone,Copy)]
pub(super) struct Reader(pub(super) u32);
impl Reader {
    /// # Safety
    /// The base is Forge's live GU 1.4 ARM text address.
    pub(super) unsafe fn new(base:u32)->Self {Self(base)}
}

#[derive(Clone, Copy)]
struct NativeStep {
    action: ActionId,
    seed: u16,
    clip: Option<u16>,
    ended: bool,
}

impl NativeStep {
    fn new(action: ActionId, seed: u16) -> Self {
        Self { action, seed, clip: None, ended: false }
    }

    fn observe(&mut self, clip: u16, ended: bool) {
        let expected = match (self.action.group, self.action.slot) {
            (8, 0) => matches!(clip, 527 | 526),
            (8, 10) => matches!(clip, 539 | 540),
            (9, 0) => clip == 526,
            (9, 1 | 3) => matches!(clip, 528 | 526),
            (9, 2) => clip == 529,
            (16, 4 | 5) => clip == 544,
            (16, 6) => clip == 545,
            (16, 11) => clip == 2,
            _ => false,
        };
        if expected {
            self.ended = ended || (self.clip == Some(clip) && self.ended);
            self.clip = Some(clip);
        }
    }

    fn started_bite_continuation(self, current_clip: u16) -> bool {
        // E7FB7C starts 526 and may submit 9:0 / 1:7 on that same tick.
        self.clip == Some(526) || (self.clip == Some(528) && current_clip == 526)
    }

    fn can_advance(self, next: ActionId, current_clip: u16) -> bool {
        match ((self.action.group, self.action.slot), (next.group, next.slot)) {
            ((8, 0), (9, 1 | 3)) => self.clip == Some(526),
            ((8, 10), (16, 4)) => self.clip == Some(540),
            ((9, 1 | 3), (9, 0)) => self.started_bite_continuation(current_clip),
            ((9, 0), (9, 1..=3)) => self.clip == Some(526),
            ((16, 4), (16, 5)) | ((16, 5), (16, 6)) => self.clip == Some(544),
            ((16, 6), (16, 11)) => self.clip == Some(545),
            ((16, 11), (16, 11)) => self.clip == Some(2),
            _ => false,
        }
    }

    fn ends_retail_lane(self, clip: u16, ended: bool) -> bool {
        // Retail vslot247 is 75224. E7FD5C and E80504 take that return
        // with a real terminal sample, before the next idle clip starts.
        let terminal = match (self.action.group, self.action.slot) {
            (9, 2) => 529,
            (16, 11) => 2,
            _ => return false,
        };
        self.clip == Some(terminal) && (self.ended || (clip == terminal && ended))
    }

    fn is_failed_edge(self, next: ActionId, current_clip: u16) -> bool {
        match ((self.action.group, self.action.slot), (next.group, next.slot)) {
            ((8, 0), (1, 7)) => self.clip == Some(526),
            ((8, 10), (1, 7)) => self.clip == Some(540),
            ((9, 0), (1, 7)) => self.clip == Some(526),
            ((9, 1 | 3), (1, 7)) => self.started_bite_continuation(current_clip),
            ((16, 5), (1, 19)) => self.clip == Some(544),
            ((16, 6), (1, 19)) => self.clip == Some(545),
            _ => false,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Attempt {
    source: ActionId,
    hunter: TargetHunter,
    life: receipts::Life,
    slot: u8,
    area: u8,
    owner: mhgu_sdk::entity::MonsterSpawn,
    actor: u32,
    cursor: Option<(u8, u8, u32)>,
    source_seed: u16,
    step: Option<NativeStep>,
    followup_seen: bool,
    locked: bool,
    last_struggle: Option<((u16, u16), u8)>,
    struggle_depleted: bool,
    exiting: Option<(ActionId,u16)>,
}

pub(super) enum Outcome { Waiting, Locked(TargetHunter), Miss, Interrupted, NativeEnd }

impl Attempt {
    fn front(&self) -> ActionId {
        ActionId::new(8, if self.source.slot == 216 { 0 } else { 10 })
    }

    pub(super) fn issue(ctx: &mut MonsterContext<'_>, source: ActionId, target: TargetHunter,
                        reader: Reader) -> Option<Self> {
        if cfg!(feature="common-large") || ctx.current_action() != source || source.group != 3 || !receipts::retail_owned(ctx) { return None; }
        // This native front can request donor-dependent optional clips.
        // Do not admit it using registration keys or ready flags from a previous spawn.
        super::source_root_receipt(ctx)?;
        let kind = TargetAction::from_slot(source.slot)?;
        let key = crate::native_motion::source_key(source)?;
        if !matches!((kind, key), (TargetAction::M137, (3, 6)) | (TargetAction::M165, (3, 76))) {
            return None;
        }
        let successors = if key == (3, 6) { [7, 8] } else { [77, 78] };
        if !successors.into_iter().all(|child| crate::species::DERIVATIVES.contains(&(key, (3, child), 4))
            && crate::species::ROUTES.iter().any(|row| row.1 == (3, child))) { return None; }
        let life = receipts::registered_life(ctx, target)?;
        // Source hunter index and GU roster order are independent.
        let slot=(0..4).find(|&slot| unsafe {
            crate::ds_sdk::predation::life_at(reader.0,life.quest,slot)==Some(life)
        })?;
        let attempt = Self {
            source, hunter: target, life, slot, area: ctx.character().area(),
            owner: ctx.spawn(), actor: ctx.actor_address(), cursor: ctx.emc_position(),
            source_seed: ctx.action_seed(), step: None, followup_seen: false, locked: false, last_struggle: None,
            struggle_depleted: false, exiting: None,
        };
        // Bind the roster slot and Life before submitting the native front.
        let initial=unsafe { crate::ds_sdk::predation::observe(reader.0, ctx, life, slot) }?;
        // A prior holder (including the same actor) is not a new attack.
        // Entry can precede the holder write. Never take over an existing
        // 64:38 / 64:81 transition while the source still reads FFFF.
        if initial.holder_set_id!=u16::MAX || matches!(initial.action,(64,38|81)|(128,_)) {return None;}
        // Both retail fronts pass the raw type/slot to C7318 and C7640.
        // Track the selected hunter in GU's direct-player mode before entry.
        ctx.track_hunter(slot);
        if ctx.primary_hunter()!=Some(slot)
            || ctx.primary_hunter_actor()?.actor_address()!=life.hunter {return None;}
        ctx.request_action(attempt.front(), TransitionMode::Normal).then_some(attempt)
    }

    fn released(&self, holder: u16, hunter_action: (u16, u16), current: ActionId) -> Outcome {
        // The hunter can leave its own held action after the monster
        // returns through 75224. FFFF is the committed hold-ID clear.
        let hold_action = matches!(
            hunter_action,
            (64, 38 | 81) | (128, 0..=2 | 5..=10 | 12 | 13 | 15..=19)
        );
        match holder {
            u16::MAX if !hold_action => {
                if self.struggle_depleted { Outcome::Interrupted } else { Outcome::NativeEnd }
            }
            owner if (owner == self.owner.set_id || owner == u16::MAX) && current.group == 0 => Outcome::Waiting,
            _ => Outcome::Interrupted,
        }
    }

    pub(super) fn sample(&mut self, ctx: &MonsterContext<'_>, reader: Reader) -> Outcome {
        use Outcome::*;
        if ctx.actor_address() != self.actor || ctx.spawn() != self.owner || !receipts::retail_owned(ctx)
            || ctx.character().area() != self.area
            || receipts::registered_life(ctx, self.hunter) != Some(self.life)
        {
            return Interrupted;
        }
        let Some(hold) = (unsafe { crate::ds_sdk::predation::observe(reader.0, ctx, self.life, self.slot) })
            else { return Interrupted };
        let holder = hold.holder_set_id;
        if holder != u16::MAX && holder != self.owner.set_id {return Interrupted;}
        let remaining = hold.struggle_remaining;
        let held = holder == self.owner.set_id && hold.action.0 == 128 && (hold.mode1 || hold.mode3);
        if self.locked && held {
            if self.last_struggle.is_some_and(|(action, count)| action == hold.action && count > 0)
                && remaining == 0
            {
                self.struggle_depleted = true;
            }
            self.last_struggle = Some((hold.action, remaining));
        } else {
            self.last_struggle = None;
        }

        let current = ctx.current_action();
        let previous = ctx.previous_action();
        let seed = ctx.action_seed();
        let character = ctx.character();
        let clip = character.packed_motion();
        let ended = character.motion_ended();

        if let Some(edge) = self.exiting {
            if edge != (current,seed) {return Interrupted;}
            return self.released(holder, hold.action, current);
        }

        let mut step = if let Some(step) = self.step {
            if (step.action, step.seed) == (current, seed) {
                step
            } else {
                if previous != step.action { return Interrupted; }
                if step.is_failed_edge(current, clip) {
                    return if self.locked { Interrupted } else { Miss };
                }
                if matches!((current.group, current.slot), (0, 0..=2))
                    && self.locked && step.ends_retail_lane(clip, ended)
                {
                    self.exiting = Some((current,seed));
                    return self.released(holder, hold.action, current);
                }
                if !step.can_advance(current, clip) { return Interrupted; }
                NativeStep::new(current, seed)
            }
        } else {
            if current == self.source {
                return if ctx.emc_position() == self.cursor && seed == self.source_seed {
                    Waiting
                } else {
                    Interrupted
                };
            }
            if current != self.front() || previous != self.source { return Interrupted; }
            NativeStep::new(current, seed)
        };
        step.observe(clip, ended);
        self.step = Some(step);

        // The native front and its C7640-qualified edge are confirmed by
        // the tracked path. 64:38 also satisfies C7318(1), but it is an
        // entry action. Wait for the same Set ID's actual group 128 hold.
        self.followup_seen |= matches!(
            (current.group, current.slot, step.clip),
            (9, 1 | 3, Some(528)) | (16, 4 | 5, Some(544)) | (16, 6, Some(545))
        );
        if !self.locked && held && self.followup_seen {
            self.locked = true;
            self.last_struggle = Some((hold.action, remaining));
            return Locked(self.hunter);
        }
        Waiting
    }
}
