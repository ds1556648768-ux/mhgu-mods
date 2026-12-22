mod hud;
use crate::{hunter, package, read, save, sound};
use anyhow::{Context, Result, ensure};
use mhfz_resource::{lmt, motion::MotionArchive, pac, rig::Rig};
use mhgu_resource::{
    arc::{self, Asset},
    hts::ShapeGroups,
    lmt::Writer,
};
use std::{fs, path::Path};

// Keep the black undercoat and red accents, lifting cool fur to silver-blue.
pub(crate) fn silverwind(rgba: &mut [u8]) {
    for px in rgba.chunks_exact_mut(4) {
        let [r, g, b, _] = [px[0], px[1], px[2], px[3]];
        if r > b.saturating_add(8) || b < 24 {
            continue;
        }
        let y = (u16::from(r) + 2 * u16::from(g) + u16::from(b)) / 4;
        let lift = (y.saturating_sub(20) * 3).min(116);
        px[0] = (y + lift * 4 / 5).min(255) as u8;
        px[1] = (y + lift).min(255) as u8;
        px[2] = (y + lift * 7 / 6).min(255) as u8;
    }
}

fn weapon_parts(source: Vec<u8>, material: &Path, name: &str) -> Result<(Vec<Asset>, Rig)> {
    let model = pac::decode(source)?;
    let rig = Rig::parse(&pac::member(&model, 1)?)?;
    let mesh = pac::member(&model, 0)?;
    ensure!(
        rig.roots.len() == 2,
        "expected a separate root for each tonfa"
    );
    let primary = format!(r"weapon\frontier\tonfa\{name}");
    let mut assets = package::material_assets(&mesh, &pac::member(&model, 2)?, &primary, material)?;
    let secondary = format!("{primary}_off");
    let mrl = assets
        .iter_mut()
        .find(|a| a.kind == arc::MATERIAL)
        .context("missing tonfa material")?;
    if matches!(name, "wk007" | "wk007_claw") {
        // Its open surfaces disappear from behind with the stock em030 RSMesh.
        mhgu_resource::mrl::show_backfaces(&mut mrl.data)?;
    }
    let offhand_material = mrl.data.clone();
    assets.push(Asset {
        name: secondary.clone(),
        kind: arc::MATERIAL,
        data: offhand_material,
    });
    for (name, root) in [primary, secondary].into_iter().zip(&rig.roots) {
        assets.push(Asset {
            name,
            kind: arc::MODEL,
            data: crate::model::convert_part(
                &mesh,
                &rig,
                crate::model::TextureV::Source,
                Some(*root),
            )?,
        });
    }
    Ok((assets, rig))
}

