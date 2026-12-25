//! Source em155 3:6 and 3:76. The caller scopes inputs and commits to the
//! current monster, hunter generations, native action and source tick.

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TargetAction {
    M137,
    M165,
}

impl TargetAction {
    pub const fn from_slot(slot: u8) -> Option<Self> {
        match slot {
            216 => Some(Self::M137),
            217 => Some(Self::M165),
            _ => None,
        }
    }

    /// Source v670 requests either motion with frame 0 and blend argument 0.
    pub const fn motion(self) -> u8 {
        match self {
            Self::M137 => 137,
            Self::M165 => 165,
        }
    }

    fn decision_frame(self) -> f32 {
        match self {
            Self::M137 => 296.0,
            Self::M165 => 452.0,
        }
    }

    /// Negative projection of the same real target controller. The retail adapter
    /// only uses this after independent elimination of every possible held target.
    pub(crate) fn negative_slot(self)->u8{self.successor(false)}
    pub(crate) fn decision_crossed(self,frame:TargetFrame)->bool{
        frame.motion==self.motion()&&frame.crossed(self.decision_frame())
    }
    fn successor(self, holding: bool) -> u8 {
        match (self, holding) {
            (Self::M137, true) => 7,
            (Self::M137, false) => 8,
            (Self::M165, true) => 77,
            (Self::M165, false) => 78,
        }
    }

