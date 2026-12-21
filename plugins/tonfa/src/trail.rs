//! Weapon-11 trails use the distance between two animated joints and the
//! first joint's orientation (81F8A174). Each hand and foot has its own strip.
use alloc::vec::Vec;
use core::sync::atomic::{AtomicU32, Ordering};
use mhfz_sdk::trail::{self, Blade, Sample};
use mhgu_sdk::{
    character::Character,
    particle::{self, Anchor},
    sync::Shared,
};

const SPANS: &[u8; 8] = include_bytes!("../target/assets/trail_spans.bin");
const ROOT_ROUTE: usize = 13;
static VERSION: AtomicU32 = AtomicU32::new(0);
static POSES: [Shared<Option<(u32, Sample)>>; 16] = [const { Shared::new(None) }; 16];

// Short overlapping trail emitters can still be alive after their pose disappears.
static UNITS: Shared<Vec<(usize, u32)>> = Shared::new(Vec::new());

pub(super) fn released(unit: u32) {
    UNITS.with(|units| {
        if let Some(index) = units.iter().position(|&(_, handle)| handle == unit) {
            units.swap_remove(index);
        }
    });
}

fn stop_strip(slot: usize) {
    POSES[slot].with(|pose| *pose = None);
    // Stopping a unit can synchronously invoke the release callback.
    while let Some(unit) = UNITS.with(|units| {
        let index = units.iter().position(|&(owner, _)| owner == slot)?;
        Some(units.swap_remove(index).1)
    }) {
        unsafe { particle::stop_unit(unit) };
    }
}

unsafe extern "C" fn snapshot<const SLOT: usize>(out: *mut Sample) -> u32 {
    POSES[SLOT].with(|pose| match *pose {
        Some((version, sample)) => {
            unsafe { out.write(sample) };
            version
        }
        None => 0,
    })
}

pub fn install() {
    macro_rules! bind {
        ($($id:literal => $slot:literal),+) => {
            $(unsafe {
                trail::bind(core::ffi::CStr::from_bytes_with_nul(concat!("effect\\frontier_tf\\m", $id, "\0").as_bytes()).unwrap(), snapshot::<$slot>);
            })+
        }
    }
    bind!(600=>0,601=>1,602=>2,603=>3,604=>4,605=>5,606=>6,607=>7,
          608=>8,609=>9,610=>10,611=>11,612=>12,613=>13,614=>14,615=>15);
}

unsafe fn pose(actor: u32, channel: usize) -> Option<Blade> {
    let hand = channel < 2;
    let (owner, base, tip) = match channel {
        0 => (unsafe { *((actor + 9120) as *const u32) }, 3, 8),
        1 => (unsafe { *((actor + 9124) as *const u32) }, 12, 17),
        2 => (actor, 15, 16),
        _ => (actor, 18, 19),
    };
    let character = unsafe { Character::from_raw(owner) }?;
    let joint = character.direct_joint_transform(base)?;
    let end = character.direct_joint_position(tip)?;
    if !joint.iter().chain(&end).all(|v| v.is_finite()) {
        return None;
    }
    let dist = libm::sqrtf(
        (0..3)
            .map(|i| {
                let delta = joint[12 + i] - end[i];
                delta * delta
            })
            .sum(),
    );
    let (x, y, z, inset, scale, span) = if hand {
        (8, 4, 0, 0.2, 0.009, &SPANS[..4])
    } else {
        (0, 8, 4, 0.1, 0.0125, &SPANS[4..])
    };
    let axis = libm::sqrtf(joint[z..z + 3].iter().map(|v| v * v).sum());
    let length = dist * scale * axis * f32::from_le_bytes(span.try_into().unwrap());
    (length.is_finite() && length > 0.).then(|| Blade {
        base: core::array::from_fn(|i| joint[12 + i] - inset * joint[z + i]),
        x: core::array::from_fn(|i| joint[x + i]),
        y: core::array::from_fn(|i| joint[y + i]),
        length,
    })
}

#[derive(Default, Clone, Copy)]
struct Strip {
    remaining: f32,
    fresh: bool,
    pose_in: f32,
    emit_in: f32,
}

#[derive(Default)]
pub struct Trails {
    strips: [Strip; 4],
    active: u8,
    clip: u16,
    frame: f32,
    player: usize,
}

impl Trails {
    pub fn clear(&mut self) {
        for channel in 0..4 {
            if self.active & (1 << channel) != 0 {
                stop_strip(channel * 4 + self.player);
            }
        }
        self.active = 0;
    }

    pub fn enter(&mut self, actor: u32, bank: u16, ticks: u16) {
        let channel = usize::from(bank - 8);
        let Some(member) = mhgu_sdk::hunter::party::member(actor) else {
            return;
        };
        let player = member.index();
        self.player = player;
        self.strips[channel] = Strip {
            remaining: 2. * f32::from(ticks),
            fresh: true,
            ..Strip::default()
        };
        self.active |= 1 << channel;
        stop_strip(4 * channel + self.player);
    }

    pub fn time(&mut self, clip: u16, frame: f32) -> f32 {
        let mut dt = 0.;
        if self.clip == clip && frame >= self.frame {
            dt = frame - self.frame;
        } else {
            self.clear();
        }
        self.clip = clip;
        self.frame = frame;
        dt
    }

    pub unsafe fn draw(&mut self, actor: u32, dt: f32) {
        let mut mask = self.active;
        while mask != 0 {
            let channel = mask.trailing_zeros() as usize;
            mask &= mask - 1;
            let slot = 4 * channel + self.player;
            let strip = &mut self.strips[channel];
            let dt = if core::mem::take(&mut strip.fresh) {
                0.
            } else {
                dt
            };
            strip.remaining -= dt;
            if strip.remaining <= 0. {
                self.active &= !(1 << channel);
                stop_strip(slot);
                continue;
            }
            strip.pose_in -= dt;
            strip.emit_in -= dt;
            if strip.pose_in <= 0. {
                let Some(blade) = (unsafe { pose(actor, channel) }) else {
                    POSES[slot].with(|p| *p = None);
                    continue;
                };
                POSES[slot].with(|record| {
                    let (version, sample) = record.get_or_insert_with(|| {
                        (
                            0,
                            Sample {
                                poses: [blade; 6],
                                tint: if channel < 2 {
                                    [0, 170, 255, 255]
                                } else {
                                    [255, 255, 255, 34]
                                },
                            },
                        )
                    });
                    sample.poses.copy_within(0..5, 1);
                    sample.poses[0] = blade;
                    *version = VERSION
                        .fetch_add(1, Ordering::Relaxed)
                        .wrapping_add(1)
                        .max(1);
                });
                strip.pose_in = 2. + strip.pose_in % 2.;
            }
            if strip.emit_in <= 0. {
                unsafe {
                    crate::fx::FX.emit_tracked(
                        ROOT_ROUTE + slot,
                        Anchor::World(
                            Character::from_raw(actor).expect("live hunter").position(),
                            0,
                        ),
                        |unit| UNITS.with(|units| units.push((slot, unit))),
                    )
                };
                strip.emit_in = 4. + strip.emit_in % 4.;
            }
        }
    }
}
impl Drop for Trails {
    fn drop(&mut self) {
        self.clear();
    }
}
