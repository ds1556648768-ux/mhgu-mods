//! Frontier motion effect rows and their GU playback transforms.

#[cfg(any(test, all(target_arch = "arm", target_endian = "little")))]
mod birth;
mod children;
#[cfg(any(test, all(target_arch = "arm", target_endian = "little")))]
mod fade;
#[cfg(any(test, all(target_arch = "arm", target_endian = "little")))]
mod lighting;
#[cfg(all(target_arch = "arm", target_endian = "little"))]
pub mod model;
#[cfg(all(target_arch = "arm", target_endian = "little"))]
pub(crate) mod vertices;
pub use children::{ChildClock, ChildEmitter};

#[cfg(all(target_arch = "arm", target_endian = "little"))]
use mhgu_sdk::character::Character;
use mhgu_sdk::motion::MotionFrame;
#[cfg(all(target_arch = "arm", target_endian = "little"))]
use mhgu_sdk::particle::{self, Anchor, Bank};

pub struct MotionEvent {
    pub frame: f32,
    pub kind: u16,
    pub bank: u16,
    pub selector: u16,
    pub node: u8,
    pub mode: u8,
    pub offset: [f32; 3],
}

pub struct MotionClock {
    clip: u16,
    frame: f32,
    scanned_until: f32,
}

impl Default for MotionClock {
    fn default() -> Self {
        Self::new()
    }
}

impl MotionClock {
    pub const fn new() -> Self {
        Self {
            clip: 0,
            frame: 0.,
            scanned_until: 0.,
        }
    }

    pub fn seek(&mut self, clip: u16, frame: f32) {
        *self = Self {
            clip,
            frame,
            scanned_until: frame,
        };
    }

    /// Scan from the evaluated pose up to the next playhead. A loop starts
    /// a new interval once GU has evaluated the restarted pose.
    pub fn advance<'a>(
        &mut self,
        rows: &'a [[u8; 18]],
        clip: u16,
        sample: MotionFrame,
    ) -> impl Iterator<Item = MotionEvent> + 'a {
        let window = self.window(clip, sample);
        motion_events(rows, clip, window.start, window.end)
    }

    pub fn window(&mut self, clip: u16, sample: MotionFrame) -> core::ops::Range<f32> {
        if self.clip != clip || sample.frame < self.frame {
            self.seek(clip, sample.frame);
        }
        self.frame = sample.frame;
        let from = sample.frame.max(self.scanned_until);
        let to = if sample.blend <= 0. && sample.next > from {
            self.scanned_until = sample.next;
            sample.next
        } else {
            from
        };
        from..to
    }
}

/// FZ 817BD900 scans [+544, +476) in the clip's authored event order.
pub fn motion_events(
    rows: &[[u8; 18]],
    clip: u16,
    from: f32,
    to: f32,
) -> impl Iterator<Item = MotionEvent> + '_ {
    let start = if from < to {
        rows.partition_point(|row| half(row, 0) < clip)
    } else {
        rows.len()
    };
    rows[start..]
        .iter()
        .take_while(move |row| half(*row, 0) == clip)
        .filter_map(move |row| {
            let frame = f32::from(half(row, 2));
            (from <= frame && frame < to).then(|| MotionEvent {
                frame,
                kind: half(row, 4),
                bank: half(row, 6),
                selector: half(row, 8),
                node: row[10],
                mode: row[11],
                offset: core::array::from_fn(|i| f32::from(half(row, 12 + i * 2) as i16)),
            })
        })
}

fn half(data: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([data[at], data[at + 1]])
}

/// Play the two whetstone routes compiled for FZ motions 413 and 1210.
/// # Safety
/// Call on the game thread with a live hunter and a matching particle bank.
#[cfg(all(target_arch = "arm", target_endian = "little"))]
pub unsafe fn sharpen(
    bank: &Bank,
    actor: u32,
    window: &core::ops::Range<f32>,
    sparks: usize,
) {
    // Sound 72 marks the four whetstone strokes. FZ emits family 21
    // at 274 through 817BEDEC (413) or the MOT event (1210).
    let strokes = [100., 146., 192., 240.];
    let finish = window.contains(&274.);
    if !finish && !strokes.iter().any(|frame| window.contains(frame)) {
        return;
    }
    let Some(character) = (unsafe { Character::from_raw(actor) }) else {
        return;
    };
    let Some(position) = character.direct_joint_position(8) else {
        return;
    };
    let yaw = unsafe { mhgu_sdk::weapon::style::movement::yaw(actor) };
    for _ in strokes.iter().filter(|frame| window.contains(frame)) {
        unsafe { bank.emit(sparks, Anchor::World(position, yaw)) };
    }
    if finish {
        let roll = unsafe { particle::random_u32() } as u16;
        unsafe { bank.emit(sparks + 1, Anchor::RotatedWorld(position, [0, 0, roll])) };
    }
}

