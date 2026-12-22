//! Import the rigid w13w GLB exports, not the Y_UP preview or its pose clips.
use anyhow::{Context, Result, ensure};
use glam::{Mat4, Vec2, Vec3};
use mhfz_resource::{image, model::material_name, pac, rig::Rig};
use mhgu_resource::{
    arc::{self, Asset},
    model::{self, Bone, MeshGroup, Vertex},
    mrl, tex,
};
use serde_json::Value;
use std::{collections::BTreeMap, path::Path};

fn index(v: &Value) -> Result<usize> {
    Ok(usize::try_from(
        v.as_u64().context("expected unsigned index")?,
    )?)
}

struct Glb<'a> {
    doc: Value,
    data: &'a [u8],
}
impl<'a> Glb<'a> {
    fn parse(bytes: &'a [u8]) -> Result<Self> {
        ensure!(
            bytes.len() >= 28 && &bytes[..8] == b"glTF\x02\0\0\0" && &bytes[16..20] == b"JSON",
            "expected GLB 2"
        );
        let end = 20 + u32::from_le_bytes(bytes[12..16].try_into()?) as usize;
        ensure!(
            end + 8 <= bytes.len() && &bytes[end + 4..end + 8] == b"BIN\0",
            "missing BIN"
        );
        Ok(Self {
            doc: serde_json::from_slice(&bytes[20..end])?,
            data: &bytes[end + 8..],
        })
    }
    fn view(&self, id: &Value) -> Result<&[u8]> {
        let v = &self.doc["bufferViews"][index(id)?];
        ensure!(
            v["buffer"] == 0 && v["byteStride"].is_null(),
            "expected packed GLB"
        );
        let start = v["byteOffset"].as_u64().unwrap_or(0) as usize;
        self.data
            .get(start..)
            .and_then(|s| s.get(..v["byteLength"].as_u64()? as usize))
            .context("invalid buffer view")
    }
    fn attr(&self, id: &Value, component: u32, kind: &str, size: usize) -> Result<&[u8]> {
        let a = &self.doc["accessors"][index(id)?];
        let b = self.view(&a["bufferView"])?;
        ensure!(
            a["componentType"] == component
                && a["type"] == kind
                && a["byteOffset"].as_u64().unwrap_or(0) == 0
                && index(&a["count"])?.checked_mul(size) == Some(b.len()),
            "unexpected {kind} layout"
        );
        Ok(b)
    }
}
fn floats<const N: usize>(row: &[u8]) -> [f32; N] {
    std::array::from_fn(|i| f32::from_le_bytes(row[i * 4..i * 4 + 4].try_into().unwrap()))
}
fn mesh(g: &Glb, p: &Value, materials: usize, slim_shell: bool) -> Result<MeshGroup> {
    let mat = index(&p["material"])?;
    ensure!(
        p["mode"] == 4 && mat < materials,
        "invalid triangle primitive"
    );
    let a = &p["attributes"];
    let pos = g.attr(&a["POSITION"], 5126, "VEC3", 12)?;
    let normal = g.attr(&a["NORMAL"], 5126, "VEC3", 12)?;
    let uv = g.attr(&a["TEXCOORD_0"], 5126, "VEC2", 8)?;
    let joints = g.attr(&a["JOINTS_0"], 5121, "VEC4", 4)?;
    let weights = g.attr(&a["WEIGHTS_0"], 5126, "VEC4", 16)?;
    let count = pos.len() / 12;
    ensure!(
        normal.len() == pos.len()
            && uv.len() == count * 8
            && joints.len() == count * 4
            && weights.len() == count * 16
            && count < 65535,
        "invalid vertex streams"
    );
    let mut vertices = Vec::with_capacity(count);
    for i in 0..count {
        let bone = joints[4 * i];
        let weights = floats::<4>(&weights[16 * i..]);
        ensure!(
            bone < 11 && weights == [1., 0., 0., 0.],
            "expected rigid w13w binding"
        );
        let mut position = Vec3::from_array(floats(&pos[12 * i..]));
        let mut normal = Vec3::from_array(floats(&normal[12 * i..]));
        // M10 folds around Y. Keep the grip and pivots intact and taper only
        // the outer shell, using the inverse transpose for surface normals.
        if slim_shell && position.y.abs() > 8.0 {
            position.y = position.y.signum() * (8.0 + (position.y.abs() - 8.0) * 0.65);
            normal.y /= 0.65;
        }
        vertices.push(Vertex {
            position,
            normal: normal.normalize_or_zero(),
            uv: Vec2::from_array(floats(&uv[8 * i..])),
            tangent: Vec3::ZERO,
            bitangent: Vec3::ZERO,
            bones: [bone; 4],
            weights,
        });
    }
    let idx = g.attr(&p["indices"], 5123, "SCALAR", 2)?;
    ensure!(idx.len() % 6 == 0, "incomplete triangle");
    let mut indices = Vec::new();
    for row in idx.chunks_exact(6) {
        let tri: [u16; 3] =
            std::array::from_fn(|i| u16::from_le_bytes([row[2 * i], row[2 * i + 1]]));
        let [a, b, c] = tri.map(usize::from);
        ensure!(a < count && b < count && c < count, "bad index");
        if !indices.is_empty() {
            indices.push(u16::MAX);
        }
        indices.extend(tri);
        let dp = vertices[b].position - vertices[a].position;
        let dq = vertices[c].position - vertices[a].position;
        let du = vertices[b].uv - vertices[a].uv;
        let dv = vertices[c].uv - vertices[a].uv;
        let det = du.perp_dot(dv);
        if det.abs() > 1e-10 {
            for k in [a, b, c] {
                vertices[k].tangent += (dp * dv.y - dq * du.y) / det;
                vertices[k].bitangent += (dq * du.x - dp * dv.x) / det;
            }
        }
    }
    Ok(MeshGroup {
        vertices,
        strips: BTreeMap::from([(mat as u32, indices)]),
    })
}

