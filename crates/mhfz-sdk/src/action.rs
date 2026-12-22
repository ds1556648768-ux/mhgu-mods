//! Frontier action event and buffered branch records in authored motion frames.

use core::ops::RangeInclusive;
use mhgu_sdk::motion::MotionFrame;

const fn half(data: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([data[at], data[at + 1]])
}

/// The little-endian cut/blunt pair directly before the first SDT bank.
/// Keep the word intact so a fixed selector can use it as a const parameter.
pub const fn hitzone_weights(program: &[u8]) -> u16 {
    let bank = u32::from_le_bytes([program[12], program[13], program[14], program[15]]) as usize;
    assert!(half(program, bank - 4) == u16::from_le_bytes(*b"HZ"));
    half(program, bank - 2)
}

// 8183E574 halves the row value. 817315F8 adds the final interpolation
// tick only when a blend was actually requested.
pub fn blend_ticks(row: u16) -> f32 {
    let ticks = row / 2;
    f32::from(ticks + u16::from(ticks != 0))
}

#[derive(Clone, Copy)]
pub struct Step {
    pub op: u16,
    pub clip: u16,
    pub start: u16,
    pub blend: u16,
    pub until: u16,
    pub loops: u16,
}

impl Step {
    pub fn read(rows: &[u8], index: u8) -> Option<Self> {
        let row = rows.chunks_exact(12).nth(usize::from(index))?;
        Some(Self {
            op: half(row, 0),
            clip: half(row, 2),
            start: half(row, 4),
            blend: half(row, 6),
            until: half(row, 8),
            loops: half(row, 10),
        })
    }

    pub fn reached_frame(self, frame: f32) -> bool {
        frame >= f32::from(self.until)
    }

    /// Playback gate from the Frontier step dispatcher at 81815D60. An open
    /// step (op 5) is advanced by the weapon's native or input branch.
    pub fn complete(self, time: Time, sample: MotionFrame, wrapped: bool) -> bool {
        match self.op {
            3 => {
                let ended = sample.complete();
                (ended || wrapped) && time.completed_cycles(ended, wrapped) >= self.loops
            }
            4 => {
                sample.blend <= 0.
                    && time.completed_cycles(sample.ended, wrapped) >= self.loops
                    && (self.reached_frame(sample.frame) || sample.ended)
            }
            _ => false,
        }
    }
}

#[derive(Clone, Copy, Default)]
pub struct Time {
    pub step: u8,
    pub cycles: u16,
    pub frame: f32,
    pub blend: f32,
}

impl Time {
    /// Record a motion sample for event and branch evaluation.
    pub fn observe(&mut self, frame: f32, blend: f32) -> bool {
        let wrapped = frame < self.frame;
        self.cycles = self.cycles.saturating_add(u16::from(wrapped));
        self.frame = frame;
        self.blend = blend;
        wrapped
    }

    /// GU can set the layer-end bit on the same tick as a visible loop wrap.
    fn completed_cycles(self, ended: bool, wrapped: bool) -> u16 {
        self.cycles.saturating_add(u16::from(ended && !wrapped))
    }

    fn reached(self, record: &[u8]) -> bool {
        let step = half(record, 0);
        if u16::from(self.step) != step {
            return u16::from(self.step) > step;
        }
        match record[2] {
            1 => true,
            0 if record[3] as i8 > 0 => self.blend <= f32::from(record[3]),
            0 => {
                // FZ 81815F30 and 81816422 use 817332B0 for the current cycle.
                let cycle = half(record, 6);
                self.cycles > cycle
                    || self.cycles == cycle
                        && self.blend <= 0.
                        && self.frame >= f32::from(half(record, 4))
            }
            _ => false,
        }
    }

    fn accepts(self, branch: &[u8]) -> bool {
        self.reached(&branch[6..]) && !self.reached(&branch[14..])
    }

    fn accepts_and_live(self, branch: &[u8]) -> bool {
        self.accepts(branch) && !self.reached(&branch[32..])
    }
}

pub struct BranchRules {
    pub order: &'static [u16],
    /// GU can resolve a chord after a single attack has already been queued.
    pub combo_override: Option<(RangeInclusive<u16>, RangeInclusive<u16>)>,
    pub art_commands: u32,
}

pub struct Cursor {
    pub state: u8,
    pub time: Time,
    events: &'static [u8],
    branches: &'static [u8],
    rules: &'static BranchRules,
    event: usize,
    pending: Option<usize>,
}

