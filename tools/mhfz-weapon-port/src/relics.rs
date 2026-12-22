use crate::{model, package, read};
use anyhow::{Result, ensure};
use glam::Mat4;
use mhfz_resource::{fmod::Fmod, pac, rig::Rig};
use mhgu_resource::{
    arc::{self, Asset},
    model::{Bone, encode_with_ids},
};
use std::path::Path;

pub fn build(dat: &Path, material: &Path) -> Result<Vec<u8>> {
    let dir = dat.join("extend");
    let wk = read(&dir.join("wk000.abn"))?;
    let wi = read(&dir.join("wi500.abn"))?;
    let wh = read(&dir.join("wh000.abn"))?;
    let wf = read(&dir.join("wf000.abn"))?;
    let mut assets = Vec::new();
    for (source, prefix, id) in [
        (&wk, "wk", 321),
        (&wk, "wk", 477),
        (&wk, "wk", 478),
        (&wi, "wi", 865),
        (&wi, "wi", 867),
        (&wi, "wi", 503),
        (&wi, "wi", 565),
        (&wi, "wi", 550),
        (&wh, "wh", 58),
        (&wf, "wf", 50),
    ] {
        let great = matches!(id, 321 | 550 | 58 | 50);
        let member = format!("{prefix}{id:03}");
        let pac = pac::decode(pac::mha_member(source, &format!("{member}.bin"))?.to_vec())?;
        let mesh = pac::member(&pac, 0)?;
        let rig = Rig::parse(&pac::member(&pac, 1)?)?;
        let images = pac::member(&pac, 2)?;
        let stem = format!("weapon\\frontier\\relics\\{member}");
        let f = Fmod::parse(&mesh)?;
        let names = f
            .materials()
            .enumerate()
            .map(|(i, _)| model::material_name(i))
            .collect::<Vec<_>>();
        // Paired models have independent root trees at 0 and 3.
        for hand in 0..if great { 1 } else { 2 } {
            let name = if hand == 0 {
                stem.clone()
            } else {
                format!("{stem}_off")
            };
            let ids: &[u8] = match (id, hand) {
                _ if great => &[0, 1, 2, 4, 3],
                (_, 0) => &[0, 1],
                _ => &[0],
            };
            let bones = ids
                .iter()
                .map(|&i| Bone {
                    parent: (i != 0).then_some(0),
                    local: Mat4::IDENTITY,
                    world: Mat4::IDENTITY,
                })
                .collect::<Vec<_>>();
            let mut groups = vec![];
            for obj in f.objects() {
                let mut group = model::extract_mesh(&obj, Some(&rig), model::TextureV::Source)?;
                let side = |b: u8| usize::from(!great && b >= 3);
                let Some(first) = group.vertices.first() else {
                    continue;
                };
                if side(first.bones[0]) != hand {
                    continue;
                }
                for v in &mut group.vertices {
                    ensure!(
                        v.bones
                            .iter()
                            .zip(v.weights)
                            .all(|(&b, w)| w == 0. || side(b) == hand),
                        "mixed hand mesh"
                    );
                    // Keep the origin at the grip. Match the reach of GU's rigid weapons.
                    v.position *= match (id, hand) {
                        (321, _) => 0.71,
                        (478 | 565 | 503, 1) => 0.78,
                        (50 | 58 | 550, _) => 0.94,
                        _ => 0.61,
                    };
                    v.bones = [0; 4];
                    v.weights = [1., 0., 0., 0.];
                }
                groups.push(group);
            }
            ensure!(!groups.is_empty(), "missing hand");
            assets.extend(package::material_assets(&mesh, &images, &name, material)?);
            assets.push(Asset {
                name,
                kind: arc::MODEL,
                data: encode_with_ids(&bones, &groups, &names, ids)?,
            });
        }
    }
    arc::encode(&assets)
}
