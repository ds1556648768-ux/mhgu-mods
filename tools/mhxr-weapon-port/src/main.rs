//! mhxr-weapon-port: Convert extracted MHXR Accel Axe (we15/acaxe) assets into Switch MHGU ARC v17 + icon TEX.
//! Author / Credit: knivesphere (Bilibili / B站ID: knivesphere)
mod android;
mod fx_gen;
mod hts_gen;
mod hud;
mod lmt64_to_32;
mod mod_v5;
use mhxr_resource::{sound, tex_v9};

use anyhow::{Context, Result, bail, ensure};
use mhgu_resource::{
    arc::{self, Asset},
    mrl, tex,
};
use std::{
    fs,
    path::{Path, PathBuf},
};

const MODELS: [usize; 6] = [1, 2, 3, 5, 6, 7];

fn load_mrl_template(em_arc: &Path) -> Result<Vec<u8>> {
    let raw = fs::read(em_arc).with_context(|| format!("read template {}", em_arc.display()))?;
    let stem = em_arc
        .file_stem()
        .and_then(|s| s.to_str())
        .context("invalid template filename")?;
    let entry = arc::entries(&raw)?
        .into_iter()
        .find(|e| {
            e.kind == arc::MATERIAL
                && e.name
                    .rsplit_once("\\mod\\")
                    .is_some_and(|(_, name)| name == stem)
        })
        .context("could not find template MRL in em030_00.arc")?;
    entry.unpack()
}

fn convert_weapon_model(
    extracted_ios: &Path,
    extracted_and: &Path,
    mrl_template: &[u8],
    weapon_id: usize,
) -> Result<Vec<Asset>> {
    let tag = format!("acaxe{weapon_id:03}");
    let mod_path = extracted_ios.join(format!("weapon/acaxe/{tag}/{tag}.mod"));
    let dir_ios = extracted_ios.join(format!("weapon/acaxe/{tag}"));
    let tex_candidates = [
        dir_ios.join(format!("{tag}_BM.tex")),
        dir_ios.join(format!("{tag}_00_BM.tex")),
        extracted_and.join(format!("weapon/acaxe/{tag}/{tag}_BM.tex")),
    ];
    let tex_path = tex_candidates
        .into_iter()
        .find(|p| p.exists())
        .with_context(|| format!("missing _BM.tex for {tag}"))?;

    let converted =
        mod_v5::convert(&fs::read(&mod_path)?).with_context(|| format!("convert MOD v5 {tag}"))?;
    let img =
        tex_v9::decode(&fs::read(&tex_path)?).with_context(|| format!("decode TEX v9 {tag}"))?;

    let base_path = format!(r"weapon\xr\accel_axe\{tag}");
    let bm_path = format!("{base_path}_BM");
    let spec_path = format!("{base_path}_spec");

    let cutout = img.rgba.chunks_exact(4).any(|p| p[3] < 128);
    let materials: Vec<mrl::Material> = converted
        .material_names
        .iter()
        .map(|name| mrl::Material {
            name: name.clone(),
            albedo: 0,
            cutout,
        })
        .collect();
    let tex_paths = vec![bm_path.clone(), spec_path.clone()];
    let mrl_bytes = mrl::encode(mrl_template, &tex_paths, &materials, 1)?;

    println!(
        "  [MOD] {tag}: {} bones, {} verts, {} mats, {}x{} tex -> MOD={}B MRL={}B",
        converted.bone_count,
        converted.vertex_count,
        converted.material_names.len(),
        img.width,
        img.height,
        converted.mod_bytes.len(),
        mrl_bytes.len()
    );

    Ok(vec![
        Asset {
            name: bm_path,
            kind: arc::TEXTURE,
            data: tex::rgba8(img.width, img.height, &img.rgba)?,
        },
        Asset {
            name: spec_path,
            kind: arc::TEXTURE,
            data: tex::rgba8(1, 1, &[0, 0, 0, 255])?,
        },
        Asset {
            name: base_path.clone(),
            kind: arc::MATERIAL,
            data: mrl_bytes,
        },
        Asset {
            name: base_path,
            kind: arc::MODEL,
            data: converted.mod_bytes,
        },
    ])
}

