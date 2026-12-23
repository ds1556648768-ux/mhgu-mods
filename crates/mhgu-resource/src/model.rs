//! Switch rModel (MOD 0xD4), including skinned, vertex-coloured and dual-UV draws.
use crate::binary::Fields;
use anyhow::{Context, Result, ensure};
use glam::{Mat4, Vec2, Vec3};
use half::f16;
use std::collections::BTreeMap;

#[cfg(feature = "motion-read")]
pub mod skeleton;

pub struct Bone {
    pub parent: Option<u8>,
    pub local: Mat4,
    pub world: Mat4,
}
#[derive(Clone, Copy)]
struct Bounds {
    lo: Vec3,
    hi: Vec3,
}
impl Default for Bounds {
    fn default() -> Self {
        Self {
            lo: Vec3::splat(f32::INFINITY),
            hi: Vec3::splat(f32::NEG_INFINITY),
        }
    }
}
impl Bounds {
    fn add(&mut self, p: Vec3) {
        self.lo = self.lo.min(p);
        self.hi = self.hi.max(p);
    }
    fn center(self) -> Vec3 {
        (self.lo + self.hi) * 0.5
    }
    fn half(self) -> Vec3 {
        (self.hi - self.lo) * 0.5
    }
    fn sphere(self) -> [f32; 4] {
        self.center().extend(self.half().length()).to_array()
    }
    fn write(&self, out: &mut Vec<u8>) {
        out.floats(self.lo.extend(0.).to_array());
        out.floats(self.hi.extend(0.).to_array());
    }
}

/// Model-space vertex. Bone indices address the supplied skeleton.
pub struct Vertex {
    pub position: Vec3,
    pub normal: Vec3,
    pub uv: Vec2,
    pub tangent: Vec3,
    pub bitangent: Vec3,
    pub bones: [u8; 4],
    pub weights: [f32; 4],
}
/// Draw group with local triangle-strip indices per material; 0xffff restarts a strip.
pub struct MeshGroup {
    pub vertices: Vec<Vertex>,
    pub strips: BTreeMap<u32, Vec<u16>>,
}

fn row(v: &Vertex, b: Bounds, side: f32, out: &mut Vec<u8>) {
    for f in ((v.position - b.lo) / side).to_array() {
        out.u16((f.clamp(0., 1.) * 32767.).round() as u16);
    }
    let [w0, w1, w2, _] = v.weights;
    let wh = [f16::from_f32(w1), f16::from_f32(w2)];
    // The last weight is implicit; keep rounding from making it negative.
    out.u16(
        ((w0 * 32767.).round() as u16)
            .min(((1. - wh[0].to_f32() - wh[1].to_f32()) * 32767.).floor() as u16),
    );
    for f in v.normal.extend(1.).to_array() {
        out.push((f.clamp(-1., 1.) * 127.).round() as i8 as u8);
    }
    out.extend(packed_tangent(v));
    out.extend(v.bones);
    for h in [f16::from_f32(v.uv.x), f16::from_f32(v.uv.y), wh[0], wh[1]] {
        out.u16(h.to_bits());
    }
}

fn packed_tangent(v: &Vertex) -> [u8; 4] {
    let mut t = (v.tangent - v.normal * v.normal.dot(v.tangent)).normalize_or_zero();
    if t == Vec3::ZERO {
        t = if v.normal == Vec3::ZERO {
            Vec3::X
        } else {
            v.normal.any_orthonormal_vector()
        };
    }
    let sign = if v.normal.cross(t).dot(v.bitangent) < 0. {
        -1.
    } else {
        1.
    };
    t.extend(sign)
        .to_array()
        .map(|f| (f.clamp(-1., 1.) * 127.).round() as i8 as u8)
}

fn envelope(out: &mut Vec<u8>, bone: u8, b: Bounds) {
    out.u32(bone.into());
    out.extend([0; 12]);
    out.floats(b.sphere());
    b.write(out);
    out.floats(Mat4::from_translation(b.center()).to_cols_array());
    out.floats(b.half().extend(0.).to_array());
}

/// Encode draw groups, bind poses and referenced material names as a single MOD.
pub fn encode(
    joints: &[Bone],
    objects: &[MeshGroup],
    material_names: &[String],
) -> Result<Vec<u8>> {
    let logical: Vec<_> = (0..joints.len())
        .map(u8::try_from)
        .collect::<Result<_, _>>()?;
    encode_with_ids(joints, objects, material_names, &logical)
}

pub fn encode_with_ids(
    joints: &[Bone],
    objects: &[MeshGroup],
    material_names: &[String],
    logical: &[u8],
) -> Result<Vec<u8>> {
    encode_draw_groups(joints, objects, material_names, logical, &BTreeMap::new())
}

/// Override the GU PartsDisp group for individual (source group, material) draws.
/// Vertex streams, joint IDs, strip order and material indices keep their original layout.
pub fn encode_draw_groups(
    joints: &[Bone],
    objects: &[MeshGroup],
    material_names: &[String],
    logical: &[u8],
    overrides: &BTreeMap<(usize, u32), u16>,
) -> Result<Vec<u8>> {
    encode_layered_skin(joints, objects, material_names, logical, overrides, &SkinLayers::default())
}

/// Optional per-draw colours, second UVs and translucent draw order for skinned meshes.
#[derive(Default)]
pub struct SkinLayers {
    pub colors: BTreeMap<usize, Vec<[u8; 4]>>,
    pub secondary_uv: BTreeMap<usize, Vec<Vec2>>,
    pub sort_keys: BTreeMap<u32, u8>,
}

