//! Shared player FX from Frontier effect.bin. Keep emission records and curves
//! in their native order; several effects use multiple definitions with one ID.
mod weapon;
use crate::{model, read, save};
use anyhow::{Context, Result, ensure};
use mhfz_resource::effects::{MeshMask, half, mesh_assets, native, particle_proof};
use mhfz_resource::{fmod::Fmod, image, pac};
use mhgu_resource::{
    arc::{self, Asset},
    tex,
};
use std::{
    collections::{BTreeMap, btree_map::Entry},
    fs,
    path::Path,
};

const BANKS: &[(u16, &[u16])] = &[(4006, &[0, 1, 2, 3, 4, 5, 6]), (4022, &[5, 21])];
const TONFA_HANDS: &[u16] = &[600, 601, 602, 603, 604, 605, 606, 607];
const TONFA_FEET: &[u16] = &[608, 609, 610, 611, 612, 613, 614, 615];
const SNS_STRIPS: &[u16] = &[501, 504, 505, 506, 507];

#[derive(Clone, Copy)]
enum WeaponEffect {
    SwordShield,
    Gunlance,
    SwitchAxe,
    GreatSword,
    DualBlades,
    LongSword,
    MagnetSpike,
    Tonfa,
}

pub fn extract(dat: &Path, out: &Path, gu_weapon: &Path) -> Result<()> {
    convert(dat, out, gu_weapon, WeaponEffect::GreatSword)
}

pub fn long_sword(dat: &Path, out: &Path, gu_weapon: &Path) -> Result<()> {
    convert(dat, out, gu_weapon, WeaponEffect::LongSword)
}

pub fn gunlance(dat: &Path, out: &Path, gu_weapon: &Path) -> Result<()> {
    convert(dat, out, gu_weapon, WeaponEffect::Gunlance)
}

pub fn sword_shield(dat: &Path, out: &Path, gu_weapon: &Path) -> Result<()> {
    convert(dat, out, gu_weapon, WeaponEffect::SwordShield)
}

pub fn switch_axe(dat: &Path, out: &Path, gu_weapon: &Path) -> Result<()> {
    convert(dat, out, gu_weapon, WeaponEffect::SwitchAxe)
}

pub fn dual_blades(dat: &Path, out: &Path, gu_weapon: &Path) -> Result<()> {
    convert(dat, out, gu_weapon, WeaponEffect::DualBlades)
}

const SWITCH_AXE_PHIAL: &[u16] = &[
    0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25,
    26, 27, 28, 29, 30, 31,
];

fn convert(dat: &Path, out: &Path, gu_weapon: &Path, weapon_effect: WeaponEffect) -> Result<()> {
    let assets = convert_assets(dat, out, gu_weapon, weapon_effect)?;
    save(&out.join("geometry.arc"), arc::encode(&assets)?)
}

pub fn tonfa(dat: &Path, out: &Path, gu_weapon: &Path) -> Result<Vec<Asset>> {
    convert_assets(dat, out, gu_weapon, WeaponEffect::Tonfa)
}

pub fn magnet_spike(dat: &Path, out: &Path, gu_weapon: &Path) -> Result<Vec<Asset>> {
    convert_assets(dat, out, gu_weapon, WeaponEffect::MagnetSpike)
}

