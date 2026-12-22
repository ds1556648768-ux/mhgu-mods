use crate::{ModelArchive, model, model::TextureV, read};
use anyhow::{Context, Result, ensure};
use mhfz_resource::{fmod::Fmod, image, pac};
use mhgu_resource::{
    arc::{self, Asset},
    mrl, tex,
};
use std::{collections::BTreeMap, path::Path};

pub(crate) fn template(path: &Path) -> Result<Vec<u8>> {
    let data = read(path)?;
    if data.starts_with(b"MRL\0") {
        return Ok(data);
    }
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .context("invalid template filename")?;
    let entries = arc::entries(&data)?;
    let m = entries
        .iter()
        .find(|e| {
            e.kind == arc::MATERIAL
                && e.name
                    .rsplit_once("\\mod\\")
                    .is_some_and(|(_, name)| name == stem)
        })
        .context("could not find the model MRL in the template ARC")?;
    m.unpack()
}

pub fn build(
    source: &ModelArchive,
    template_path: &Path,
    name: &str,
    texture_member: usize,
    motion_member: usize,
    group: usize,
) -> Result<Vec<u8>> {
    let (species, variant) = name
        .split_once('_')
        .context("expected a resource name like em150_00")?;
    ensure!(
        species.len() == 5
            && species.starts_with("em")
            && species[2..].bytes().all(|c| c.is_ascii_digit())
            && variant.len() == 2
            && variant.bytes().all(|c| c.is_ascii_digit()),
        "expected emNNN_VV"
    );
    let base = format!("enemy\\{species}\\{name}");
    let model_path = format!("{base}\\mod\\{name}");
    let (pac, pair, rig) = source.open()?;
    let source = pac::member(&pair, 0)?;
    let images = pac::member(&pac, texture_member)?;
    let mut assets = appearance(
        &source,
        &images,
        &rig,
        &model_path,
        template_path,
        TextureV::Flip,
    )?;
    assets.push(Asset {
        name: format!("{base}\\mot\\{name}_{group}"),
        kind: arc::MOTION,
        data: mhfz_resource::lmt::convert(
            &pac::member(&pac, motion_member)?,
            &rig,
            group,
            None,
            None,
            None,
        )?,
    });
    arc::encode(&assets)
}

fn appearance(
    source: &[u8],
    images: &[u8],
    rig: &mhfz_resource::rig::Rig,
    model_path: &str,
    template_path: &Path,
    texture_v: TextureV,
) -> Result<Vec<Asset>> {
    let mut assets = material_assets(source, images, model_path, template_path)?;
    assets.push(Asset {
        name: model_path.to_owned(),
        kind: arc::MODEL,
        data: model::convert(source, rig, texture_v)?,
    });
    Ok(assets)
}

