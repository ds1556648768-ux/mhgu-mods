//! Switch MHGU `rCollision` (`SBC\xff`, version `2015021600`) codec.
//!
//! Emits and decodes the retail stage layout (`v59 = 0` top-level `BVHC`,
//! `v60 = 2` per-object `grco` flat 2D XZ grid + per-pair AABBs), supporting
//! multiple `StageAttr` material rows (`face.stage_index` at `+18`) and all 5
//! stage collision roles (`-a-g00`, `-a-w00`, `-a-g00-shell`, `-a-w00-shell`, `-a-cam`).
use anyhow::{Context, Result, ensure};
use std::collections::HashMap;

/// Unconditional walkable stone ground (`m16a00d-a-g00` / `m02` permanent floor).
pub const GROUND_STAGE_STONE: [u32; 8] = [0x0200_0000, 0x0100_0001, 1, 0, 0, 0, 0, 0];
/// Unconditional walkable dirt/soil ground (`m02` dirt floor).
pub const GROUND_STAGE_DIRT: [u32; 8] = [0x0200_0000, 0x0100_0002, 1, 0, 0, 0, 0, 0];
/// Unconditional walkable grass ground (`m02` grass floor).
pub const GROUND_STAGE_GRASS: [u32; 8] = [0x0200_0000, 0x0100_0004, 1, 0, 0, 0, 0, 0];
/// Unconditional walkable wood/tent ground (`m16a00d-a-g00` stage[0]).
pub const GROUND_STAGE_WOOD: [u32; 8] = [0x0200_0000, 0x0100_000a, 1, 0, 0, 0, 0, 0];
/// Default permanent ground stage row (stone).
pub const GROUND_STAGE: [u32; 8] = GROUND_STAGE_STONE;

/// Blocking wall collision stage row (`-a-w00`).
pub const WALL_STAGE: [u32; 8] = [0x0200_0051, 0, 1, 0, 0, 0, 0, 0];
/// Projectile/shell ground collision stage row (`-a-g00-shell`).
pub const SHELL_GROUND_STAGE: [u32; 8] = [0x0200_0000, 0x0100_0001, 1, 0, 0, 0, 0, 0];
/// Projectile/shell wall collision stage row (`-a-w00-shell`).
pub const SHELL_WALL_STAGE: [u32; 8] = [0x0200_003f, 0, 1, 0, 0, 0, 0, 0];
/// Camera floor/wall collision stage row (`-a-cam`).
pub const CAMERA_STAGE: [u32; 8] = [0x0200_0000, 0, 1, 0, 0, 0, 0, 0];

/// Default surface edge attribute for walkable ground faces.
pub const GROUND_SURFACE_ATTR: u32 = 0x0000_0101;
/// Default surface edge attribute for blocking wall faces.
pub const WALL_SURFACE_ATTR: u32 = 0x0001_0002;
/// Default surface attribute for camera collision faces (`m16a00d-a-cam` / `m16a01d-a-cam`).
pub const CAMERA_SURFACE_ATTR: u32 = 0x0000_0100;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CollisionTriangle {
    pub v: [[f32; 3]; 3],
    pub surface_attr: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StageCollisionTriangle {
    pub v: [[f32; 3]; 3],
    pub stage_index: u16,
    pub surface_attr: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Aabb {
    pub min: [f32; 3],
    pub max: [f32; 3],
}

impl Aabb {
    fn empty() -> Self {
        Self {
            min: [f32::INFINITY; 3],
            max: [f32::NEG_INFINITY; 3],
        }
    }
    fn include_point(&mut self, p: [f32; 3]) {
        for k in 0..3 {
            self.min[k] = self.min[k].min(p[k]);
            self.max[k] = self.max[k].max(p[k]);
        }
    }
    fn from_tri(v: &[[f32; 3]; 3]) -> Self {
        let mut b = Self::empty();
        for &p in v {
            b.include_point(p);
        }
        for k in 0..3 {
            if (b.max[k] - b.min[k]).abs() < 1.0 {
                b.min[k] -= 0.5;
                b.max[k] += 0.5;
            }
        }
        b
    }
}

/// 112-byte 4-way QBVH node (`BVHC` type 1).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct QbvhNode {
    pub child_types: [u8; 4],
    pub child_indices: [u16; 4],
    pub pad: u32,
    pub min_x: [f32; 4],
    pub min_y: [f32; 4],
    pub min_z: [f32; 4],
    pub max_x: [f32; 4],
    pub max_y: [f32; 4],
    pub max_z: [f32; 4],
}

impl QbvhNode {
    fn write(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.child_types);
        for &idx in &self.child_indices {
            out.extend_from_slice(&idx.to_le_bytes());
        }
        out.extend_from_slice(&self.pad.to_le_bytes());
        for arr in [
            &self.min_x,
            &self.min_y,
            &self.min_z,
            &self.max_x,
            &self.max_y,
            &self.max_z,
        ] {
            for &f in arr {
                out.extend_from_slice(&f.to_le_bytes());
            }
        }
    }
}

