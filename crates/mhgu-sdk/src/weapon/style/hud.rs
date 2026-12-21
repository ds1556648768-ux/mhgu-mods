//! Native GU weapon-gauge backing sprites and segmented meters.
use crate::resource::CachedResource;
use crate::service;
use alloc::boxed::Box;
use core::sync::atomic::{AtomicU32, Ordering};

use crate::memory::entry;
use core::ffi::CStr;

const METER_SERVICE: service::Endpoint<MeterService> =
    service::Endpoint::new(c"mhgu::WeaponMeter", *b"WMTR");

pub const MAX_METER_SEGMENTS: usize = 8;

#[repr(u8)]
#[derive(Clone, Copy, Default)]
pub enum Signal {
    #[default]
    None,
    Near,
    Far,
}

/// Optional progress track below the main meter. A zero color hides it.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct MeterTrack {
    pub percent: u8,
    pub color: u32,
}

/// Static UTF-8 text for the native task HUD.
pub struct MeterLabel(&'static CStr);

impl MeterLabel {
    pub const fn new(text: &'static CStr) -> Self {
        Self(text)
    }

    #[doc(hidden)]
    pub fn text(&self) -> &'static CStr {
        self.0
    }
}

/// Optional centered task prompt with up to two progress tracks.
/// A missing label hides the entire panel. A zero color hides a track.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct MeterPanel {
    pub label: Option<&'static MeterLabel>,
    pub tracks: [MeterTrack; 2],
}

/// Optional atlas frames over the first segment and individual filled segments.
/// Frame zero hides the corresponding sprite.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct MeterOverlay {
    pub atlas: Option<&'static GaugePlate>,
    pub spend: u8,
    pub refill: [u8; MAX_METER_SEGMENTS],
}

/// An authored sprite on the quest HUD, relative to sharpness or the screen center.
#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct MeterSprite {
    pub atlas: Option<&'static GaugePlate>,
    pub frame: u16,
    pub centered: bool,
    pub offset: [f32; 2],
    pub scale: [f32; 2],
}

pub const METER_SPRITES: usize = 12;

/// Snapshot of the active hunter's weapon meter. The HUD clamps charge to
/// the capacity implied by the number and size of the segments.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Meter {
    pub charge: u16,
    pub units_per_segment: u16,
    pub segments: u8,
    pub signal: Signal,
    pub tracks: [MeterTrack; 2],
    pub overlay: MeterOverlay,
    pub panel: MeterPanel,
    pub sprites: [MeterSprite; METER_SPRITES],
}

pub type SampleMeter = extern "C" fn(actor: u32) -> Meter;

#[doc(hidden)]
#[repr(C)]
pub struct MeterService(pub extern "C" fn(u32, SampleMeter) -> bool);

/// # Safety
/// Publish once from the registry during Forge initialization.
#[doc(hidden)]
pub unsafe fn publish_meter(api: &'static MeterService) -> bool {
    unsafe { METER_SERVICE.publish(api) }
}

/// Display one to eight segments beside the native sharpness indicator.
/// Register during initialization of an extended weapon's style. GU's task
/// HUD samples the callback with the ID of the live local hunter.
pub fn bind_meter(style: u32, sample: SampleMeter) -> bool {
    unsafe { METER_SERVICE.find_on_game_thread() }.is_some_and(|api| (api.0)(style, sample))
}

unsafe fn read<T: Copy>(p: u32, off: u32) -> T {
    unsafe { ((p + off) as *const T).read_unaligned() }
}
unsafe fn write<T>(p: u32, off: u32, value: T) {
    unsafe {
        ((p + off) as *mut T).write_unaligned(value);
    }
}
/// A private 1024-pixel-high HUD texture, drawn through GU sprite objects.
#[repr(C)]
pub struct GaugePlate {
    id: u32,
    texture: CachedResource,
    stock: [f32; 4],
    columns: u32,
    cell: [u32; 2],
    atlas: AtomicU32,
    stock_id: AtomicU32,
}
impl GaugePlate {
    pub const fn new(id: u32, path: &'static CStr, stock: [f32; 4]) -> Self {
        Self {
            id,
            texture: CachedResource::new(0x21255d0, path),
            stock,
            columns: 1,
            cell: [128, 24],
            atlas: AtomicU32::new(0),
            stock_id: AtomicU32::new(0),
        }
    }

    /// Select the visible crop in each row of a private sheet. Rows are at
    /// least 32 pixels high and grow to fit taller sprites.
    pub const fn with_cells(mut self, columns: u32, cell: [u32; 2]) -> Self {
        assert!(
            columns > 0 && cell[0] > 0 && columns * cell[0] <= 8191 && cell[1] > 0 && cell[1] <= 1024
        );
        self.cell = cell;
        self.columns = columns;
        self
    }

