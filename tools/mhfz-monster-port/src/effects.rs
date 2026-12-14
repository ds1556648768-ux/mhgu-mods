use crate::{Extensions, MonsterTables, Vita};
use anyhow::{Context, Result, ensure};
use mhf_resource::{fmod::Fmod, pac};
use mhfz2mhgu::effects::{
    half, mesh_bank_assets,
    native::{Compiler, MonsterEmitter, monster_child_keys, monster_emitters},
    particle_proof,
};
use mhgu_resource::arc::{self, Asset};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write,
    fs,
};

/// PAC order is significant for the generated PEL. Plugins can bind an
/// original shell table to a controller before its layers are compiled.
pub struct ParticleBank {
    pub id: u16,
    pub emitters: BTreeMap<u16, MonsterEmitter>,
    data: Vec<u8>,
}

impl ParticleBank {
    /// Original child key times and selectors, for motion-specific controllers.
    pub fn child_keys(&self, selector: u16) -> Result<Vec<(u32, u16)>> {
        let keys = monster_child_keys(&self.data, selector)?;
        ensure!(
            keys.iter()
                .all(|(_, child)| self.emitters.contains_key(child)),
            "unknown child of {}:{selector}",
            self.id
        );
        Ok(keys)
    }
}

fn particle_banks(pac_data: &[u8]) -> Result<Vec<ParticleBank>> {
    let Some(banks) = pac::optional_member(pac_data, 5)? else {
        return Ok(Vec::new());
    };
    let index = pac::member(&banks, 0)?;
    ensure!(half(&index, 0)? == 1, "unsupported FZ effect directory");
    let count = usize::from(half(&index, 2)?);
    let directory = index
        .get(4..4 + 4 * count)
        .context("truncated FZ effect directory")?;
    let mut seen = BTreeSet::new();
    let mut particles = Vec::new();
    for (slot, entry) in directory.as_chunks::<4>().0.iter().enumerate() {
        if half(entry, 0)? == 1 {
            let bank = half(entry, 2)?;
            ensure!(seen.insert(bank), "duplicate FZ particle bank {bank}");
            let data = pac::member(&banks, slot + 1)?;
            let emitters =
                monster_emitters(&data).with_context(|| format!("FZ particle bank {bank}"))?;
            particles.push(ParticleBank {
                id: bank,
                data,
                emitters,
            });
        }
    }
    Ok(particles)
}

