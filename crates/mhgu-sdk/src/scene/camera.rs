//! Active world camera queries and HUD projection on GU's game thread.
use crate::memory::{Field, Object, singleton};

fn eye_and_view() -> Option<([f32; 3], [f32; 3])> {
    unsafe {
        let camera = Object::at(singleton(0x2126504)?.get(Field::at(84)))?;
        let eye = camera.get::<[f32; 3]>(Field::at(64));
        let target = camera.get::<[f32; 3]>(Field::at(96));
        Some((eye, core::array::from_fn(|i| target[i] - eye[i])))
    }
}

pub(crate) fn view() -> Option<[f32; 3]> {
    eye_and_view().map(|(_, view)| view)
}

/// The active world camera's normalized look direction.
///
/// # Safety
/// Call on GU's game thread while an active world camera is initialized.
pub unsafe fn direction() -> Option<[f32; 3]> {
    unsafe { center_ray() }.map(|(_, direction)| direction)
}

/// The active camera's eye and the unit ray through the center of the HUD.
///
/// # Safety
/// Call on GU's game thread while an active world camera is initialized.
pub unsafe fn center_ray() -> Option<([f32; 3], [f32; 3])> {
    let (eye, view) = eye_and_view()?;
    let length = libm::sqrtf(view.into_iter().map(|x| x * x).sum());
    (length.is_finite() && length > 0.).then(|| (eye, view.map(|x| x / length)))
}

/// Project a world point to an offset from the center of GU's 1280×720 HUD.
///
/// # Safety
/// The active quest camera must be accessible on the game thread.
pub unsafe fn hud_projection(point: [f32; 3]) -> Option<[f32; 2]> {
    let camera = unsafe { Object::at(singleton(0x2126504)?.get(Field::at(84))) }?;
    let eye = camera.get::<[f32; 3]>(Field::at(64));
    let target = camera.get::<[f32; 3]>(Field::at(96));
    let fov = camera.get::<f32>(Field::at(60));
    let view: [f32; 3] = core::array::from_fn(|i| target[i] - eye[i]);
    let length = libm::sqrtf(view.into_iter().map(|x| x * x).sum());
    if !length.is_finite() || length <= 0. {
        return None;
    }
    let forward = view.map(|x| x / length);
    let horizontal = libm::hypotf(forward[0], forward[2]);
    if !(fov > 0. && fov < 180.) || horizontal < 0.0001 {
        return None;
    }
    let right = [-forward[2] / horizontal, 0., forward[0] / horizontal];
    let up = [-right[2] * forward[1], horizontal, right[0] * forward[1]];
    let dot = |axis: [f32; 3]| (0..3).map(|i| (point[i] - eye[i]) * axis[i]).sum::<f32>();
    let depth = dot(forward);
    if depth <= 0. {
        return None;
    }
    let focal = 360. / libm::tanf(0.5 * fov.to_radians());
    let offset = [focal * dot(right) / depth, -focal * dot(up) / depth];
    offset.into_iter().all(f32::is_finite).then_some(offset)
}