impl SkinLayers {
    fn write_vertices(
        &self,
        draw: usize,
        vertices: &[Vertex],
        bounds: Bounds,
        side: f32,
        out: &mut Vec<u8>,
    ) -> Result<(u32, u32)> {
        let colors = self.colors.get(&draw);
        let second = self.secondary_uv.get(&draw);
        let format = match (colors, second) {
            (Some(c), None) if c.len() == vertices.len() => (32, 0x77d8_7024),
            (None, Some(uv)) if uv.len() == vertices.len() => (40, 0x6459_3025),
            (None, None) => (28, 0x14d4_0022),
            _ => anyhow::bail!("incompatible skin layers or vertex count for draw {draw}"),
        };
        for (i, vertex) in vertices.iter().enumerate() {
            row(vertex, bounds, side, out);
            if let Some(colors) = colors {
                out.extend(colors[i]);
            }
            if let Some(second) = second {
                // em003_00: the first 28 bytes match IASkinTB4wt.
                // The second pair of half-floats starts at +36.
                out.extend([0; 8]);
                for value in second[i].to_array() {
                    let value = f16::from_f32(value);
                    ensure!(value.is_finite(), "invalid secondary UV");
                    out.u16(value.to_bits());
                }
            }
        }
        Ok(format)
    }
}

pub fn encode_layered_skin(
    joints: &[Bone],
    objects: &[MeshGroup],
    material_names: &[String],
    logical: &[u8],
    overrides: &BTreeMap<(usize, u32), u16>,
    layers: &SkinLayers,
) -> Result<Vec<u8>> {
    ensure!(joints.len() == logical.len(), "missing logical joint IDs");
    let mut remap = [255u8; 256];
    for (i, &id) in logical.iter().enumerate() {
        ensure!(
            id != 255 && remap[usize::from(id)] == 255,
            "duplicate or invalid logical joint"
        );
        remap[usize::from(id)] = i.try_into()?;
    }
    ensure!(
        !joints.is_empty() && joints.len() <= 255,
        "MOD needs 1..=255 bone records"
    );
    let materials = material_names.len();
    ensure!(
        materials <= 4096,
        "too many materials for a 12-bit MOD index"
    );
    ensure!(
        !objects.is_empty() && objects.len() <= 4096,
        "expected 1..=4096 MOD draw groups"
    );
    let mut bounds = Bounds::default();
    let mut groups = Vec::with_capacity(32 * objects.len());
    for (group, o) in objects.iter().enumerate() {
        ensure!(
            !o.vertices.is_empty() && o.vertices.len() <= u16::MAX as usize,
            "vertex count does not fit a MOD draw"
        );
        let mut b = Bounds::default();
        for v in &o.vertices {
            b.add(v.position);
        }
        bounds.add(b.lo);
        bounds.add(b.hi);
        groups.u32(group as u32);
        groups.extend([0; 12]);
        groups.floats(b.sphere());
    }
    let mut extra = BTreeMap::<u16, Bounds>::new();
    for (&(object, material), &group) in overrides {
        ensure!(
            usize::from(group) >= objects.len() && group < 512,
            "invalid additional draw group"
        );
        let obj = objects.get(object).context("missing draw object")?;
        let strips = obj.strips.get(&material).context("missing draw material")?;
        let b = extra.entry(group).or_default();
        for &index in strips.iter().filter(|&&index| index != u16::MAX) {
            b.add(
                obj.vertices
                    .get(usize::from(index))
                    .context("invalid draw index")?
                    .position,
            );
        }
    }
    let group_count = objects.len() + extra.len();
    for (i, (id, b)) in extra.into_iter().enumerate() {
        ensure!(
            usize::from(id) == objects.len() + i && b.lo.is_finite(),
            "missing draw group"
        );
        groups.u32(u32::from(id));
        groups.extend([0; 12]);
        groups.floats(b.sphere());
    }
    let side = (bounds.hi - bounds.lo).max_element();
    let side = if side == 0. { 1. } else { side };
    let dequant =
        Mat4::from_scale_rotation_translation(Vec3::splat(side), glam::Quat::IDENTITY, bounds.lo);
    let mut vb = vec![];
    let mut ib = vec![];
    let mut meshes = vec![];
    let mut envs = vec![];
    let mut vertex_count = 0;
    let mut furthest = vec![0f32; joints.len()];
    for (group, o) in objects.iter().enumerate() {
        let stream = u32::try_from(vb.len())?;
        let (stride, layout) = layers.write_vertices(group, &o.vertices, bounds, side, &mut vb)?;
        vertex_count += o.vertices.len();
        for (&mat, indices) in &o.strips {
            ensure!(
                (mat as usize) < materials,
                "MOD material {mat} not in material table"
            );
            let start = u32::try_from(ib.len() / 2)?;
            let mut used = BTreeMap::<u8, Bounds>::new();
            let mut nweights = 0;
            let mut min = u16::MAX;
            let mut max = 0;
            for &i in indices {
                ib.u16(i);
                if i == u16::MAX {
                    continue;
                }
                min = min.min(i);
                max = max.max(i);
                let v = o
                    .vertices
                    .get(i as usize)
                    .context("strip index outside MOD vertices")?;
                let active = v.weights.iter().filter(|&&w| w > 0.).count();
                nweights = nweights.max(active);
                for (&b, &w) in v.bones.iter().zip(&v.weights) {
                    if w <= 0. {
                        continue;
                    }
                    ensure!(
                        (b as usize) < joints.len(),
                        "vertex refers to missing MOD bone {b}"
                    );
                    used.entry(b).or_default().add(v.position);
                    let i = b as usize;
                    furthest[i] =
                        furthest[i].max(v.position.distance(joints[i].world.w_axis.truncate()));
                }
            }
            ib.u16(u16::MAX);
            let mesh_id = u16::try_from(meshes.len() / 48 + 1)?;
            meshes.u16(0xefff);
            meshes.u16(o.vertices.len() as u16);
            for x in [
                0xff00_0000
                    | (mat << 12)
                    | u32::from(
                        overrides
                            .get(&(group, mat))
                            .copied()
                            .unwrap_or(group as u16),
                    ),
                1 | ((nweights.max(3) as u32) << 3)
                    | (u32::from(*layers.sort_keys.get(&mat).unwrap_or(&0)) << 8)
                    | (stride << 16) | (4 << 24),
                0,
                stream,
                layout,
                start,
                u32::try_from(indices.len())?,
                0,
            ] {
                meshes.u32(x);
            }
            meshes.extend([0, u8::try_from(used.len())?]);
            meshes.u16(mesh_id);
            meshes.u16(min);
            meshes.u16(max);
            meshes.u32(0);
            for (bone, b) in used {
                envelope(&mut envs, bone, b);
            }
        }
    }
    let mut bones = vec![];
    for (i, b) in joints.iter().enumerate() {
        bones.extend([logical[i], b.parent.unwrap_or(255), i as u8, 0]);
        let p = b.local.w_axis.truncate();
        bones.floats([furthest[i], p.length(), p.x, p.y, p.z]);
    }
    for b in joints {
        bones.floats(b.local.to_cols_array());
    }
    for b in joints {
        bones.floats((b.world.inverse() * dequant).to_cols_array());
    }
    bones.extend(remap);
    let mut names = vec![];
    for s in material_names {
        let mut name = [0; 128];
        ensure!(
            s.len() < 128 && !s.as_bytes().contains(&0),
            "material name cannot fit the 128-byte MOD field"
        );
        name[..s.len()].copy_from_slice(s.as_bytes());
        names.extend(name);
    }
    let mut out = b"MOD\0".to_vec();
    out.u16(0xd4);
    out.u16(joints.len() as u16);
    out.u16(u16::try_from(meshes.len() / 48)?);
    out.u16(materials as u16);
    for n in [vertex_count, ib.len() / 2, 0, vb.len(), 0, group_count] {
        out.u32(u32::try_from(n)?);
    }
    let mut pos = 0x84usize;
    for size in [
        bones.len(),
        groups.len(),
        names.len(),
        meshes.len() + envs.len(),
        vb.len(),
        ib.len(),
        0,
    ] {
        out.u32(u32::try_from(pos)?);
        pos += size;
    }
    out.floats(bounds.sphere());
    bounds.write(&mut out);
    for v in [1000, 3000, 0x80000001, 0, u32::try_from(envs.len() / 144)?] {
        out.u32(v);
    }
    for block in [bones, groups, names, meshes, envs, vb, ib] {
        out.extend(block);
    }
    Ok(out)
}

