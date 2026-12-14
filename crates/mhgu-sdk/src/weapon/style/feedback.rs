//! GU quest-camera events and one-shot controller waves.
use crate::memory::{Field, Object, entry, singleton};

/// Dispatch the same camera request as a GU weapon action (2A063C).
/// The native dispatcher selects the active camera and checks the hunter owner.
///
/// # Safety
/// Call on the game thread with a live quest hunter.
pub unsafe fn camera(actor: u32, kind: u8, frames: f32) {
    unsafe { camera_request(actor, kind, frames, 0x400) }
}

/// Request vertical shake using the nearest stock GU peak. The caller supplies
/// the desired world-space displacement at the current source-to-eye distance.
///
/// # Safety
/// Call on the game thread with a live quest hunter.
pub unsafe fn camera_vertical(actor: u32, frames: f32, peak_at: impl FnOnce(f32) -> f32) {
    // One commoncamera row per distinct peak. 1D1AC indexes 1595498 with
    // the row's first field and applies half the lookup value at full strength.
    const PRESETS: [(u8, f32); 17] = [
        (21, 3.),
        (8, 4.),
        (2, 6.5),
        (1, 7.5),
        (12, 8.),
        (0, 10.),
        (13, 13.),
        (9, 13.5),
        (14, 15.),
        (6, 15.5),
        (5, 19.),
        (15, 20.),
        (11, 23.),
        (17, 27.),
        (18, 34.),
        (19, 38.),
        (29, 46.),
    ];
    unsafe {
        let Some(hunter) = Object::at(actor) else {
            return;
        };
        let Some(manager) = singleton(0x184d750) else {
            return;
        };
        let Some(camera) = Object::at(manager.get(Field::at(84))) else {
            return;
        };
        let eye = camera.get::<[f32; 3]>(Field::at(64));
        let origin = hunter.get::<[f32; 3]>(Field::at(64));
        let distance = libm::sqrtf(
            (0..3)
                .map(|i| {
                    let delta = origin[i] - eye[i];
                    delta * delta
                })
                .sum(),
        );
        let gain = 1. - distance / 2600.;
        let peak = peak_at(distance);
        if gain > 0. && peak > 0. && peak.is_finite() {
            let desired = peak / gain;
            let &(kind, _) = PRESETS
                .iter()
                .min_by(|a, b| (a.1 - desired).abs().total_cmp(&(b.1 - desired).abs()))
                .unwrap();
            camera_request(actor, kind, frames, 0);
        }
    }
}

unsafe fn camera_request(actor: u32, kind: u8, frames: f32, flags: u32) {
    unsafe {
        if let Some(manager) = singleton(0x184d750)
            && actor != 0
            && kind <= 29
            && frames.is_finite()
            && frames > 0.
        {
            let request: unsafe extern "C" fn(u32, u32, u32) -> u32 =
                core::mem::transmute(entry(0x2a063c));
            if request(actor, u32::from(kind), flags) == 1
                && let Some(camera) = crate::memory::Object::at(manager.get(Field::at(84)))
                && camera.get::<u8>(Field::at(432)) != 0
                && camera.get::<u32>(Field::at(436)) == 0
                && camera.get::<u32>(Field::at(440)) == u32::from(kind)
            {
                // Initial and remaining time of the accepted 1CE9C request.
                camera.set(Field::at(472), frames);
                camera.set(Field::at(476), frames);
            }
        }
    }
}

/// A GU rVibration resource with indexed, non-positional controller effects.
pub struct PadBank(crate::resource::CachedResource);

impl PadBank {
    pub const fn new(path: &'static core::ffi::CStr) -> Self {
        Self(crate::resource::CachedResource::new(0x2125d8c, path))
    }

    /// Queue the resource at hunt setup.
    ///
    /// # Safety
    /// Call on the game thread with an initialized resource manager.
    pub unsafe fn preload(&self) {
        unsafe { self.0.preload() };
    }

    /// # Safety
    /// Call on the game thread with a live quest hunter.
    pub unsafe fn play(&self, actor: u32, slot: u16) {
        unsafe {
            let Some(audio) = singleton(0x1896f5c) else {
                return;
            };
            if actor == 0 || audio.get(Field::<u8>::at(7200)) == 0 {
                return;
            }
            let local: unsafe extern "C" fn(u32) -> u32 = core::mem::transmute(entry(0x27bcd0));
            if local(actor) != 1 {
                return;
            }
            let Some(resource) = self.0.get() else { return };
            let Some(manager) = singleton(0x2126f74) else {
                play_wave_without_manager(resource, slot);
                return;
            };
            // GU AECE50 uses C0AB50 for a non-positional effect. Bit 0 of
            // the pad mask follows the local controller, including handheld.
            let targets = [entry(0x1790f7c) as u32, 1];
            let submit: unsafe extern "C" fn(u32, u32, u32, &[u32; 2], u32) -> i32 =
                core::mem::transmute(entry(0xc0ab50));
            submit(manager.addr(), u32::from(slot), 0, &targets, resource);
        }
    }
}

// When sVibration is absent there is no manager update to stop a directly
// loaded HD wave. Use the same sPad entry points as GU's sound player.
unsafe fn play_wave_without_manager(resource: u32, slot: u16) {
    unsafe {
        let Some(pad) = singleton(0x2126888) else {
            return;
        };
        let Some(bank) = crate::memory::Object::at(resource) else {
            return;
        };
        let Some(data) = crate::memory::Object::at(bank.get(Field::at(100))) else {
            return;
        };
        let size = bank.get::<u32>(Field::at(104)) as usize;
        let row = usize::from(slot) * 16;
        if u32::from(slot) >= bank.get(Field::at(112)) || row + 16 > size {
            return;
        }
        let descriptor = data.get::<u32>(Field::at(row));
        let offset = (descriptor >> 8) as usize;
        let wave = offset + 24;
        if descriptor as u8 != 2 || offset == 0 || wave + 12 > size {
            return;
        }
        let header = data.get::<u32>(Field::at(wave)) as usize;
        if header < 4 || header > size - wave - 8 {
            return;
        }
        let bytes = data.get::<u32>(Field::at(wave + header + 4)) as usize;
        if bytes > size - wave - header - 8 {
            return;
        }
        let load: unsafe extern "C" fn(u32, u32, u32, u32) = core::mem::transmute(entry(0xbac628));
        let play: unsafe extern "C" fn(u32, u32) = core::mem::transmute(entry(0xbac764));
        load(pad.addr(), 0, data.addr() + wave as u32, 0);
        play(pad.addr(), 0);
    }
}