// 81F4A230 relocates the signed motion range, first-row indices and
// 32-byte records. 81F4A8D2 walks consecutive rows for the selected MOT.
fn motion_effects(
    data: &[u8],
    clips: &[u16],
    rig: &crate::Rig,
    banks: &[ParticleBank],
    names: &mut String,
) -> Result<()> {
    let directory = pac::member(data, 0)?;
    let count = usize::from(half(&directory, 2)?);
    let directory = directory
        .get(4..4 + 4 * count)
        .context("truncated effect directory")?;
    ensure!(
        clips.iter().copied().collect::<BTreeSet<_>>().len() == clips.len(),
        "duplicate motion effect clip"
    );
    let mut events = BTreeMap::<u16, Vec<_>>::new();
    for (i, entry) in directory.as_chunks::<4>().0.iter().enumerate() {
        if half(entry, 0)? != 2 {
            continue;
        }
        let table = pac::member(data, i + 1)?;
        let first = i32::from(half(&table, 8)? as i16);
        let end = i32::from(half(&table, 10)? as i16);
        let count = usize::from(half(&table, 2)?);
        ensure!(end - first == count as i32, "invalid motion effect range");
        let rows = table
            .get(12 + count * 4..)
            .context("short motion effect index")?;
        ensure!(
            rows.len() == usize::from(half(&table, 4)?) * 32,
            "invalid motion effect rows"
        );
        for &clip in clips {
            let motion = 1000 + i32::from(clip);
            if !(first..end).contains(&motion) {
                continue;
            }
            let index = super::vita::word(&table, 12 + 4 * (motion - first) as usize)?;
            if index == u32::MAX {
                continue;
            }
            let rows = rows.as_chunks::<32>().0;
            ensure!(
                (index as usize) < rows.len(),
                "invalid motion effect index for {clip}"
            );
            for row in &rows[index as usize..] {
                if i32::from(half(row, 12)? as i16) != motion {
                    break;
                }
                let frame = half(row, 14)?;
                let joint = rig
                    .by_id
                    .get(&half(row, 16)?)
                    .context("unknown motion effect joint")?;
                let selector = half(row, 18)?;
                let bank = half(row, 20)?;
                let flags = half(row, 22)?;
                ensure!(
                    matches!(flags, 0 | 1 | 2 | 3 | 8 | 9 | 0x12 | 0x29 | 0xc1 | 0xc9),
                    "unsupported motion effect flags {flags:#x}"
                );
                ensure!(
                    banks
                        .iter()
                        .any(|b| b.id == bank && b.emitters.contains_key(&selector)),
                    "missing motion effect {bank}:{selector}"
                );
                let offset =
                    [0, 4, 8].map(|p| f32::from_le_bytes(row[p..p + 4].try_into().unwrap()));
                ensure!(
                    offset.iter().all(|v| v.is_finite()),
                    "non-finite motion effect offset"
                );
                events.entry(clip).or_default().push((
                    frame,
                    u16::try_from(*joint)?,
                    offset,
                    flags,
                    bank,
                    selector,
                ));
            }
        }
    }
    names.push_str("#[derive(Clone, Copy)] pub struct MotionEffect {pub frame:u16,pub joint:u16,pub offset:[f32;3],pub flags:u16,pub route:usize}\npub fn motion_effects(clip:u16)->&'static [MotionEffect]{match clip {\n");
    for &clip in clips {
        let rows = events
            .get_mut(&clip)
            .with_context(|| format!("missing motion effects for {clip}"))?;
        rows.sort_by_key(|r| r.0);
        writeln!(names, "{clip} => &[")?;
        for (frame, joint, offset, flags, bank, selector) in rows {
            writeln!(
                names,
                "MotionEffect{{frame:{frame},joint:{joint},offset:{offset:?},flags:{flags},route:FX_{bank}_{selector}}},"
            )?;
        }
        names.push_str("],\n");
    }
    names.push_str("_ => &[],}}\n");
    Ok(())
}

