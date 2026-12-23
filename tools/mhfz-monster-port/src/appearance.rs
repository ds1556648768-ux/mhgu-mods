//! Compile native material choices into per-instance GU PartsDisp groups.
use super::{MonsterTables, Vita};
use anyhow::{Context, Result, bail, ensure};
use mhfz_resource::fmod::{self, Component, Fmod, Object};
pub use mhgu_resource::dtp::{BreakReward, PartBreak};
use mhgu_resource::{
    model::{MeshGroup, SkinLayers, StageVertex},
    mrl::{Material, SkinBlend},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write,
};

/// Original FMOD object and local palette slot, before removing detached meshes.
pub type Slot = (usize, usize);

pub struct Source<'a> {
    vita: &'a Vita<'a>,
    pub tables: &'a MonsterTables,
    species: u8,
    slots: Vec<usize>,
}

fn palette<'a>(obj: &'a Object<'_>) -> Result<&'a [u32]> {
    obj.components
        .iter()
        .find_map(|c| match c {
            Component::MaterialList(list) => Some(list.values.as_slice()),
            _ => None,
        })
        .context("missing body palette")
}

impl<'a> Source<'a> {
    pub(super) fn new(
        vita: &'a Vita<'a>,
        tables: &'a MonsterTables,
        species: u8,
        fmod: &Fmod<'_>,
    ) -> Result<Self> {
        let slots = fmod
            .objects()
            .map(|obj| Ok(palette(obj)?.len()))
            .collect::<Result<_>>()?;
        Ok(Self {
            vita,
            tables,
            species,
            slots,
        })
    }

    /// 81D92E74 looks up four-byte rows until a negative local slot.
    pub fn table(&self, directory: u32, index: u8) -> Result<BTreeMap<Slot, bool>> {
        let entry = directory
            .checked_add(4 * u32::from(index))
            .context("visibility directory overflow")?;
        let address = self.vita.ptr(entry)?;
        read_table(self.vita.at(address)?, &self.slots)
            .with_context(|| format!("visibility table {index} at {address:#x}"))
    }

    /// Part, stagger count and bit index in the 28-byte records passed to 81694418.
    pub fn break_rows(&self, address: u32, count: usize) -> Result<Vec<(u8, u8, u8)>> {
        let bytes = self
            .vita
            .at(address)?
            .get(..count.checked_mul(28).context("break row count")?)
            .context("truncated Vita break rows")?;
        bytes
            .as_chunks::<28>()
            .0
            .iter()
            .map(|row| break_row(self.species, row))
            .collect()
    }
}

fn read_table(bytes: &[u8], slots: &[usize]) -> Result<BTreeMap<Slot, bool>> {
    let mut values = BTreeMap::new();
    for row in bytes.as_chunks::<4>().0 {
        if (row[1] as i8) < 0 {
            return Ok(values);
        }
        ensure!(row[2] <= 1 && row[0] < 128, "invalid Vita visibility row");
        let key = (usize::from(row[0]), usize::from(row[1]));
        // 816B7778 invokes the callback only for slots present in this
        // model. A shared directory can also cover other model variants.
        if slots.get(key.0).is_none_or(|&count| key.1 >= count) {
            continue;
        }
        ensure!(
            values.insert(key, row[2] != 0).is_none(),
            "duplicate visibility row"
        );
    }
    bail!("unterminated Vita visibility table");
}

