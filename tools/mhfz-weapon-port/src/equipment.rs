//! Convert native melee models, object tracks and particle banks.
mod material;

use crate::{model, read, save};
use anyhow::{Context, Result, ensure};
use glam::Mat4;
use mhfz_resource::{
    effects::{
        self,
        equipment::{Appearance, Tables},
        native::Compiler,
    },
    fmod::Fmod,
    pac,
    rig::Rig,
};
use mhgu_resource::{
    arc::{self, Asset},
    model::{Bone, SkinLayers, encode_layered_skin},
};

use std::{collections::BTreeMap, path::PathBuf};

#[derive(clap::Args)]
pub struct Equipment {
    dat: PathBuf,
    #[arg(long)]
    romfs: PathBuf,
    /// Destination weapon directory and effect namespace suffix.
    #[arg(long)]
    bank: String,
    /// mhfdat melee row, primary reach scale and optional off-hand scale.
    #[arg(required=true,value_name="ROW:SCALE[:OFFHAND]",value_parser=parse_row)]
    weapons: Vec<Source>,
    #[arg(short, long)]
    output: PathBuf,
}

#[derive(Clone, Copy)]
struct Source {
    row: u16,
    scale: [f32; 2],
}

fn parse_row(arg: &str) -> Result<Source> {
    let mut fields = arg.split(':');
    let row = fields.next().context("missing weapon index")?.parse()?;
    let main: f32 = fields.next().context("missing weapon scale")?.parse()?;
    let off = fields.next().map(str::parse).transpose()?.unwrap_or(main);
    ensure!(
        fields.next().is_none() && [main, off].iter().all(|x| x.is_finite() && *x > 0.),
        "expected ROW:SCALE[:OFFHAND]"
    );
    Ok(Source {
        row,
        scale: [main, off],
    })
}

fn member(id: u16) -> Result<String> {
    let prefix = match id / 1000 {
        1 => "wf",
        3 => "wh",
        4 => "wi",
        6 => "wk",
        _ => anyhow::bail!("unknown weapon archive for {id}"),
    };
    Ok(format!("{prefix}{:03}", id % 1000))
}

#[derive(Default)]
struct Hand {
    materials: material::Materials,
    objects: Vec<mhgu_resource::model::MeshGroup>,
    layers: SkinLayers,
}

impl Hand {
    fn encode(self, name: &str, ids: &[u8], templates: &material::Templates) -> Result<Vec<Asset>> {
        ensure!(!self.objects.is_empty(), "missing hand in {name}");
        let bones = ids
            .iter()
            .map(|&i| Bone {
                parent: (i != 0).then_some(0),
                local: Mat4::IDENTITY,
                world: Mat4::IDENTITY,
            })
            .collect::<Vec<_>>();
        let (mut assets, names) = self.materials.encode(name, templates)?;
        assets.push(Asset {
            name: name.to_owned(),
            kind: arc::MODEL,
            data: encode_layered_skin(
                &bones,
                &self.objects,
                &names,
                ids,
                &BTreeMap::new(),
                &self.layers,
            )?,
        });
        Ok(assets)
    }
}

fn add_model(
    tables: &Tables,
    source: &[u8],
    appearance: Appearance,
    scale: [f32; 2],
    hands: &mut [Hand],
) -> Result<()> {
    let file = format!("{}.bin", member(appearance.model)?);
    let pac = pac::decode(pac::mha_member(source, &file)?.to_vec())?;
    let mesh = pac::member(&pac, 0)?;
    let f = Fmod::parse(&mesh)?;
    let rig = Rig::parse(&pac::member(&pac, 1)?)?;
    let images = pac::member(&pac, 2)?;
    let controllers = tables.materials(appearance)?;
    let paired = hands.len() == 2;
    // The paired models have independent root trees at 0 and 3.
    let side = |b: u8| usize::from(paired && b >= 3);
    for (index, obj) in f.objects().enumerate() {
        let mut group = model::extract_mesh(obj, Some(&rig), model::TextureV::Source)?;
        let Some(first) = group.vertices.first() else {
            continue;
        };
        let slot = side(first.bones[0]);
        let hand = &mut hands[slot];
        for v in &mut group.vertices {
            ensure!(
                v.bones
                    .iter()
                    .zip(v.weights)
                    .all(|(&b, w)| w == 0. || side(b) == slot),
                "mixed hand mesh in {file}"
            );
            v.position *= scale[slot];
            v.bones = [0; 4];
            v.weights = [1., 0., 0., 0.];
        }
        let draw = hand.objects.len();
        let style = material::Style::read(&f, index, &controllers)?;
        if style.overlay() {
            hand.layers
                .colors
                .insert(draw, vec![[255; 4]; group.vertices.len()]);
        }
        for (index, strip) in std::mem::take(&mut group.strips) {
            let material = hand
                .materials
                .add(&f, &images, appearance.model, index, &style)?;
            if style.overlay() {
                hand.layers
                    .sort_keys
                    .insert(material, (draw + 1).try_into()?);
            }
            group.strips.insert(material, strip);
        }
        hand.objects.push(group);
    }
    Ok(())
}

