//! Embedded cs_main recordings for Starscourge Greatsword and Ruins Greatsword.
use crate::asset;
use anyhow::{Context, Result};
use eldenring_resource::{sound::Wem, vfs::VfsPath};
use mhgu_resource::{
    arc::Asset,
    sound::{self, Command, Limit, Program, Request, Scope, Zone},
};
use std::{
    collections::BTreeSet,
    io::{Read, Seek, SeekFrom},
};

// Each row is one GU request. Consecutive takes come from the same Wwise event.
// Cue, (TAE sound type, event number), media ID, RIFF offset in sd.bdt, byte count, gain.
type Wave = (u8, (i32, i32), u32, u64, usize, u8);

// Starscourge bank: keep cue 4 (the removed sword return) vacant so all other requests stay stable.
const STARSCOURGE_WAVES: &[Wave] = &[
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

// Ruins Greatsword bank: 2H colossal sword swings, gravity charge (450115),
// Charged R2 burst (450111), Wave of Destruction eruption (450116), and Lion's Claw.
const RUINS_WAVES: &[Wave] = &[
    (0, (1, 102660000), 337_360_267, 513_440_992, 14_507, 112),
    (1, (1, 102660000), 494_448_665, 522_219_904, 13_171, 112),
    (2, (1, 102660100), 961_144_889, 553_523_056, 15_562, 106),
    (3, (1, 102660300), 283_153_297, 509_679_088, 9_797, 104),
    (4, (1, 102660300), 775_910_358, 540_446_864, 9_935, 104),
    (5, (1, 102665000), 526_556_379, 524_793_360, 21_082, 103),
    (6, (1, 102667000), 52_829_672, 492_355_360, 13_668, 88),
    (7, (1, 102667000), 709_866_910, 536_430_064, 14_399, 88),
    (8, (1, 6800), 940_890_873, 551_798_592, 15_227, 95),
    (9, (5, 450115), 278_157_976, 509_381_616, 116_668, 102),
    (10, (5, 450115), 972_366_766, 554_300_352, 46_921, 90),
    (11, (5, 450111), 187_768_499, 502_630_512, 70_714, 110),
    (12, (5, 450111), 348_036_303, 514_190_400, 87_855, 110),
    (13, (5, 450116), 381_079_827, 516_135_600, 36_789, 108),
    (14, (5, 450116), 307_106_572, 511_239_648, 35_150, 108),
    (15, (5, 450116), 495_537_731, 522_388_432, 34_348, 108),
    (16, (1, 102660200), 87_829_957, 495_141_584, 18_166, 106),
    (17, (1, 102563100), 422_034_569, 518_128_064, 26_652, 108),
    (18, (1, 999996100), 481_993_628, 521_583_792, 14_172, 102),
    (19, (1, 999996100), 734_404_455, 537_939_328, 13_692, 102),
];

fn lookup(waves: &[Wave], kind: i32, id: i32) -> Option<(u8, u8)> {
    // Share identical embedded media across weapon-offset and ash-of-war sound IDs.
    let key = match (kind, id) {
        (1, 102665100 | 100065000 | 100065100) => (1, 102665000),
        (1, 102667100 | 100067100) => (1, 102667000),
        (1, 102560300) => (1, 102660200),
        (1, 999996105) => (1, 999996100),
        key => key,
    };
    let first = waves.iter().position(|w| w.1 == key)?;
    let takes = waves[first..].iter().take_while(|w| w.1 == key).count();
    Some((waves[first].0, takes as u8))
}

pub fn starscourge_request(kind: i32, id: i32) -> Option<(u8, u8)> {
    lookup(STARSCOURGE_WAVES, kind, id)
}

pub fn ruins_request(kind: i32, id: i32) -> Option<(u8, u8)> {
    lookup(RUINS_WAVES, kind, id)
}

fn bake_bank(
    sd: &mut (impl Read + Seek),
    bank_path: &str,
    waves: &[Wave],
    encoded_waves: &mut BTreeSet<u32>,
    assets: &mut Vec<Asset>,
) -> Result<()> {
    let mut programs = vec![];
    let mut zones = vec![];
    let mut requests = vec![];
    for (i, &(cue, event, id, at, size, gain)) in waves.iter().enumerate() {
        let name = format!(r"sound\se\pl\tarnished\{id}");
        if encoded_waves.insert(id) {
            sd.seek(SeekFrom::Start(at))?;
            let mut bytes = vec![0; size];
            sd.read_exact(&mut bytes)?;
            let wem = Wem::parse(&bytes).with_context(|| format!("cs_main media {id} at {at}"))?;
            let mut pcm = wem.mono().with_context(|| format!("cs_main media {id}"))?;
            sound::reserve_dsp_headroom(&mut pcm);
            assets.push(asset(
                &name,
                sound::WAVE,
                sound::encode_switch_adpcm(&pcm, wem.format.rate),
            ));
        }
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
                keys: [i16::from(lookup(waves, event.0, event.1).unwrap().0), -1, -1],
                priority: 64,
                replace_equal: true,
                max: 2,
            },
        ));
    }
    assets.extend(sound::private_bank(
        bank_path,
        &programs,
        &zones,
        &[],
        &requests,
    )?);
    Ok(())
}

pub fn bake(dat: &VfsPath, assets: &mut Vec<Asset>) -> Result<()> {
    let mut sd = dat.join("sd/sd.bdt")?.open_file()?;
    let mut encoded = BTreeSet::new();
    bake_bank(
        &mut sd,
        r"sound\se\pl\tarnished\starscourge",
        STARSCOURGE_WAVES,
        &mut encoded,
        assets,
    )?;
    bake_bank(
        &mut sd,
        r"sound\se\pl\tarnished\ruins",
        RUINS_WAVES,
        &mut encoded,
        assets,
    )?;
    Ok(())
}