fn convert_assets(
    dat: &Path,
    out: &Path,
    gu_weapon: &Path,
    weapon_effect: WeaponEffect,
) -> Result<Vec<Asset>> {
    let (namespace, effects): (_, &[(u16, &[u16])]) = match weapon_effect {
        WeaponEffect::SwordShield => (
            "frontier_sns",
            &[
                (3013, &[10]),
                (4020, &[0, 4, 5, 9, 11, 12, 13, 17, 18]),
                (4035, &[2, 3, 7]),
                (4036, &[2, 7]),
            ],
        ),
        WeaponEffect::Gunlance => (
            "frontier_gl",
            &[
                (
                    4027,
                    &[
                        0, 1, 2, 3, 4, 5, 6, 7, 11, 13, 14, 15, 16, 17, 18, 22, 23, 24, 25,
                    ],
                ),
                (4035, &[2, 4, 11, 16]),
                (4036, &[2, 4, 11, 16]),
            ],
        ),
        WeaponEffect::GreatSword => ("frontier_gs", BANKS),
        WeaponEffect::SwitchAxe => (
            "frontier_sa",
            &[
                (
                    4013,
                    &[
                        0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20,
                        21, 22, 23, 24, 25, 26, 27,
                    ],
                ),
                (
                    4014,
                    &[
                        0, 1, 2, 3, 4, 5, 6, 7, 8, 10, 11, 12, 13, 16, 17, 18, 19, 20, 21, 22, 23,
                        24, 25, 26,
                    ],
                ),
                (4015, &[0, 1, 2, 3, 4, 13]),
                (4035, &[0, 5, 6, 7, 8, 10, 11, 12, 13, 14, 15, 16, 17]),
                (4036, &[0, 5, 6, 7, 8, 10, 11, 12, 13, 14, 15, 16, 17]),
                (4019, SWITCH_AXE_PHIAL),
                (4018, SWITCH_AXE_PHIAL),
                (4016, SWITCH_AXE_PHIAL),
                (4017, SWITCH_AXE_PHIAL),
            ],
        ),
        WeaponEffect::LongSword => (
            "frontier_ls",
            &[
                (4007, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14]),
                (
                    4023,
                    &[
                        0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18,
                    ],
                ),
                (4035, &[2, 6]),
                (4036, &[2, 6]),
            ],
        ),
        WeaponEffect::DualBlades => ("frontier_db", &[(4021, &[1])]),
        WeaponEffect::Tonfa => ("frontier_tf", &[]),
        WeaponEffect::MagnetSpike => (
            "frontier_ms",
            &[(4037, &[11, 14, 70, 71, 22]), (4035, &[2]), (4036, &[2])],
        ),
    };
    let bundle = pac::decode(read(&dat.join("effect.bin"))?)?;
    let banks = pac::member(&bundle, 18)?;
    let directory = pac::member(&banks, 0)?;
    let bank_entries = directory
        .get(4..)
        .context("short effect index")?
        .chunks_exact(4)
        .take(usize::from(half(&directory, 2)?));
    let load_bank = |id: u16| -> Result<Vec<u8>> {
        let slot = bank_entries
            .clone()
            .position(|r| r[..2] == 1u16.to_le_bytes() && r[2..] == id.to_le_bytes())
            .with_context(|| format!("missing effect bank {id}"))?;
        pac::member(&banks, slot + 1)
    };
    let gu = read(gu_weapon)?;
    let weapon = arc::entries(&gu)?;
    let mut playback = native::Compiler::new(&weapon, particle_proof(&weapon)?, namespace)?;
    fs::create_dir_all(out)?;
    let mhfdat = pac::decode(read(&dat.join("mhfdat.bin"))?)?;
    for &(id, selectors) in effects {
        let data = load_bank(id)?;
        if id == 3013 && matches!(weapon_effect, WeaponEffect::SwordShield) {
            let directory = u32::from_le_bytes(
                mhfdat
                    .get(1836..1840)
                    .context("missing parameter directory")?
                    .try_into()?,
            ) as usize;
            let at = directory + 61 * 32;
            let speed = f32::from_le_bytes(
                mhfdat
                    .get(at..at + 4)
                    .context("missing vacuum speed")?
                    .try_into()?,
            );
            playback.moving_bank(&data, id, selectors, speed)?;
        } else {
            playback.bank(&data, id, selectors)?;
        }
        if id == 4022 {
            weapon::charge(&mut playback)?;
            weapon::charged_slash(&mut playback)?;
            weapon::ground_impacts(&mut playback)?;
            // 817C08AA: clip 1476 also uses selector 5 from the initial bank routes.
            playback.bank(&data, id, &[10, 16, 6])?;
        }
        if id == 4023 {
            weapon::discharge_water(&mut playback)?;
            weapon::sword_flash(&mut playback, 0)?;
            weapon::sword_flash(&mut playback, 17)?;
            weapon::parry_impact(&mut playback)?;
        }
        save(&out.join(format!("{id}.bank")), data)?;
    }
    let dual_blades = matches!(weapon_effect, WeaponEffect::DualBlades);
    let motion_weapon = match weapon_effect {
        WeaponEffect::Tonfa => {
            weapon::footfalls(&mut playback, 0.)?;
            let dragon = [14, 15, 16, 18, 19, 20, 23, 27, 32, 33];
            playback.bank(&load_bank(4010)?, 4010, &dragon)?;
            for &mesh in TONFA_HANDS.iter().chain(TONFA_FEET) {
                weapon::blade_strip(&mut playback, mesh)?;
            }
            let fist = [9, 7, 2, 3, 4, 0];
            let evade = load_bank(4012)?;
            playback.bank(&evade, 4012, &fist)?;
            let release = [57, 0, 49, 50, 51, 58, 59, 60];
            playback.bank(&load_bank(4010)?, 4010, &release)?;
            let blood = [0, 3, 6];
            let bleed = load_bank(4011)?;
            playback.bank(&bleed, 4011, &blood)?;
            let extra = [31, 43];
            playback.bank(&load_bank(4010)?, 4010, &extra)?;
            let mut motion = motion_fx(&mhfdat, 11)?;
            let mut routes = BTreeMap::new();
            for row in motion.chunks_exact_mut(18) {
                let kind = half(row, 4)?;
                if matches!(kind, 2..=4 | 6) {
                    let bank = half(row, 6)?;
                    let selector = half(row, 8)?;
                    let next = (3
                        + dragon.len()
                        + TONFA_HANDS.len()
                        + TONFA_FEET.len()
                        + fist.len()
                        + release.len()
                        + blood.len()
                        + extra.len()
                        + routes.len()) as u16;
                    let route = match routes.entry((bank, selector)) {
                        Entry::Occupied(e) => *e.get(),
                        Entry::Vacant(e) => {
                            let source = load_bank(bank)?;
                            if matches!((bank, selector), (4031, 0..=4) | (4012, 32..=39)) {
                                playback.delayed_bank(&source, bank, &[selector])?;
                            } else {
                                playback.bank(&source, bank, &[selector])?;
                            }
                            *e.insert(next)
                        }
                    };
                    row[8..10].copy_from_slice(&route.to_le_bytes());
                }
            }
            // The shared whetstone player handles w11's family 21 event.
            motion = motion
                .chunks_exact(18)
                .filter(|row| row[..2] != 1210u16.to_le_bytes())
                .flatten()
                .copied()
                .collect();
            // 817BFDC8 / 817BFDE8 emit this ground burst outside the clip timeline.
            playback.delayed_bank(&load_bank(4010)?, 4010, &[39])?;
            weapon::sharpen(&mut playback)?;
            // Family 101 discharge and the aerial follow-up from 817C069C.
            let pierce = load_bank(4010)?;
            save(
                &out.join("pierce_offsets.bin"),
                playback.delayed_bank_with_offsets(&pierce, 4010, 10)?,
            )?;
            playback.split_delayed_bank(&pierce, 4010, 38, 2)?;
            // 81ED0690 applies the three stages to both wrists; 81ECD974
            // uses the same paired effect callbacks for the evade bonus, and
            // 81ECD848 repeats 4012:31 on both wrists while the bonus lasts.
            playback.bank(&evade, 4012, &[17, 18, 19])?;
            playback.delayed_bank(&evade, 4012, &[30])?;
            playback.bank(&evade, 4012, &[31])?;
            // 816B30E2 uses family 4011 for the periodic blood pulse.
            playback.bank(&bleed, 4011, &[1])?;
            playback.bank(&evade, 4012, &[13, 14, 15, 16])?;
            // Local Vita/GU replay inputs, never packaged in the ARC.
            save(&out.join("4011.bank"), bleed)?;
            save(&out.join("4012.bank"), evade)?;
            playback.bank(&load_bank(4010)?, 4010, &[0, 1, 2, 4, 5])?;
            playback.bank(&load_bank(4010)?, 4010, &[17, 21])?;
            // 81ED18A4 adds these five charge stages outside the MOT timeline.
            playback.bank(&load_bank(4010)?, 4010, &[52, 53, 54, 55, 56])?;
            save(&out.join("motion_fx.bin"), motion)?;
            None
        }
        WeaponEffect::Gunlance => {
            weapon::footfalls(&mut playback, 0.03)?;
            weapon::sword_flash(&mut playback, 0)?;
            weapon::gunlance_blade(&mut playback)?;
            weapon::gunlance_shell_feedback(&mut playback)?;
            weapon::wyvern_blast(&mut playback, &load_bank(4004)?)?;
            playback.bank(&load_bank(4006)?, 4006, &[3])?;
            Some(9)
        }
        WeaponEffect::SwordShield => {
            weapon::footfalls(&mut playback, 0.)?;
            for &id in SNS_STRIPS {
                weapon::blade_strip(&mut playback, id)?;
            }
            weapon::round_force_ring(&mut playback)?;
            Some(4)
        }
        WeaponEffect::SwitchAxe => {
            let mut keys = Vec::new();
            for &(bank, selectors) in effects {
                for selector in selectors {
                    keys.extend(bank.to_le_bytes());
                    keys.extend(selector.to_le_bytes());
                }
            }
            save(&out.join("selectors.bin"), keys)?;
            weapon::footfalls(&mut playback, 0.)?;
            weapon::switch_axe_cartridge(&mut playback)?;
            Some(12)
        }
        WeaponEffect::GreatSword => {
            let weapon = load_bank(4022)?;
            let dry = load_bank(4035)?;
            let wet = load_bank(4036)?;
            playback.bank(&weapon, 4022, &[4, 9, 11, 12, 13])?;
            playback.bank(&dry, 4035, &[3, 4, 14])?;
            playback.bank(&wet, 4036, &[4, 14])?;
            // Source clips 1469 (sprint slash) and 1474 (successful guard).
            playback.bank(&weapon, 4022, &[15, 17])?;
            playback.bank(&dry, 4035, &[15])?;
            playback.bank(&wet, 4036, &[15])?;
            Some(0)
        }
        WeaponEffect::DualBlades => {
            let params = crate::hunter::dual_blades_parameters(&mhfdat)?;
            weapon::dual_blades(&mut playback, params)?;
            playback.bank(&load_bank(4021)?, 4021, &[2, 3])?;
            for bank in [4035, 4036] {
                playback.bank(&load_bank(bank)?, bank, &[2, 5, 6, 12, 13])?;
            }
            weapon::dual_blade_swing(&mut playback)?;
            playback.bank(&load_bank(4002)?, 4002, &[2])?;
            playback.bank(&load_bank(4021)?, 4021, &[0])?;
            for bank in [4035, 4036] {
                playback.bank(&load_bank(bank)?, bank, &[4])?;
            }
            weapon::dual_blade_glows(&mut playback, params, true)?;
            Some(6)
        }
        WeaponEffect::LongSword => {
            for mesh in 504..=512 {
                weapon::blade_strip(&mut playback, mesh)?;
            }
            playback.bank(&load_bank(4035)?, 4035, &[11, 13, 14])?;
            weapon::footfalls(&mut playback, 0.)?;
            weapon::spirit_full(&mut playback)?;
            playback.bank(&load_bank(4036)?, 4036, &[11, 13, 14])?;
            Some(7)
        }
        WeaponEffect::MagnetSpike => {
            let bank = load_bank(4037)?;
            // FZ 8102CDDC, effects A and 6. One FZ update is two GU frames.
            playback.staggered_bank(
                &bank,
                4037,
                21,
                &[
                    (8, [30., 0., -100.]),
                    (12, [60., 0., 10.]),
                    (16, [30., 0., 100.]),
                ],
            )?;
            playback.staggered_bank(
                &bank,
                4037,
                21,
                &[
                    (0, [0., 0., 40.]),
                    (12, [0., 0., 100.]),
                    (24, [0., 0., 170.]),
                ],
            )?;
            // 8102CDDC requests 11/12 share the joint flash, endpoint flash,
            // and direction-dependent pulse.
            playback.bank(&bank, 4037, &[1, 77, 78])?;
            // 8102CDDC requests 13/14 emit the activation flash and the
            // distinct periodic effects for each form.
            let bank_4038 = load_bank(4038)?;
            playback.bank(&bank_4038, 4038, &[16])?;
            playback.bank(&bank, 4037, &[85, 86, 87, 88])?;
            // 8116783E requests this flash on the first successful contact.
            playback.bank(&bank_4038, 4038, &[34])?;
            // 8102CDDC request 15, including the local-only upper flash.
            playback.bank(&bank_4038, 4038, &[45, 46, 47, 48])?;
            playback.bank(&bank, 4037, &[84])?;
            // Request 16 is the ordinary impact's separate visual sequence.
            playback.bank(&bank_4038, 4038, &[50, 51, 52])?;
            playback.bank(&bank, 4037, &[83])?;
            // Magnet Bind readiness, 8102CDDC request 7.
            playback.bank(&bank, 4037, &[54])?;
            // Authored bind drop and finisher effects, selected by motion_fx.
            playback.bank(&bank, 4037, &[3, 4, 20, 27, 28, 36, 38, 63, 65, 90, 93])?;
            playback.bank(&bank_4038, 4038, &[36])?;
            // Monster-side restraint and release, 81142966 / 811425BC.
            playback.bank(&bank, 4037, &[45, 46, 48])?;
            // Caster-only confirmation/release and the aimed pulse.
            playback.bank(&bank, 4037, &[42, 44])?;
            playback.bank(&bank_4038, 4038, &[30])?;
            // Index the ordinary (unmodified) bank routes already compiled above.
            let mut routes: BTreeMap<(u16, u16), u16> = BTreeMap::new();
            for (bank, start, selectors) in [
                (4037, 0, &[11, 14, 70, 71, 22][..]),
                (4035, 5, &[2]),
                (4036, 6, &[2]),
                (4037, 9, &[1, 77, 78]),
                (4038, 12, &[16]),
                (4037, 13, &[85, 86, 87, 88]),
                (4038, 17, &[34, 45, 46, 47, 48]),
                (4037, 22, &[84]),
                (4038, 23, &[50, 51, 52]),
                (
                    4037,
                    26,
                    &[83, 54, 3, 4, 20, 27, 28, 36, 38, 63, 65, 90, 93],
                ),
                (4038, 39, &[36]),
                (4037, 40, &[45, 46, 48, 42, 44]),
                (4038, 45, &[30]),
            ] {
                for (i, &selector) in selectors.iter().enumerate() {
                    routes.insert((bank, selector), start + i as u16);
                }
            }
            weapon::footfalls(&mut playback, 0.)?;
            let mut next = 49;
            let motion = motion_fx(&mhfdat, 13)?;
            let mut keys = std::collections::BTreeSet::from([(4038, 17), (4038, 14)]);
            for row in motion.chunks_exact(18) {
                let kind = half(row, 4)?;
                if kind != 1 {
                    let bank = half(row, 6)?;
                    let selector = half(row, 8)?;
                    keys.insert((bank, selector));
                    if kind == 5 {
                        keys.insert((bank + 1, selector));
                    }
                }
            }
            // 81221D50 clip switch, 81226156 charge entry, and delayed
            // attraction/impact requests in 8102CDDC. Preserve earlier route IDs.
            let native = [
                0, 1, 2, 3, 5, 7, 20, 21, 26, 28, 34, 40, 48, 55, 56, 57, 58, 59, 61, 62, 64, 69,
                79, 93, 94,
            ]
            .map(|n| (4037, n));
            for key @ (bank, selector) in
                keys.into_iter()
                    .chain(native)
                    .chain([(4038, 18), (4037, 74), (4037, 73)])
            {
                if let Entry::Vacant(slot) = routes.entry(key) {
                    playback
                        .bank(&load_bank(bank)?, bank, &[selector])
                        .with_context(|| format!("w13 effect {bank}:{selector}"))?;
                    slot.insert(next);
                    next += 1;
                }
            }
            // Common 413 submits family 21 from 817BEDEC at frame 274.
            weapon::sharpen(&mut playback)?;
            weapon::contact_dust(&mut playback, 3, 0.)?;
            let mut index = Vec::new();
            for ((bank, selector), route) in routes {
                index.extend(bank.to_le_bytes());
                index.extend(selector.to_le_bytes());
                index.extend(route.to_le_bytes());
            }
            save(&out.join("selectors.bin"), index)?;
            Some(13)
        }
    };
    if let Some(weapon_id) = motion_weapon {
        let mut motion = motion_fx(&mhfdat, weapon_id)?;
        if weapon_id == 13 {
            // Keep the source w13 particle-bank ordering. The converted clip
            // 1018 uses plcom 413, whose only FX event is a type-8 no-op.
            motion = motion
                .chunks_exact(18)
                .filter(|row| row[..2] != 1018u16.to_le_bytes())
                .flatten()
                .copied()
                .collect();
        }
        save(&out.join("motion_fx.bin"), motion)?;
    }
    let pair = pac::member(&bundle, 0)?;
    let bytes = pac::member(&pair, 0)?;
    let images = pac::member(&bundle, 1)?;
    let mut assets = vec![];
    let mrl = weapon
        .iter()
        .find(|e| e.kind == arc::MATERIAL && e.name == r"effect\base\cm153_000")
        .context("missing GU effect material")?
        .unpack()?;
    let mut bindings = String::from("mesh\tmaterial\ttexture_slot\tatlas\n");
    let main_strip: &[u16] = match weapon_effect {
        WeaponEffect::Tonfa => TONFA_HANDS,
        WeaponEffect::SwordShield => SNS_STRIPS,
        WeaponEffect::DualBlades => &[501, 504, 505],
        WeaponEffect::LongSword => &[501, 504, 505, 506, 507, 508, 509, 510, 511, 512],
        _ => &[],
    };
    if !main_strip.is_empty() {
        let extra: &[u16] = if dual_blades { &[502, 503] } else { &[] };
        let feet = if matches!(weapon_effect, WeaponEffect::Tonfa) {
            TONFA_FEET
        } else {
            &[]
        };
        let strips = [feet, main_strip, extra];
        let spans = blade_trails(&bundle, &mrl, &mut assets, namespace, strips)?;
        if !feet.is_empty() {
            let bytes = [spans[1], spans[0]]
                .into_iter()
                .flat_map(f32::to_le_bytes)
                .collect::<Vec<_>>();
            save(&out.join("trail_spans.bin"), bytes)?;
        } else if !dual_blades {
            save(&out.join("trail_span.bin"), spans[1].to_le_bytes().to_vec())?;
        }
        for &id in strips.into_iter().flatten() {
            playback.meshes.remove(&usize::from(id));
        }
    }
    assets.extend(mesh_assets(
        &bytes,
        &images,
        &mrl,
        &mut playback,
        namespace,
        (!matches!(weapon_effect, WeaponEffect::GreatSword)).then_some(MeshMask {
            mesh: weapon::CHARGE_AURA_MESH,
            encode: charge_aura_texture,
        }),
        &mut bindings,
    )?);
    let (effects, routes) = playback.finish();
    assets.extend(effects);
    save(&out.join("routes.bin"), routes)?;
    fs::write(out.join("bindings.tsv"), bindings)?;
    Ok(assets)
}