pub(crate) fn material_assets(
    source: &[u8],
    images: &[u8],
    model_path: &str,
    template_path: &Path,
) -> Result<Vec<Asset>> {
    let f = Fmod::parse(source)?;
    let textures: Vec<_> = f.textures().collect();
    let mut assets = vec![];
    let mut paths = vec![];
    let mut by_id = BTreeMap::new();
    let mut materials = vec![];
    for (i, mat) in f.materials().enumerate() {
        // wi989 has a four-index strip with a constant colour and no texture.
        if matches!(
            model_path,
            r"weapon\frontier\tonfa\wi989" | r"weapon\frontier\tonfa\wi989_pale"
        ) && i == 2
            && mat.texture_indices.is_empty()
        {
            let path = format!("{model_path}_flat");
            let rgba = mat.color_10.map(|v| (v * 255.0).round() as u8);
            materials.push(mrl::Material {
                name: model::material_name(i),
                albedo: paths.len(),
                cutout: false,
            });
            paths.push(path.clone());
            assets.push(Asset {
                name: path,
                kind: arc::TEXTURE,
                data: tex::rgba8(1, 1, &rgba)?,
            });
            continue;
        }
        let [ordinal] = mat.texture_indices.as_slice() else {
            anyhow::bail!(
                "material {i}: expected one diffuse texture, found {}",
                mat.texture_indices.len()
            );
        };
        let binding = textures
            .get(*ordinal as usize)
            .with_context(|| format!("material {i}: missing texture {ordinal}"))?;
        let id = binding.image_id;
        let (idx, cutout, w, h) = if let Some(&record) = by_id.get(&id) {
            record
        } else {
            let mut img = image::decode(&pac::member(images, id as usize)?)
                .with_context(|| format!("decode PAC image {id} as PNG"))?;
            if model_path == r"weapon\frontier\tonfa\wi737_sw" {
                crate::tonfa::silverwind(&mut img.rgba);
            }
            recolor_variant(model_path, &mut img.rgba);
            let cutout = img.rgba.as_chunks::<4>().0.iter().any(|p| p[3] != 255);
            let path = format!("{model_path}_BM{id:03}");
            let record = (paths.len(), cutout, img.width, img.height);
            assets.push(Asset {
                name: path.clone(),
                kind: arc::TEXTURE,
                data: tex::rgba8(img.width, img.height, &img.rgba)?,
            });
            paths.push(path);
            by_id.insert(id, record);
            record
        };
        ensure!(
            (w, h) == (binding.width, binding.height),
            "material {i}: FMOD dimensions differ from image {id}"
        );
        materials.push(mrl::Material {
            name: model::material_name(i),
            albedo: idx,
            cutout,
        });
    }
    let specular = paths.len();
    let spec = format!("{model_path}_spec");
    paths.push(spec.clone());
    assets.push(Asset {
        name: spec,
        kind: arc::TEXTURE,
        data: tex::rgba8(1, 1, &[0, 0, 0, 255])?,
    });
    assets.push(Asset {
        name: model_path.to_owned(),
        kind: arc::MATERIAL,
        data: mrl::encode(&template(template_path)?, &paths, &materials, specular)?,
    });
    Ok(assets)
}

const MAGNET_MODELS: &[(&str, &[&str])] = &[
    (
        "wk000.abn",
        &[
            "wk400", "wk451", "wk401", "wk409", "wk410", "wk404", "wk415", "wk411", "wk414",
            "wk403", "wk407", "wk405", "wk466", "wk408", "wk419", "wk418", "wk412", "wk413",
            "wk417", "wk402", "wk476",
        ],
    ),
    (
        "wk500.abn",
        &[
            "wk517", "wk594", "wk606", "wk556", "wk565", "wk597", "wk531", "wk580", "wk595",
            "wk596", "wk598", "wk607",
        ],
    ),
];

pub fn weapon(path: &Path, member: &str, material: &Path, name: &str) -> Result<Vec<u8>> {
    let magnet = member
        .strip_suffix(".bin")
        .is_some_and(|id| MAGNET_MODELS.iter().any(|(_, models)| models.contains(&id)));
    let texture_v = if magnet {
        TextureV::Source
    } else {
        TextureV::Flip
    };
    let archive = read(path)?;
    let bytes = pac::mha_member(&archive, member)?;
    arc::encode(&weapon_parts(bytes, material, name, texture_v)?)
}

pub(crate) fn magnet_models(
    dat: &Path,
    material: &Path,
    wk476: Option<&Path>,
) -> Result<Vec<Asset>> {
    let external = wk476.map(read).transpose()?;
    let mut assets = Vec::new();
    for &(pack, models) in MAGNET_MODELS {
        let archive = read(&dat.join("extend").join(pack))?;
        for &name in models {
            let bytes = match (name, external.as_deref()) {
                ("wk476", Some(bytes)) => bytes,
                _ => pac::mha_member(&archive, &format!("{name}.bin"))
                    .with_context(|| format!("{pack}: {name}"))?,
            };
            if name == "wk476" {
                ensure!(
                    mhfz_resource::crypto::crc32(bytes) == 0x5c65_74db,
                    "unexpected wk476.bin, supply the original BBQ Magnet Spike with --wk476 FILE"
                );
            }
            let model = format!(r"weapon\frontier\magnet_spike\{name}");
            for suffix in variants(name) {
                let variant = format!("{model}_{suffix}");
                assets.extend(weapon_parts(bytes, material, &variant, TextureV::Source)?);
            }
            assets.extend(
                weapon_parts(bytes, material, &model, TextureV::Source)
                    .with_context(|| format!("{pack}: {name}"))?,
            );
        }
    }
    Ok(assets)
}

