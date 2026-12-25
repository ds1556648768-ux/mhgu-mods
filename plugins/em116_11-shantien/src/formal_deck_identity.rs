// Local development files for the day quest. Runtime ownership is acquired via STG2/STU1.
const DRAFT_EXT:File=File{size:369,fnv:0x150f0fc3};
const DRAFT_ARC:File=File{size:34718,fnv:0xfe2c32a3};
// R38 overview and combined arrivals, selected for development pending manual play.
// The three locales with complete area UI are English, Simplified and Traditional Chinese.
const DEVELOPMENT_MAP:MapSeal=MapSeal{
 overview:File{size:47136,fnv:0x20965e07},
 common:File{size:763866,fnv:0x0e9ec19b},
 languages:(1<<1)|(1<<7)|(1<<8),
};
