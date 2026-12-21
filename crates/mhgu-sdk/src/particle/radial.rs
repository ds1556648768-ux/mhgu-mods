//! World-space uRadialBlurFilter. GU owns the render targets and the
//! unit. The caller controls its width, lifetime and display-area gate.
use crate::{
    memory::{Field, Object, entry, singleton},
    service::on_game_thread,
};

const LINE: usize = 17; // Stage post-processing units.
const VTABLE: u32 = 0x178a1e4;
const WIDTH: Field<f32> = Field::at(136);
const WORLD: Field<[f32; 3]> = Field::at(80);
const FACTOR: Field<u32> = Field::at(216);
const FLAGS: Field<u32> = Field::at(12);

/// A GU post-process on the main view. The filter remains at the position
/// sampled on creation. Dropping the handle requests normal deferred removal.
pub struct RadialBlur {
    manager: u32,
    unit: u32,
    factor: u32,
    position: [f32; 3],
}

impl RadialBlur {
    /// Spawn in an active scene. Range is the camera distance over which
    /// the alpha fades to zero. Width uses GU's signed radial UV scale.
    pub fn world(
        position: [f32; 3],
        range: f32,
        alpha: f32,
        samples: u8,
        priority: u32,
    ) -> Option<Self> {
        if !on_game_thread()
            || !position.iter().all(|v| v.is_finite())
            || !range.is_finite()
            || range <= 0.
            || !(0.0..=1.).contains(&alpha)
            || !(1..=15).contains(&samples)
            || priority >= 1 << 20
        {
            return None;
        }
        unsafe {
            let manager = singleton(0x2126f48)?;
            let renderer = singleton(0x2126998)?;
            if manager.get(Field::<u32>::at(0x61c)) <= LINE as u32
                || renderer.get(Field::<u32>::at(4438880)) == 0
            {
                return None;
            }
            // The native DTI constructs both GPU references (8B8CFC).
            let create: unsafe extern "C" fn() -> u32 = core::mem::transmute(entry(0x8b8a9c));
            let unit = Object::at(create())?;
            let factor = unit.get(FACTOR);
            // 8BBA0C registers mWPos, mMode, mSamples, mColor, mStartZ and
            // mEndZ. Mode 1 projects mWPos and attenuates alpha in 8B9070.
            unit.set(Field::at(52), priority);
            unit.set(WORLD, position);
            unit.set(Field::at(96), [1.0f32, 1., 1., alpha]);
            unit.set(Field::at(128), [1u8, samples, 1]);
            unit.set(WIDTH, 0.);
            unit.set(Field::at(144), [0.0f32, range]);
            let add: unsafe extern "C" fn(u32, u32, u32, u32, u32, u32) -> u32 =
                core::mem::transmute(entry(0xc067ec));
            if factor == 0 || add(manager.addr(), LINE as u32, unit.addr(), 0, 0, 0) == 0 {
                // Not linked into sUnit. Run the native deleting destructor.
                let destroy: unsafe extern "C" fn(u32) = core::mem::transmute(entry(0x8b8fd0));
                destroy(unit.addr());
                return None;
            }
            Some(Self {
                manager: manager.addr(),
                unit: unit.addr(),
                factor,
                position,
            })
        }
    }

    // The scene may release its units before the monster's teardown.
    // Find a live member first, then check its type and owned render target.
    fn current(&self) -> Option<Object<'_>> {
        if !on_game_thread() {
            return None;
        }
        unsafe {
            let manager = singleton(0x2126f48)?;
            if manager.addr() != self.manager || manager.get(Field::<u32>::at(0x61c)) <= LINE as u32
            {
                return None;
            }
            let mut next = manager.get(Field::at(40 + 24 * LINE));
            while let Some(unit) = Object::at(next) {
                if next == self.unit {
                    return (unit.get(Field::<u32>::at(0)) == entry(VTABLE) as u32
                        && matches!(unit.get(FLAGS) & 7, 1 | 2)
                        && unit.get(FACTOR) == self.factor
                        && unit.get(WORLD) == self.position)
                        .then_some(unit);
                }
                next = unit.get(Field::at(20));
            }
        }
        None
    }

    pub fn set_width(&mut self, width: f32) -> bool {
        if !width.is_finite() {
            return false;
        }
        let Some(unit) = self.current() else {
            return false;
        };
        unit.set(WIDTH, width);
        true
    }
}

impl Drop for RadialBlur {
    fn drop(&mut self) {
        if let Some(unit) = self.current() {
            unsafe {
                // Virtual +64 marks the unit for C07640 to retire.
                let stop: unsafe extern "C" fn(u32) -> u32 = core::mem::transmute(entry(0x1ebb4));
                stop(unit.addr());
            }
        }
    }
}