impl Cursor {
    pub fn new(
        state: u8,
        branches: &'static [u8],
        events: &'static [u8],
        rules: &'static BranchRules,
    ) -> Self {
        Self {
            state,
            time: Time::default(),
            events,
            branches,
            rules,
            event: 0,
            pending: None,
        }
    }

    pub fn next_event(&mut self) -> Option<(u16, u16, f32)> {
        let row = self.events.chunks_exact(12).nth(self.event)?;
        if !self.time.reached(row) {
            return None;
        }
        self.event += 1;
        let late = if half(row, 0) == u16::from(self.time.step)
            && row[2] == 0
            && row[3] == 0
            && half(row, 6) == self.time.cycles
        {
            (self.time.frame - f32::from(half(row, 4))).max(0.)
        } else {
            0.
        };
        Some((half(row, 8), half(row, 10), late))
    }

    pub fn branch(&mut self, commands: u32, eligible: impl Fn(u16) -> bool) -> Option<u16> {
        self.branch_with_press_time(commands, eligible, |_| None)
    }

    /// Take ownership of the selected branch after its execution window opens.
    pub fn consume_branch(&mut self) {
        self.pending = None;
    }

    /// Whether an unresolved input can still belong to this action.
    pub fn press_window(&self, commands: u32, time: Time, eligible: impl Fn(u16) -> bool) -> bool {
        self.branches.chunks_exact(40).any(|row| {
            commands.checked_shr(half(row, 4).into()).unwrap_or(0) & 1 != 0
                && eligible(half(row, 2))
                && time.accepts_and_live(row)
        })
    }

    /// Check the press sample as well as the current sample for commands that
    /// the engine confirms late. A late confirmation can execute once after
    /// expiry if the original press was inside both windows.
    pub fn branch_with_press_time(
        &mut self,
        commands: u32,
        eligible: impl Fn(u16) -> bool,
        press_time: impl Fn(u16) -> Option<Time>,
    ) -> Option<u16> {
        self.branch_with_timing(commands, eligible, press_time, false)
    }

    /// A deferred edge is received only in the window where it was pressed.
    pub fn branch_at_press_time(
        &mut self,
        commands: u32,
        eligible: impl Fn(u16) -> bool,
        press_time: impl Fn(u16) -> Option<Time>,
    ) -> Option<u16> {
        self.branch_with_timing(commands, eligible, press_time, true)
    }

    fn branch_with_timing(
        &mut self,
        commands: u32,
        eligible: impl Fn(u16) -> bool,
        press_time: impl Fn(u16) -> Option<Time>,
        require_press_window: bool,
    ) -> Option<u16> {
        let table = self.branches;
        self.pending = self
            .pending
            .filter(|&at| !self.time.reached(&table[at + 32..]));
        let previous = self
            .pending
            .map(|at| (half(table, at), half(table, at + 4)));
        let mut confirmed_late = false;
        for &command in self.rules.order {
            if commands & (1 << command) == 0 {
                continue;
            }
            let press = press_time(command);
            let pressed_in_time = |row: &[u8]| press.is_some_and(|time| time.accepts_and_live(row));
            let candidate = table
                .chunks_exact(40)
                .enumerate()
                .filter(|(_, row)| {
                    half(row, 4) == command
                        && previous.is_none_or(|(priority, pending)| {
                            let next = half(row, 0);
                            next > priority
                                || (next == priority
                                    && self.rules.combo_override.as_ref().is_some_and(
                                        |(plain, chord)| {
                                            plain.contains(&pending)
                                                && !chord.contains(&pending)
                                                && chord.contains(&command)
                                        },
                                    ))
                        })
                        && eligible(half(row, 2))
                        && (pressed_in_time(row)
                            || (!require_press_window || press.is_none()) && self.time.accepts(row))
                })
                .max_by_key(|(_, row)| half(row, 0));
            if let Some((i, row)) = candidate {
                self.pending = Some(i * 40);
                confirmed_late = pressed_in_time(row);
                break;
            }
        }
        let at = self.pending?;
        let row = &table[at..at + 40];
        if eligible(half(row, 2))
            && self.time.reached(&row[24..])
            && (confirmed_late || !self.time.reached(&row[32..]))
        {
            // GU may defer the change during hitstop. The next action gets a
            // new cursor on acceptance, so keep this input until its window ends.
            Some(half(row, 22))
        } else {
            None
        }
    }

    pub fn pending_action(&self) -> Option<u16> {
        self.pending.map(|at| half(self.branches, at + 22))
    }

