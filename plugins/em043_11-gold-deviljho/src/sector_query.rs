//! Runtime inputs for the original 816A960C ordered 0x20 branch.

pub const ORDERED_SECTOR_QUERY: u8 = 230;
pub const ORDERED_SECTOR_EDGES: [u16; 4] = [2560, 16384, 49152, 62720];

/// #55917 source map 97 area 461 corresponds to GU m70 area 1.
/// Undo the conversion translation before applying the original quest area
/// record. Retain both f32 additions separately for each actor.
/// Call on the corresponding source sample edge after confirming map and area.
pub fn ruins_battle_xz([x, _, z]: [f32; 3]) -> Option<[f32; 2]> {
    let source_local = [x + 8044.0, z + 8600.0];
    let projected = [source_local[0] - 2300.0, source_local[1] - 3100.0];
    projected.into_iter().all(f32::is_finite).then_some(projected)
}

/// Use 8183FCF0's stored monster +814 and the hunter projection requested by
/// 816950BA and 8183FD96 at 816A960C. The caller owns validity, source target
/// kind/mode, and identity. Coincident points follow the original zero vector.
pub fn case(monster_814: [f32; 2], hunter_projected: [f32; 2], yaw: u16) -> i32 {
    let x = monster_814[0] - hunter_projected[0];
    let z = monster_814[1] - hunter_projected[1];
    let length = libm::sqrtf(x * x + z * z);
    if !length.is_finite() {
        return 0;
    }
    let [x, z] = if length == 0.0 {
        [0.0, 0.0]
    } else {
        let reciprocal = 1.0 / length;
        [x * reciprocal, z * reciprocal]
    };
    // 81719FC4 and 81694CF4: normalize, atan2(-z,x), f32 scale,
    // signed truncation then u16 wrap, rotate the basis by a quarter turn.
    let units = libm::atan2f(-z, x) * 65536.0 / f32::from_bits(0x40c9_0fdb) + 0.5;
    let relative = (units as i32 as u16).wrapping_sub(0x4000).wrapping_sub(yaw);
    1 + ORDERED_SECTOR_EDGES.partition_point(|&upper| upper < relative) as i32
}