fn write_bvhc(out: &mut Vec<u8>, bbox: Aabb, nodes: &[QbvhNode]) {
    out.extend_from_slice(b"BVHC");
    out.extend_from_slice(&2008_1201_00u32.to_le_bytes());
    out.extend_from_slice(&1u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    for f in [bbox.min[0], bbox.min[1], bbox.min[2], 0.0] {
        out.extend_from_slice(&f.to_le_bytes());
    }
    for f in [bbox.max[0], bbox.max[1], bbox.max[2], 0.0] {
        out.extend_from_slice(&f.to_le_bytes());
    }
    out.extend_from_slice(&(nodes.len() as u32).to_le_bytes());
    out.extend_from_slice(&[0u8; 12]);
    for node in nodes {
        node.write(out);
    }
}

/// Build an MHGU `SBC\xff` (`rCollision`, version `2015021600`) binary with one `StageAttr` row.
pub fn build_sbc(triangles: &[CollisionTriangle], stage_row: [u32; 8]) -> Result<Vec<u8>> {
    let converted: Vec<StageCollisionTriangle> = triangles
        .iter()
        .map(|t| StageCollisionTriangle {
            v: t.v,
            stage_index: 0,
            surface_attr: t.surface_attr,
        })
        .collect();
    build_sbc_multi(&converted, &[stage_row])
}

/// One toggleable collision object group inside an `SBC\xff` (`rCollision`) file.
///
/// `group_id == 0` is permanent stage collision; `group_id >= 1` matches `uKowareObj::mId`
/// (`sub_C46CFC` disables the object whose `SBCInfo` field at `+68` equals `mId`).
#[derive(Clone, Copy, Debug)]
pub struct SbcObjectGroup<'a> {
    pub group_id: u32,
    pub triangles: &'a [StageCollisionTriangle],
}