    /// These events come from actual playback v588 (81090568) and v616
    /// (81090FA2). Run them in the native playback lane; the action logic
    /// itself uses a different vslot. Each enum value is one ordered batch.
    pub fn playback_events(self, frame: TargetFrame) -> [Option<PlaybackEvent>; 2] {
        if frame.motion != self.motion() {
            return [None; 2];
        }
        match self {
            Self::M137 => [
                frame.crossed(150.0).then_some(PlaybackEvent::M137At150),
                frame.crossed(208.0).then_some(PlaybackEvent::Owner90),
            ],
            Self::M165 => [
                frame.crossed(168.0).then_some(PlaybackEvent::M165At168),
                (frame.crossed(300.0) || frame.crossed(370.0))
                    .then_some(PlaybackEvent::Owner80),
            ],
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PlaybackEvent {
    /// 147:10 at source bone 28 with EMD row 137 X/Z and ground-derived Y,
    /// then rows 66 and 51 at the owner position.
    M137At150,
    Owner90,
    /// 147:77, then three row 78 instances and five row 79 instances.
    /// The positions derive from bone 20, the source floor Y and owner yaw.
    M165At168,
    Owner80,
}

#[derive(Clone, Copy)]
pub struct TargetFrame {
    pub epoch: u64,
    pub motion: u8,
    pub current: f32,
    pub advance: f32,
    pub loop_start: Option<f32>,
    pub end: f32,
    /// Verified source controller +516 is zero.
    pub controls_open: bool,
}

impl TargetFrame {
    pub(super) fn valid(self) -> bool {
        self.current.is_finite()
            && self.advance.is_finite()
            && self.advance >= 0.0
            && self.end.is_finite()
            && self.current <= self.end
            && self.loop_start.is_none_or(|start| start.is_finite() && start < self.end)
    }

    /// 81733142, for the fixed source frame thresholds used by these clips.
    fn crossed(self, threshold: f32) -> bool {
        if !self.controls_open || !self.valid() {
            return false;
        }
        let next = self.current + self.advance;
        if next > self.end {
            if let Some(start) = self.loop_start {
                return self.current <= threshold && (next - self.end) + start < self.end;
            }
        }
        self.current <= threshold && next.min(self.end) > threshold
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TargetHunter {
    pub address: u32,
    pub generation: u64,
}

#[derive(Clone, Copy)]
pub struct TargetCandidate {
    pub hunter: TargetHunter,
    pub source_index: u16,
    /// Result of 8182D384(hunter, 0x10000000).
    pub qualified: bool,
}

#[derive(Clone, Copy)]
pub struct TargetOffer {
    pub target: TargetCandidate,
    /// Source hunter +16.
    pub non_player: bool,
    /// Source hunter +0/+1 nonzero and +2266/+2042 zero.
    pub available: bool,
    /// The original 8183EF72(-7, 0) eligibility test returned positive.
    pub admits_hold: bool,
}

pub struct TargetSnapshot {
    /// Original +2739 inhibits the whole acquisition callback.
    pub inhibited: bool,
    /// Source actor +1316.
    pub cached: Option<TargetCandidate>,
    /// Available only when actor +25 is set and +2120 is non-null.
    pub offer: Option<TargetOffer>,
    /// Source hunter array order, with empty or unavailable slots explicit.
    pub hunters: [Option<TargetCandidate>; 8],
}

#[derive(Clone, Copy)]
pub enum OfferUpdate {
    Unchanged,
    Clear,
    Cache(TargetHunter),
}

#[derive(Clone, Copy)]
pub struct TargetSelection {
    pub offer: OfferUpdate,
    pub target: Option<TargetHunter>,
    /// Shared source index written to +1826/+2612 and to both target tuples.
    pub source_index: Option<u8>,
}

impl TargetSnapshot {
    /// 81B4A632 evaluates the pending offer, then the cached target, then
    /// the first qualified slot. A rejected offer may still qualify via
    /// the fallback scan. Only the specific invalid offer clears +25/+2120.
    pub fn select(self) -> TargetSelection {
        let mut offer = OfferUpdate::Unchanged;
        let mut cached = self.cached;
        let target = if self.inhibited {
            None
        } else {
            if let (None, Some(pending)) = (cached, self.offer) {
                if pending.non_player || pending.target.source_index >= 8 {
                    offer = OfferUpdate::Clear;
                } else if pending.available && pending.admits_hold {
                    offer = OfferUpdate::Cache(pending.target.hunter);
                    cached = Some(pending.target);
                }
            }
            cached.filter(|candidate| candidate.qualified)
                .or_else(|| self.hunters.into_iter().flatten().find(|candidate| candidate.qualified))
        };
        TargetSelection {
            offer,
            target: target.map(|candidate| candidate.hunter),
            source_index: target.map(|candidate| candidate.source_index as u8),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TargetTurn {
    /// 816A2DDE(rate, 8), followed by writing the resulting yaw to +8D0.
    TowardCachedPoint { rate: u16 },
    /// 816A2FEA(0x222, 0), including its native steering/root accounting.
    NativeAdvance,
}

#[derive(Clone, Copy)]
pub struct HeldTarget {
    /// Original hunter group/action, read from +21/+20.
    pub action: (u8, u8),
    /// Source distance from owner +AC to hunter +AC.
    pub distance: f32,
}

pub trait TargetActionIo {
    fn turn(&mut self, turn: TargetTurn) -> Option<()>;
    fn target_snapshot(&mut self) -> Option<TargetSnapshot>;

    /// Commit offer changes, the paired target tuples on success, then +520
    /// and the sticky CC4 mask 0x04. A null target overwrites +520 only.
    fn select_target(&mut self, selection: TargetSelection) -> Option<()>;
    fn held_target(&mut self, target: TargetHunter) -> Option<HeldTarget>;

    /// Capture source position and apply 81B4A44C(1), then 81B4A734(2).
    /// Return the resulting +520, which can be null on this branch.
    fn prepare_hold(&mut self, target: TargetHunter) -> Option<Option<TargetHunter>>;

    /// Original +AB3 is zero after the hold preparation.
    fn transition_open(&mut self) -> Option<bool>;

    /// Submit v655 and report that the request was accepted. The host must
    /// observe actual successor entry before running its phase-zero effects.
    fn request_followup(&mut self, group: u8, slot: u8, mode: u8) -> bool;
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Phase {
    Acquire,
    Followup,
    Requested,
    Unavailable,
}

pub struct TargetSequence {
    action: TargetAction,
    turn: TargetTurn,
    phase: Phase,
    held: Option<TargetHunter>,
    last_epoch: Option<u64>,
}

impl TargetSequence {
    /// Construct after the accepted original phase-zero motion/reset.
    /// For M137, start_yaw is (81694CF4(actor +AC, actor +B24), actor yaw).
    /// M165 does not need this bearing; its phase-zero +AAD is set to 1.
    pub fn new(action: TargetAction, start_yaw: Option<(u16, u16)>) -> Option<Self> {
        let turn = match action {
            TargetAction::M137 => {
                let (bearing, facing) = start_yaw?;
                let difference = bearing.wrapping_sub(facing).wrapping_add(0x4000);
                TargetTurn::TowardCachedPoint {
                    rate: difference.min(difference.wrapping_neg()) / 25,
                }
            }
            TargetAction::M165 => TargetTurn::NativeAdvance,
        };
        Some(Self { action, turn, phase: Phase::Acquire, held: None, last_epoch: None })
    }

    pub(crate) fn entered_turn(&self)->TargetTurn{self.turn}
    pub(super) fn fresh_epoch(&self, epoch:u64)->bool {
        self.last_epoch.is_none_or(|last|epoch>last)
    }

    pub fn step(&mut self, frame: TargetFrame, io: &mut impl TargetActionIo) -> Option<()> {
        if self.phase == Phase::Unavailable || frame.motion != self.action.motion() || !frame.valid() {
            return None;
        }
        if !self.fresh_epoch(frame.epoch) {return Some(());}
        self.last_epoch = Some(frame.epoch);
        if self.phase == Phase::Requested {return Some(());}
        let result = self.advance(frame, io);
        if result.is_none() {
            self.phase = Phase::Unavailable;
        }
        result
    }

    fn advance(&mut self, frame: TargetFrame, io: &mut impl TargetActionIo) -> Option<()> {
        if self.phase == Phase::Acquire {
            if frame.controls_open && (90.0..142.0).contains(&frame.current) {
                io.turn(self.turn)?;
            }
            let selected = io.target_snapshot()?.select();
            io.select_target(selected)?;
            self.held = selected.target;

            if !frame.crossed(self.action.decision_frame()) {
                return Some(());
            }
            self.phase = Phase::Followup;
        }

        // Phase 2 is entered on the crossing tick and re-evaluates +520 on
        // subsequent ticks if +AB3 prevented the native request.
        let mut holding = false;
        if let Some(hunter) = self.held {
            let held = io.held_target(hunter)?;
            if held.action == (2, 158) {
                if !held.distance.is_finite() || held.distance < 0.0 {
                    return None;
                }
                if held.distance <= 5000.0 {
                    self.held = io.prepare_hold(hunter)?;
                    holding = true;
                }
            }
        }
        if io.transition_open()? && io.request_followup(3, self.action.successor(holding), 4) {
            self.phase = Phase::Requested;
        }
        Some(())
    }
}