/// Skinned draw mesh tagged with an explicit GU draw group ID (`0..512`, e.g. sparse part-break
/// groups `[0..13, 15..25, 100..108]`).
pub struct GroupedSkinMesh {
    pub group_id: u16,
    pub mesh: MeshGroup,
}

/// Encode a skinned GU `MOD 0xD4` preserving arbitrary sparse draw group IDs (`0..512`).
pub fn encode_skinned_grouped(
    joints: &[Bone],
    objects: &[GroupedSkinMesh],
    material_names: &[String],
    logical: &[u8],
    layers: &SkinLayers,
) -> Result<Vec<u8>> {
    ensure!(joints.len() == logical.len(), "missing logical joint IDs");
    let mut remap = [255u8; 256];
    for (i, &id) in logical.iter().enumerate() {
        ensure!(
            id != 255 && remap[usize::from(id)] == 255,
            "duplicate or invalid logical joint"
        );
        remap[usize::from(id)] = i.try_into()?;
    }
    ensure!(
        !joints.is_empty() && joints.len() <= 255,
        "MOD needs 1..=255 bone records"
    );
    let materials = material_names.len();
    ensure!(
        materials <= 4096,
        "too many materials for a 12-bit MOD index"
    );
    ensure!(!objects.is_empty(), "expected at least one skinned draw");

    let mut bounds = Bounds::default();
    let mut group_bounds: BTreeMap<u16, Bounds> = BTreeMap::new();
    for g in objects {
        ensure!(g.group_id < 512, "invalid skinned draw group {}", g.group_id);
        ensure!(
            !g.mesh.vertices.is_empty() && g.mesh.vertices.len() <= u16::MAX as usize,
            "vertex count does not fit a MOD draw"
        );
        let gb = group_bounds.entry(g.group_id).or_default();
        for v in &g.mesh.vertices {
            gb.add(v.position);
            bounds.add(v.position);
        }
    }
    let group_count = group_bounds.len();
    let mut groups = Vec::with_capacity(32 * group_count);
    for (id, gb) in group_bounds {
        groups.u32(u32::from(id));
        groups.extend([0; 12]);
        groups.floats(gb.sphere());
    }

    let side = (bounds.hi - bounds.lo).max_element();
    let side = if side == 0. { 1. } else { side };
    let dequant =
        Mat4::from_scale_rotation_translation(Vec3::splat(side), glam::Quat::IDENTITY, bounds.lo);
    let mut vb = vec![];
    let mut ib = vec![];
    let mut meshes = vec![];
    let mut envs = vec![];
    let mut vertex_count = 0;
    let mut furthest = vec![0f32; joints.len()];

    for (obj_idx, gm) in objects.iter().enumerate() {
        let o = &gm.mesh;
        let stream = u32::try_from(vb.len())?;
        let (stride, layout) = layers.write_vertices(obj_idx, &o.vertices, bounds, side, &mut vb)?;
        vertex_count += o.vertices.len();
        for (&mat, indices) in &o.strips {
            ensure!(
                (mat as usize) < materials,
                "MOD material {mat} not in material table"
            );
            let start = u32::try_from(ib.len() / 2)?;
            let mut used = BTreeMap::<u8, Bounds>::new();
            let mut nweights = 0;
            let mut min = u16::MAX;
            let mut max = 0;
            for &i in indices {
                ib.u16(i);
                if i == u16::MAX {
                    continue;
                }
                min = min.min(i);
                max = max.max(i);
                let v = o
                    .vertices
                    .get(i as usize)
                    .context("strip index outside MOD vertices")?;
                let active = v.weights.iter().filter(|&&w| w > 0.).count();
                nweights = nweights.max(active);
                for (&b, &w) in v.bones.iter().zip(&v.weights) {
                    if w <= 0. {
                        continue;
                    }
                    ensure!(
                        (b as usize) < joints.len(),
                        "vertex refers to missing MOD bone {b}"
                    );
                    used.entry(b).or_default().add(v.position);
                    let bi = b as usize;
                    furthest[bi] =
                        furthest[bi].max(v.position.distance(joints[bi].world.w_axis.truncate()));
                }
            }
            ib.u16(u16::MAX);
            let mesh_id = u16::try_from(meshes.len() / 48 + 1)?;
            meshes.u16(0xefff);
            meshes.u16(o.vertices.len() as u16);
            for x in [
                0xff00_0000 | (mat << 12) | u32::from(gm.group_id),
                1 | ((nweights.max(3) as u32) << 3)
                    | (u32::from(*layers.sort_keys.get(&mat).unwrap_or(&0)) << 8)
                    | (stride << 16)
                    | (4 << 24),
                0,
                stream,
                layout,
                start,
                u32::try_from(indices.len())?,
                0,
            ] {
                meshes.u32(x);
            }
            meshes.extend([0, u8::try_from(used.len())?]);
            meshes.u16(mesh_id);
            meshes.u16(min);
            meshes.u16(max);
            meshes.u32(0);
            for (bone, b) in used {
                envelope(&mut envs, bone, b);
            }
        }
    }

    let mut bones = vec![];
    for (i, b) in joints.iter().enumerate() {
        bones.extend([logical[i], b.parent.unwrap_or(255), i as u8, 0]);
        let p = b.local.w_axis.truncate();
        bones.floats([furthest[i], p.length(), p.x, p.y, p.z]);
    }
    for b in joints {
        bones.floats(b.local.to_cols_array());
    }
    for b in joints {
        bones.floats((b.world.inverse() * dequant).to_cols_array());
    }
    bones.extend(remap);
    let mut names = vec![];
    for s in material_names {
        let mut name = [0; 128];
        ensure!(
            s.len() < 128 && !s.as_bytes().contains(&0),
            "material name cannot fit the 128-byte MOD field"
        );
        name[..s.len()].copy_from_slice(s.as_bytes());
        names.extend(name);
    }
    let mut out = b"MOD\0".to_vec();
    out.u16(0xd4);
    out.u16(joints.len() as u16);
    out.u16(u16::try_from(meshes.len() / 48)?);
    out.u16(materials as u16);
    for n in [vertex_count, ib.len() / 2, 0, vb.len(), 0, group_count] {
        out.u32(u32::try_from(n)?);
    }
    let mut pos = 0x84usize;
    for size in [
        bones.len(),
        groups.len(),
        names.len(),
        meshes.len() + envs.len(),
        vb.len(),
        ib.len(),
        0,
    ] {
        out.u32(u32::try_from(pos)?);
        pos += size;
    }
    out.floats(bounds.sphere());
    bounds.write(&mut out);
    for v in [1000, 3000, 0x80000001, 0, u32::try_from(envs.len() / 144)?] {
        out.u32(v);
    }
    for block in [bones, groups, names, meshes, envs, vb, ib] {
        out.extend(block);
    }
    Ok(out)
}

