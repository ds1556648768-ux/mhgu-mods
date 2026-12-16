//! 4U action handlers supported by the player, with their GU query bindings.
//! The source ELF supplies all destinations, motion markers and wait clips.
use mh4u_monster_port::NativeQuery;

pub const HANDLERS: &[u32] = &[
    0x84383c, 0x845fe8, 0x846bac, 0x846ec4, 0x847a40, 0x847bdc, 0x848310, 0x8499bc, 0x84a234,
    0x84a444, 0x84a59c, 0x84ab60, 0x84b548, 0x84bad8, 0x84bff8, 0x84c280, 0x84d488, 0x84f50c,
    0x84fbe4, 0x853704, 0x854088,
];

pub const QUERIES: &[(NativeQuery, u8)] = &[
    (
        NativeQuery::WorkAtLeast {
            offset: 0,
            minimum: 100,
        },
        5,
    ),
    (NativeQuery::RankRoll, 12),
    (NativeQuery::Target(0), 13),
];
