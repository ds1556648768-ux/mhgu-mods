//! GU carries the actor pose, seed, hunter slot, HP and broken parts.
//! The action words describe a resumable branch. Separate snapshots carry
//! the em118 field, and can overtake an action without rewinding its clip.
use crate::{
    ActionId, MonsterContext,
    cactus::{Plant, Planting},
    port,
    transport::Flight,
    with_state,
};
use mhgu_sdk::monster::network::{self, ActionSequence, CheckedCodec, Words};

pub static CODEC: CheckedCodec = CheckedCodec {
    pack,
    unpack,
    snapshot: Some(receive),
};

// Longer than any phase. A prolonged control reaction can postpone
// the next boundary, but must never make our own packets invalid.
const CLOCK_LIMIT: u16 = 16000;
fn clock_word(frames: f32) -> u16 {
    (frames as u16).min(CLOCK_LIMIT)
}

#[derive(Default)]
pub struct Stream {
    actions: ActionSequence,
    snapshots: [ActionSequence; 4],
    sent_entry: Option<(u8, u16)>,
    entry: Option<(u8, u16)>,
    pending: [Option<(u8, Report)>; 4],
    elapsed: f32,
    last: Option<u16>,
}

#[derive(Clone, Copy)]
pub struct Synced {
    pub heat: u8,
    pub age: f32,
    pub previous: f32,
    pub cycles: u8,
    pub intro: bool,
    pub first: bool,
    pub right: bool,
    pub plant: Plant,
    pub planting: Option<Planting>,
    pub cool: [f32; 4],
    pub script: u8,
    pub pc: u8,
}

impl Default for Synced {
    fn default() -> Self {
        Self {
            heat: 1,
            age: 0.,
            previous: 0.,
            cycles: 0,
            intro: true,
            first: true,
            right: false,
            plant: Plant::default(),
            planting: None,
            cool: [0.; 4],
            script: 0,
            pc: 0,
        }
    }
}

impl Synced {
    pub fn change(&mut self, phase: u8) {
        if self.heat == phase {
            return;
        }
        self.heat = phase;
        self.age = 0.;
        self.pc = 0;
        self.plant.pos = None;
        self.plant.carrier = 0;
        self.plant.flight = Flight::Stem;
        self.plant.fraction = 0.;
        self.plant.swallowed = false;
        self.intro = phase == 1;
        if phase == 1 {
            self.previous = 0.;
            self.first = false;
        }
        if phase == 2 {
            self.cycles = self.cycles.saturating_add(1);
        }
    }

    // 81AC5164 checks the timers at an action boundary. Only the owner
    // changes native HP. A successful capture of the fruit prevents attrition.
    pub fn boundary(&mut self) -> bool {
        let timer = port::EMD[36].shorts;
        let rank = port::EMD[100].shorts[0] != 0;
        let limit = if rank {
            (timer[0] as f32 * 0.5 - 300. * self.cycles as f32 + 600.).max(3000.)
        } else {
            (timer[0] as f32 - 1800. * self.cycles as f32).max(3600.)
        };
        match self.heat {
            0 if rank && self.age > 5400. => self.change(1),
            1 if self.age > limit && !self.plant.swallowed => {
                self.change(0);
                return true;
            }
            2 if self.age > timer[1] as f32 - self.previous + 3600. => self.change(1),
            _ => {}
        }
        false
    }
}

extern "C" fn pack(ctx: &MonsterContext<'_>, action: ActionId, out: &mut Words) {
    with_state(ctx, |state| {
        let s = &mut state.synced;
        if action.group == 10 {
            s.pc = 0;
            s.right = crate::control::right(ctx, action);
        }
        let cooldowns = s.cool.map(|v| v as u16);
        let serial = state.stream.actions.issue();
        state.stream.sent_entry = ctx.network_controller().map(|owner| (owner, serial));
        state.stream.pending = [None; 4];
        state.stream.last = None;
        *out = [
            u32::from(serial) | u32::from(s.script) << 16 | u32::from(s.pc) << 24,
            u32::from(clock_word(s.age)) | u32::from(clock_word(s.previous)) << 16,
            u32::from(cooldowns[0])
                | u32::from(cooldowns[1]) << 10
                | u32::from(cooldowns[2]) << 20
                | u32::from(s.heat) << 30,
            u32::from(cooldowns[3])
                | u32::from(s.cycles) << 10
                | u32::from(s.intro) << 18
                | u32::from(s.plant.swallowed) << 19
                | u32::from(s.right) << 20
                | u32::from(s.plant.seed_mask()) << 21
                | u32::from(s.plant.carrier) << 24
                | u32::from(s.first) << 27,
        ];
    });
}