// 817BE150 resolves the weapon's clip directory from mhfdat + 0x618.
// 817BD900 replays these records independently of the action's hit program.
fn motion_fx(data: &[u8], weapon_id: usize) -> Result<Vec<u8>> {
    let word = |at: usize| -> Result<usize> {
        Ok(u32::from_le_bytes(
            data.get(at..at + 4)
                .context("short motion FX directory")?
                .try_into()?,
        ) as usize)
    };
    let weapon = word(0x618)? + (weapon_id + 1) * 8;
    let clips = word(weapon + 4)?;
    let mut rows = Vec::new();
    for i in 0..usize::from(half(data, weapon)?) {
        let entry = clips + 8 * i;
        let clip = half(data, entry)?;
        let start = word(entry + 4)?;
        let size = 16 * usize::from(half(data, entry + 2)?);
        for row in data
            .get(start..start + size)
            .context("short motion FX track")?
            .chunks_exact(16)
        {
            let kind = half(row, 2)?;
            let bank = half(row, 4)?;
            let selector = half(row, 6)?;
            let keep = match (weapon_id, clip, kind) {
                (_, _, 8) => false, // 817BD8FE immediately returns.
                (0, 1465 | 1476, 5..=7) => (bank, selector) != (4022, 8), // Alpha stays zero.
                (0, 1469 | 1474, 5 | 6) => true,
                (6, 1444..=1447, 0 | 3 | 5 | 7) | (6, 1448, 2 | 5) | (6, 1450, 0) => true,
                (4 | 9, _, 1 | 3..=7) => true,
                (12, _, 1 | 5..=7) => true,
                (11, _, 0..=4 | 6) => true,
                (13, _, 1 | 5..=7) => true,
                (13, _, _) => anyhow::bail!("unsupported w13 motion FX row {clip}: {row:?}"),
                (7, _, _) => match (kind, bank, selector, row[8], row[9]) {
                    (0, 5, _, 0, 0)
                    | (1, 0 | 3 | 4 | 7 | 10 | 20, 100, 0 | 5 | 8 | 10, 0)
                    | (3, 4023, 17, 10, 0)
                    | (5, 4035, 2 | 6 | 11 | 13 | 14, 0, 0 | 2 | 4)
                    | (6, 4035, 2, 0, 3)
                    | (6, 4023, 0..=18, 0, 0 | 2 | 3 | 4)
                    | (6, 4023, 0..=18, 10, 0 | 5) => true,
                    _ => anyhow::bail!("unsupported w07 motion FX row {clip}: {row:?}"),
                },
                _ => false,
            };
            if keep {
                rows.push((clip, row));
            }
        }
    }
    ensure!(!rows.is_empty(), "missing weapon {weapon_id} motion FX");
    // 818046B2 submits bank 4006/3 on joint 14 at FZ frame 40.
    let mut guard_flash = [0; 16];
    if weapon_id == 9 {
        for (at, value) in [(0, 40u16), (2, 3), (4, 4006), (6, 3), (12, 75), (14, 10)] {
            guard_flash[at..at + 2].copy_from_slice(&value.to_le_bytes());
        }
        guard_flash[8] = 14;
        rows.push((1447, &guard_flash));
    }
    rows.sort_by_key(|&(clip, _)| clip);
    let mut output = Vec::with_capacity(rows.len() * 18);
    for (clip, row) in rows {
        output.extend(clip.to_le_bytes());
        output.extend_from_slice(row);
    }
    Ok(output)
}

