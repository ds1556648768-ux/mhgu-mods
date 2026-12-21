//! Convert the two first-encounter films from the same 4U RomFS as the monsters.
mod audio;
mod scheduler;

use anyhow::{Context, Result, ensure};
use mh4u_monster_port::SceneBuilder;
use mh4u_resource::{arc as m4, camera, effect, scene, sdl, sound};
use mhgu_resource::arc::{self, Asset};
use std::fs;

pub fn dalamadur(ctx: &SceneBuilder<'_>, bindings: &mut String) -> Result<()> {
    build(ctx, bindings, "d0801", "em024", "em083", "em096_00")
}

pub fn shah(ctx: &SceneBuilder<'_>, bindings: &mut String) -> Result<()> {
    build(ctx, bindings, "d0802", "em110", "em111", "em096_01")
}

fn path(name: &str, target: &str) -> String {
    if name == r"enemy\em110\mod\em110" {
        return format!(r"enemy\{target}\mod\{target}");
    }
    if name == r"enemy\em110\mod\em110_event" {
        return r"enemy\d0802_skin\mod\d0802_skin".into();
    }
    if name == r"event\evm\evm011\evm011" {
        return r"enemy\d0801_rig\mod\d0801_rig".into();
    }
    if name == r"event\image\radial" {
        return format!(r"event\{target}\radial");
    }
    if name == r"system\texture\NullWhite" {
        return format!(r"event\{target}\white");
    }
    // Restrict map renaming to map components, including prop textures.
    // em083 is the original rear actor's motion bank.
    let mut s = name.replace("m08a", "m60a").replace("m08d", "m60d");
    if name.starts_with("stage\\") {
        for id in 0..3 {
            let k = format!("-k0{id}");
            if s.contains(&k) {
                s = s.replace(&k, &format!("-k0{}", id + 1));
                break;
            }
        }
    }
    s
}

fn player_effects(ctx: &SceneBuilder<'_>, source: &[m4::Asset], tag: &str) -> Result<Asset> {
    let mef = m4::find_asset(
        source,
        &format!(r"effect\mef\event\{tag}\{tag}_pl000"),
        0x148b_6f89,
    )?;
    let mut entries = Vec::new();
    for def in effect::parse_mef(&mef.data)? {
        ensure!(
            def.kind == 11 && def.mode == 0 && def.gate == 0 && def.flags & 0x200 != 0,
            "unsupported player effect {}",
            def.key
        );
        let efl_path = format!(r"effect\efl\event\{tag}\d{:04}_{:03}", def.bank, def.efl_id);
        m4::find_asset(source, &efl_path, effect::EFL_KIND)?;
        entries.push((
            effect::PelEntry {
                efl_path,
                index: def.key,
                offset: def.offset,
                rotation: def.rotation,
                scale: def.scale,
                generator_mask: def.generator_mask(),
                surface_mask: effect::surface_mask(def.flags, 0)?,
                stage_color: false,
            },
            def.joint,
        ));
    }
    Ok(Asset {
        name: format!(r"effect\pel\event\{tag}_pl000"),
        kind: effect::GU_PEL_KIND,
        data: effect::encode_actor_pel(&entries, ctx.proof)?,
    })
}

fn build(
    ctx: &SceneBuilder<'_>,
    bindings: &mut String,
    tag: &str,
    body: &str,
    tail: &str,
    target: &str,
) -> Result<()> {
    let source = m4::read_arc(&ctx.dat.join(format!("data/{tag}.arc")))?;
    let stem = format!(r"event\{tag}\{tag}");
    let raw = m4::find_asset(&source, &stem, m4::SCHEDULER)?;
    let scene = sdl::decode(&raw.data, |name| path(name, target))?;
    let mut assets = ctx.effects(&source, tag)?;
    assets.push(player_effects(ctx, &source, tag)?);
    if tag == "d0801" {
        audio::voices(ctx, bindings, &mut assets)?;
    }
    for row in &source {
        let name = path(&row.name, target);
        match row.kind {
            m4::SCHEDULER if row.name != stem => {
                let mut child = sdl::decode(&row.data, |name| path(name, target))?;
                for o in &mut child.nodes {
                    if o.kind == 2 && o.class == 0x45a4_68ee {
                        o.parent = 4;
                    }
                }
                assets.push(Asset {
                    name,
                    kind: m4::SCHEDULER,
                    data: child.encode()?,
                });
            }
            m4::TEXTURE
                if matches!(
                    row.name.as_str(),
                    r"system\texture\NullWhite" | r"event\image\radial"
                ) =>
            {
                let tex = mh4u_resource::tex::decode(&row.data)?;
                assets.push(Asset {
                    name,
                    kind: arc::TEXTURE,
                    data: mhgu_resource::tex::rgba8_unmipped(tex.width, tex.height, tex.rgba())?,
                });
            }
            sound::MH4U_MSS_KIND => {
                let enemy = name == format!(r"sound\call\demo\em\{tag}_{body}");
                ensure!(
                    enemy || name.starts_with(&format!(r"sound\call\demo\pl\{tag}_pl0")),
                    "unknown event sound sequence {name}"
                );
                assets.push(Asset {
                    name,
                    kind: sound::GU_MSS_KIND,
                    data: sound::event_mss(
                        &row.data,
                        enemy.then_some(sound::GU_CUSTOM_CUE_OFFSET),
                    )?,
                });
            }
            m4::CAMERA_LIST => assets.push(Asset {
                name,
                kind: row.kind,
                data: camera::convert(&row.data)?,
            }),
            m4::MOTION_LIST => {
                ensure!(row.data.starts_with(b"LMT\0\x43\0"), "unexpected event LMT");
                assets.push(Asset {
                    name,
                    kind: arc::MOTION,
                    data: row.data.clone(),
                });
            }
            m4::MODEL if row.name.contains(r"\scr_model\") => {
                let props = scene::convert_static_model(&source, &row.name, |s| path(s, target))?;
                for a in props {
                    if let Some(old) = assets.iter().find(|v| v.kind == a.kind && v.name == a.name)
                    {
                        ensure!(old.data == a.data, "inconsistent scene resource {}", a.name);
                    } else {
                        assets.push(a);
                    }
                }
            }
            m4::MODEL if row.name.ends_with("em110_event") || row.name.ends_with("evm011") => {
                let tag = if row.name.ends_with("evm011") {
                    "d0801_rig"
                } else {
                    "d0802_skin"
                };
                assets.extend(ctx.model(&source, &row.name, tag)?);
            }
            _ => {}
        }
    }
    let cut = scheduler::convert(&scene, &source, tag, body, tail, target)?;
    assets.push(Asset {
        name: stem,
        kind: m4::SCHEDULER,
        data: cut.encode()?,
    });
    let dir = ctx.output.join("arc/ev");
    fs::create_dir_all(&dir)?;
    fs::write(dir.join(format!("{tag}.arc")), arc::encode(&assets)?)?;
    audio::convert(ctx, tag, &scene)
}
