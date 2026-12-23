//! A severed FMOD object becomes a GU static model and an independently loaded tail.
use anyhow::{Context, Result};
use glam::{Vec2, Vec3, Vec4};
use mhgu_resource::{
    arc::{self, Asset},
    lmt::{Track, Usage, Writer},
    model::{self, MeshGroup},
};

/// The detached object is skinned exclusively to a separate FSKL tree.
/// Reject ambiguous extra rigs instead of assuming an object number.
pub(super) fn detached_object(rig: &super::Rig, groups: &[MeshGroup]) -> Result<usize> {
    let body = *rig.roots.first().context("missing main skeleton")?;
    let mut roots = Vec::new();
    for mut joint in 0..rig.joints.len() {
        while let Some(parent) = rig.joints[joint].parent {
            joint = parent;
        }
        roots.push(joint);
    }
    let mut candidates = groups.iter().enumerate().filter(|(_, group)| {
        let mut used = group
            .vertices
            .iter()
            .flat_map(|v| v.bones.into_iter().zip(v.weights))
            .filter_map(|(joint, w)| (w > 0.).then_some(roots[usize::from(joint)]));
        used.next()
            .is_some_and(|root| root != body && used.all(|other| other == root))
    });
    let (index, _) = candidates.next().context("no independent tail mesh")?;
    anyhow::ensure!(
        candidates.next().is_none(),
        "ambiguous independent tail meshes"
    );
    Ok(index)
}

pub(super) fn model_assets(
    name: &str,
    mut group: MeshGroup,
    names: &[String],
    material: Vec<u8>,
    carve_offset: [i16; 3],
    assets: &mut Vec<Asset>,
) -> Result<()> {
    // The child faces its landing point. Rebase the Frontier vertices from the
    // release joint into that frame, preserving their offset from the carve.
    let [x, y, z] = carve_offset.map(f32::from);
    // At a zero offset the release and carve points coincide. Keep the local axes.
    let heading = Vec2::new(x, z).try_normalize().unwrap_or(Vec2::Y);
    let rotate = |p: Vec3| {
        Vec3::new(
            heading.y * p.x - heading.x * p.z,
            p.y,
            heading.x * p.x + heading.y * p.z,
        )
    };
    for v in &mut group.vertices {
        // 81F9164E places the detached model at ground + row[36] + 30.
        v.position = rotate(v.position + Vec3::new(-x, y + 30., -z));
        v.normal = rotate(v.normal);
    }
    let tail = format!("{name}_tail");
    assets.push(Asset {
        name: tail.clone(),
        kind: arc::MATERIAL,
        data: material,
    });
    assets.push(Asset {
        name: tail,
        kind: arc::MODEL,
        data: model::static_prop(&group, names)?,
    });
    Ok(())
}

// GU 70CB4 binds the option bank on the child. 74038 plays slot 1 and rescales
// its final Z to the horizontal landing distance. Supply a nonzero reference
// distance even for Frontier's immediate placement at the sever joint.
pub(super) fn motion(em: &str) -> Result<Asset> {
    let mut lmt = Writer::new(2)?;
    lmt.clip(
        1,
        2,
        &[Track {
            bone: 255,
            usage: Usage::RootTranslation,
            samples: vec![Vec4::ZERO, Vec4::Z],
        }],
    )?;
    Ok(Asset {
        kind: arc::MOTION,
        name: format!(r"enemy\em_option\mot\{em}_option"),
        data: lmt.finish(),
    })
}
