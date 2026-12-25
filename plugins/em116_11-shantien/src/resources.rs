use mhgu_sdk::monster::species::{Resource, ResourceSlot};
pub const BODY_RESOURCES:&[Resource]=&[
    Resource{slot:ResourceSlot::Model,path:c"enemy\\z2716\\z2716_00\\mod\\em116_00"},
    Resource{slot:ResourceSlot::Motion0,path:c"enemy\\z2716\\z2716_00\\mot\\fz_pose"},
    Resource{slot:ResourceSlot::Body,path:c"enemy\\z2716\\z2716_00\\data\\body"},
    Resource{slot:ResourceSlot::BaseParameters,path:c"enemy\\z2716\\z2716_00\\data\\parameters"},
    Resource{slot:ResourceSlot::Tuning,path:c"enemy\\z2716\\z2716_00\\data\\tuning"},
    Resource{slot:ResourceSlot::Attack,path:c"enemy\\z2716\\z2716_00\\data\\attack"},
    Resource{slot:ResourceSlot::HitSize,path:c"enemy\\z2716\\z2716_00\\data\\hit_size"},
    #[cfg(feature="formal-original-deck")]
    Resource{slot:ResourceSlot::Parts,path:c"enemy\\dt_base\\em116_11_dtbparts"},
    Resource{slot:ResourceSlot::Commands,path:c"enemy\\z2716\\z2716_00\\data\\cmd"},
    Resource{slot:ResourceSlot::AreaLink,path:c"enemy\\area_link\\z2716_00"},
    Resource{slot:ResourceSlot::AreaEat,path:c"enemy\\area_eat\\z2716_00"},
    Resource{slot:ResourceSlot::MapInfo,path:c"enemy\\map_info\\z2716_00"},
    Resource{slot:ResourceSlot::AreaSelect,path:c"enemy\\area_select\\z2716_00"},
    Resource{slot:ResourceSlot::AreaPatrol,path:c"enemy\\area_patrol\\z2716_00"},
];