    /// Clear a queued branch when its input is consumed by a different command.
    pub fn discard_pending_command(&mut self, command: u16) {
        self.pending = self
            .pending
            .filter(|&at| half(self.branches, at + 4) != command);
    }

    /// Test a held modifier against its authored input and expiry windows.
    pub fn accepts_command(&self, command: u16, eligible: impl Fn(u16) -> bool) -> bool {
        self.branches.chunks_exact(40).any(|row| {
            half(row, 4) == command && self.time.accepts_and_live(row) && eligible(half(row, 2))
        })
    }

    pub fn art_window(&self, eligible: impl Fn(u16) -> bool) -> bool {
        self.branches.chunks_exact(40).any(|row| {
            self.rules
                .art_commands
                .checked_shr(u32::from(half(row, 4)))
                .unwrap_or(0)
                & 1
                != 0
                && eligible(half(row, 2))
                && self.time.reached(&row[24..])
                && !self.time.reached(&row[32..])
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weights_follow_the_sdt_offset_and_keep_the_dat_byte_order() {
        let mut program = [0u8; 64];
        program[12..16].copy_from_slice(&44u32.to_le_bytes());
        for pair in [[125, 0], [0, 100], [100, 100], [100, 72]] {
            program[40..42].copy_from_slice(b"HZ");
            program[42..44].copy_from_slice(&pair);
            assert_eq!(hitzone_weights(&program).to_le_bytes(), pair);
        }
    }

    #[test]
    #[should_panic]
    fn a_missing_weight_header_is_rejected() {
        let mut program = [0u8; 64];
        program[12..16].copy_from_slice(&40u32.to_le_bytes());
        hitzone_weights(&program);
    }

    const fn branch_row(
        priority: u16,
        command: u16,
        action: u16,
        open: u16,
        close: u16,
    ) -> [u8; 40] {
        let mut row = [0; 40];
        let words = [
            (0, priority),
            (4, command),
            (18, close),
            (22, action),
            (28, open),
            (36, close),
        ];
        let mut i = 0;
        while i < words.len() {
            let (at, value) = words[i];
            let [low, high] = value.to_le_bytes();
            row[at] = low;
            row[at + 1] = high;
            i += 1;
        }
        row
    }

    #[test]
    fn rejected_transition_can_retry_and_expired_priority_releases_buffer() {
        static RULES: BranchRules = BranchRules {
            order: &[0, 1],
            combo_override: None,
            art_commands: 0,
        };
        static ROWS: [[u8; 40]; 2] = [branch_row(10, 0, 74, 8, 16), branch_row(1, 1, 20, 12, 30)];
        let mut cursor = Cursor::new(1, ROWS.as_flattened(), &[], &RULES);
        assert_eq!(cursor.branch(1, |_| true), None);
        assert_eq!(cursor.pending_action(), Some(74));
        cursor.time.observe(8., 0.);
        assert_eq!(cursor.branch(0, |_| true), Some(74));
        assert_eq!(cursor.branch(0, |_| true), Some(74));
        cursor.time.observe(16., 0.);
        assert_eq!(cursor.branch(2, |_| true), Some(20));
    }

    #[test]
    fn frame_gates_wait_for_blend_but_blend_count_and_immediate_gates_do_not() {
        static RULES: BranchRules = BranchRules {
            order: &[0],
            combo_override: None,
            art_commands: 1,
        };
        static ROW: [u8; 40] = {
            let mut row = branch_row(1, 0, 12, 30, 60);
            row[9] = 1;
            row
        };
        static EVENTS: [u8; 24] = [
            0, 0, 1, 0, 0, 0, 0, 0, 2, 0, 1, 0, 0, 0, 0, 0, 30, 0, 0, 0, 3, 0, 2, 0,
        ];
        let mut cursor = Cursor::new(1, &ROW, &EVENTS, &RULES);
        cursor.time.observe(30., 2.);
        assert_eq!(cursor.next_event(), Some((2, 1, 0.)));
        assert_eq!(cursor.next_event(), None);
        assert_eq!(cursor.branch(1, |_| true), None);
        assert_eq!(cursor.pending_action(), None);
        cursor.time.observe(30., 1.);
        assert_eq!(cursor.branch(1, |_| true), None);
        assert_eq!(cursor.pending_action(), Some(12));
        assert!(!cursor.art_window(|_| true));
        cursor.time.observe(30., 0.);
        assert_eq!(cursor.next_event(), Some((3, 2, 0.)));
        assert!(cursor.art_window(|_| true));
        assert_eq!(cursor.branch(0, |_| true), Some(12));
    }
}