fn build_object_qbvh(obj_boxes: &[Aabb], nodes: &mut Vec<QbvhNode>, indices: &[u16]) -> (u16, Aabb) {
    let node_idx = nodes.len() as u16;
    nodes.push(QbvhNode {
        child_types: [0; 4],
        child_indices: [0; 4],
        pad: 0,
        min_x: [0.0; 4],
        min_y: [0.0; 4],
        min_z: [0.0; 4],
        max_x: [0.0; 4],
        max_y: [0.0; 4],
        max_z: [0.0; 4],
    });

    let mut mask = 0u8;
    let mut child_indices = [0u16; 4];
    let mut lane_boxes = [Aabb::empty(); 4];
    let mut node_box = Aabb::empty();

    if indices.len() <= 4 {
        for (lane, &oi) in indices.iter().enumerate() {
            mask |= 1u8 << (lane + 4);
            child_indices[lane] = oi;
            lane_boxes[lane] = obj_boxes[oi as usize];
            node_box.include_point(lane_boxes[lane].min);
            node_box.include_point(lane_boxes[lane].max);
        }
    } else {
        // Put up to 3 objects directly as leaves and recurse on the remainder in lane 3,
        // matching retail MHGU `m01a03d-a-g00-shell` (`0x78` = 3 leaves + 1 internal child).
        for lane in 0..3 {
            let oi = indices[lane];
            mask |= 1u8 << (lane + 4);
            child_indices[lane] = oi;
            lane_boxes[lane] = obj_boxes[oi as usize];
            node_box.include_point(lane_boxes[lane].min);
            node_box.include_point(lane_boxes[lane].max);
        }
        let (sub_idx, sub_box) = build_object_qbvh(obj_boxes, nodes, &indices[3..]);
        mask |= 1u8 << 3;
        child_indices[3] = sub_idx;
        lane_boxes[3] = sub_box;
        node_box.include_point(sub_box.min);
        node_box.include_point(sub_box.max);
    }

    // Pad unused lanes with lane 0's bounds (matching retail `m16a01d-a-w00` / `m01a03d-a-g00-shell`).
    for lane in 0..4 {
        let is_used = ((mask >> (lane + 4)) & 1) != 0 || ((mask >> lane) & 1) != 0;
        if !is_used {
            lane_boxes[lane] = lane_boxes[0];
        }
    }

    let node = &mut nodes[node_idx as usize];
    node.child_types = [mask; 4];
    node.child_indices = child_indices;
    for lane in 0..4 {
        node.min_x[lane] = lane_boxes[lane].min[0];
        node.min_y[lane] = lane_boxes[lane].min[1];
        node.min_z[lane] = lane_boxes[lane].min[2];
        node.max_x[lane] = lane_boxes[lane].max[0];
        node.max_y[lane] = lane_boxes[lane].max[1];
        node.max_z[lane] = lane_boxes[lane].max[2];
    }

    (node_idx, node_box)
}

/// Build an MHGU `SBC\xff` (`rCollision`, version `2015021600`) binary with multiple `StageAttr` rows.
pub fn build_sbc_multi(
    triangles: &[StageCollisionTriangle],
    stage_rows: &[[u32; 8]],
) -> Result<Vec<u8>> {
    build_sbc_groups(
        &[SbcObjectGroup {
            group_id: 0,
            triangles,
        }],
        stage_rows,
    )
}

