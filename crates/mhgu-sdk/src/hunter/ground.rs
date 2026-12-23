//! Optional moving support for the quest hunter's normal ground pass.
//! Register with [super::interaction::register_ground]. Other rays are unchanged.
use super::Hunter;

#[derive(Clone, Copy)]
#[repr(C)]
pub struct Sample {
    /// Translate before the ray, independently of where the next step lands.
    pub displacement: [f32; 3],
    /// Set to true for an additional surface above the stage.
    pub contact: bool,
    pub height: f32,
    pub normal: [f32; 3],
    /// Follow downward motion beyond GU's automatic snap distance.
    pub follow: bool,
}

impl Sample {
    pub const EMPTY: Self = Self {
        displacement: [0.; 3],
        contact: false,
        height: 0.,
        normal: [0., 1., 0.],
        follow: false,
    };
}

#[repr(C)]
pub struct Provider {
    /// Return false to leave this hunter's pass entirely to GU. The second
    /// argument is GU's airborne locomotion state (2E846C).
    pub sample: extern "C" fn(&Hunter<'_>, bool, &mut Sample) -> bool,
    /// Called only for the chosen provider. True if GU accepted the sample
    /// in place of the underlying terrain.
    pub resolved: extern "C" fn(&Hunter<'_>, bool),
}