extern "C" fn unpack(ctx: &MonsterContext<'_>, action: ActionId, &[a, b, c, d]: &Words) -> bool {
    let Some(owner) = ctx.network_controller() else {
        return false;
    };
    let serial = a as u16;
    let heat = (c >> 30) as u8;
    let script = (a >> 16) as u8;
    let pc = (a >> 24) as u8;
    let cool = [c, c >> 10, c >> 20, d].map(|v| (v & 1023) as f32);
    let carrier = ((d >> 24) & 7) as u8;
    let swallowed = d & (1 << 19) != 0;
    if heat > 2
        || d >> 28 != 0
        || carrier > 4
        || (carrier > 0 && swallowed)
        || b as u16 > CLOCK_LIMIT
        || (b >> 16) as u16 > CLOCK_LIMIT
        || (heat != 1 && (carrier > 0 || swallowed))
        || cool.iter().any(|&v| v > 600.)
        || port::MACROS.get(script as usize).is_none_or(|code| {
            let offset = pc as usize;
            offset >= code.len()
                || (offset != 0 && (offset < 4 || code[offset - 4] != 5 || code[offset - 1] != 0))
        })
    {
        return false;
    }
    with_state(ctx, |s| {
        if !s.stream.actions.accept(ctx, serial) {
            return false;
        }
        s.stream.sent_entry = None;
        s.stream.entry = Some((owner, serial));
        s.stream.last = None;
        let st = &mut s.synced;
        st.change(heat);
        st.age = (b as u16) as f32;
        st.previous = (b >> 16) as f32;
        st.cycles = (d >> 10) as u8;
        st.intro = d & (1 << 18) != 0;
        st.first = d & (1 << 27) != 0;
        if carrier != 0 || swallowed || st.plant.carrier != 0 {
            st.plant.flight = if swallowed {
                Flight::Stem
            } else {
                Flight::Ground
            };
            st.plant.fraction = 0.;
        }
        st.plant.swallowed = swallowed;
        st.plant.carrier = carrier;
        if swallowed {
            st.plant.pos = None;
        }
        st.planting = Planting::reserve(action, ((d >> 21) & 7) as u8);
        for (i, seed) in st.plant.seeds.iter_mut().enumerate() {
            if d & (1 << (21 + i)) == 0 {
                seed.remaining = 0.;
            }
        }
        st.right = d & (1 << 20) != 0;
        st.cool = cool;
        st.script = script;
        st.pc = pc;
        for pending in &mut s.stream.pending {
            if let Some((sender, r)) = *pending {
                if sender == owner && r.entry == serial {
                    r.apply(st);
                }
                if sender != owner || r.entry.wrapping_sub(serial) as i16 <= 0 {
                    *pending = None;
                }
            }
        }
        if let Some(grip) = &mut s.grip {
            grip.confirm(st.plant.carrier);
        }
        true
    })
}

// The m16 geometry fits signed 16-bit world units. The main report
// contains its own action serial so a new controller can resume the chase.
// Seed reports use the same encoding and independent slot indices.
#[derive(Clone, Copy)]
struct Report {
    entry: u16,
    pos: [f32; 3],
    flags: u16,
    clock: u16,
    previous: u16,
}

fn half(v: u32) -> f32 {
    (v as i16) as f32
}

impl Report {
    fn words(self, serial: u16) -> Words {
        let [x, y, z] = self.pos.map(|v| u32::from(v as i16 as u16));
        [
            u32::from(serial) | u32::from(self.entry) << 16,
            x | z << 16,
            y | u32::from(self.flags) << 16,
            u32::from(self.clock) | u32::from(self.previous) << 16,
        ]
    }
    fn read([a, b, c, d]: Words) -> Option<Self> {
        let flags = (c >> 16) as u16;
        let clock = d as u16;
        let previous = (d >> 16) as u16;
        let slot = flags >> 14;
        if slot == 0 {
            let phase = flags & 3;
            let carrier = (flags >> 2) & 7;
            let ate = flags & 32 != 0;
            let placed = flags & 128 != 0;
            let flight = Flight::read(flags >> 8, previous)?;
            if phase > 2
                || carrier > 4
                || (carrier > 0 && !placed)
                || (ate && placed)
                || (phase != 1 && (ate || placed))
                || (!placed && flags >> 8 != 0)
                || (carrier > 0 && !matches!(flight, Flight::Ground))
                || (!matches!(flight, Flight::Rolling(..)) && previous > CLOCK_LIMIT)
                || clock > CLOCK_LIMIT
            {
                return None;
            }
        } else if flags & 0x3fff != 0 || previous != 0 || clock > 3600 {
            return None;
        }
        Some(Self {
            entry: (a >> 16) as u16,
            pos: [half(b), half(c), half(b >> 16)],
            flags,
            clock,
            previous,
        })
    }
    fn apply(self, s: &mut Synced) {
        let slot = self.flags >> 14;
        if slot != 0 {
            let index = slot as usize - 1;
            if let Some(plan) = &mut s.planting
                && plan.slot == index
            {
                plan.reported = true;
            }
            let seed = &mut s.plant.seeds[index];
            seed.pos = self.pos;
            seed.remaining = self.clock as f32;
        } else {
            s.change((self.flags & 3) as u8);
            let carrier = ((self.flags >> 2) & 7) as u8;
            let swallowed = self.flags & 32 != 0;
            if (s.plant.carrier, s.plant.swallowed) != (carrier, swallowed) {
                // A handoff can occur between this report and the next
                // action. Don't resume a macro drawn for the old holder.
                s.pc = 0;
            }
            s.plant.carrier = carrier;
            s.plant.swallowed = swallowed;
            s.intro = self.flags & 64 != 0;
            s.plant.pos = (self.flags & 128 != 0).then_some(self.pos);
            // Both clocks advance together during the fruit race. While
            // rolling, the redundant word carries full-resolution yaw.
            s.plant.flight = Flight::read(self.flags >> 8, self.previous).unwrap_or_default();
            s.plant.fraction = 0.;
            s.age = self.clock as f32;
            s.previous = if matches!(s.plant.flight, Flight::Rolling(..)) {
                s.age
            } else {
                self.previous as f32
            };
        }
    }
}