pub fn build(args: Equipment) -> Result<()> {
    let Equipment {
        dat,
        romfs,
        bank,
        weapons,
        output,
    } = args;
    ensure!(
        !bank.is_empty() && bank.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'),
        "invalid equipment bank"
    );
    let namespace = format!("frontier_{bank}");
    let root = romfs.join("nativeNX/arc");
    let templates = material::Templates::read(&root)?;
    let weapon = read(&root.join("player/quest/w00.arc"))?;
    let entries = arc::entries(&weapon)?;
    let mut fx = Compiler::new(&entries, effects::particle_proof(&entries)?, &namespace)?;
    let dat_bytes = pac::decode(read(&dat.join("mhfdat.bin"))?)?;
    let tables = Tables::new(&dat_bytes)?;
    let mut assets = Vec::new();
    let mut archives = BTreeMap::new();
    let mut groups = BTreeMap::new();
    let mut models = BTreeMap::new();
    for Source { row, scale } in weapons {
        let first = tables.melee(row, 1)?;
        ensure!(
            matches!(first.class, 0 | 4 | 6),
            "unsupported melee class {} at {row}",
            first.class
        );
        let mut variants = Vec::new();
        for level in 1..=50 {
            let appearance = tables.melee(row, level)?;
            if !variants
                .iter()
                .any(|a: &Appearance| a.model == appearance.model)
            {
                variants.push(appearance);
            }
            if appearance.group != 0
                && let Some(old) = groups.insert(appearance.group, scale[0])
            {
                ensure!(
                    old == scale[0],
                    "inconsistent scale for effect group {}",
                    appearance.group
                );
            }
        }
        if let Some(old) = models.insert(first.model, (variants.clone(), scale)) {
            ensure!(
                old == (variants, scale),
                "incompatible variants for model {}",
                first.model
            );
            continue;
        }
        let stem = format!(r"weapon\frontier\{bank}\{}", member(first.model)?);
        let mut hands = vec![Hand::default()];
        if first.class != 0 {
            hands.push(Hand::default());
        }
        for appearance in variants {
            let member = member(appearance.model)?;
            let archive = format!(
                "{}{:03}.abn",
                &member[..2],
                appearance.model % 1000 / 500 * 500
            );
            if !archives.contains_key(&archive) {
                archives.insert(archive.clone(), read(&dat.join("extend").join(&archive))?);
            }
            add_model(&tables, &archives[&archive], appearance, scale, &mut hands)
                .with_context(|| format!("converting {member}"))?;
        }
        for (slot, hand) in hands.into_iter().enumerate() {
            let ids: &[u8] = match (first.class, slot) {
                (0, _) => &[0, 1, 2, 4, 3],
                (_, 0) => &[0, 1],
                _ => &[0],
            };
            let name = if slot == 0 {
                stem.clone()
            } else {
                format!("{stem}_off")
            };
            assets.extend(hand.encode(&name, ids, &templates)?);
        }
    }
    let mut lists = Vec::new();
    for (group, size) in groups {
        let first = fx.layer_count();
        for (id, emitter) in tables.emitters(group)? {
            let start = fx.layer_count() - first;
            emitter
                .compile(&mut fx, size)
                .with_context(|| format!("equipment emitter {id}"))?;
            println!(
                "g{group}  {}..{}  source={id} joint={} condition={}",
                start,
                fx.layer_count() - first,
                emitter.joint(),
                emitter.condition()
            );
        }
        lists.push(fx.take_list(&format!("g{group}")));
    }
    if !lists.is_empty() {
        let bank = read(&dat.join("extend/efeq000.abn"))?;
        for mesh in fx.meshes.clone() {
            let file = format!("efeq{mesh:03}.bin");
            let data = pac::decode(pac::mha_member(&bank, &file)?.to_vec())?;
            let raw = pac::member(&data, 0)?;
            let model = Fmod::parse(&raw)?;
            assets.extend(
                effects::mesh_bank_assets(
                    &model,
                    &pac::member(&data, 2)?,
                    &mut fx,
                    &namespace,
                    None,
                    &mut String::new(),
                    mesh..mesh + 1,
                )
                .with_context(|| format!("converting {file}"))?,
            );
        }
        assets.extend(fx.finish().0);
    }
    assets.sort_by_key(|asset| match asset.kind {
        arc::TEXTURE => 0,
        arc::MATERIAL => 1,
        arc::MODEL => 2,
        _ => 3,
    });
    assets.extend(lists);
    save(&output, arc::encode(&assets)?)
}
