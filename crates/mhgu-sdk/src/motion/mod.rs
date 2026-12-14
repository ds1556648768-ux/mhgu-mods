//! A slot in a GU rMotionList (LMT) and primary motion-layer timing, independent of actor class.
#[cfg(all(target_arch = "arm", target_endian = "little"))]
mod list;
#[cfg(all(target_arch = "arm", target_endian = "little"))]
pub use list::MotionList;

/// LMT stores its slot count as a u16. The resource itself has no bank number.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MotionSlot(pub u16);

/// Timing of a GU `uModel` / `uFestaChar` primary motion layer (`actor + 1200`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MotionFrame {
    pub frame: f32,
    /// The layer's next playhead after sampling `frame` (GU `951A80`).
    pub next: f32,
    pub end: f32,
    pub restart: f32,
    pub blend: f32,
    /// Native terminal flag (`actor + 1206 & 4 != 0`, matching GU `950BCC` / `B0A84`).
    pub ended: bool,
}

impl MotionFrame {
    /// Sample the primary motion layer of a live `uFestaChar` actor.
    ///
    /// # Safety
    /// `actor` must point to a live GU `uFestaChar` (hunter, monster, or weapon part) on the game thread.
    #[cfg(all(target_arch = "arm", target_endian = "little"))]
    pub unsafe fn sample(actor: u32) -> Self {
        unsafe {
            crate::character::Character::from_raw(actor)
                .expect("MotionFrame::sample requires a non-null actor")
                .motion_frame()
        }
    }

    pub fn complete(self) -> bool {
        self.ended || (self.end > 0. && self.frame >= self.end)
    }
}

#[cfg(test)]
mod tests {
    use super::MotionFrame;

    #[test]
    fn motion_frame_completion() {
        let base = MotionFrame {
            frame: 10.,
            next: 11.,
            end: 20.,
            restart: 0.,
            blend: 0.,
            ended: false,
        };
        assert!(!base.complete());
        assert!(MotionFrame { ended: true, ..base }.complete());
        assert!(MotionFrame { frame: 20., ..base }.complete());
        assert!(!MotionFrame { end: 0., frame: 10., ..base }.complete());
    }
}