pub fn assets(dat: &Path, dir: &Path, template: &Path) -> Result<Vec<Asset>> {
    let source = crate::read(&dat.join("extend/wk000.abn"))?;
    let model = pac::decode(pac::mha_member(&source, "wk407.bin")?.to_vec())?;
    let rig = Rig::parse(&pac::member(&model, 1)?)?;
    let bones: Vec<_> = rig
        .joints
        .iter()
        .map(|b| Bone {
            parent: b.parent.map(|i| i as u8),
            local: b.local,
            world: b.world,
        })
        .collect();
    let template = crate::package::template(template)?;
    let mut out = Vec::new();
    for key in ["M05", "M06", "M10"] {
        let name = format!(r"weapon\frontier\magnet_spike\{}", key.to_ascii_lowercase());
        let raw = crate::read(&dir.join(format!("{key}.glb")))?;
        let g = Glb::parse(&raw)?;
        let skin = &g.doc["skins"][0];
        let ib = g.attr(&skin["inverseBindMatrices"], 5126, "MAT4", 64)?;
        ensure!(bones.len() == 11 && ib.len() == 11 * 64, "invalid skeleton");
        for (i, b) in bones.iter().enumerate() {
            let inv = Mat4::from_cols_array(&floats(&ib[64 * i..]));
            ensure!(
                skin["joints"][i] == i && (b.world * inv).abs_diff_eq(Mat4::IDENTITY, 0.001),
                "{key} inverse bind {i}"
            );
        }
        let mut mats = Vec::new();
        let mut paths = Vec::new();
        let mut names = Vec::new();
        for (i, m) in g.doc["materials"]
            .as_array()
            .context("materials")?
            .iter()
            .enumerate()
        {
            let p = &m["pbrMetallicRoughness"];
            let t = &g.doc["textures"][index(&p["baseColorTexture"]["index"])?];
            let img = &g.doc["images"][index(&t["source"])?];
            let mut rgba = image::decode(g.view(&img["bufferView"])?)?;
            let mut tint = [1.0; 3];
            for (k, v) in tint.iter_mut().enumerate() {
                *v = p["baseColorFactor"][k].as_f64().context("tint")?.sqrt();
            }
            for pixel in rgba.rgba.chunks_exact_mut(4) {
                for k in 0..3 {
                    pixel[k] = (pixel[k] as f64 * tint[k]).round() as u8;
                }
            }
            let path = format!("{name}_BM{i:03}");
            out.push(Asset {
                name: path.clone(),
                kind: arc::TEXTURE,
                data: tex::rgba8(rgba.width, rgba.height, &rgba.rgba)?,
            });
            paths.push(path);
            names.push(material_name(i));
            mats.push(mrl::Material {
                name: material_name(i),
                albedo: i,
                cutout: m["alphaMode"] == "MASK",
            });
        }
        let spec = paths.len();
        paths.push(format!("{name}_spec"));
        out.push(Asset {
            name: paths[spec].clone(),
            kind: arc::TEXTURE,
            data: tex::rgba8(1, 1, &[0, 0, 0, 255])?,
        });
        let mut data = mrl::encode(&template, &paths, &mats, spec)?;
        mrl::show_backfaces(&mut data)?;
        out.push(Asset {
            name: name.clone(),
            kind: arc::MATERIAL,
            data,
        });
        let groups = g.doc["meshes"][0]["primitives"]
            .as_array()
            .context("primitives")?
            .iter()
            .map(|p| mesh(&g, p, mats.len(), key == "M10"))
            .collect::<Result<Vec<_>>>()?;
        out.push(Asset {
            name,
            kind: arc::MODEL,
            data: model::encode(&bones, &groups, &names)?,
        });
    }
    Ok(out)
}
