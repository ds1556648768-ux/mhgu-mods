//! 81B6C458: each source table selects a disjoint set of PartsDisp bits.
use mhgu_sdk::monster::context::MonsterContext;
#[path="../../hd/groups.rs"]
mod groups;
use groups::{FIRST_GROUP,SWITCHED};

static TABLES:&[u8;37*8]=include_bytes!("../../hd/visibility.bin");

fn table(id:usize)->u64 {
    let offset=(id-2)*8;
    u64::from_le_bytes(TABLES[offset..offset+8].try_into().unwrap())
}

// Local hunt, no multi-party server progression. Preserve breaks through
// transitions and controller handoffs; a new em149 starts at zero.
pub fn breaks(ctx:&MonsterContext<'_>)->u8 {
    u8::from(ctx.part_break_state(1)>=3)
        | (u8::from(ctx.part_break_state(4)>=3)<<1)
        | (u8::from(ctx.part_break_state(5)>=3)<<2)
}

fn visible(flags:u16,phase:u8,broken:bool)->u64 {
    let head=if flags&8!=0 {5} else if flags&4!=0 {4} else if flags&2!=0 {3} else {2};
    let mut mask=table(head);
    for bit in 4..=14 {
        mask|=table(6+2*(bit-4)+usize::from((flags>>bit)&1));
    }
    // Table 28 clears all crystal groups. Build from zero to avoid
    // inheriting the previous phase's crystal or its light pass.
    mask|table(29+2*usize::from(phase-1)+usize::from(broken))
}

pub fn apply(ctx:&mut MonsterContext<'_>,phase:u8,broken:bool,parts:u8,support:u16) {
    let bits=u16::from(parts);
    let flags=((bits&1)<<4)|((bits&2)<<9)|((bits&4)<<11);
    let mask=visible(flags|support,phase,broken);
    // Compare the live mask, since GU resets it on re-entry and model reload.
    for group in FIRST_GROUP..FIRST_GROUP+SWITCHED.len() as u16 {
        let show=mask&(1u64<<group)!=0;
        if ctx.character().draw_group_visible(group)!=show {
            ctx.set_draw_group_visible(group,show);
        }
    }
}