pub fn build(
    dat: &Path,
    material: &Path,
    gu_weapon: &Path,
    output: &Path,
    wh989: &Path,
) -> Result<()> {
    let curse = read(wh989).context("missing Tonfa 10059 model, supply --wh989 PATH")?;
    fs::create_dir_all(output)?;
    // Share motion tracks, but split each pair using its own bind pose.
    let mut assets = Vec::new();
    let mut template = None;
    for (pack, models) in [
        (
            "wi000.abn",
            &[
                "wi010", "wi007", "wi351", "wi008", "wi473", "wi428", "wi454",
            ][..],
        ),
        (
            "wk000.abn",
            &["wk007", "wk000", "wk039", "wk480", "wk233", "wk391"][..],
        ),
        (
            "wh500.abn",
            &[
                "wh681", "wh657", "wh663", "wh804", "wh658", "wh666", "wh659", "wh683", "wh667",
                "wh674", "wh661", "wh669", "wh660", "wh662", "wh670", "wh673", "wh682", "wh687",
            ][..],
        ),
        (
            "wi500.abn",
            &[
                "wi602", "wi989", "wi842", "wi529", "wi855", "wi537", "wi950", "wi737", "wi549",
            ][..],
        ),
    ] {
        let archive = read(&dat.join("extend").join(pack))?;
        for &name in models {
            let bytes = pac::mha_member(&archive, &format!("{name}.bin"))?;
            let (parts, rig) = weapon_parts(bytes.to_vec(), material, name)
                .with_context(|| format!("{pack}: {name}"))?;
            for suffix in crate::package::variants(name) {
                let variant = format!("{name}_{suffix}");
                assets.extend(weapon_parts(bytes.to_vec(), material, &variant)?.0);
            }
            if name == "wi737" {
                // Separate material paths let both variants appear in a comparison.
                assets.extend(weapon_parts(bytes.to_vec(), material, "wi737_sw")?.0);
            }
            if name == "wi010" {
                template = Some(rig);
            }
            assets.extend(parts);
        }
    }
    let rig = template.context("missing wi010 motion template")?;
    assets.extend(
        weapon_parts(curse, material, "wh989")
            .context("invalid wh989 pair")?
            .0,
    );
    assets.extend(hunter::motion_assets(dat, hunter::Weapon::Tonfa)?);
    // Both forearms have their own root, grip tracks (tags 0/2) and piston
    // tracks (tags 1/3). Preserve the source slot numbers and sparse tracks.
    for (file, tag) in [("w11w", 0), ("w11t1", 1)] {
        let bytes = pac::decode(read(&dat.join(format!("motion/{file}.mot")))?)?;
        let motions = MotionArchive::from_directory(&bytes)?;
        for (group, pair) in motions.groups.chunks_exact(2).enumerate() {
            ensure!(
                pair[0].motion_offsets.len() == pair[1].motion_offsets.len(),
                "unpaired w11 part groups"
            );
            let mut writer = Writer::new(pair[0].motion_offsets.len())?;
            for slot in 0..pair[0].motion_offsets.len() {
                let mut frames = 0;
                let mut tracks = Vec::new();
                let mut loop_frame = None;
                for side in 0..2 {
                    let Some(clip) = motions.motion(2 * group + side, slot)? else {
                        continue;
                    };
                    let (end, layer) =
                        lmt::bake(&clip, &rig, Some(tag + 2 * side as u16), Some(side))
                            .with_context(|| {
                                format!("{file} group {group} side {side} slot {slot}")
                            })?;
                    frames = frames.max(end);
                    if clip.metadata_present != 0 {
                        loop_frame = Some(f32::from_bits(clip.metadata) as u32);
                    }
                    let first = tracks.is_empty();
                    tracks.extend(layer.into_iter().filter(|t| t.bone != 255 || first));
                }
                if frames == 0 {
                    continue;
                }
                let frames = frames + 2 * u32::from(loop_frame.is_some());
                for track in tracks.iter_mut().filter(|t| t.samples.len() > 1) {
                    track
                        .samples
                        .resize(frames as usize, *track.samples.last().unwrap());
                }
                if let Some(restart) = loop_frame {
                    lmt::finish_loop(&mut tracks, restart, frames)?;
                }
                writer.clip_with_loop(slot, frames, &tracks, loop_frame)?;
            }
            assets.push(Asset {
                name: format!(r"weapon\frontier\tonfa\{file}\{group}"),
                kind: arc::MOTION,
                data: writer.finish(),
            });
        }
    }
    let sdt = pac::decode(read(&dat.join("mhfsdt.bin"))?)?;
    let word = |at| -> Result<usize> {
        Ok(u32::from_le_bytes(sdt.get(at..at + 4).context("short SDT")?.try_into()?) as usize)
    };
    let bank = 5 * 28;
    ensure!(
        word(bank)? == 100 << 16 && word(bank + 4)? == (12 << 16 | 117),
        "unknown w11 contact bank"
    );
    let dir = word(bank + 16)?;
    for id in 1..12 {
        let mut groups = Vec::new();
        for reach in 0..3 {
            let at = word(dir + 32 * id + 4 * reach)?;
            let mut shapes = Vec::new();
            for row in sdt.get(at..).context("short w11 shapes")?.chunks_exact(40) {
                if row[..2] == [255, 255] {
                    break;
                }
                let joint = match (row[8], row[0]) {
                    (8, n) => {
                        (if usize::from(n) < rig.roots[1] {
                            0x4000
                        } else {
                            0x4100
                        }) | u16::from(n)
                    }
                    (0, n) => u16::from(
                        *hunter::BONES
                            .get(usize::from(n) - 2)
                            .context("unknown hunter joint")?,
                    ),
                    _ => anyhow::bail!("unknown w11 shape anchor"),
                };
                let mut shape = [0; 48];
                shape[..2].copy_from_slice(&joint.to_le_bytes());
                shape[4] = row[2];
                shape[12..28].copy_from_slice(&row[12..28]);
                shape[32..44].copy_from_slice(&row[28..40]);
                shapes.push(shape);
            }
            ensure!(!shapes.is_empty(), "empty w11 contact {id}");
            groups.push(shapes);
        }
        assets.push(Asset {
            name: format!(r"player\hit\frontier_tf\melee_{id}"),
            kind: 0x5653c1b0,
            data: ShapeGroups::new(groups).encode()?,
        });
    }
    dragon_data(&sdt, &output.join("dragon.bin"))?;
    save(&output.join("icon.tex"), crate::weapon_icon(dat, 93)?)?;
    let (sounds, timeline) = sound::tonfa(dat)?;
    assets.extend(sounds);
    assets.extend(crate::hunter_fx::tonfa(
        dat,
        &output.join("effects"),
        gu_weapon,
    )?);
    let actions = hunter::actions(dat, hunter::Weapon::Tonfa)?;
    let at = actions.len() - 152 + (1452 - 1400);
    let [b, g, r, a] = actions[at..at + 4].try_into().unwrap();
    assets.push(Asset {
        name: r"GUI\frontier_tf\gauge".into(),
        kind: arc::TEXTURE,
        data: hud::texture(dat, [r, g, b, a])?,
    });
    save(&output.join("tonfa.arc"), arc::encode(&assets)?)?;
    save(&output.join("tonfa.ftfa"), actions)?;
    save(&output.join("frontier_tf_sound.flse"), timeline)
}

// 816F96BA takes buildup from family 100's 16-byte auxiliary rows.
fn dragon_data(sdt: &[u8], output: &Path) -> Result<()> {
    fn pointer(b: &[u8], at: usize) -> Result<usize> {
        Ok(
            u32::from_le_bytes(b.get(at..at + 4).context("short tonfa table")?.try_into()?)
                as usize,
        )
    }
    let aux = pointer(sdt, 5 * 28 + 12)?;
    let parameters = pointer(sdt, 5 * 28 + 20)?;
    let mut out = Vec::new();
    for i in 0..117 {
        let row = aux + i * 16;
        out.push(u8::try_from(pointer(sdt, row + 4)?)?);
        out.push(u8::try_from(pointer(sdt, row)?)?);
    }
    // The five ordinary Extreme combo tiers use SDT row 130.
    for i in 0..5 {
        let at = parameters + 130 * 32 + i * 4;
        let bits = pointer(sdt, at)? as u32;
        let percent = if i < 4 {
            f32::from_bits(bits) as u32
        } else {
            bits
        };
        out.push(u8::try_from(percent)?);
    }
    // 81DE1934 reads parameter row 95, word 4.
    out.extend(u16::try_from(pointer(sdt, parameters + 95 * 32 + 16)?)?.to_le_bytes());
    save(output, out)
}