/// FZ 81FC8398 types 0 and 17. The colour variant selects eight consecutive
/// routes produced by the converter's sword_flash.
/// # Safety
/// Call on the game thread with a live hunter.
#[cfg(all(target_arch = "arm", target_endian = "little"))]
pub unsafe fn sword_flash(bank: &Bank, actor: u32, first: usize) {
    let Some(character) = (unsafe { Character::from_raw(actor) }) else {
        return;
    };
    unsafe {
        if let Some(parent) = character.particle_parent() {
            bank.emit(
                first,
                Anchor::Joint {
                    parent,
                    joint: 2,
                    offset: Some([0.; 3]),
                },
            );
        }
        let Some(point) = character.direct_joint_position(2) else {
            return;
        };
        for i in 0..3 {
            let angles = core::array::from_fn(|_| particle::random_u32() as u16);
            let sign = ((particle::random_u32() >> 12) & 1) as usize;
            bank.emit(
                first + 2 + 2 * i + sign,
                Anchor::RotatedWorld(point, angles),
            );
        }
        let floor = character
            .floor_at(point)
            .unwrap_or_else(|| character.position()[1]);
        let yaw = mhgu_sdk::weapon::style::movement::yaw(actor);
        bank.emit(first + 1, Anchor::World([point[0], floor, point[2]], yaw));
    }
}

/// Preserve the sampled bone basis when submitting a GU world particle.
/// FZ 810050CC and GU 8A7DC4 use different Euler orders. GU builds Ry * Rx * Rz.
pub fn world_pose_angles(pose: &[f32; 16]) -> [u16; 3] {
    let normalize = |i: usize| {
        let [x, y, z] = [pose[i], pose[i + 1], pose[i + 2]];
        let len = libm::sqrtf(x * x + y * y + z * z).max(f32::EPSILON);
        [x / len, y / len, z / len]
    };
    let [xx, xy, xz] = normalize(0);
    let [_, yy, _] = normalize(4);
    let [zx, zy, zz] = normalize(8);
    let horizontal = libm::hypotf(zx, zz);
    let (yaw, roll) = if horizontal > f32::EPSILON {
        (libm::atan2f(zx, zz), libm::atan2f(xy, yy))
    } else {
        (libm::atan2f(-xz, xx), 0.)
    };
    [libm::atan2f(-zy, horizontal), yaw, roll]
        .map(|r| mhgu_sdk::geometry::Angle::from_radians(r).units())
}

/// Match FZ 817BCA7C / 817BCBE8 (motion FX mode 2), which negates the sampled
/// basis via 8100617E(-1, -1, -1) before decomposing it with 810050CC.
/// For a horizontal Ry(yaw) root matrix this rotates the heading by 180 degrees.
pub fn world_pose_angles_inverted(pose: &[f32; 16]) -> [u16; 3] {
    let normalize = |i: usize| {
        let [x, y, z] = [pose[i], pose[i + 1], pose[i + 2]];
        let len = libm::sqrtf(x * x + y * y + z * z).max(f32::EPSILON);
        [x / len, y / len, z / len]
    };
    let [xx, xy, xz] = normalize(0);
    let [yx, yy, yz] = normalize(4);
    let [_, _, zz] = normalize(8);
    let sy = xz.clamp(-1., 1.);
    let cy = libm::sqrtf((1. - sy * sy).max(0.));
    let (rx, ry, rz) = if cy > f32::EPSILON {
        (
            libm::atan2f(-yz, -zz),
            libm::atan2f(sy, cy),
            libm::atan2f(-xy, -xx),
        )
    } else {
        (
            core::f32::consts::PI,
            libm::atan2f(sy, 0.),
            libm::atan2f(-sy * yx, -yy),
        )
    };
    let (sx, cx) = libm::sincosf(rx);
    let (sy, cy) = libm::sincosf(ry);
    let (sz, cz) = libm::sincosf(rz);
    #[rustfmt::skip]
    let basis = [
        cy * cz,                    cy * sz,                    -sy,     0.,
        sx * sy * cz - cx * sz,     sx * sy * sz + cx * cz,     sx * cy, 0.,
        cx * sy * cz + sx * sz,     cx * sy * sz - sx * cz,     cx * cy, 0.,
        0.,                         0.,                         0.,      1.,
    ];
    world_pose_angles(&basis)
}