fn break_row(source: u8, row: &[u8; 28]) -> Result<(u8, u8, u8)> {
    let species = u16::from_le_bytes([row[0], row[1]]);
    let (part, threshold) = (row[2], row[3]);
    let bit = u16::from_le_bytes([row[6], row[7]]);
    ensure!(
        species == u16::from(source) && part < 8 && threshold > 0 && (1..16).contains(&bit),
        "invalid break credit row"
    );
    Ok((part, threshold, bit as u8))
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Visibility {
    #[default]
    Always,
    Hidden,
    When {
        required: u16,
        forbidden: u16,
    },
}

impl Visibility {
    pub fn switch(mask: u16, visible_when_set: bool) -> Self {
        if visible_when_set {
            Self::When {
                required: mask,
                forbidden: 0,
            }
        } else {
            Self::When {
                required: 0,
                forbidden: mask,
            }
        }
    }

    fn condition(self, phases: u8) -> Result<(u8, u16, u16)> {
        Ok(match self {
            Self::Always => (phases, 0, 0),
            Self::Hidden => (0, 0, 0),
            Self::When {
                required,
                forbidden,
            } => {
                ensure!(
                    required | forbidden != 0 && required & forbidden == 0,
                    "invalid visibility masks"
                );
                (phases, required, forbidden)
            }
        })
    }
}

/// Given the original object and image, select (phase mask, image) draws.
pub type TextureBanks = fn(usize, usize) -> Result<Vec<(u8, usize)>>;

#[derive(Default)]
pub struct Plan {
    pub breaks: Vec<PartBreak>,
    pub visibility: BTreeMap<Slot, Visibility>,
    pub opacity: BTreeMap<Slot, &'static [(u32, f32)]>,
    /// Alpha-blended FMOD objects whose solid surfaces need GU depth
    /// writes. Keep texture holes via the standard alpha-test template.
    pub cutout_objects: BTreeSet<usize>,
    pub textures: Option<TextureBanks>,
    /// Object-local (phase mask, linear diffuse RGBA) alternatives.
    /// Phase masks share the same bits as texture banks.
    pub colors: BTreeMap<usize, &'static [(u8, [f32; 4])]>,
    pub bindings: String,
}

#[derive(Default)]
pub(super) struct Layout {
    pub breaks: Vec<PartBreak>,
    pub draws: BTreeMap<(usize, u32), u16>,
    pub layers: SkinLayers,
    pub blends: BTreeMap<u32, SkinBlend>,
    pub opacity: BTreeMap<u32, &'static [(u32, f32)]>,
    pub inverse_images: BTreeSet<usize>,
    pub diffuse: BTreeMap<u32, [f32; 4]>,
    pub bindings: String,
}

fn blend(obj: &Object<'_>) -> Result<Option<SkinBlend>> {
    let render = obj.components.iter().find_map(|c| match c {
        Component::Rendering(r) => Some(&r.words),
        _ => None,
    });
    let Some(r) = render else { return Ok(None) };
    match (
        r[fmod::SRC_BLEND_WORD],
        r[fmod::DEST_BLEND_WORD],
        r[fmod::BLEND_OP_WORD],
    ) {
        (1, 0, 0) => Ok(None),
        (1, 1, 0) => Ok(Some(SkinBlend::Add)),
        (1, 1, 2) => Ok(Some(SkinBlend::ReverseSubtract)),
        (1, 2, 0) => Ok(Some(SkinBlend::InverseComposite)),
        (2, 3, 0) => Ok(Some(SkinBlend::Alpha)),
        (2, 1, 0) => Ok(Some(SkinBlend::AddAlpha)),
        (0, 7, 0) => Ok(Some(SkinBlend::InverseSourceColor)),
        state => bail!("unsupported body blend {state:?}"),
    }
}

fn banks(draws: Vec<(u8, usize)>) -> Result<BTreeMap<usize, u8>> {
    let mut masks = BTreeMap::new();
    let mut used = 0;
    for (mask, image) in draws {
        ensure!(mask != 0 && used & mask == 0, "overlapping texture phases");
        used |= mask;
        *masks.entry(image).or_default() |= mask;
    }
    ensure!(used != 0, "empty texture bank");
    Ok(masks)
}

fn by_material<Rule>(
    source: usize,
    palette: &[u32],
    group: &MeshGroup,
    slots: &mut BTreeMap<Slot, Rule>,
) -> Result<BTreeMap<u32, Rule>> {
    let mut rules = BTreeMap::new();
    for (slot, &id) in palette.iter().enumerate() {
        if let Some(rule) = slots.remove(&(source, slot)) {
            ensure!(
                group.strips.contains_key(&id)
                    && !palette[..slot].contains(&id)
                    && !palette[slot + 1..].contains(&id),
                "ambiguous or missing material on {source}/{slot}"
            );
            rules.insert(id, rule);
        }
    }
    Ok(rules)
}

fn material_rules(
    source: usize,
    palette: &[u32],
    group: &MeshGroup,
    visibility: &mut BTreeMap<Slot, Visibility>,
) -> Result<(Visibility, BTreeMap<u32, Visibility>)> {
    let rules = by_material(source, palette, group, visibility)?;
    let first = rules.values().next().copied().unwrap_or_default();
    let whole = if rules.len() == group.strips.len() && rules.values().all(|&v| v == first) {
        first
    } else {
        Visibility::Always
    };
    Ok((whole, rules))
}

/// Only split an object when slots differ or the callback selects multiple skins.
/// Whole-object switches can reuse the object's original draw group.
pub(super) fn build(
    plan: Option<Plan>,
    fmod: &Fmod<'_>,
    detached: &[usize],
    groups: &mut [MeshGroup],
    materials: &mut Vec<Material>,
    image_count: usize,
) -> Result<Layout> {
    let native = plan.is_some();
    let Plan {
        breaks,
        mut visibility,
        mut opacity,
        mut cutout_objects,
        textures,
        mut colors,
        bindings,
    } = plan.unwrap_or_default();
    let mut layout = Layout {
        breaks,
        bindings,
        ..Default::default()
    };
    let group_count = groups.len();
    let all_phases = if colors.is_empty() { 1 } else { u8::MAX };
    let mut extra = BTreeMap::new();
    let mut original = Vec::new();
    let mut states = BTreeMap::new();
    let mut regular_images = BTreeSet::new();
    let mut variants = BTreeMap::new();
    let objects = fmod
        .objects()
        .enumerate()
        .filter(|(i, _)| !detached.contains(i));
    ensure!(
        fmod.objects().count() == group_count + detached.len(),
        "body layout lost a source object"
    );
    for ((source, obj), (body, group)) in objects.zip(groups.iter_mut().enumerate()) {
        let palette = palette(obj)?;
        let mut mode = blend(obj).with_context(|| format!("object {source}"))?;
        if cutout_objects.remove(&source) {
            ensure!(
                mode == Some(SkinBlend::Alpha),
                "expected alpha blending on cutout object {source}"
            );
            mode = None;
        }
        let inverse = mode == Some(SkinBlend::InverseSourceColor);
        if inverse {
            // GU uses RGB and alpha from the same vertex intensity.
            let mut colors = Vec::new();
            for &[r, g, b, a] in &obj.colors().context("missing overlay colors")?.values {
                ensure!(
                    r == g && g == b && a == 255.,
                    "expected grayscale overlay intensity"
                );
                colors.push(StageVertex::encode_rgba([r / 255.; 4]));
            }
            layout.layers.colors.insert(body, colors);
        }
        let (whole, rules) = material_rules(source, palette, group, &mut visibility)?;
        let tracks = by_material(source, palette, group, &mut opacity)?;
        let tints = colors.remove(&source);
        if let Some(tints) = tints {
            let mut seen = 0;
            for &(phase, rgba) in tints {
                ensure!(
                    phase != 0 && seen & phase == 0 && rgba.iter().all(|v| v.is_finite()),
                    "invalid color bank for object {source}"
                );
                seen |= phase;
            }
            ensure!(seen != 0, "empty color bank for object {source}");
        }
        if native && textures.is_none() {
            original.push((whole.condition(all_phases)?, u16::try_from(body)?));
        }
        for (base_id, strip) in std::mem::take(&mut group.strips) {
            let rule = rules.get(&base_id).copied().unwrap_or_default();
            let track = tracks.get(&base_id).copied();
            let base = materials
                .get(base_id as usize)
                .context("missing body material")?;
            let image = base.albedo;
            let selected = if let Some(select) = textures {
                banks(select(source, image)?)?
            } else {
                BTreeMap::from([(image, all_phases)])
            };
            let mut choices = Vec::new();
            for (texture, phases) in selected {
                if let Some(tints) = tints {
                    for &(mask, rgba) in tints {
                        if phases & mask != 0 {
                            choices.push((texture, phases & mask, Some(rgba)));
                        }
                    }
                } else {
                    choices.push((texture, phases, None));
                }
            }
            ensure!(
                !choices.is_empty(),
                "no shared texture/color phase for object {source}"
            );
            for (texture, phases, tint) in choices {
                ensure!(texture < image_count, "missing body texture {texture}");
                let mat = if let Some(rgba) = tint {
                    let id = u32::try_from(materials.len())?;
                    let name = format!("{}_c{id}", materials[base_id as usize].name);
                    materials.push(Material {
                        name,
                        albedo: texture,
                        cutout: false,
                    });
                    layout.diffuse.insert(id, rgba);
                    id
                } else if texture == image {
                    base_id
                } else if let Some(&id) = variants.get(&(base_id, texture)) {
                    id
                } else {
                    let id = u32::try_from(materials.len())?;
                    materials.push(Material {
                        name: format!("{}_t{texture}", materials[base_id as usize].name),
                        albedo: texture,
                        cutout: false,
                    });
                    variants.insert((base_id, texture), id);
                    id
                };
                ensure!(
                    states
                        .insert(mat, (mode, track))
                        .is_none_or(|old| old == (mode, track)),
                    "material {mat} has conflicting blends or opacity tracks"
                );
                if let Some(keys) = track {
                    ensure!(
                        matches!(mode, Some(SkinBlend::AddAlpha | SkinBlend::Alpha)),
                        "invalid opacity target {source}/{mat}"
                    );
                    layout.opacity.insert(mat, keys);
                }
                group.strips.insert(mat, strip.clone());
                if tint.is_some() || textures.is_some() || rule != whole {
                    let key = rule.condition(phases)?;
                    let next = u16::try_from(group_count + extra.len())?;
                    layout
                        .draws
                        .insert((body, mat), *extra.entry(key).or_insert(next));
                }
                if inverse {
                    layout.inverse_images.insert(texture);
                } else {
                    regular_images.insert(texture);
                }
                if let Some(blend) = mode {
                    layout.blends.insert(mat, blend);
                    layout
                        .layers
                        .sort_keys
                        .insert(mat, if inverse { 0x90 } else { 0x10 });
                }
            }
        }
    }
    ensure!(
        visibility.keys().all(|(i, _)| detached.contains(i)),
        "missing visibility slots {:?}",
        visibility.keys()
    );
    ensure!(
        opacity.is_empty(),
        "missing opacity slots {:?}",
        opacity.keys()
    );
    ensure!(
        colors.is_empty(),
        "missing tinted objects {:?}",
        colors.keys()
    );
    ensure!(
        cutout_objects.is_empty(),
        "missing cutout objects {cutout_objects:?}"
    );
    ensure!(
        regular_images.is_disjoint(&layout.inverse_images),
        "texture shared by inverse and regular draws"
    );
    if native {
        let count = group_count + extra.len();
        ensure!(count <= 512, "too many GU draw groups");
        // For a single skin the callbacks also own every original group,
        // so the actor can hide the entire body and restore it in one pass.
        if textures.is_none() {
            writeln!(
                layout.bindings,
                "pub const DRAW_GROUP_COUNT: u16 = {count};"
            )?;
        }
        layout
            .bindings
            .push_str("pub const BODY_GROUPS: &[(u16,u8,u16,u16)] = &[\n");
        for ((phases, required, forbidden), group) in original.into_iter().chain(extra) {
            writeln!(
                layout.bindings,
                "    ({group}, {phases}, {required}, {forbidden}),"
            )?;
        }
        layout.bindings.push_str("];\n");
    }
    Ok(layout)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn visibility_directory_is_projected_onto_the_actual_palette() -> Result<()> {
        let rows = [0, 0, 1, 0, 1, 2, 0, 0, 1, 3, 1, 0, 3, 0, 0, 0, 0, 255, 0, 0];
        assert_eq!(
            read_table(&rows, &[1, 3])?,
            BTreeMap::from([((0, 0), true), ((1, 2), false)])
        );
        assert!(read_table(&rows[..19], &[1, 3]).is_err());
        assert!(read_table(&[0, 0, 1, 0, 0, 0, 0, 0, 0, 255, 0, 0], &[1]).is_err());
        assert!(read_table(&[0, 0, 2, 0, 0, 255, 0, 0], &[1]).is_err());
        Ok(())
    }

    #[test]
    fn break_record_checks_species_counter_and_mask() -> Result<()> {
        let mut row = [0; 28];
        row[..8].copy_from_slice(&[7, 0, 3, 2, 0, 0, 4, 0]);
        assert_eq!(break_row(7, &row)?, (3, 2, 4));
        assert!(break_row(6, &row).is_err());
        for (offset, value) in [(2, 8), (3, 0), (6, 0), (6, 16)] {
            let mut bad = row;
            bad[offset] = value;
            assert!(break_row(7, &bad).is_err());
        }
        Ok(())
    }

    #[test]
    fn whole_object_and_split_slots_use_independent_conditions() -> Result<()> {
        let group = MeshGroup {
            vertices: vec![],
            strips: BTreeMap::from([(5, vec![]), (12, vec![])]),
        };
        let rule = Visibility::switch(4, true);
        let mut all = BTreeMap::from([((3, 0), rule), ((3, 1), rule)]);
        let (whole, _) = material_rules(3, &[12, 5], &group, &mut all)?;
        assert_eq!(whole.condition(1)?, (1, 4, 0));
        assert!(all.is_empty());
        let mut one = BTreeMap::from([((3, 0), Visibility::switch(4, false))]);
        let (base, rules) = material_rules(3, &[12, 5], &group, &mut one)?;
        assert_eq!(base.condition(1)?, (1, 0, 0));
        assert_eq!(rules[&12].condition(1)?, (1, 0, 4));
        assert!(!rules.contains_key(&5));
        one.insert((3, 0), rule);
        assert!(material_rules(3, &[12, 12], &group, &mut one).is_err());
        Ok(())
    }

    #[test]
    fn opacity_follows_the_local_slot_and_rejects_ambiguous_materials() -> Result<()> {
        let group = MeshGroup {
            vertices: vec![],
            strips: BTreeMap::from([(5, vec![]), (12, vec![])]),
        };
        let curve = &[(0, 0.8), (20, 0.3)][..];
        let mut slots = BTreeMap::from([((3, 0), curve), ((4, 0), curve)]);
        let tracks = by_material(3, &[12, 5], &group, &mut slots)?;
        assert_eq!(tracks, BTreeMap::from([(12, curve)]));
        assert!(by_material(4, &[12, 12], &group, &mut slots).is_err());
        Ok(())
    }

    #[test]
    fn phase_masks_can_share_an_image_but_cannot_overlap() -> Result<()> {
        assert_eq!(
            banks(vec![(1, 3), (2, 3), (4, 8)])?,
            BTreeMap::from([(3, 3), (8, 4)])
        );
        assert!(banks(vec![(3, 1), (2, 3)]).is_err());
        assert!(banks(vec![(0, 2)]).is_err());
        assert!(banks(vec![]).is_err());
        assert!(
            Visibility::When {
                required: 2,
                forbidden: 3
            }
            .condition(1)
            .is_err()
        );
        Ok(())
    }

    #[test]
    fn profiles_do_not_select_native_material_rules() {
        for field in ["attached_object=2", "attached_materials=[3]"] {
            let input = format!("target=1\nsource='em001'\n{field}\n");
            assert!(toml::from_str::<crate::Entity>(&input).is_err());
        }
        for section in ["appearance", "body_phases"] {
            let input = format!("target=1\nsource='em001'\n[{section}]\n");
            let error = toml::from_str::<crate::Entity>(&input).err().unwrap();
            assert!(error.message().contains("unknown field") && error.message().contains(section));
        }
    }
}