fn build_motions(extracted_ios: &Path) -> Result<Vec<Asset>> {
    let m1000 = fs::read(extracted_ios.join("player/mot/w15/mot_w15_1000.lmt"))?;
    let m1100 = fs::read(extracted_ios.join("player/mot/w15/mot_w15_1100.lmt"))?;
    let m1300 = fs::read(extracted_ios.join("player/mot/w15/mot_w15_1300.lmt"))?;
    let wg15 = fs::read(extracted_ios.join("weapon/acaxe/mot/wg15.lmt"))?;

    // Bank 0: player\mot\xr_ax\0 (IDs 1000..1099 -> mot_w15_1000 slots 0..28)
    let mut b0 = lmt64_to_32::BankBuilder::new(64)?;
    let n0 = b0.build_movement_bank(&m1000)?;

    // Bank 2: player\mot\xr_ax\2 (IDs 1200..1299 -> fallback idle/sheathe from mot_w15_1000)
    let mut b2 = lmt64_to_32::BankBuilder::new(32)?;
    b2.copy_clip_from_64(&m1000, 1, 1)?;
    b2.copy_clip_from_64(&m1000, 2, 2)?;
    b2.copy_clip_from_64(&m1000, 3, 3)?;

    // Bank 4: player\mot\xr_ax\4 (IDs 1400..1499 -> mot_w15_1100 slots 0..43 + mot_w15_1300 at 50..52 and generated transitions at 53..54)
    let mut b4 = lmt64_to_32::BankBuilder::new(64)?;
    let n4 = b4.build_attack_bank(&m1100, &m1300, &m1000)?;

    // Weapon gimmick bank: weapon\xr\accel_axe\mot\0 (unified slots 0/1/2/6/7 driving the flaps, lever, rotor and rods)
    let mut bw = lmt64_to_32::BankBuilder::new(16)?;
    let nw = bw.build_unified_wg15(&wg15)?;

    println!(
        "  [LMT] Converted 64->32 LMT v67: bank0={n0} clips, bank4={n4} clips, wg15={nw} clips"
    );

    Ok(vec![
        Asset {
            name: r"player\mot\xr_ax\0".to_owned(),
            kind: arc::MOTION,
            data: b0.finish(),
        },
        Asset {
            name: r"player\mot\xr_ax\2".to_owned(),
            kind: arc::MOTION,
            data: b2.finish(),
        },
        Asset {
            name: r"player\mot\xr_ax\4".to_owned(),
            kind: arc::MOTION,
            data: b4.finish(),
        },
        Asset {
            name: r"weapon\xr\accel_axe\mot\0".to_owned(),
            kind: arc::MOTION,
            data: bw.finish(),
        },
    ])
}

fn collect_audio(dir: &Path) -> Result<Vec<PathBuf>> {
    let mut list = Vec::new();
    if dir.exists() {
        for ent in fs::read_dir(dir)? {
            let p = ent?.path();
            if matches!(
                p.extension().and_then(|e| e.to_str()),
                Some("caff" | "fwse")
            ) {
                list.push(p);
            }
        }
    }
    list.sort();
    Ok(list)
}

fn build_sounds(extracted_ios: &Path) -> Result<Vec<Asset>> {
    let mut assets = Vec::new();
    let weapon = collect_audio(&extracted_ios.join("sound/se/pl/wp/acaxe/001/wav"))?;
    let common = collect_audio(&extracted_ios.join("sound/se/pl/wp/acaxe/com/wav"))?;

    ensure!(
        weapon.len() == 5 && common.len() == 20,
        "expected 5 weapon and 20 common samples, found {} and {}",
        weapon.len(),
        common.len()
    );
    let refs: Vec<_> = weapon.iter().map(|p| (p.as_path(), 1.)).collect();
    assets.extend(sound::build_bank(&refs, r"sound\se\pl\xr_ax\weapon", 10)?);
    ensure!(
        common[5]
            .file_stem()
            .is_some_and(|s| s == "acaxe_com_hatch"),
        "unexpected common sound order"
    );
    // The two pitches share the same hatch recording, in slots 5 and 20.
    let mut refs: Vec<_> = common
        .iter()
        .enumerate()
        .map(|(i, p)| (p.as_path(), if i == 5 { 1.08 } else { 1. }))
        .collect();
    refs.push((common[5].as_path(), 0.76));
    assets.extend(sound::build_bank(&refs, r"sound\se\pl\xr_ax\common", 11)?);
    Ok(assets)
}

