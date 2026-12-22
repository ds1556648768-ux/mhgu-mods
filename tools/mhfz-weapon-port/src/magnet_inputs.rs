//! Temporary inputs for the procedural model builder. Only the two wing donors
//! and the fist need geometry. The other models supply diffuse colours.
use anyhow::{Context, Result, ensure};
use mhfz_resource::{
    fmod::Fmod,
    image,
    model::{TextureV, extract_mesh},
    pac,
    rig::Rig,
};
use serde_json::json;
use std::{fs, path::Path};

pub fn export(dat: &Path, out: &Path) -> Result<()> {
    fs::create_dir_all(out)?;
    for (file, names) in [
        ("wk000.abn", &["wk039", "wk391", "wk405", "wk407"][..]),
        ("wi500.abn", &["wi529", "wi549", "wi855", "wi950"][..]),
    ] {
        let source = crate::read(&dat.join("extend").join(file))?;
        for name in names {
            let model = pac::decode(pac::mha_member(&source, &format!("{name}.bin"))?.to_vec())?;
            donor(&model, name, out).with_context(|| format!("preparing {name}"))?;
        }
    }
    Ok(())
}

fn donor(model: &[u8], name: &str, out: &Path) -> Result<()> {
    let raw = pac::member(model, 0)?;
    let f = Fmod::parse(&raw)?;
    let rig = Rig::parse(&pac::member(model, 1)?)?;
    if name == "wk407" {
        ensure!(rig.joints.len() == 11, "expected w13w rig");
        let bones: Vec<_> = rig
            .joints
            .iter()
            .map(|b| {
                json!({
                    "parent": b.parent,
                    "local": b.local.to_cols_array(),
                    "inverse": b.world.inverse().to_cols_array()
                })
            })
            .collect();
        fs::write(out.join("rig.json"), serde_json::to_vec(&bones)?)?;
    }
    let mut groups = Vec::new();
    let mut material = None;
    for o in f.objects() {
        let mesh = extract_mesh(o, Some(&rig), TextureV::Source)?;
        for (id, strip) in mesh.strips {
            material.get_or_insert(id);
            if !matches!(name, "wk391" | "wk405" | "wk407") {
                break;
            }
            let mut vertices = Vec::new();
            for run in strip.split(|&i| i == u16::MAX) {
                for (offset, t) in run.windows(3).enumerate() {
                    if t[0] == t[1] || t[1] == t[2] || t[2] == t[0] {
                        continue;
                    }
                    // The wing donors use alternating strip winding. The fist
                    // uses its original corner order to calculate the new face normal.
                    let mut indices = [t[0], t[1], t[2]];
                    if name != "wk391" && offset % 2 == 1 {
                        indices.swap(0, 1);
                    }
                    for i in indices {
                        let v = mesh
                            .vertices
                            .get(usize::from(i))
                            .context("bad strip index")?;
                        let [x, y, z] = v.position.to_array();
                        let [nx, ny, nz] = if name == "wk391" {
                            v.normal.to_array()
                        } else {
                            o.normals().context("missing normals")?.values[usize::from(i)]
                        };
                        let [u, w] = v.uv.to_array();
                        vertices.push(
                            [x, y, z, nx, ny, nz, u, w, f32::from(v.bones[0])].map(f64::from),
                        );
                    }
                }
            }
            groups.push(vertices);
        }
        if groups.is_empty() {
            break;
        }
    }
    let mat = f
        .materials()
        .nth(material.context("missing mesh")? as usize)
        .context("missing material")?;
    let id = *mat.texture_indices.first().context("missing diffuse map")?;
    let tex = f.textures().nth(id as usize).context("missing texture")?;
    let img = image::decode(&pac::member(
        &pac::member(model, 2)?,
        tex.image_id as usize,
    )?)?;
    fs::write(out.join(format!("{name}.rgba")), img.rgba)?;
    fs::write(
        out.join(format!("{name}.json")),
        serde_json::to_vec(&json!({"w":img.width,"h":img.height,"groups":groups}))?,
    )?;
    Ok(())
}
