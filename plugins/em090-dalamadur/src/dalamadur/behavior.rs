use mhgu_sdk::monster::context::MonsterContext;

// MH4U 772B44 / 772C60. Only the normal species uses the rage table.
pub(crate) fn sync_parts(
    ctx: &mut MonsterContext<'_>,
    [p0, p1, p2, p3, _]: [u8; 5],
    enraged: bool,
) {
    if enraged {
        const ENRAGED_ROWS: [u8; 6] = [5, 6, 7, 4, 4, 1];
        for (slot, &alt) in ENRAGED_ROWS.iter().enumerate() {
            ctx.set_hit_zone(slot as u8, alt);
        }
    } else {
        if p0 >= 1 {
            ctx.set_hit_zone(0, 0);
        }
        if p3 >= 1 {
            ctx.set_hit_zone(2, 2);
        }
        if p2 >= 3 {
            ctx.set_hit_zone(3, 3);
        }
        if p1 >= 3 {
            ctx.set_hit_zone(4, 3);
        }
    }
}