// FZ 81F8B4F8 uses model bank 4 (effect.bin members 8/9). Each
// successive pair of vertices is rigidly bound to one historical pose.
fn blade_trails(
    bundle: &[u8],
    mrl: &[u8],
    assets: &mut Vec<Asset>,
    namespace: &str,
    strips: [&[u16]; 3],
) -> Result<[f32; 3]> {
    let pair = pac::member(bundle, 8)?;
    let bytes = pac::member(&pair, 0)?;
    let model = Fmod::parse(&bytes)?;
    let images = pac::member(bundle, 9)?;
    // The two demon trails bind separate runtime buffers backed by the same strip.
    let mut spans = [0.; 3];
    for (object, ids) in strips.into_iter().enumerate() {
        if ids.is_empty() {
            continue;
        }
        let obj = model
            .objects()
            .nth(object)
            .context("missing FZ blade trail")?;
        let mut mesh = model::static_mesh(obj)?;
        let span = mesh
            .vertices
            .first()
            .context("empty blade strip")?
            .position
            .z;
        ensure!(span > 0., "invalid blade span");
        spans[object] = span;
        let skin = &obj
            .weights()
            .context("missing blade history weights")?
            .vertices;
        ensure!(
            mesh.vertices.len() == if object == 0 { 50 } else { 48 }
                && skin.len() == mesh.vertices.len(),
            "unexpected blade strip size"
        );
        let uv = &obj.uvs().context("missing blade UVs")?.values;
        for (i, vert) in mesh.vertices.iter_mut().enumerate() {
            let [weight] = skin[i].influences.as_slice() else {
                anyhow::bail!("unexpected blade skin")
            };
            // The foot strip has a UV seam at bone 18. The source emits bones
            // 18..2 followed by 25..18, duplicating the seam's vertex pair.
            let bone = if object == 0 {
                (16 + 24 - i / 2) % 24 + 2
            } else {
                25 - i / 2
            };
            ensure!(
                weight.weight == 100. && weight.bone_index as usize == bone,
                "unexpected blade pose order"
            );
            // Remove the bind-pose spacing between adjacent bones. The
            // runtime places each vertex pair using that bone's sampled pose.
            vert.position.x = 0.;
            vert.uv = glam::Vec2::from_array(uv[i]);
        }
        let (mat, mut strip) = mesh.strips.pop_first().context("missing blade strip")?;
        if object == 0 {
            // The two seam pairs differ by one wrapped V coordinate. Fold
            // the foot mesh into the same 24-pair order as the wrist strip.
            for vertex in &mut mesh.vertices[..34] {
                vertex.uv.y -= 1.;
            }
            mesh.vertices.truncate(48);
            mesh.vertices.rotate_right(14);
            for index in strip.iter_mut().filter(|i| **i != u16::MAX) {
                *index = if *index < 34 {
                    *index + 14
                } else {
                    *index - 34
                };
            }
        }
        ensure!(mesh.strips.is_empty(), "unexpected blade materials");
        mesh.strips.insert(0, strip);
        let mat = model
            .materials()
            .nth(mat as usize)
            .context("missing blade material")?;
        let [slot] = mat.texture_indices.as_slice() else {
            anyhow::bail!("unexpected blade textures")
        };
        let tex_id = model
            .textures()
            .nth(*slot as usize)
            .context("missing blade atlas")?
            .image_id;
        let atlas = format!(r"effect\{namespace}\blade_atlas{tex_id}");
        if !assets
            .iter()
            .any(|a| a.kind == arc::TEXTURE && a.name == atlas)
        {
            let png = image::decode(&pac::member(&images, tex_id as usize)?)?;
            assets.push(Asset {
                name: atlas.clone(),
                kind: arc::TEXTURE,
                data: tex::rgba8_unmipped(png.width, png.height, &png.rgba)?,
            });
        }
        let colors = obj.colors().map(|c| {
            let mut rgba: Vec<_> = c.values.iter().map(|v| v.map(|x| x / 255.)).collect();
            if object == 0 {
                rgba.truncate(48);
                rgba.rotate_right(14);
            }
            rgba
        });
        let material = mhgu_resource::mrl::effect(mrl, "blade", &atlas, false)?;
        let strip =
            mhgu_resource::model::static_colored(&mesh, &["blade".into()], colors.as_deref())?;
        for id in ids {
            let name = format!(r"effect\{namespace}\m{id}");
            assets.push(Asset {
                name: name.clone(),
                kind: arc::MATERIAL,
                data: material.clone(),
            });
            assets.push(Asset {
                name,
                kind: arc::MODEL,
                data: strip.clone(),
            });
        }
    }
    Ok(spans)
}

fn charge_aura_texture(source: &image::Image) -> Result<Vec<u8>> {
    // The sprite has opaque near-black texels. Smoothly fade their coverage
    // between RGB intensities 12 and 96 while preserving the bright core.
    let mut rgba = source.rgba.clone();
    for [red, green, blue, alpha] in rgba.as_chunks_mut::<4>().0 {
        let intensity = f32::from((*red).max(*green).max(*blue));
        let t = ((intensity - 12.) / (96. - 12.)).clamp(0., 1.);
        let coverage = t * t * (3. - 2. * t);
        *alpha = (f32::from(*alpha) * coverage).round() as u8;
    }
    tex::rgba8_unmipped(source.width, source.height, &rgba)
}
