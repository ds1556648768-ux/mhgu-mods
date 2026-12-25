//! Original source launcher contract. This is source metadata, not an autonomous strike timer.
#[derive(Clone,Copy,Debug)] pub struct ObjectEvent { pub address:u32,pub source_state:u16,pub flags:u32,pub row:u16,pub angle_relative:bool }
pub const EVENTS: &[ObjectEvent] = &[
    ObjectEvent { address:0x81aaee58,source_state:112,flags:3,row:20,angle_relative:false },
    ObjectEvent { address:0x81aaef5c,source_state:111,flags:3,row:24,angle_relative:false },
    ObjectEvent { address:0x81aaef80,source_state:111,flags:3,row:8,angle_relative:false },
    ObjectEvent { address:0x81aaf362,source_state:102,flags:3,row:20,angle_relative:false },
    ObjectEvent { address:0x81aaf41a,source_state:102,flags:2,row:12,angle_relative:false },
    ObjectEvent { address:0x81aaf868,source_state:102,flags:3,row:26,angle_relative:false },
    ObjectEvent { address:0x81aaf964,source_state:101,flags:3,row:25,angle_relative:false },
    ObjectEvent { address:0x81aaf988,source_state:101,flags:2,row:11,angle_relative:false },
    ObjectEvent { address:0x81aafa4c,source_state:97,flags:3,row:27,angle_relative:false },
    ObjectEvent { address:0x81aafbf8,source_state:97,flags:3,row:6,angle_relative:true },
    ObjectEvent { address:0x81aafda6,source_state:97,flags:3,row:6,angle_relative:true },
    ObjectEvent { address:0x81aaffbc,source_state:96,flags:3,row:23,angle_relative:false },
    ObjectEvent { address:0x81ab0078,source_state:96,flags:3,row:29,angle_relative:false },
    ObjectEvent { address:0x81ab0196,source_state:96,flags:3,row:49,angle_relative:false },
    ObjectEvent { address:0x81ab03c6,source_state:84,flags:3,row:28,angle_relative:false },
    ObjectEvent { address:0x81ab0532,source_state:84,flags:3,row:9,angle_relative:false },
    ObjectEvent { address:0x81ab0640,source_state:84,flags:2,row:10,angle_relative:false },
    ObjectEvent { address:0x81ab077e,source_state:83,flags:3,row:39,angle_relative:false },
    ObjectEvent { address:0x81ab07a0,source_state:83,flags:3,row:40,angle_relative:false },
    ObjectEvent { address:0x81ab07c4,source_state:83,flags:3,row:48,angle_relative:false },
    ObjectEvent { address:0x81ab0a18,source_state:82,flags:2,row:9,angle_relative:true },
    ObjectEvent { address:0x81ab0b44,source_state:82,flags:2,row:10,angle_relative:false },
    ObjectEvent { address:0x81ab0bb8,source_state:80,flags:3,row:24,angle_relative:false },
    ObjectEvent { address:0x81ab0c8c,source_state:80,flags:3,row:8,angle_relative:false },
    ObjectEvent { address:0x81ab0ff2,source_state:58,flags:3,row:34,angle_relative:false },
    ObjectEvent { address:0x81ab1014,source_state:58,flags:3,row:35,angle_relative:false },
    ObjectEvent { address:0x81ab1038,source_state:58,flags:3,row:36,angle_relative:false },
    ObjectEvent { address:0x81ab10bc,source_state:57,flags:3,row:31,angle_relative:false },
    ObjectEvent { address:0x81ab10de,source_state:57,flags:3,row:32,angle_relative:false },
    ObjectEvent { address:0x81ab1102,source_state:57,flags:3,row:33,angle_relative:false },
    ObjectEvent { address:0x81ab11b8,source_state:56,flags:3,row:2,angle_relative:false },
    ObjectEvent { address:0x81ab11da,source_state:56,flags:3,row:18,angle_relative:false },
    ObjectEvent { address:0x81ab1344,source_state:55,flags:3,row:1,angle_relative:false },
    ObjectEvent { address:0x81ab1366,source_state:55,flags:3,row:18,angle_relative:false },
    ObjectEvent { address:0x81ab1430,source_state:54,flags:3,row:46,angle_relative:false },
    ObjectEvent { address:0x81ab1592,source_state:53,flags:3,row:37,angle_relative:false },
    ObjectEvent { address:0x81ab16f6,source_state:52,flags:3,row:45,angle_relative:false },
    ObjectEvent { address:0x81ab18b8,source_state:51,flags:3,row:42,angle_relative:false },
    ObjectEvent { address:0x81ab18f0,source_state:50,flags:3,row:44,angle_relative:false },
    ObjectEvent { address:0x81ab1a84,source_state:46,flags:3,row:41,angle_relative:false },
    ObjectEvent { address:0x81ab1ba8,source_state:46,flags:2,row:50,angle_relative:false },
    ObjectEvent { address:0x81ab1bda,source_state:42,flags:3,row:38,angle_relative:false },
    ObjectEvent { address:0x81ab1cfa,source_state:32,flags:3,row:14,angle_relative:false },
];
#[derive(Clone,Copy,Debug)] pub struct Strike {pub row:u16,pub delay:u16,pub active:u16,pub power:u16,pub reaction:u16,pub source_update:u32,pub source_contact:u32}
pub const STRIKES: &[Strike] = &[
    Strike {row:0,delay:0,active:0,power:0,reaction:0,source_update:0x81deb51b,source_contact:0x81debdcf},
    Strike {row:1,delay:0,active:7,power:50,reaction:2,source_update:0x81deb4c1,source_contact:0x81debdcf},
    Strike {row:2,delay:0,active:7,power:50,reaction:2,source_update:0x81deb4c1,source_contact:0x81debdcf},
    Strike {row:3,delay:0,active:100,power:40,reaction:2,source_update:0x81deb51d,source_contact:0x81debdd1},
    Strike {row:4,delay:0,active:7,power:40,reaction:2,source_update:0x81deb4c1,source_contact:0x81debdcf},
    Strike {row:5,delay:5,active:77,power:70,reaction:3,source_update:0x81deb4c1,source_contact:0x81debdcf},
    Strike {row:6,delay:0,active:15,power:60,reaction:2,source_update:0x81deb4c1,source_contact:0x81debdcf},
    Strike {row:7,delay:0,active:20,power:40,reaction:1,source_update:0x81deb4c1,source_contact:0x81debdcf},
    Strike {row:8,delay:0,active:66,power:80,reaction:2,source_update:0x81deb4c1,source_contact:0x81debdcf},
    Strike {row:9,delay:0,active:15,power:70,reaction:3,source_update:0x81deb613,source_contact:0x81debdcf},
    Strike {row:10,delay:0,active:25,power:80,reaction:2,source_update:0x81deb4c1,source_contact:0x81debdcf},
    Strike {row:11,delay:0,active:6,power:100,reaction:3,source_update:0x81deb4c1,source_contact:0x81debdcf},
    Strike {row:12,delay:0,active:6,power:110,reaction:3,source_update:0x81deb4c1,source_contact:0x81debdcf},
    Strike {row:13,delay:0,active:49,power:45,reaction:2,source_update:0x81deb4c1,source_contact:0x81debdcf},
    Strike {row:14,delay:0,active:35,power:0,reaction:14,source_update:0x81deb4c1,source_contact:0x81debdcf},
    Strike {row:15,delay:0,active:10,power:30,reaction:2,source_update:0x81deb4c1,source_contact:0x81debdcf},
    Strike {row:16,delay:0,active:10,power:30,reaction:2,source_update:0x81deb4c1,source_contact:0x81debdcf},
    Strike {row:17,delay:0,active:10,power:30,reaction:2,source_update:0x81deb4c1,source_contact:0x81debdcf},
    Strike {row:18,delay:0,active:18,power:45,reaction:1,source_update:0x81deb4c1,source_contact:0x81debdcf},
    Strike {row:19,delay:0,active:50,power:0,reaction:57,source_update:0x81deb4c1,source_contact:0x81debdcf},
    Strike {row:20,delay:0,active:75,power:0,reaction:57,source_update:0x81deb4c1,source_contact:0x81debdcf},
    Strike {row:21,delay:0,active:60,power:10,reaction:1,source_update:0x81deb685,source_contact:0x81debdcf},
    Strike {row:22,delay:0,active:100,power:10,reaction:1,source_update:0x81deb6f9,source_contact:0x81debdcf},
    Strike {row:23,delay:0,active:25,power:0,reaction:57,source_update:0x81deb4c1,source_contact:0x81debdcf},
    Strike {row:24,delay:0,active:25,power:0,reaction:57,source_update:0x81deb4c1,source_contact:0x81debdcf},
    Strike {row:25,delay:0,active:50,power:80,reaction:1,source_update:0x81deb4c1,source_contact:0x81debdcf},
    Strike {row:26,delay:0,active:12,power:40,reaction:1,source_update:0x81deb4c1,source_contact:0x81debdcf},
    Strike {row:27,delay:0,active:5,power:70,reaction:2,source_update:0x81deb4c1,source_contact:0x81debdcf},
    Strike {row:28,delay:0,active:10,power:65,reaction:2,source_update:0x81deb4c1,source_contact:0x81debdcf},
    Strike {row:29,delay:0,active:15,power:65,reaction:2,source_update:0x81deb4c1,source_contact:0x81debdcf},
    Strike {row:30,delay:0,active:25,power:50,reaction:2,source_update:0x81deb4c1,source_contact:0x81debdcf},
    Strike {row:31,delay:0,active:10,power:50,reaction:2,source_update:0x81deb4c1,source_contact:0x81debdcf},
    Strike {row:32,delay:0,active:8,power:40,reaction:2,source_update:0x81deb4c1,source_contact:0x81debdcf},
    Strike {row:33,delay:0,active:10,power:45,reaction:2,source_update:0x81deb4c1,source_contact:0x81debdcf},
    Strike {row:34,delay:0,active:10,power:50,reaction:2,source_update:0x81deb4c1,source_contact:0x81debdcf},
    Strike {row:35,delay:0,active:8,power:40,reaction:2,source_update:0x81deb4c1,source_contact:0x81debdcf},
    Strike {row:36,delay:0,active:10,power:45,reaction:2,source_update:0x81deb4c1,source_contact:0x81debdcf},
    Strike {row:37,delay:0,active:11,power:45,reaction:1,source_update:0x81deb4c1,source_contact:0x81debdcf},
    Strike {row:38,delay:0,active:15,power:55,reaction:2,source_update:0x81deb4c1,source_contact:0x81debdcf},
    Strike {row:39,delay:0,active:33,power:70,reaction:3,source_update:0x81deb4c1,source_contact:0x81debdcf},
    Strike {row:40,delay:3,active:6,power:70,reaction:2,source_update:0x81deb4c1,source_contact:0x81debdcf},
    Strike {row:41,delay:0,active:10,power:65,reaction:2,source_update:0x81deb7a5,source_contact:0x81debdcf},
    Strike {row:42,delay:0,active:100,power:65,reaction:2,source_update:0x81deb819,source_contact:0x81debdcf},
    Strike {row:43,delay:0,active:15,power:65,reaction:2,source_update:0x81deb4c1,source_contact:0x81debdcf},
    Strike {row:44,delay:0,active:120,power:60,reaction:2,source_update:0x81deb949,source_contact:0x81debdcf},
    Strike {row:45,delay:5,active:10,power:80,reaction:2,source_update:0x81deb4c1,source_contact:0x81debdcf},
    Strike {row:46,delay:0,active:14,power:55,reaction:2,source_update:0x81deb4c1,source_contact:0x81debdcf},
    Strike {row:47,delay:0,active:7,power:40,reaction:2,source_update:0x81deb4c1,source_contact:0x81debdcf},
    Strike {row:48,delay:0,active:7,power:0,reaction:21,source_update:0x81deb4c1,source_contact:0x81debdcf},
    Strike {row:49,delay:0,active:86,power:80,reaction:2,source_update:0x81debb37,source_contact:0x81debdcf},
    Strike {row:50,delay:0,active:25,power:80,reaction:2,source_update:0x81deb4c1,source_contact:0x81debdcf},
    Strike {row:51,delay:240,active:0,power:50,reaction:2,source_update:0x81debc17,source_contact:0x81debdcf},
    Strike {row:52,delay:10,active:0,power:50,reaction:2,source_update:0x81debcab,source_contact:0x81debdcf},
];
/// An exact source gate must report a real source motion step (including condition and position
/// production at this individual callsite). No time crossing or actor position substitute is accepted.
/// The consumer uses actual source state pair, not just the mapped GU action ID.
pub fn admit(address:u32,source_state:u16,source_guard:bool,origin:[f32;3]) -> Option<(&'static ObjectEvent,&'static Strike)> {
    if !source_guard || !origin.iter().all(|x| x.is_finite()) { return None; }
    let event=EVENTS.iter().find(|e| e.address==address && e.source_state==source_state)?;
    let strike=STRIKES.get(event.row as usize)?;
    // Only the source generic update and ordinary damage are executable here. Specialized callbacks
    // and nonmapped actual hunter reactions remain independent evidence; no counterfeit contact.
    if strike.source_update!=0x81deb4c1 || !matches!(strike.reaction,1..=3) || strike.active==0 || event.angle_relative { return None; }
    Some((event,strike))
}
/// Source 81EC71DA cancels flag2 objects when source state (bytes +20/+21) changes;
/// flag4 compares source action (+812). This is deliberately not a host motion-slot heuristic.
pub fn still_owned(flags:u32,src_state:[u8;2],current_state:[u8;2],src_action:u16,current_action:u16) -> bool {
    (flags & 2 == 0 || src_state==current_state) && (flags & 4 == 0 || src_action==current_action)
}
