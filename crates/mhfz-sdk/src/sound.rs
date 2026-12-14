//! Trigger cues from the converted Frontier sound timeline.
use mhgu_sdk::{
    hunter::Hunter,
    monster::context::MonsterContext,
    scene::random_u32,
    sound::Bank,
};

#[derive(Clone, Copy)]
pub struct Clock {
    clip: u16,
    frame: f32,
}

impl Clock {
    pub const fn new() -> Self {
        Self { clip: 0, frame: 0. }
    }

    /// Play authored cues crossed since the last sample. Each record contains
    /// a motion frame, bank number and up to four weighted cue alternatives.
    ///
    /// # Safety
    /// The actor must be a live hunter on GU's game thread.
    pub unsafe fn update(
        &mut self,
        actor: u32,
        banks: &[Bank],
        timeline: &[u8],
        clip: Option<u16>,
        frame: f32,
        first: Option<f32>,
    ) {
        unsafe {
            let Some(hunter) = Hunter::from_raw(actor) else {
                return;
            };
            self.update_with(timeline, clip, frame, first, |bank, cue| {
                if let Some(bank) = banks.get(usize::from(bank)) {
                    bank.play_hunter(hunter, cue);
                }
            });
        }
    }

    /// Dispatch crossed cues to content-specific banks or native contact sounds.
    ///
    /// # Safety
    /// Call on the game thread for access to the hunter random generator.
    pub unsafe fn update_with(
        &mut self,
        timeline: &[u8],
        clip: Option<u16>,
        frame: f32,
        first: Option<f32>,
        play: impl FnMut(u8, u8),
    ) {
        let Some(clip @ 1000..1500) = clip else {
            self.clip = 0;
            return;
        };
        let from = if let Some(start) = first {
            start - 1.
        } else if self.clip != clip || frame < self.frame {
            frame - 1.
        } else {
            self.frame
        };
        self.clip = clip;
        self.frame = frame;
        unsafe { play_events(timeline, clip, |time| from < time && time <= frame, play) };
    }
}

/// Select the authored variant for each event in the sampled interval.
///
/// # Safety
/// Run on the game thread for access to the hunter random generator.
pub unsafe fn play_events(timeline: &[u8], clip: u16, contains: impl Fn(f32) -> bool, mut play: impl FnMut(u8, u8)) {
    if !(1000..1500).contains(&clip) { return; }
        let index = 4 * usize::from(clip - 1000);
        let Some(&[a, b, c, d]) = timeline.as_chunks::<4>().0.get(index / 4) else {
            return;
        };
        let offset = usize::from(u16::from_le_bytes([a, b]));
        let count = usize::from(u16::from_le_bytes([c, d]));
        let Some(track) = timeline.get(offset..offset + 12 * count) else {
            return;
        };
        for row in track.chunks_exact(12) {
            let time = f32::from(u16::from_le_bytes([row[0], row[1]]));
            if !contains(time) {
                continue;
            }
            let Some(choices) = row.get(4..4 + 2 * usize::from(row[3])) else {
                continue;
            };
            let total: u32 = choices.chunks_exact(2).map(|c| u32::from(c[1])).sum();
            if total == 0 {
                continue;
            }
            let mut roll = if choices.len() > 2 {
                (unsafe { random_u32() }) % total
            } else {
                0
            };
            for c in choices.chunks_exact(2) {
                if roll < u32::from(c[1]) {
                    if c[0] != 255 {
                        play(row[2], c[0]);
                    }
                    break;
                }
                roll -= u32::from(c[1]);
            }
        }
}

impl Default for Clock {
    fn default() -> Self {
        Self::new()
    }
}

/// Converted Frontier monster motion-sound entry: `(frame, extra_bank, cue, joint)`.
pub type MonsterSoundEvent = (u16, bool, u8, u16);

/// Per-instance cursor over a monster clip's sorted [`MonsterSoundEvent`] slice.
#[derive(Clone, Copy, Default)]
pub struct MonsterAudio {
    pub clip: u16,
    next: usize,
    end: usize,
}

impl MonsterAudio {
    /// Reset the cursor for `clip` over `[first, end)` in motion frames.
    pub fn begin(
        &mut self,
        clip: u16,
        events: &[MonsterSoundEvent],
        first: u32,
        end: Option<u32>,
    ) {
        *self = Self {
            clip,
            next: events.partition_point(|e| u32::from(e.0) < first),
            end: end.map_or(events.len(), |cut| {
                events.partition_point(|e| u32::from(e.0) < cut)
            }),
        };
    }

    /// Row index within the current clip, including distinct events at the same frame.
    pub fn next_index(&self) -> usize {
        self.next
    }

    /// Advance the cursor to `frame` and return the newly crossed events.
    pub fn sample<'a>(
        &mut self,
        events: &'a [MonsterSoundEvent],
        frame: f32,
    ) -> &'a [MonsterSoundEvent] {
        let from = self.next.min(self.end);
        let pending = &events[from..self.end];
        self.next = from + pending.partition_point(|e| f32::from(e.0) <= frame);
        &events[from..self.next]
    }
}

/// Play a slice of due monster sound events at their authored joint or actor position.
pub fn play_monster_events(
    ctx: &MonsterContext<'_>,
    due: &[MonsterSoundEvent],
    base: &Bank,
    plus: &Bank,
) {
    for &event in due {
        play_monster_event(ctx, event, base, plus);
    }
}

/// Play a single event after the species callback has resolved the request.
pub fn play_monster_event(
    ctx: &MonsterContext<'_>,
    (_, extra, cue, joint): MonsterSoundEvent,
    base: &Bank,
    plus: &Bank,
) {
    let character = ctx.character();
    let position = character
        .joint_position(joint)
        .unwrap_or_else(|| character.position());
    (if extra { plus } else { base }).play_monster_at(ctx, cue, position);
}

/// Play one of two equally weighted monster cues at `position`.
pub fn play_random(ctx: &MonsterContext<'_>, bank: &Bank, cues: [u8; 2], position: [f32; 3]) {
    let index = unsafe { random_u32() } & 1;
    bank.play_monster_at(ctx, cues[index as usize], position);
}