/// Unskinned prop, using the existing 28-byte prop vertex declaration.
pub fn static_prop(o: &MeshGroup, names: &[String]) -> Result<Vec<u8>> {
    static_prop_parts(&o.vertices, &single_group(o), names)
}

/// Unskinned prop supporting explicit (possibly sparse, e.g. `[0, 100]`) draw group IDs.
pub fn static_prop_parts(
    vertices: &[Vertex],
    parts: &[StaticPart<'_>],
    names: &[String],
) -> Result<Vec<u8>> {
    let mut vb = Vec::new();
    for v in vertices {
        vb.floats(v.position.to_array());
        for x in v.normal.extend(0.).to_array() {
            vb.push((x.clamp(-1., 1.) * 127.).round() as i8 as u8);
        }
        // 0x5e7f2030 uses the signed tangent at +16 for normal-mapped props.
        vb.extend(if v.tangent == Vec3::ZERO {
            [255; 4]
        } else {
            packed_tangent(v)
        });
        for x in [v.uv.x, v.uv.y, v.uv.x, v.uv.y] {
            vb.u16(f16::from_f32(x).to_bits());
        }
    }
    static_model_inner(vertices, parts, names, vb, StaticDraw::PROP)
}

/// A single group of model-particle draws. Missing colors select neutral white.
pub fn particle_mesh(
    o: &MeshGroup,
    names: &[String],
    colors: Option<&[[u8; 4]]>,
) -> Result<Vec<u8>> {
    particle_parts(&o.vertices, &single_group(o), names, colors)
}

/// The particle shader decodes UNORM8 x as x / (1.001 - x) for RGB.
/// Invert that operation for linear colors and pass alpha through unchanged.
pub fn particle_rgba([r, g, b, a]: [f32; 4]) -> [u8; 4] {
    let [r, g, b] = [r, g, b].map(|c| {
        let c = c.clamp(0., 1.);
        (255. * 1.001 * c / (1. + c)).round() as u8
    });
    [r, g, b, (255. * a.clamp(0., 1.)).round() as u8]
}

/// Each static draw has an independent group ID and material slot. GU model
/// emitters look up the first draw with the requested group (0xB49090).
pub struct StaticPart<'a> {
    pub group: u16,
    pub material: u32,
    pub strip: &'a [u16],
}