fn weapon_parts(
    source: &[u8],
    material: &Path,
    name: &str,
    texture_v: TextureV,
) -> Result<Vec<Asset>> {
    let pac = pac::decode(source.to_vec())?;
    let model = pac::member(&pac, 0)?;
    let rig = mhfz_resource::rig::Rig::parse(&pac::member(&pac, 1)?)?;
    appearance(
        &model,
        &pac::member(&pac, 2)?,
        &rig,
        name,
        material,
        texture_v,
    )
}

// Separate paths keep the original materials available in smithy comparisons.
pub(crate) fn variants(name: &str) -> &'static [&'static str] {
    match name {
        "wk409" | "wk007" => &["claw"],
        "wk419" => &["night", "wind"],
        "wk596" | "wh687" => &["eye"],
        "wk411" | "wi602" => &["snow"],
        "wk413" | "wh661" => &["mist"],
        "wk414" | "wh670" => &["bolt"],
        "wk565" | "wi529" => &["thunder"],
        "wk403" | "wh682" => &["ancestor"],
        "wk531" | "wk233" => &["frost"],
        "wk417" | "wi989" => &["pale"],
        "wk410" => &["blue", "venom"],
        "wh657" => &["blue"],
        "wk594" => &["silver", "pair", "twin"],
        "wk408" | "wh667" => &["gold"],
        "wh663" => &["silver", "king"],
        _ => &[],
    }
}

fn recolor_variant(path: &str, rgba: &mut [u8]) {
    let Some((base, variant)) = path
        .rsplit('\\')
        .next()
        .unwrap_or_default()
        .rsplit_once('_')
    else {
        return;
    };
    if !variants(base).contains(&variant) {
        return;
    }
    for p in rgba.chunks_exact_mut(4) {
        let [r, g, b] = [p[0] as u32, p[1] as u32, p[2] as u32];
        let light = (3 * r + 5 * g + 2 * b) / 10;
        let warm = r > b + 12 && r > g + 8;
        let tint: [u32; 3] = match variant {
            // Retain bright cutting edges against brushed dark and pale metal.
            "night" if warm => [188, 40, 48],
            "night" if light > 150 => [163, 184, 205],
            "night" => [52, 64, 86],
            "wind" if warm => [76, 151, 190],
            "wind" if light > 150 => [204, 220, 230],
            "wind" => [137, 172, 194],
            "claw" if warm => [234, 144, 49],
            "claw" => [46, 97, 179],
            "eye" if warm => [239, 74, 114],
            "eye" => [92, 135, 205],
            "snow" | "pale" => [235, 220, 236],
            "mist" => [130, 87, 174],
            "bolt" if warm => [96, 237, 131],
            "bolt" => [47, 145, 238],
            "thunder" => [254, 193, 45],
            "ancestor" if warm => [249, 86, 90],
            "ancestor" => [230, 225, 214],
            "frost" => [102, 224, 247],
            "blue" if r > g && g > b + 35 => [255, 192, 93],
            "blue" => [73, 175, 255],
            "venom" => [188, 119, 237],
            "gold" => [255, 194, 58],
            "pair" if warm => [255, 183, 45],
            "pair" | "silver" => [196, 223, 255],
            "king" | "twin" if warm => [255, 54, 22],
            "king" => [79, 65, 76],
            "twin" => [148, 61, 196],
            _ => continue,
        };
        for (channel, color) in p[..3].iter_mut().zip(tint) {
            *channel = (light * color / 185).min(255) as u8;
        }
    }
}
