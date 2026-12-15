use crate::port;
use mhgu_sdk::{geometry::Bearing, monster::context::MonsterContext};

pub(super) fn update(ctx: &mut MonsterContext<'_>) {
    // The engine increments the completed stage before dispatching the reaction.
    // The ordinary 600-point stagger on this same part must leave both meshes alone.
    if !ctx.tail_detached()
        && ctx.locally_owned()
        && ctx.part_break_stage(port::TAIL_PART).is_some_and(|n| n > 0)
        && let Some(m) = ctx.character().joint_transform(port::TAIL_JOINT.into())
    {
        // 8171A158 measures the joint's projected +Z axis. 81F9189E adds
        // a quarter turn, then 81F9164E rotates the scaled gathering offset.
        let yaw = Bearing::between_xz((0., 0.), (-m[10], m[8]))
            .yaw
            .offset(0x4000);
        let (sin, cos) = yaw.sin_cos();
        let [dx, _, dz] = port::TAIL_CARVE_OFFSET.map(f32::from);
        let [sx, _, sz] = ctx.character().scale();
        let landing = [
            m[12] + dx * sx * cos + dz * sz * sin,
            m[13],
            m[14] + dz * sz * cos - dx * sx * sin,
        ];
        ctx.detach_tail(port::TAIL_JOINT, landing);
    }
}