fn single_group(o: &MeshGroup) -> Vec<StaticPart<'_>> {
    o.strips
        .iter()
        .map(|(&material, strip)| StaticPart {
            group: 0,
            material,
            strip,
        })
        .collect()
}

/// Write pre-encoded colors and preserve each draw's material and group ID.
/// Groups may be sparse. Use `particle_rgba` for linear color inputs.
pub fn particle_parts(
    vertices: &[Vertex],
    parts: &[StaticPart<'_>],
    names: &[String],
    colors: Option<&[[u8; 4]]>,
) -> Result<Vec<u8>> {
    ensure!(
        colors.is_none_or(|c| c.len() == vertices.len()),
        "effect vertex color count mismatch"
    );
    let white = particle_rgba([1.; 4]);
    let mut vb = Vec::with_capacity(24 * vertices.len());
    for (i, v) in vertices.iter().enumerate() {
        vb.floats(v.position.to_array());
        let [x, y, z] = v
            .normal
            .to_array()
            .map(|n| ((n.clamp(-1., 1.) + 1.) * 511.5).round() as u32);
        vb.u32(x | y << 10 | z << 20 | 3 << 30);
        vb.u16(f16::from_f32(v.uv.x).to_bits());
        vb.u16(f16::from_f32(v.uv.y).to_bits());
        vb.extend(colors.map_or(white, |c| c[i]));
    }
    static_model_inner(vertices, parts, names, vb, StaticDraw::EFFECT)
}

/// Model-space static stage vertex (`IANonSkinBC`, 24 bytes).
#[derive(Clone, Copy, Debug)]
pub struct StageVertex {
    pub position: Vec3,
    pub normal: Vec3,
    pub uv: Vec2,
    /// GU stage vertex color (`[0x7f, 0x7f, 0x7f, 0xff]` = neutral 1.0x white).
    pub color: [u8; 4],
}

impl StageVertex {
    pub const NEUTRAL_COLOR: [u8; 4] = [0x7f, 0x7f, 0x7f, 0xff];

    pub fn encode_rgba(rgba: [f32; 4]) -> [u8; 4] {
        [
            (127.0 * rgba[0].clamp(0.0, 1.0)).round() as u8,
            (127.0 * rgba[1].clamp(0.0, 1.0)).round() as u8,
            (127.0 * rgba[2].clamp(0.0, 1.0)).round() as u8,
            (255.0 * rgba[3].clamp(0.0, 1.0)).round() as u8,
        ]
    }
}

/// Static stage draw group with per-vertex colors and pass-sort hint.
pub struct StageMeshGroup {
    pub vertices: Vec<StageVertex>,
    pub strips: BTreeMap<u32, Vec<u16>>,
    pub transparent: bool,
}

/// Unskinned stage terrain with multiple draw groups, using the native
/// 24-byte `IANonSkinBC` (`0x207d603b`) static stage vertex declaration.
pub fn static_stage(objects: &[MeshGroup], names: &[String]) -> Result<Vec<u8>> {
    let colored: Vec<StageMeshGroup> = objects
        .iter()
        .map(|o| StageMeshGroup {
            vertices: o
                .vertices
                .iter()
                .map(|v| StageVertex {
                    position: v.position,
                    normal: v.normal,
                    uv: v.uv,
                    color: StageVertex::NEUTRAL_COLOR,
                })
                .collect(),
            strips: o.strips.clone(),
            transparent: false,
        })
        .collect();
    static_stage_colored(&colored, names)
}

/// Static stage draw group with an explicit GU `PartsDisp` group ID (`0..=4095`).
pub struct GroupedStageMesh {
    pub group_id: u16,
    pub mesh: StageMeshGroup,
}

/// Encode unskinned stage meshes with per-vertex RGBA colors and opaque/transparent pass flags.
pub fn static_stage_colored(objects: &[StageMeshGroup], names: &[String]) -> Result<Vec<u8>> {
    let grouped: Vec<(u16, &StageMeshGroup)> = objects.iter().map(|o| (0u16, o)).collect();
    encode_static_stage_grouped(&grouped, names, &BTreeMap::new())
}

/// Encode unskinned stage meshes preserving sparse GU draw group IDs (e.g. `0, 50, 51, 52`).
pub fn static_stage_colored_grouped(
    objects: &[GroupedStageMesh],
    names: &[String],
) -> Result<Vec<u8>> {
    static_stage_grouped_with_normals(objects, names, &BTreeMap::new())
}

/// Use retail terrain streams for the normal-mapped materials in each batch.
pub fn static_stage_grouped_with_normals(
    objects: &[GroupedStageMesh],
    names: &[String],
    normals: &BTreeMap<u32, usize>,
) -> Result<Vec<u8>> {
    let grouped: Vec<(u16, &StageMeshGroup)> =
        objects.iter().map(|g| (g.group_id, &g.mesh)).collect();
    encode_static_stage_grouped(&grouped, names, normals)
}

fn encode_static_stage_grouped(
    objects: &[(u16, &StageMeshGroup)],
    names: &[String],
    normals: &BTreeMap<u32, usize>,
) -> Result<Vec<u8>> {
    ensure!(
        !objects.is_empty(),
        "expected at least one stage draw group"
    );
    ensure!(
        names.len() <= 4096,
        "too many materials for a 12-bit MOD index"
    );
    let mut b = Bounds::default();
    let mut group_bounds: BTreeMap<u16, Bounds> = BTreeMap::new();
    let mut vb = Vec::new();
    let mut meshes = Vec::new();
    let mut ib = Vec::new();
    let mut env = Vec::new();
    let mut total_verts = 0usize;
    let mut mesh_count = 0usize;
    let mut trans_rank = 0u32;
    for &(group_id, o) in objects {
        ensure!(
            group_id < 4096,
            "stage MOD group {group_id} exceeds 12-bit limit"
        );
        ensure!(
            !o.vertices.is_empty() && o.vertices.len() <= u16::MAX as usize,
            "stage group vertex count does not fit a MOD draw"
        );
        let mapped = o.strips.keys().any(|m| normals.contains_key(m));
        ensure!(
            !mapped || o.strips.keys().all(|m| normals.contains_key(m)),
            "mixed stage vertex declarations in one batch"
        );
        let stream = u32::try_from(vb.len())?;
        let gb = group_bounds.entry(group_id).or_default();
        for v in &o.vertices {
            b.add(v.position);
            gb.add(v.position);
            vb.floats(v.position.to_array());
            let uv = [f16::from_f32(v.uv.x).to_bits(), f16::from_f32(v.uv.y).to_bits()];
            if mapped {
                // m16a00d-rock01: signed normal, fixed terrain tangent,
                // matching UV0/UV1, then vertex color at +28.
                vb.extend(v.normal.to_array().map(|n| (n.clamp(-1., 1.) * 127.).round() as i8 as u8));
                vb.push(0xff);
                vb.extend([0x49, 0x49, 0x49, 0x7f]);
                vb.u16(uv[0]);
                vb.u16(uv[1]);
            } else {
                let [x, y, z] = v.normal.to_array()
                    .map(|n| ((n.clamp(-1., 1.) + 1.) * 511.5).round() as u32);
                vb.u32(x | y << 10 | z << 20 | 3 << 30);
            }
            vb.u16(uv[0]);
            vb.u16(uv[1]);
            vb.extend(v.color);
        }
        total_verts += o.vertices.len();
        let fmt = if mapped {
            StaticDraw::STAGE_NORMAL
        } else if o.transparent {
            StaticDraw::EFFECT
        } else {
            StaticDraw::STAGE
        };
        let draw_word = if o.transparent {
            let sort_byte = 0x10 + trans_rank.min(0xdf);
            trans_rank += 1;
            (fmt.draw & 0xffff_00ff) | (sort_byte << 8)
        } else {
            fmt.draw
        };
        for (&material, strip) in &o.strips {
            ensure!(
                (material as usize) < names.len(),
                "stage MOD material {material} out of range ({})",
                names.len()
            );
            let mut mb = Bounds::default();
            let verts = strip.iter().copied().filter(|&i| i != u16::MAX);
            for i in verts.clone() {
                mb.add(o.vertices[usize::from(i)].position);
            }
            let min = verts.clone().min().context("empty static stage draw")?;
            let max = verts.max().unwrap();
            mesh_count += 1;
            meshes.u16(fmt.mesh_flags);
            meshes.u16(o.vertices.len().try_into()?);
            for n in [
                0xff00_0000 | (material << 12) | u32::from(group_id),
                draw_word,
                0,
                stream,
                fmt.vertex_layout,
                (ib.len() / 2) as u32,
                strip.len() as u32,
                0,
            ] {
                meshes.u32(n);
            }
            meshes.extend([0, 1]);
            meshes.u16(u16::try_from(env.len() / 144 + 1)?);
            meshes.u16(min);
            meshes.u16(max);
            meshes.u32(0);
            for &i in strip {
                ib.u16(i);
            }
            ib.u16(u16::MAX);
            envelope(&mut env, 255, mb);
        }
    }
    let group_count = group_bounds.len();
    let mut groups = Vec::with_capacity(32 * group_count);
    for (gid, gb) in group_bounds {
        groups.u32(u32::from(gid));
        groups.extend([0; 12]);
        groups.floats(if group_count == 1 {
            b.sphere()
        } else {
            gb.sphere()
        });
    }
    let mut materials = Vec::with_capacity(128 * names.len());
    for name in names {
        let mut row = [0; 128];
        ensure!(
            name.len() < 128 && !name.as_bytes().contains(&0),
            "material name cannot fit the 128-byte MOD field"
        );
        row[..name.len()].copy_from_slice(name.as_bytes());
        materials.extend(row);
    }
    let mut out = b"MOD\0".to_vec();
    out.u16(0xd4);
    out.u16(0);
    out.u16(mesh_count.try_into()?);
    out.u16(names.len().try_into()?);
    for v in [total_verts, ib.len() / 2, 0, vb.len(), 0, group_count] {
        out.u32(v.try_into()?);
    }
    out.u32(0);
    let mut pos = 0x84usize;
    for size in [
        groups.len(),
        materials.len(),
        meshes.len() + env.len(),
        vb.len(),
        ib.len(),
        0,
    ] {
        out.u32(pos.try_into()?);
        pos += size;
    }
    out.floats(b.sphere());
    b.write(&mut out);
    for v in [
        1000,
        3000,
        StaticDraw::STAGE.model_flags,
        0,
        mesh_count.try_into()?,
    ] {
        out.u32(v);
    }
    for data in [groups, materials, meshes, env, vb, ib] {
        out.extend(data);
    }
    Ok(out)
}

struct StaticDraw {
    vertex_layout: u32,
    draw: u32,
    mesh_flags: u16,
    model_flags: u32,
}

impl StaticDraw {
    const PROP: Self = Self {
        vertex_layout: 0x5e7f2030,
        draw: 0x441c0001,
        mesh_flags: 0xefff,
        model_flags: 0x80000001,
    };
    // Model particles share this vertex layout with the MaterialStd EFL
    // permutation. GU includes the draw word's second byte in the sort key.
    const EFFECT: Self = Self {
        vertex_layout: 0x207d603b,
        draw: 0x04189a01,
        mesh_flags: 0xe4c1,
        model_flags: 1,
    };
    // IANonSkinTBNC is used for both opaque terrain and blended draws (m06a07d).
    const STAGE_NORMAL: Self = Self {
        vertex_layout: 0x926f_d032,
        draw: 0x0420_0001,
        ..Self::STAGE
    };
    const STAGE: Self = Self {
        vertex_layout: 0x207d603b,
        draw: 0x04180101,
        mesh_flags: 0xe5c5,
        model_flags: 0x80000001,
    };
}

fn static_model_inner(
    vertices: &[Vertex],
    parts: &[StaticPart<'_>],
    names: &[String],
    vb: Vec<u8>,
    format: StaticDraw,
) -> Result<Vec<u8>> {
    let mut b = Bounds::default();
    for v in vertices {
        b.add(v.position);
    }
    let mut bounds = BTreeMap::<u16, Bounds>::new();
    let mut materials = vec![];
    for name in names {
        let mut row = [0; 128];
        row[..name.len()].copy_from_slice(name.as_bytes());
        materials.extend(row);
    }
    let mut meshes = vec![];
    let mut ib = vec![];
    let mut env = vec![];
    for &StaticPart {
        group,
        material,
        strip,
    } in parts
    {
        ensure!(
            group < 4096 && material < 4096 && (material as usize) < names.len(),
            "invalid static draw binding"
        );
        let mut mb = Bounds::default();
        let group_bounds = bounds.entry(group).or_default();
        let verts = strip.iter().copied().filter(|&i| i != u16::MAX);
        for i in verts.clone() {
            let p = vertices
                .get(usize::from(i))
                .context("invalid static index")?
                .position;
            mb.add(p);
            group_bounds.add(p);
        }
        meshes.u16(format.mesh_flags);
        meshes.u16(vertices.len().try_into()?);
        for n in [
            0xff00_0000 | material << 12 | u32::from(group),
            format.draw,
            0,
            0,
            format.vertex_layout,
            (ib.len() / 2) as u32,
            strip.len() as u32,
            0,
        ] {
            meshes.u32(n);
        }
        meshes.extend([0, 1]);
        meshes.u16((env.len() / 144 + 1) as u16);
        meshes.u16(verts.clone().min().context("empty static draw")?);
        meshes.u16(verts.max().unwrap());
        meshes.u32(0);
        for &i in strip {
            ib.u16(i);
        }
        ib.u16(u16::MAX);
        envelope(&mut env, 255, mb);
    }
    let group_count = bounds.len();
    let mut groups = Vec::with_capacity(32 * group_count);
    for (id, group) in bounds {
        groups.u32(u32::from(id));
        groups.extend([0; 12]);
        groups.floats(if group_count == 1 {
            b.sphere()
        } else {
            group.sphere()
        });
    }
    let mut out = b"MOD\0".to_vec();
    out.u16(0xd4);
    out.u16(0);
    out.u16(parts.len().try_into()?);
    out.u16(names.len().try_into()?);
    for v in [vertices.len(), ib.len() / 2, 0, vb.len(), 0, group_count] {
        out.u32(v.try_into()?);
    }
    out.u32(0);
    let mut pos = 0x84;
    for size in [
        groups.len(),
        materials.len(),
        meshes.len() + env.len(),
        vb.len(),
        ib.len(),
        0,
    ] {
        out.u32(pos as u32);
        pos += size;
    }
    out.floats(b.sphere());
    b.write(&mut out);
    for v in [1000, 3000, format.model_flags, 0, parts.len() as u32] {
        out.u32(v);
    }
    for data in [groups, materials, meshes, env, vb, ib] {
        out.extend(data);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn particle_rgb_inverts_shader_decode_without_changing_alpha() {
        assert_eq!(
            particle_rgba([1., 109. / 255., 25. / 255., 0.5]),
            [128, 76, 23, 128]
        );
        for byte in 0..=255u8 {
            let source = f32::from(byte) / 255.;
            let [r, g, b, alpha] = particle_rgba([source; 4]);
            assert_eq!((g, b, alpha), (r, r, byte));
            let x = f32::from(r) / 255.;
            assert!((x / (1.001 - x) - source).abs() < 0.008);
        }
    }

    fn tri(x0: f32) -> StageMeshGroup {
        StageMeshGroup {
            vertices: vec![
                StageVertex {
                    position: Vec3::new(x0, 0.0, 0.0),
                    normal: Vec3::Y,
                    uv: Vec2::new(0.0, 0.0),
                    color: StageVertex::NEUTRAL_COLOR,
                },
                StageVertex {
                    position: Vec3::new(x0 + 10.0, 0.0, 0.0),
                    normal: Vec3::Y,
                    uv: Vec2::new(1.0, 0.0),
                    color: StageVertex::NEUTRAL_COLOR,
                },
                StageVertex {
                    position: Vec3::new(x0, 0.0, 10.0),
                    normal: Vec3::Y,
                    uv: Vec2::new(0.0, 1.0),
                    color: StageVertex::NEUTRAL_COLOR,
                },
            ],
            strips: BTreeMap::from([(0u32, vec![0, 1, 2])]),
            transparent: false,
        }
    }

    #[test]
    fn transparent_stage_normals_keep_their_vertex_layout_and_sort_order() {
        let names = vec!["mapped".into(), "plain".into()];
        let normals = BTreeMap::from([(0, 0)]);
        let mut mesh = tri(0.);
        mesh.transparent = true;
        let encode = |mesh: &StageMeshGroup| {
            encode_static_stage_grouped(&[(0, mesh)], &names, &normals)
        };
        let data = encode(&mesh).unwrap();
        let word = |at: usize| u32::from_le_bytes(data[at..at + 4].try_into().unwrap());
        let row = word(48) as usize;
        assert_eq!(word(row + 20), 0x926f_d032);
        assert_eq!(word(row + 8), 0x0420_1001);
        mesh.strips.insert(1, vec![0, 1, 2]);
        assert!(encode(&mesh).is_err());
    }

    #[test]
    fn static_stage_colored_grouped_preserves_sparse_group_ids() {
        let names = vec!["mat0".to_string()];
        let single_a = static_stage_colored(&[tri(0.0)], &names).unwrap();
        let single_b = static_stage_colored_grouped(
            &[GroupedStageMesh {
                group_id: 0,
                mesh: tri(0.0),
            }],
            &names,
        )
        .unwrap();
        assert_eq!(single_a, single_b);

        let sparse = static_stage_colored_grouped(
            &[
                GroupedStageMesh {
                    group_id: 0,
                    mesh: tri(0.0),
                },
                GroupedStageMesh {
                    group_id: 51,
                    mesh: tri(100.0),
                },
                GroupedStageMesh {
                    group_id: 52,
                    mesh: tri(200.0),
                },
            ],
            &names,
        )
        .unwrap();
        let u32_at = |o: usize| u32::from_le_bytes(sparse[o..o + 4].try_into().unwrap());
        assert_eq!(&sparse[..4], b"MOD\0");
        assert_eq!(u32_at(0x20), 3);
        let group_off = u32_at(0x28) as usize;
        let mesh_off = u32_at(0x30) as usize;
        let gids: Vec<u32> = (0..3).map(|i| u32_at(group_off + i * 32)).collect();
        assert_eq!(gids, vec![0, 51, 52]);
        let mgids: Vec<u32> = (0..3).map(|i| u32_at(mesh_off + i * 48 + 4) & 0xfff).collect();
        assert_eq!(mgids, vec![0, 51, 52]);
    }

    #[test]
    fn encode_skinned_grouped_preserves_sparse_part_break_groups() {
        let joint = Bone {
            parent: None,
            local: Mat4::IDENTITY,
            world: Mat4::IDENTITY,
        };
        let make_mesh = |x0: f32| MeshGroup {
            vertices: vec![
                Vertex {
                    position: Vec3::new(x0, 0.0, 0.0),
                    normal: Vec3::Y,
                    uv: Vec2::ZERO,
                    tangent: Vec3::X,
                    bitangent: Vec3::Z,
                    bones: [0, 0, 0, 0],
                    weights: [1.0, 0.0, 0.0, 0.0],
                },
                Vertex {
                    position: Vec3::new(x0 + 10.0, 0.0, 0.0),
                    normal: Vec3::Y,
                    uv: Vec2::X,
                    tangent: Vec3::X,
                    bitangent: Vec3::Z,
                    bones: [0, 0, 0, 0],
                    weights: [1.0, 0.0, 0.0, 0.0],
                },
                Vertex {
                    position: Vec3::new(x0, 0.0, 10.0),
                    normal: Vec3::Y,
                    uv: Vec2::Y,
                    tangent: Vec3::X,
                    bitangent: Vec3::Z,
                    bones: [0, 0, 0, 0],
                    weights: [1.0, 0.0, 0.0, 0.0],
                },
            ],
            strips: BTreeMap::from([(0u32, vec![0, 1, 2])]),
        };
        let names = vec!["mat0".to_string()];
        let out = encode_skinned_grouped(
            &[joint],
            &[
                GroupedSkinMesh { group_id: 0, mesh: make_mesh(0.0) },
                GroupedSkinMesh { group_id: 15, mesh: make_mesh(20.0) },
                GroupedSkinMesh { group_id: 100, mesh: make_mesh(40.0) },
            ],
            &names,
            &[200],
            &SkinLayers::default(),
        )
        .unwrap();
        let u32_at = |o: usize| u32::from_le_bytes(out[o..o + 4].try_into().unwrap());
        assert_eq!(u32_at(0x20), 3);
        let group_off = u32_at(0x28) as usize;
        let mesh_off = u32_at(0x30) as usize;
        let gids: Vec<u32> = (0..3).map(|i| u32_at(group_off + i * 32)).collect();
        assert_eq!(gids, vec![0, 15, 100]);
        let mgids: Vec<u32> = (0..3).map(|i| u32_at(mesh_off + i * 48 + 4) & 0xfff).collect();
        assert_eq!(mgids, vec![0, 15, 100]);
    }
}
