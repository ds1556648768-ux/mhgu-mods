//! Embedded cs_main recordings used by the player's paired swords and Starcaller Cry.
use crate::asset;
use anyhow::{Context, Result};
use eldenring_resource::{sound::Wem, vfs::VfsPath};
use mhgu_resource::{
    arc::Asset,
    sound::{self, Command, Limit, Program, Request, Scope, Zone},
};
use std::io::{Read, Seek, SeekFrom};

// Each row is one GU request. Consecutive takes come from the same Wwise event.
// Keep cue 4 (the removed sword return) vacant so all other requests stay stable.
// Cue, (TAE sound type, event number), media ID, RIFF offset in sd.bdt, byte count, gain.
type Wave = (u8, (i32, i32), u32, u64, usize, u8);
const WAVES: &[Wave] = &[
    (0, (1, 102660000), 337_360_267, 513_440_992, 14_507, 112),
    (1, (1, 102660000), 494_448_665, 522_219_904, 13_171, 112),
    (2, (1, 102660100), 961_144_889, 553_523_056, 15_562, 106),
    (3, (1, 102665000), 526_556_379, 524_793_360, 21_082, 103),
    (5, (5, 450550), 890_051_266, 548_084_848, 126_593, 104),
    (6, (5, 450551), 972_366_766, 554_300_352, 46_921, 89),
    (7, (5, 450553), 778_193_425, 540_681_376, 19_503, 106),
    (8, (5, 450554), 187_768_499, 502_630_512, 70_714, 113),
    (9, (5, 450554), 348_036_303, 514_190_400, 87_855, 113),
    (10, (5, 450554), 522_904_447, 524_519_488, 54_827, 113),
    (11, (5, 450555), 657_220_531, 533_535_904, 34_511, 103),
    (12, (1, 6800), 940_890_873, 551_798_592, 15_227, 95),
    (13, (1, 102667000), 52_829_672, 492_355_360, 13_668, 88),
    (14, (1, 102667000), 709_866_910, 536_430_064, 14_399, 88),
    (15, (1, 102660200), 87_829_957, 495_141_584, 18_166, 106),
    (16, (1, 102563100), 422_034_569, 518_128_064, 26_652, 108),
    (17, (1, 999996100), 481_993_628, 521_583_792, 14_172, 102),
    (18, (1, 999996100), 734_404_455, 537_939_328, 13_692, 102),
];

pub fn request(kind: i32, id: i32) -> Option<(u8, u8)> {
    // Share identical embedded media across weapon-offset and ash-of-war sound IDs.
    let key = match (kind, id) {
        (1, 102665100 | 100065000 | 100065100) => (1, 102665000),
        (1, 102667100 | 100067100) => (1, 102667000),
        (1, 102560300) => (1, 102660200),
        (1, 999996105) => (1, 999996100),
        key => key,
    };
    let first = WAVES.iter().position(|w| w.1 == key)?;
    let takes = WAVES[first..].iter().take_while(|w| w.1 == key).count();
    Some((WAVES[first].0, takes as u8))
}

pub fn bake(dat: &VfsPath, assets: &mut Vec<Asset>) -> Result<()> {
    let mut sd = dat.join("sd/sd.bdt")?.open_file()?;
    let mut programs = vec![];
    let mut zones = vec![];
    let mut requests = vec![];
    for (i, &(cue, event, id, at, size, gain)) in WAVES.iter().enumerate() {
        sd.seek(SeekFrom::Start(at))?;
        let mut bytes = vec![0; size];
        sd.read_exact(&mut bytes)?;
        let wem = Wem::parse(&bytes).with_context(|| format!("cs_main media {id} at {at}"))?;
        let mut pcm = wem.mono().with_context(|| format!("cs_main media {id}"))?;
        sound::reserve_dsp_headroom(&mut pcm);
        let name = format!(r"sound\se\pl\tarnished\{id}");
        assets.push(asset(
            &name,
            sound::WAVE,
            sound::encode_switch_adpcm(&pcm, wem.format.rate),
        ));
        let program = u16::from(cue);
        programs.push(Program {
            flags: u32::from(program) | (1 << 17),
            first: i as u32,
            weight_mix: 0,
        });
        zones.push(Zone::mono(name, 60, gain, 0));
        requests.push(Request::new(
            sound::PRIVATE_BASE + program,
            Command::Play {
                program,
                note: 60,
                velocity: 127,
            },
            Limit {
                scope: Scope::ResourceOwner,
                keys: [i16::from(request(event.0, event.1).unwrap().0), -1, -1],
                priority: 64,
                replace_equal: true,
                max: 2,
            },
        ));
    }
    assets.extend(sound::private_bank(
        r"sound\se\pl\tarnished\starscourge",
        &programs,
        &zones,
        &[],
        &requests,
    )?);
    Ok(())
}