    /// Queue the texture before the first HUD update.
    /// # Safety
    /// Call on the game thread while the resource manager is active.
    pub unsafe fn preload(&self) {
        unsafe { self.texture.preload() };
    }

    unsafe fn atlas(&self) -> Option<u32> {
        let cached = self.atlas.load(Ordering::Acquire);
        if cached != 0 {
            return Some(cached);
        }
        unsafe {
            let texture = self.texture.get_async()?;
            if read::<[u32; 2]>(texture, 220) != [self.cell[0] * self.columns, 1024] {
                return None;
            }
            // B80FD0 GUI descriptor. Retain one native reference while the HUD can draw it.
            let mut desc = Box::new([0u32; 16]);
            desc[0] = self.id;
            desc[1] = 4;
            desc[3] = (1024 << 16) | (self.cell[0] * self.columns);
            desc[10] = texture;
            let ptr = Box::into_raw(desc);
            match self
                .atlas
                .compare_exchange(0, ptr as u32, Ordering::AcqRel, Ordering::Acquire)
            {
                Ok(_) => Some(ptr as u32),
                Err(existing) => {
                    drop(Box::from_raw(ptr));
                    Some(existing)
                }
            }
        }
    }

    /// Update the weapon HUD backing. A missing frame restores its original texture.
    /// # Safety
    /// Called on the GUI thread with the live GU hud4 or hud5 layout.
    pub unsafe fn show(&self, layout: u32, frame: Option<u32>) {
        unsafe {
            if frame.is_none() && self.atlas.load(Ordering::Relaxed) == 0 {
                return;
            }
            let Some(children) = weapon_children(layout) else {
                return;
            };
            let sprite = read::<u32>(children, 4);
            if sprite == 0 {
                return;
            }
            self.show_sprite(sprite, frame, self.stock);
        }
    }

    fn crop(&self, frame: u32) -> [f32; 4] {
        let top = (32u32.max(self.cell[1]) * (frame / self.columns)) as f32;
        let left = (self.cell[0] * (frame % self.columns)) as f32;
        [
            left,
            top,
            left + self.cell[0] as f32,
            top + self.cell[1] as f32,
        ]
    }

    /// Apply an atlas cell to a sprite created specifically for the meter.
    /// # Safety
    /// The sprite must be a live GU texture object owned by the meter on the GUI thread.
    #[doc(hidden)]
    pub unsafe fn paint_meter_sprite(&self, sprite: u32, frame: u16) -> Option<[f32; 2]> {
        if u32::from(frame) >= (1024 / 32u32.max(self.cell[1])) * self.columns {
            return None;
        }
        let desc = unsafe { self.atlas() }?;
        unsafe {
            write(sprite, 256, self.id);
            write(sprite, 260, desc);
            set_crop(sprite, self.crop(u32::from(frame)));
        }
        Some(self.cell.map(|size| size as f32))
    }

    /// Apply a private cell to a known weapon sprite, or restore its captured native crop.
    /// # Safety
    /// The sprite must be live on the GUI thread and owned by this gauge.
    pub unsafe fn show_sprite(&self, sprite: u32, frame: Option<u32>, stock: [f32; 4]) {
        unsafe {
            let id = read::<u32>(sprite, 256);
            let rect = if let Some(frame) = frame {
                if id != self.id {
                    if read::<[f32; 4]>(sprite, 268) != stock {
                        return;
                    }
                    let Some(desc) = self.atlas() else { return };
                    self.stock_id.store(id, Ordering::Relaxed);
                    write(sprite, 256, self.id);
                    write(sprite, 260, desc);
                }
                self.crop(frame)
            } else if id == self.id {
                let bind: unsafe extern "C" fn(u32, u32) = core::mem::transmute(entry(0xa4faf0));
                bind(sprite, self.stock_id.load(Ordering::Relaxed));
                stock
            } else {
                return;
            };
            set_crop(sprite, rect);
        }
    }
}

unsafe fn set_crop(sprite: u32, rect: [f32; 4]) {
    let crop: unsafe extern "C" fn(u32, *const f32) =
        unsafe { core::mem::transmute(entry(0xa4fb58)) };
    unsafe { crop(sprite, rect.as_ptr()) };
}

/// # Safety
/// The layout must be a live GU weapon HUD from its update callback.
pub unsafe fn weapon_children(layout: u32) -> Option<u32> {
    unsafe {
        if layout == 0 {
            return None;
        }
        let groups = read::<u32>(
            layout,
            if read::<u32>(layout, 664) != 0 {
                248
            } else {
                660
            },
        );
        if groups == 0 {
            return None;
        }
        let group = read::<u32>(groups, 0);
        if group == 0 {
            return None;
        }
        let children = read::<u32>(group, 216);
        (children != 0).then_some(children)
    }
}
