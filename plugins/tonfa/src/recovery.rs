use mhgu_sdk::{character::Character, weapon::style::movement};

// FZ 81804996 / 818052F6 and the other fixed-air callers pass (26, 26)
// to 81ECF2A8 after a 16-tick lockout. GU uses two motion units per FZ tick.
const AIR_LOCKOUT: f32 = 32.;

#[derive(Default)]
pub struct Recovery {
    // Track FZ's lockout where GU has no equivalent clock. 2BE768 measures
    // travel time and the short 2BB164 variants count down to touchdown.
    launch_clock: Option<(u16, f32)>,
}

impl Recovery {
    pub unsafe fn sample(&mut self, actor: u32, (group, slot): (u16, u16), pressed: bool) -> bool {
        if group != 64 {
            self.launch_clock = None;
            return false;
        }
        unsafe {
            let phase = ((actor + 5) as *const u8).read();
            let aimed = matches!(slot, 37 | 38 | 69);
            let short = matches!(slot, 141 | 142);
            let timed_phase = aimed && phase == 1 || short && matches!(phase, 1 | 2);
            if (aimed || short) && phase == 0 {
                let age = if short {
                    movement::motion_frames(actor)
                } else {
                    0.
                };
                self.launch_clock = Some((slot, age));
            } else if !timed_phase {
                self.launch_clock = None;
            }
            if !matches!(
                slot,
                4 | 5 | 8 | 25 | 36 | 37 | 38 | 67 | 69 | 117 | 118 | 139 | 141 | 142
            ) {
                return false;
            }
            let ready = if timed_phase {
                let launch = self.launch_clock.get_or_insert((slot, 0.));
                if launch.0 != slot {
                    *launch = (slot, 0.);
                }
                let ready = launch.1 >= AIR_LOCKOUT;
                launch.1 += movement::motion_frames(actor);
                ready
            } else {
                false
            };
            if !pressed || ((actor + 5078) as *const i16).read() <= 0 || !matches!(phase, 1 | 2) {
                return false;
            }
            let vtable = (actor as *const *const usize).read();
            let motion: unsafe extern "C" fn(u32, u16) -> u32 =
                core::mem::transmute(vtable.add(192 / 4).read());
            let character = Character::from_raw(actor).expect("live hunter");
            let clip = motion(actor, character.packed_motion());
            if phase == 2 {
                if short {
                    // FZ 81813A2A keeps (26, 26) after touchdown. Its
                    // 288/289 reactions only allow the first 10 ticks.
                    return ready
                        && clip == 48
                        && ((actor + 11988) as *const u8).read() != 0
                        && character.motion_sample() < 20.;
                }
                // FZ 817CD4E6 keeps motions 206/209 eligible for their first
                // 26 ticks. GU 2BA82C and 2BBC1C play 1006/1009 on touchdown.
                return matches!((slot, clip), (4 | 8 | 67, 1006) | (5, 1009))
                    && character.motion_sample() < 52.;
            }
            let height = character.position()[1] - ((actor + 4336) as *const f32).read();
            if height <= 0. || ((actor + 9477) as *const u8).read() != 2 {
                return false;
            }
            let timer = ((actor + 9512) as *const f32).read();
            match slot {
                // GU 2BA82C starts at 32. FZ 818052F6 checks after the
                // decrement, while the GU style controller runs before it.
                4 | 8 | 25 | 139 => {
                    matches!(clip, 1005 | 1014) && timer <= movement::motion_frames(actor)
                }
                5 | 36 => matches!(clip, 1008 | 1020) && timer <= movement::motion_frames(actor),
                37 | 38 | 69 => ready && matches!(clip, 1019 | 1020),
                // GU 2BBC1C counts elapsed time up from zero.
                67 => timer >= AIR_LOCKOUT && matches!(clip, 1005 | 1014),
                // GU 2BB164 starts the long 1034 variants at 60. The native
                // timer also delays landing, so recovery can open before zero.
                117 | 118 => timer <= 60. - AIR_LOCKOUT && clip == 1034,
                // 2EE508 uses the short 1034 variant for an aerial hunter
                // hit by an ally launch. Keep FZ's lockout if still in flight.
                141 | 142 => ready && clip == 1034,
                _ => false,
            }
        }
    }
}