extern "C" fn receive(ctx: &MonsterContext<'_>, data: &Words) {
    let Some(owner) = ctx.network_controller() else {
        return;
    };
    let Some(report) = Report::read(*data) else {
        return;
    };
    with_state(ctx, |s| {
        let current = s.stream.entry.filter(|v| v.0 == owner).map(|v| v.1);
        if current.is_some_and(|id| (report.entry.wrapping_sub(id) as i16) < 0) {
            return;
        }
        let channel = usize::from(report.flags >> 14);
        if !s.stream.snapshots[channel].accept(ctx, data[0] as u16) {
            return;
        }
        if current == Some(report.entry) || (current.is_none() && report.entry == 0) {
            report.apply(&mut s.synced);
            if channel == 0
                && let Some(grip) = &mut s.grip
            {
                grip.confirm(s.synced.plant.carrier);
            }
        } else {
            s.stream.pending[channel] = Some((owner, report));
        }
    });
}

pub fn publish(ctx: &MonsterContext<'_>, frames: f32) {
    if !ctx.locally_owned() {
        return;
    }
    let Some(owner) = ctx.network_controller() else {
        return;
    };
    let Some((set, reports)) = with_state(ctx, |s| {
        let st = &s.synced;
        let plant = st.plant;
        let stream = &mut s.stream;
        stream.elapsed += frames;
        let flags = u16::from(st.heat)
            | u16::from(plant.carrier) << 2
            | u16::from(plant.swallowed) << 5
            | u16::from(st.intro) << 6
            | u16::from(plant.pos.is_some()) << 7;
        let motion = match plant.flight {
            Flight::Stem => 0,
            Flight::Ground => 1,
            Flight::Dropping(_) => 2,
            Flight::Rolling(0, _) => 4,
            Flight::Stopping => 5,
            Flight::Rolling(..) => 3,
        };
        let set = flags | u16::from(plant.seed_mask()) << 8 | motion << 11;
        if stream.last == Some(set)
            && stream.elapsed
                < if plant.carrier == 0 && plant.flight.resting() {
                    60.
                } else {
                    15.
                }
        {
            return None;
        }
        let entry = stream
            .sent_entry
            .or(stream.entry)
            .filter(|v| v.0 == owner)
            .map_or(0, |v| v.1);
        let mut reports = [None; 4];
        reports[0] = Some(Report {
            entry,
            pos: plant.pos.unwrap_or_default(),
            flags: flags | plant.flight.code() << 8,
            clock: clock_word(st.age),
            previous: if let Flight::Rolling(_, yaw) = plant.flight {
                yaw
            } else {
                clock_word(st.previous)
            },
        });
        for (i, seed) in plant.seeds.iter().enumerate() {
            if seed.remaining > 0. || stream.last.is_some_and(|last| last & (1 << (8 + i)) != 0) {
                reports[i + 1] = Some(Report {
                    entry,
                    pos: seed.pos,
                    flags: ((i + 1) as u16) << 14,
                    clock: seed.remaining as u16,
                    previous: 0,
                });
            }
        }
        Some((set, reports))
    }) else {
        return;
    };
    let mut ok = true;
    for (channel, report) in reports.into_iter().enumerate() {
        let Some(report) = report else {
            continue;
        };
        let serial = with_state(ctx, |s| s.stream.snapshots[channel].issue());
        ok &= network::send(ctx, &report.words(serial));
    }
    if ok {
        with_state(ctx, |s| {
            s.stream.elapsed = 0.;
            s.stream.last = Some(set);
        });
    }
}
