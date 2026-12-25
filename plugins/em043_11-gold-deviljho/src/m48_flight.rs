//! Offline family147 slot31 flight, source 81E1BDBC / 81E1CA0A.
//! No producer is registered here. M48 has no flight dispatch; real M41/M52
//! both choose row81 only for the matching logical aliases 3:81 / 3:80 at
//! F118, otherwise the distinct row31 family. Do not convert one to the other.
//! The two flights share a surface lifecycle but row81 has its own initializer
//! (81E1C1BA, motion-parameter row52 accel/scale) and landing row82 (81E1D1C4).
//! A height-only GU floor probe cannot supply the required new-cell material.

#[derive(Clone, Copy)]
pub struct Surface {
    /// Source material is nonzero with bit 0x8000 clear.
    pub accepts_impact: bool,
}

pub enum FlightUpdate {
    Airborne([f32; 3]),
    Impact([f32; 3]),
    Retire,
}

pub struct Flight {
    pos: [f32; 3],
    velocity: [f32; 3],
    remaining: u8,
}

impl Flight {
    pub fn new(pos: [f32; 3], world_velocity: [f32; 3]) -> Option<Self> {
        pos.into_iter().chain(world_velocity).all(f32::is_finite)
            .then_some(Self { pos, velocity: world_velocity, remaining: 150 })
    }

    // Source samples surface height using the old XZ, then advances the
    // position, and tests the new point's material before spawning row32.
    // These are separate queries: do not use the old cell's material.
    pub fn step(&mut self, surface_height: impl FnOnce([f32; 3]) -> Option<f32>,
        surface_at_new_point: impl FnOnce([f32; 3], f32) -> Option<Surface>,
    ) -> FlightUpdate {
        if self.remaining == 0 { return FlightUpdate::Retire; }
        let Some(y) = surface_height(self.pos).filter(|y| y.is_finite()) else {
            self.remaining = 0;
            return FlightUpdate::Retire;
        };
        for (p,v) in self.pos.iter_mut().zip(self.velocity) { *p += v; }
        // Species155 EMD row41 +0x18, not inherited from a native GU shell.
        self.velocity[1] += -3.;
        self.remaining -= 1;
        if !self.pos.into_iter().all(f32::is_finite) || self.remaining == 0 ||
            y - self.pos[1] > 500. {
            self.remaining = 0;
            return FlightUpdate::Retire;
        }
        if self.pos[1] <= y &&
            let Some(material) = surface_at_new_point(self.pos, y) &&
            material.accepts_impact {
            self.remaining = 0;
            self.pos[1] = y;
            return FlightUpdate::Impact(self.pos);
        }
        FlightUpdate::Airborne(self.pos)
    }
}