pub(super) fn convert(
    extensions: &Extensions,
    tables: &MonsterTables,
    pac_data: &[u8],
    args: &super::Args,
    vita: Option<&Vita<'_>>,
    monster: &super::Monster<'_>,
    assets: &mut Vec<Asset>,
) -> Result<String> {
    let rig = monster.rig;
    let mut banks = particle_banks(pac_data)?;
    let mut names = String::new();
    if let Some(prepare) = extensions.prepare_particles {
        names.push_str(&prepare(
            &mut banks,
            vita.context("particle callback requires --vita")?,
            tables,
        )?);
    }
    if !extensions.motion_effect_clips.is_empty() {
        motion_effects(
            &pac::member(pac_data, 5)?,
            extensions.motion_effect_clips,
            rig,
            &banks,
            &mut names,
        )?;
    }
    if banks.is_empty() && extensions.particles.is_none() {
        return Ok(names);
    }
    // GU common model-particle format templates. The emitted mesh, texture,
    // lifetime, curves and layer list come from the Frontier monster PAC.
    let template = fs::read(args.romfs.join("nativeNX/arc/player/quest/w00.arc"))?;
    let gu = arc::entries(&template)?;
    let ns = format!("frontier_{}", monster.tag);
    let mut compiler = Compiler::new(&gu, particle_proof(&gu)?, &ns)?;
    let geometry = pac::optional_member(pac_data, 3)?
        .map(|pair| pac::optional_member(&pair, 0))
        .transpose()?
        .flatten();
    let local = geometry.as_deref().map(Fmod::parse).transpose()?;
    compiler.use_monster_meshes(local.as_ref().map_or(0, |model| model.objects().count()));
    if let Some(vita) = vita {
        // The ARC can be used in multiple quests. Bake the base area palette.
        let [_, r, g, b] = vita.area_color(0)?.to_be_bytes();
        compiler.dust_color = [r, g, b];
    }
    // Preserve every PAC route for other variants and offline audits. Only the
    // raw catalogue is optional. Plugin callbacks and their aliases stay linted.
    names.push_str("#[allow(dead_code, reason = \"each variant consumes part of the PAC catalogue\")]\nmod catalog {\n");
    for (id, joint) in &rig.by_id {
        writeln!(
            names,
            "pub const JOINT_{id}:i16={};",
            i16::try_from(*joint)?
        )?;
    }
    let mut controllers = String::new();
    let mut route = 0;
    for ParticleBank {
        id: bank,
        data,
        emitters,
    } in banks
    {
        for (selector, emitter) in emitters {
            if !emitter.children.is_empty() {
                writeln!(
                    controllers,
                    "FX_{bank}_{selector} => CHILDREN_{bank}_{selector},"
                )?;
                writeln!(
                    names,
                    "pub const CHILDREN_{bank}_{selector}: &[ChildEmitter] = &["
                )?;
                for child in &emitter.children {
                    writeln!(
                        names,
                        "ChildEmitter {{ route: FX_{bank}_{}, delay: {}, interval: {}, life: {}, offset: {:?} }},",
                        child.selector, child.delay, child.interval, child.life, child.offset,
                    )?;
                }
                names.push_str("];\n");
                if emitter.children.len() == 1 {
                    writeln!(
                        names,
                        "pub const CHILD_{bank}_{selector}: ChildEmitter = CHILDREN_{bank}_{selector}[0];"
                    )?;
                }
            }
            compiler
                .monster_emitter(&data, bank, selector, emitter)
                .with_context(|| format!("FZ effect {bank}:{selector}"))?;
            writeln!(names, "pub const FX_{bank}_{selector}:usize={route};")?;
            route += 1;
        }
    }
    if !controllers.is_empty() {
        names.push_str("pub use mhfz_sdk::effects::ChildEmitter;\n");
        names.push_str(
            "pub fn child_tracks(route:usize) -> &'static [ChildEmitter] { match route {\n",
        );
        names.push_str(&controllers);
        names.push_str("_ => &[], }}\n");
    }
    names.push_str("}\npub use self::catalog::*;\n");
    if let Some(append) = extensions.particles {
        names.push_str(&append(&mut compiler, rig, vita)?);
    }
    if compiler.meshes.is_empty() {
        return Ok(names);
    }
    let mrl = gu
        .iter()
        .find(|e| e.kind == arc::MATERIAL && e.name == r"effect\base\cm153_000")
        .context("missing GU effect shader template")?
        .unpack()?;
    if compiler.meshes.range(..0x8000).next().is_some() {
        let images = pac::member(pac_data, 4)?;
        assets.extend(mesh_bank_assets(
            local.as_ref().context("missing local effect model")?,
            &images,
            &mrl,
            &mut compiler,
            &ns,
            false,
            &mut String::new(),
            0..0x8000,
        )?);
    }
    if compiler.meshes.range(0x8000..).next().is_some() {
        let bundle = pac::decode(fs::read(args.dat.join("effect.bin"))?)?;
        let pair = pac::member(&bundle, 0)?;
        let geometry = pac::member(&pair, 0)?;
        let images = pac::member(&bundle, 1)?;
        assets.extend(mesh_bank_assets(
            &Fmod::parse(&geometry)?,
            &images,
            &mrl,
            &mut compiler,
            &ns,
            false,
            &mut String::new(),
            0x8000..0x10000,
        )?);
    }
    let (bank, routes) = compiler.finish();
    assets.extend(bank);
    let path = format!(r"effect\{ns}\particles");
    writeln!(
        names,
        "pub static EFFECTS: mhgu_sdk::weapon::style::particle::Bank=mhgu_sdk::weapon::style::particle::Bank::new(c{path:?},&{routes:?});"
    )?;
    Ok(names)
}