/// Build an MHGU `SBC\xff` (`rCollision`, version `2015021600`) binary with one or more toggleable
/// object groups (`SBCInfo` entries with `group_id` at offset `+68`, top-level `BVHC`, and
/// per-object `grco` grids).
pub fn build_sbc_groups(
    groups: &[SbcObjectGroup<'_>],
    stage_rows: &[[u32; 8]],
) -> Result<Vec<u8>> {
    let non_empty: Vec<&SbcObjectGroup<'_>> =
        groups.iter().filter(|g| !g.triangles.is_empty()).collect();
    ensure!(!non_empty.is_empty(), "SBC requires at least one non-empty object group");
    ensure!(!stage_rows.is_empty(), "SBC requires at least one StageAttr row");
    ensure!(
        non_empty.len() <= u16::MAX as usize,
        "SBC supports at most 65535 objects"
    );
    ensure!(
        stage_rows.len() <= u16::MAX as usize,
        "SBC supports at most 65535 StageAttr rows"
    );

    struct BuiltObject {
        group_id: u32,
        bbox: Aabb,
        pair_start: u32,
        pair_count: u32,
        face_start: u32,
        face_count: u32,
        vert_start: u32,
        vert_count: u32,
        verts: Vec<[f32; 3]>,
        face_verts: Vec<[u16; 3]>,
        face_normals: Vec<[f32; 3]>,
        stage_indices: Vec<u16>,
        surface_attrs: Vec<u32>,
        prim_boxes: Vec<Aabb>,
        nx: usize,
        nz: usize,
        cell_headers: Vec<(u32, u32)>,
        flat_indices: Vec<u16>,
    }

    let mut built_objects: Vec<BuiltObject> = Vec::with_capacity(non_empty.len());
    let mut total_box = Aabb::empty();
    let mut total_pairs: u32 = 0;
    let mut total_faces: u32 = 0;
    let mut total_verts: u32 = 0;

    for (gi, grp) in non_empty.iter().enumerate() {
        ensure!(
            grp.triangles.len() <= u16::MAX as usize,
            "SBC object {gi} exceeds 65535 triangles"
        );
        let mut verts: Vec<[f32; 3]> = Vec::new();
        let mut vmap: HashMap<(i32, i32, i32), u16> = HashMap::new();
        let mut face_verts: Vec<[u16; 3]> = Vec::with_capacity(grp.triangles.len());
        let mut face_normals: Vec<[f32; 3]> = Vec::with_capacity(grp.triangles.len());
        let mut stage_indices: Vec<u16> = Vec::with_capacity(grp.triangles.len());
        let mut surface_attrs: Vec<u32> = Vec::with_capacity(grp.triangles.len());
        let mut prim_boxes: Vec<Aabb> = Vec::with_capacity(grp.triangles.len());
        let mut obj_box = Aabb::empty();

        for (ti, tri) in grp.triangles.iter().enumerate() {
            ensure!(
                (tri.stage_index as usize) < stage_rows.len(),
                "object {gi} triangle {ti} references out-of-range stage_index {}",
                tri.stage_index
            );
            let mut idx = [0u16; 3];
            for (k, &p) in tri.v.iter().enumerate() {
                let key = (
                    (p[0] * 10.0).round() as i32,
                    (p[1] * 10.0).round() as i32,
                    (p[2] * 10.0).round() as i32,
                );
                let vi = if let Some(&existing) = vmap.get(&key) {
                    existing
                } else {
                    ensure!(verts.len() < u16::MAX as usize, "SBC object vertex limit exceeded");
                    let id = verts.len() as u16;
                    verts.push(p);
                    vmap.insert(key, id);
                    id
                };
                idx[k] = vi;
                obj_box.include_point(p);
            }
            let e1 = [
                tri.v[1][0] - tri.v[0][0],
                tri.v[1][1] - tri.v[0][1],
                tri.v[1][2] - tri.v[0][2],
            ];
            let e2 = [
                tri.v[2][0] - tri.v[0][0],
                tri.v[2][1] - tri.v[0][1],
                tri.v[2][2] - tri.v[0][2],
            ];
            let mut n = [
                e1[1] * e2[2] - e1[2] * e2[1],
                e1[2] * e2[0] - e1[0] * e2[2],
                e1[0] * e2[1] - e1[1] * e2[0],
            ];
            let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
            if len > 1e-6 {
                n[0] /= len;
                n[1] /= len;
                n[2] /= len;
            } else {
                n = [0.0, 1.0, 0.0];
            }
            face_verts.push(idx);
            face_normals.push(n);
            stage_indices.push(tri.stage_index);
            surface_attrs.push(tri.surface_attr);
            prim_boxes.push(Aabb::from_tri(&tri.v));
        }

        for k in 0..3 {
            obj_box.min[k] -= 1.0;
            obj_box.max[k] += 1.0;
        }
        total_box.include_point(obj_box.min);
        total_box.include_point(obj_box.max);

        // Build per-object flat 2D XZ `grco` grid over object-local pairs (1 pair per triangle).
        let span_x = (obj_box.max[0] - obj_box.min[0]).max(1.0);
        let span_z = (obj_box.max[2] - obj_box.min[2]).max(1.0);
        let nx = ((span_x / 250.0).ceil() as usize).clamp(4, 64);
        let nz = ((span_z / 250.0).ceil() as usize).clamp(4, 64);
        let inv_dx = nx as f32 / span_x;
        let inv_dz = nz as f32 / span_z;

        let mut grid_cells: Vec<Vec<u16>> = vec![Vec::new(); nx * nz];
        for (pi, b) in prim_boxes.iter().enumerate() {
            let x0 = (((b.min[0] - obj_box.min[0]) * inv_dx).floor() as isize)
                .clamp(0, nx as isize - 1) as usize;
            let x1 = (((b.max[0] - obj_box.min[0]) * inv_dx).floor() as isize)
                .clamp(0, nx as isize - 1) as usize;
            let z0 = (((b.min[2] - obj_box.min[2]) * inv_dz).floor() as isize)
                .clamp(0, nz as isize - 1) as usize;
            let z1 = (((b.max[2] - obj_box.min[2]) * inv_dz).floor() as isize)
                .clamp(0, nz as isize - 1) as usize;
            for iz in z0..=z1 {
                for ix in x0..=x1 {
                    grid_cells[ix + nx * iz].push(pi as u16);
                }
            }
        }

        let mut cell_headers: Vec<(u32, u32)> = Vec::with_capacity(nx * nz);
        let mut flat_indices: Vec<u16> = Vec::new();
        for cell in &grid_cells {
            let start = flat_indices.len() as u32;
            let count = cell.len() as u32;
            cell_headers.push((count, start));
            flat_indices.extend_from_slice(cell);
        }

        let pair_count = grp.triangles.len() as u32;
        let face_count = grp.triangles.len() as u32;
        let vert_count = verts.len() as u32;
        built_objects.push(BuiltObject {
            group_id: grp.group_id,
            bbox: obj_box,
            pair_start: total_pairs,
            pair_count,
            face_start: total_faces,
            face_count,
            vert_start: total_verts,
            vert_count,
            verts,
            face_verts,
            face_normals,
            stage_indices,
            surface_attrs,
            prim_boxes,
            nx,
            nz,
            cell_headers,
            flat_indices,
        });
        total_pairs += pair_count;
        total_faces += face_count;
        total_verts += vert_count;
    }

    let obj_boxes: Vec<Aabb> = built_objects.iter().map(|o| o.bbox).collect();
    let obj_indices: Vec<u16> = (0..built_objects.len() as u16).collect();
    let mut bvh_nodes: Vec<QbvhNode> = Vec::new();
    build_object_qbvh(&obj_boxes, &mut bvh_nodes, &obj_indices);

    let num_objects = built_objects.len() as u16;
    let num_stages = stage_rows.len() as u16;
    let extra_bytes: u32 = (bvh_nodes.len() * 112) as u32
        + built_objects
            .iter()
            .map(|o| (o.nx * o.nz * 8 + o.flat_indices.len() * 2) as u32)
            .sum::<u32>();

    let mut out = Vec::with_capacity(
        extra_bytes as usize
            + 80 * built_objects.len()
            + 28 * total_pairs as usize
            + 32 * total_faces as usize
            + 16 * total_verts as usize
            + 32 * stage_rows.len()
            + 10 * total_pairs as usize
            + 512,
    );

    // 1. Header (80 bytes)
    out.extend_from_slice(b"SBC\xff");
    out.extend_from_slice(&2015_0216_00u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes()); // v59 = 0 (top BVHC)
    out.extend_from_slice(&2u32.to_le_bytes()); // v60 = 2 (per-object grco grid)
    out.extend_from_slice(&num_objects.to_le_bytes());
    out.extend_from_slice(&num_stages.to_le_bytes());
    out.extend_from_slice(&total_pairs.to_le_bytes());
    out.extend_from_slice(&total_faces.to_le_bytes());
    out.extend_from_slice(&total_verts.to_le_bytes());
    out.extend_from_slice(&[0u8; 16]);
    for f in [total_box.min[0], total_box.min[1], total_box.min[2], 0.0] {
        out.extend_from_slice(&f.to_le_bytes());
    }
    for f in [total_box.max[0], total_box.max[1], total_box.max[2], 0.0] {
        out.extend_from_slice(&f.to_le_bytes());
    }
    debug_assert_eq!(out.len(), 80);

    // 2. Extra allocation byte count (4 bytes)
    out.extend_from_slice(&extra_bytes.to_le_bytes());

    // 3. SBCInfo[0..num_objects] (80 bytes each)
    for obj in &built_objects {
        for f in [obj.bbox.min[0], obj.bbox.min[1], obj.bbox.min[2], 0.0] {
            out.extend_from_slice(&f.to_le_bytes());
        }
        for f in [obj.bbox.max[0], obj.bbox.max[1], obj.bbox.max[2], 0.0] {
            out.extend_from_slice(&f.to_le_bytes());
        }
        out.extend_from_slice(&[0u8; 12]);
        out.extend_from_slice(&obj.pair_start.to_le_bytes());
        out.extend_from_slice(&obj.pair_count.to_le_bytes());
        out.extend_from_slice(&obj.face_start.to_le_bytes());
        out.extend_from_slice(&obj.face_count.to_le_bytes());
        out.extend_from_slice(&obj.vert_start.to_le_bytes());
        out.extend_from_slice(&obj.vert_count.to_le_bytes());
        out.extend_from_slice(&obj.group_id.to_le_bytes());
        out.extend_from_slice(&[0u8; 8]);
    }

    // 4. Per-pair AABBs for v60 == 2 (28 bytes each)
    for obj in &built_objects {
        for b in &obj.prim_boxes {
            for f in [b.min[0], b.min[1], b.min[2], 0.0, b.max[0], b.max[1], b.max[2]] {
                out.extend_from_slice(&f.to_le_bytes());
            }
        }
    }

    // 5. Top-level BVHC (v59 == 0)
    write_bvhc(&mut out, total_box, &bvh_nodes);

    // 6. Faces (32 bytes each, vertex indices are object-local)
    for obj in &built_objects {
        for i in 0..obj.face_verts.len() {
            for f in obj.face_normals[i] {
                out.extend_from_slice(&f.to_le_bytes());
            }
            for vi in obj.face_verts[i] {
                out.extend_from_slice(&vi.to_le_bytes());
            }
            out.extend_from_slice(&obj.stage_indices[i].to_le_bytes());
            out.extend_from_slice(&0u32.to_le_bytes()); // special_attr
            out.extend_from_slice(&obj.surface_attrs[i].to_le_bytes());
            out.extend_from_slice(&0u32.to_le_bytes()); // reserved
        }
    }

    // 7. Vertices (16 bytes each)
    for obj in &built_objects {
        for v in &obj.verts {
            for f in [v[0], v[1], v[2], 0.0] {
                out.extend_from_slice(&f.to_le_bytes());
            }
        }
    }

    // 8. StageAttr rows (32 bytes each)
    for row in stage_rows {
        for w in row {
            out.extend_from_slice(&w.to_le_bytes());
        }
    }

    // 9. Pairs (10 bytes each, face indices are object-local)
    for obj in &built_objects {
        for i in 0..obj.pair_count as u16 {
            out.extend_from_slice(&i.to_le_bytes());
            out.extend_from_slice(&0xffffu16.to_le_bytes());
            out.extend_from_slice(&0xffffu16.to_le_bytes());
            out.extend_from_slice(&0xffffu16.to_le_bytes());
            // GU filters pairs by StageAttr before testing their individual faces.
            out.extend_from_slice(&obj.stage_indices[i as usize].to_le_bytes());
        }
    }

    // 10. Per-object `grco` flat 2D XZ grids
    for obj in &built_objects {
        out.extend_from_slice(b"grco");
        out.extend_from_slice(&2009_1117_00u32.to_le_bytes());
        for f in [obj.bbox.min[0], obj.bbox.min[1], obj.bbox.min[2], 0.0] {
            out.extend_from_slice(&f.to_le_bytes());
        }
        for f in [obj.bbox.max[0], obj.bbox.max[1], obj.bbox.max[2], 0.0] {
            out.extend_from_slice(&f.to_le_bytes());
        }
        out.extend_from_slice(&(obj.nx as u16).to_le_bytes());
        out.extend_from_slice(&(obj.nz as u16).to_le_bytes());
        out.push(1);
        out.push(1);
        for &(count, start) in &obj.cell_headers {
            out.extend_from_slice(&count.to_le_bytes());
            out.extend_from_slice(&start.to_le_bytes());
        }
        out.extend_from_slice(&(obj.flat_indices.len() as u32).to_le_bytes());
        for &pi in &obj.flat_indices {
            out.extend_from_slice(&pi.to_le_bytes());
        }
    }

    Ok(out)
}

#[derive(Clone, Debug, PartialEq)]
pub struct DecodedFace {
    pub normal: [f32; 3],
    pub vertex_indices: [u16; 3],
    pub stage_index: u16,
    pub special_attr: u32,
    pub surface_attr: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DecodedSbc {
    pub version: u32,
    pub top_accel_kind: u32,
    pub obj_accel_kind: u32,
    pub num_objects: u16,
    pub object_group_ids: Vec<u32>,
    pub bbox: Aabb,
    pub faces: Vec<DecodedFace>,
    pub vertices: Vec<[f32; 3]>,
    pub stage_rows: Vec<[u32; 8]>,
    pub grid_dims: Option<(u16, u16)>,
}

fn u16_at(b: &[u8], o: usize) -> Result<u16> {
    Ok(u16::from_le_bytes(b.get(o..o + 2).context("truncated SBC u16")?.try_into()?))
}
fn u32_at(b: &[u8], o: usize) -> Result<u32> {
    Ok(u32::from_le_bytes(b.get(o..o + 4).context("truncated SBC u32")?.try_into()?))
}
fn f32_at(b: &[u8], o: usize) -> Result<f32> {
    Ok(f32::from_bits(u32_at(b, o)?))
}

/// Decode and validate an MHGU `SBC\xff` (`rCollision`) binary.
pub fn decode_sbc(bytes: &[u8]) -> Result<DecodedSbc> {
    ensure!(bytes.len() >= 84 && &bytes[..4] == b"SBC\xff", "invalid SBC header");
    let version = u32_at(bytes, 4)?;
    ensure!(version == 2015_0216_00, "unexpected SBC version {version}");
    let top_accel_kind = u32_at(bytes, 8)?;
    let obj_accel_kind = u32_at(bytes, 12)?;
    let num_objects = u16_at(bytes, 16)?;
    let num_stages = u16_at(bytes, 18)? as usize;
    let num_pairs = u32_at(bytes, 20)? as usize;
    let num_faces = u32_at(bytes, 24)? as usize;
    let num_verts = u32_at(bytes, 28)? as usize;
    let bbox = Aabb {
        min: [f32_at(bytes, 48)?, f32_at(bytes, 52)?, f32_at(bytes, 56)?],
        max: [f32_at(bytes, 64)?, f32_at(bytes, 68)?, f32_at(bytes, 72)?],
    };

    let mut object_group_ids = Vec::with_capacity(num_objects as usize);
    for oi in 0..num_objects as usize {
        object_group_ids.push(u32_at(bytes, 84 + oi * 80 + 68)?);
    }

    let mut cur = 84 + (num_objects as usize) * 80;
    if obj_accel_kind == 2 {
        cur += num_pairs * 28;
    }
    if top_accel_kind == 0 {
        ensure!(
            bytes.get(cur..cur + 4) == Some(b"BVHC"),
            "missing top-level BVHC at {cur:#x}"
        );
        let bvh_nodes = u32_at(bytes, cur + 48)? as usize;
        cur += 64 + bvh_nodes * 112;
    }

    let mut faces = Vec::with_capacity(num_faces);
    for i in 0..num_faces {
        let r = cur + i * 32;
        let stage_index = u16_at(bytes, r + 18)?;
        ensure!(
            (stage_index as usize) < num_stages,
            "SBC face {i} stage_index {stage_index} >= {num_stages}"
        );
        faces.push(DecodedFace {
            normal: [f32_at(bytes, r)?, f32_at(bytes, r + 4)?, f32_at(bytes, r + 8)?],
            vertex_indices: [
                u16_at(bytes, r + 12)?,
                u16_at(bytes, r + 14)?,
                u16_at(bytes, r + 16)?,
            ],
            stage_index,
            special_attr: u32_at(bytes, r + 20)?,
            surface_attr: u32_at(bytes, r + 24)?,
        });
    }
    cur += num_faces * 32;

    let mut vertices = Vec::with_capacity(num_verts);
    for i in 0..num_verts {
        let r = cur + i * 16;
        vertices.push([f32_at(bytes, r)?, f32_at(bytes, r + 4)?, f32_at(bytes, r + 8)?]);
    }
    cur += num_verts * 16;

    let mut stage_rows = Vec::with_capacity(num_stages);
    for i in 0..num_stages {
        let r = cur + i * 32;
        let mut row = [0u32; 8];
        for (k, slot) in row.iter_mut().enumerate() {
            *slot = u32_at(bytes, r + k * 4)?;
        }
        stage_rows.push(row);
    }
    cur += num_stages * 32 + num_pairs * 10;

    let mut grid_dims = None;
    if obj_accel_kind == 2 && num_objects >= 1 {
        for oi in 0..num_objects as usize {
            ensure!(
                bytes.get(cur..cur + 4) == Some(b"grco"),
                "missing grco header for object {oi} at {cur:#x}"
            );
            let nx = u16_at(bytes, cur + 40)?;
            let nz = u16_at(bytes, cur + 42)?;
            if oi == 0 {
                grid_dims = Some((nx, nz));
            }
            let cells = (nx as usize) * (nz as usize);
            let idx_count_off = cur + 46 + cells * 8;
            let idx_count = u32_at(bytes, idx_count_off)? as usize;
            cur = idx_count_off + 4 + idx_count * 2;
        }
        ensure!(cur == bytes.len(), "SBC trailing bytes after grco grids: {cur} != {}", bytes.len());
    }

    Ok(DecodedSbc {
        version,
        top_accel_kind,
        obj_accel_kind,
        num_objects,
        object_group_ids,
        bbox,
        faces,
        vertices,
        stage_rows,
        grid_dims,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grco_grid_and_multi_stage_roundtrip() {
        let rows = [GROUND_STAGE_STONE, GROUND_STAGE_DIRT, GROUND_STAGE_GRASS];
        let mut tris = Vec::new();
        for i in 0..25 {
            let x = (i as f32) * 100.0;
            tris.push(StageCollisionTriangle {
                v: [[x, 0.0, 0.0], [x + 50.0, 0.0, 0.0], [x, 0.0, 50.0]],
                stage_index: (i % 3) as u16,
                surface_attr: GROUND_SURFACE_ATTR,
            });
        }
        let sbc = build_sbc_multi(&tris, &rows).unwrap();
        let dec = decode_sbc(&sbc).unwrap();
        assert_eq!(dec.stage_rows, rows);
        assert_eq!(dec.object_group_ids, vec![0]);
        assert_eq!(dec.faces.len(), 25);
        assert_eq!(dec.faces[0].stage_index, 0);
        assert_eq!(dec.faces[1].stage_index, 1);
        assert_eq!(dec.faces[2].stage_index, 2);
        // This fixture has one object with one 10-byte pair per triangle.
        let grid = sbc.windows(4).position(|w| w == b"grco").unwrap();
        let pairs = &sbc[grid - tris.len() * 10..grid];
        for (pair, tri) in pairs.chunks_exact(10).zip(&tris) {
            assert_eq!(u16_at(pair, 8).unwrap(), tri.stage_index);
        }
        // Ensure unconditional permanent bit (`0x0200_0000`, NOT Sanctuary's `0x0200_0004`).
        assert_eq!(GROUND_STAGE[0], 0x0200_0000);
        assert!(dec.grid_dims.is_some());
    }

    #[test]
    fn multi_object_groups_and_qbvh_roundtrip() {
        let mut per_group: Vec<Vec<StageCollisionTriangle>> = Vec::new();
        for g in 0..7u32 {
            let ox = (g as f32) * 400.0;
            per_group.push(vec![
                StageCollisionTriangle {
                    v: [[ox, 0.0, 0.0], [ox + 80.0, 0.0, 0.0], [ox, 200.0, 0.0]],
                    stage_index: 0,
                    surface_attr: WALL_SURFACE_ATTR,
                },
                StageCollisionTriangle {
                    v: [[ox + 80.0, 0.0, 0.0], [ox + 80.0, 200.0, 0.0], [ox, 200.0, 0.0]],
                    stage_index: 0,
                    surface_attr: WALL_SURFACE_ATTR,
                },
            ]);
        }
        let groups: Vec<SbcObjectGroup<'_>> = per_group
            .iter()
            .enumerate()
            .map(|(i, tris)| SbcObjectGroup {
                group_id: i as u32,
                triangles: tris,
            })
            .collect();
        let sbc = build_sbc_groups(&groups, &[WALL_STAGE]).unwrap();
        let dec = decode_sbc(&sbc).unwrap();
        assert_eq!(dec.num_objects, 7);
        assert_eq!(dec.object_group_ids, vec![0, 1, 2, 3, 4, 5, 6]);
        assert_eq!(dec.faces.len(), 14);
        assert!(dec.grid_dims.is_some());
    }
}
