//! Read-only monster attack shapes expanded by GU for the current collision pass.
use crate::{
    hunter::Hunter,
    memory::{Field, Object, entry},
};

/// The incoming attacks in the local quest hunter's collision pass.
#[repr(C)]
pub struct AttackScene<'a> {
    manager: Object<'a>,
    hunter: Object<'a>,
}

impl AttackScene<'_> {
    /// # Safety
    /// Call with the live local quest hunter and manager after GU 16ABAC has
    /// expanded the attack list, before GU 16B15C starts settling hits.
    #[doc(hidden)]
    pub unsafe fn from_raw(manager: u32, hunter: u32) -> Option<Self> {
        Some(Self {
            manager: unsafe { Object::at(manager) }?,
            hunter: unsafe { Object::at(hunter) }?,
        })
    }

    pub fn owner(&self) -> u32 {
        self.hunter.addr()
    }

    /// Borrow the local quest hunter participating in this collision pass.
    pub fn hunter(&self) -> Hunter<'_> {
        Hunter::from_object(self.hunter)
    }

    /// Delta of GU's unscaled scene clock, in 60 Hz frames.
    pub fn frames(&self) -> f32 {
        super::scene_frames()
    }

    /// Whether the collision manager still has a live attack with this serial.
    /// Movement, targeting changes and separation from the hunter do not
    /// retire an attack. GU 16919C can leave the active byte set for one
    /// pass after the timer reaches zero.
    pub fn strike_is_live(&self, serial: u16) -> bool {
        let mut next = self.manager.get(Field::at(8224));
        while let Some(hit) = unsafe { Object::at(next) } {
            if hit.get::<u16>(Field::at(52)) == serial
                && hit.get::<u8>(Field::at(5)) != 0
                && hit.get::<f32>(Field::at(96)) > 0.
            {
                return true;
            }
            next = hit.get(Field::at(44));
        }
        false
    }

    /// Test a world-space sphere against active monster strikes and projectiles
    /// targeting this hunter. This query leaves native hit settlement untouched.
    pub fn overlaps_monster_attack(&self, center: [f32; 3], radius: f32) -> bool {
        if radius <= 0. || !radius.is_finite() || !center.into_iter().all(f32::is_finite) {
            return false;
        }
        let [x, y, z] = center;
        let sphere = [x, y, z, radius];
        self.any_active_strike(|hit| {
            self.any_shape(hit, |index| self.overlaps_shape(index, &sphere))
        })
    }

    /// Visit attacks overlapping GU's own evaluated hunter capsule, once per
    /// contact regardless of how many attacking shapes touch it. The arguments
    /// are GU's contact serial and the power copied from its HDP record.
    pub fn visit_body_hits(&self, mut visit: impl FnMut(u16, u16)) {
        let index = self.hunter.get::<usize>(Field::at(12896));
        if index > 255 {
            return;
        }
        let body = unsafe { self.manager.embedded(28 + 32 * index) };
        if body.get::<u8>(Field::at(0)) != 2 {
            return;
        }
        let capsule = volume(body);
        self.any_active_strike(|hit| {
            let serial = hit.get(Field::at(52));
            if hit.get::<f32>(Field::at(96)) <= 0. {
                return false;
            }
            // 16B15C skips contacts already settled against this hunter.
            let history = unsafe { self.hunter.embedded(12772) };
            let seen: unsafe extern "C" fn(u32, u32, u16) -> bool =
                unsafe { core::mem::transmute(entry(0x16ba4c)) };
            if unsafe { seen(0, history.addr(), serial) } {
                return false;
            }
            if self.any_shape(hit, |index| {
                let shape = unsafe { self.manager.embedded(8240 + 32 * index) };
                let kind = shape.get::<u8>(Field::at(0));
                let offset = match kind {
                    1 => 0x168198,
                    2 => 0x167b5c,
                    3 => 0x1683dc,
                    _ => return false,
                };
                // 16BB38 dispatches sphere/capsule, capsule/capsule and cylinder/capsule.
                let mut attack = volume(shape);
                if kind == 1 {
                    attack[3] = attack[8];
                }
                let mut point = [0.; 4];
                let intersect: unsafe extern "C" fn(*const f32, *const f32, *mut f32) -> u32 =
                    unsafe { core::mem::transmute(entry(offset)) };
                unsafe { intersect(attack.as_ptr(), capsule.as_ptr(), point.as_mut_ptr()) != 0 }
            }) {
                visit(serial, hit.get(Field::at(56)));
            }
            false
        });
    }

    fn any_active_strike(&self, mut test: impl FnMut(Object<'_>) -> bool) -> bool {
        let area = self.hunter().area();
        let mut next = self.manager.get(Field::at(8224));
        while let Some(hit) = unsafe { Object::at(next) } {
            next = hit.get(Field::at(44));
            // Match GU 16B15C's activity, area, hunter mask and target filter.
            // Owner type 1 is a monster, including the root owner of projectiles.
            let owner = hit.get::<u8>(Field::at(16));
            if (owner == 1 || owner >= 2 && hit.get::<u8>(Field::at(110)) == 1)
                && hit.get::<u8>(Field::at(5)) != 0
                && hit.get::<f32>(Field::at(92)) <= 0.
                && hit.get::<u8>(Field::at(7)) == area
                && hit.get::<u8>(Field::at(8)) & 1 != 0
                && (hit.get::<u8>(Field::at(50)) & 0x80 == 0
                    || hit.get::<u32>(Field::at(140)) == self.owner())
                && !matches!(hit.get::<u8>(Field::at(58)), 8 | 9 | 0x34 | 0x45)
                && test(hit)
            {
                return true;
            }
        }
        false
    }

    fn any_shape(&self, hit: Object<'_>, mut test: impl FnMut(usize) -> bool) -> bool {
        let Some(resource) = (unsafe { Object::at(hit.get(Field::at(132))) }) else {
            return false;
        };
        let Some(vtable) = (unsafe { Object::at(resource.get(Field::at(0))) }) else {
            return false;
        };
        let get_group: unsafe extern "C" fn(u32, u32) -> u32 =
            unsafe { core::mem::transmute(vtable.get::<u32>(Field::at(68))) };
        let group = unsafe { get_group(resource.addr(), hit.get(Field::at(136))) };
        let Some(group) = (unsafe { Object::at(group) }) else {
            return false;
        };
        let Some(rows) = (unsafe { Object::at(group.get(Field::at(8))) }) else {
            return false;
        };
        let used = self.manager.get::<usize>(Field::at(10288)).min(64);
        let first = hit.get::<usize>(Field::at(28)).min(used);
        let count = group.get::<usize>(Field::at(4)).min(used - first);
        (0..count).any(|index| rows.get::<u32>(Field::at(4 * index)) != 0 && test(first + index))
    }

    fn overlaps_shape(&self, index: usize, sphere: &[f32; 4]) -> bool {
        // Same pool and stride as GU 16BB38 and 1706A8.
        let shape = unsafe { self.manager.embedded(8240 + 32 * index) };
        let kind = shape.get::<u8>(Field::at(0));
        if !(1..=3).contains(&kind) {
            return false;
        }
        let radius = shape.get::<f32>(Field::at(4));
        let [x, y, z] = shape.get::<[f32; 3]>(Field::at(8));
        if kind == 1 {
            let [dx, dy, dz] = [x - sphere[0], y - sphere[1], z - sphere[2]];
            let reach = radius + sphere[3];
            return dx * dx + dy * dy + dz * dz <= reach * reach;
        }
        let offset = match kind {
            2 => 0x168198, // sphere and capsule
            3 => 0x168280, // sphere and flat-ended cylinder
            _ => return false,
        };
        let [ex, ey, ez] = shape.get::<[f32; 3]>(Field::at(20));
        let volume = [x, y, z, 0., ex, ey, ez, 0., radius];
        let mut point = [0.; 4];
        let test: unsafe extern "C" fn(*const f32, *const f32, *mut f32) -> u32 =
            unsafe { core::mem::transmute(entry(offset)) };
        unsafe { test(sphere.as_ptr(), volume.as_ptr(), point.as_mut_ptr()) != 0 }
    }
}

fn volume(shape: Object<'_>) -> [f32; 9] {
    let [x, y, z] = shape.get(Field::at(8));
    let [ex, ey, ez] = shape.get(Field::at(20));
    [x, y, z, 0., ex, ey, ez, 0., shape.get(Field::at(4))]
}