#[cfg(all(target_arch = "arm", target_endian = "little"))]
/// # Safety
/// The actor must be a live GU hunter on the game thread.
pub unsafe fn motion_ground(actor: u32, e: &MotionEvent) -> Option<(Anchor, bool)> {
    let character = unsafe { Character::from_raw(actor) }?;
    let (mut pos, yaw) = character.model_world_offset(e.offset);
    let (floor, water) = character.ground_heights(pos)?;
    pos[1] = water.unwrap_or(floor);
    let yaw = if e.mode == 4 {
        yaw.wrapping_add(0x4000)
    } else {
        yaw
    };
    Some((Anchor::World(pos, yaw), water.is_some()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn world_particle_angles_preserve_a_scaled_pose() {
        // FZ local X/Y/Z angles 20/35/50 degrees with column scales 2/3/4.
        #[rustfmt::skip]
        let pose = [
             1.0530816, 1.2550137, -1.1471529, 0.,
            -1.7812429, 2.2629039,  0.8404995, 0.,
             2.4338234, 0.7721623,  3.0790045, 0.,
             0.,        0.,         0.,        1.,
        ];
        for (actual, expected) in world_pose_angles(&pose)
            .into_iter()
            .zip([63510, 6976, 7237])
        {
            assert!((actual.wrapping_sub(expected) as i16).abs() <= 1);
        }
        // At +90 degrees of pitch the same basis is represented with zero roll.
        #[rustfmt::skip]
        let vertical = [
             0.,  0., -1., 0.,
             1.,  0.,  0., 0.,
             0., -1.,  0., 0.,
             0.,  0.,  0., 1.,
        ];
        assert_eq!(world_pose_angles(&vertical), [0x4000, 0x4000, 0]);
    }

    #[test]
    fn inverted_world_pose_turns_horizontal_root_by_half_turn() {
        for yaw in [0.0f32, 0.7, core::f32::consts::FRAC_PI_2, -core::f32::consts::FRAC_PI_2] {
            let (s, c) = libm::sincosf(yaw);
            #[rustfmt::skip]
            let root = [
                 c, 0., -s, 0.,
                0., 1., 0., 0.,
                 s, 0.,  c, 0.,
                0., 0., 0., 1.,
            ];
            let [pitch, actual_yaw, roll] = world_pose_angles_inverted(&root);
            let expected_yaw = mhgu_sdk::geometry::Angle::from_radians(yaw)
                .units()
                .wrapping_add(0x8000);
            assert!((pitch as i16).abs() <= 1, "yaw={yaw} pitch={pitch}");
            assert!(
                (actual_yaw.wrapping_sub(expected_yaw) as i16).abs() <= 1,
                "yaw={yaw} actual={actual_yaw} expected={expected_yaw}"
            );
            assert!((roll as i16).abs() <= 1, "yaw={yaw} roll={roll}");
        }
    }

    #[test]
    fn events_use_the_pose_and_exclude_the_next_playhead() {
        let rows = [20u16, 22, 50, 51, 59, 60, 84].map(|frame| {
            let mut row = [0u8; 18];
            row[..2].copy_from_slice(&1448u16.to_le_bytes());
            row[2..4].copy_from_slice(&frame.to_le_bytes());
            row
        });
        let mut clock = MotionClock::default();
        clock.seek(1448, 48.);
        let mut check = |frame, next, blend, expected: &[u16]| {
            let events = clock
                .advance(
                    &rows,
                    1448,
                    MotionFrame {
                        frame,
                        next,
                        end: 100.,
                        restart: 20.,
                        blend,
                        ended: false,
                    },
                )
                .map(|event| event.frame as u16);
            assert!(events.eq(expected.iter().copied()), "{frame}..{next}");
        };
        check(48., 50., 0., &[]);
        check(50., 52., 0., &[50, 51]);
        check(50., 52., 0., &[]);
        check(58., 60., 0., &[59]);
        check(60., 20., 0., &[]);
        check(20., 20., 0., &[]);
        check(20., 22., 0., &[20]);
        check(22., 23., 0., &[22]);
        check(82., 84., 2., &[]);
        check(84., 85., 0., &[84]);
    }
}