fn build_icon(out_path: &Path) -> Result<()> {
    // 64x64 MHGU-style monochrome (white/gray + crisp black outline + alpha) Accel Axe icon,
    // calibrated against native Tonfa & Magnet Spike icons so MHGU rarity tinting renders cleanly.
    const ICON_RGBA: &[u8] = include_bytes!("../icon_64x64.rgba");
    let switch_tex = tex::rgba8_unmipped(64, 64, ICON_RGBA)?;
    ensure!(
        switch_tex.len() == 16408,
        "expected 16408-byte 64x64 Switch icon TEX, got {}",
        switch_tex.len()
    );
    fs::write(out_path, &switch_tex)?;
    println!(
        "  [ICON] embedded MHGU monochrome 64x64 -> {} ({}B)",
        out_path.display(),
        switch_tex.len()
    );
    Ok(())
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().collect();
    if args.len() != 4 {
        bail!("Usage: mhxr-weapon-port <mhxr_dir> <mhgu_romfs_dir> <out_dir>");
    }
    let extracted_root = PathBuf::from(&args[1]);
    let romfs_root = PathBuf::from(&args[2]);
    let out_dir = PathBuf::from(&args[3]);
    fs::create_dir_all(&out_dir)?;

    let temp = tempfile::tempdir()?;
    let extracted_ios = if extracted_root.join("arc_cmn").is_dir() {
        android::extract(&extracted_root, temp.path())?;
        temp.path().to_owned()
    } else if extracted_root.join("ios_v0316").is_dir() {
        extracted_root.join("ios_v0316")
    } else {
        extracted_root.clone()
    };
    let extracted_and = extracted_root.join("android_v0282");
    let mrl_template = load_mrl_template(&romfs_root.join("nativeNX/arc/enemy/em030_00.arc"))?;

    println!("Building MHGU Switch assets for Accel Axe (WeaponId 18)...");
    let mut assets = Vec::new();

    // Convert 6 clean single-texture Accel Axe weapon models (skip 004 Hello Kitty 3-BM collab; use 007 crystal-ice axe)
    for id in MODELS {
        assets.extend(
            convert_weapon_model(&extracted_ios, &extracted_and, &mrl_template, id)
                .with_context(|| format!("weapon model acaxe{id:03}"))?,
        );
    }

    // Hunter and weapon hatch motions
    assets.extend(build_motions(&extracted_ios)?);

    // Blade, blast and shockwave hit shapes
    let hit_assets = hts_gen::build_all(&extracted_ios)?;
    println!("  [HTS] Generated {} hit shape groups", hit_assets.len());
    assets.extend(hit_assets);

    // Convert weapon/common sounds -> Switch DSP ADPCM + SBKR v4 + SRQR v5
    assets.extend(build_sounds(&extracted_ios)?);

    // Port native MHXR Accel Axe EFLs, 3D FX MODs/MRLs, EANs, FX TEXs -> Switch PEL
    assets.extend(fx_gen::build_all(
        &extracted_ios,
        &extracted_and,
        &romfs_root,
        &out_dir,
    )?);

    assets.push(hud::build(&extracted_root)?);

    // Pack Switch ARC v17
    let arc_bytes = arc::encode(&assets)?;
    let arc_out = out_dir.join("accel_axe.arc");
    fs::write(&arc_out, &arc_bytes)?;
    println!(
        "  [ARC] Wrote {} ({} assets, {} bytes)",
        arc_out.display(),
        assets.len(),
        arc_bytes.len()
    );

    // Build 64x64 weapon icon TEX
    build_icon(&out_dir.join("icon.tex"))?;

    println!("Done!");
    Ok(())
}
