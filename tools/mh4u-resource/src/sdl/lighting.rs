//! Stage lighting is identified by the SDL classes and light groups.
//! An auxiliary scheduler can animate a scene light without owning the rig.
use anyhow::{Context, Result, ensure};
use mhgu_resource::sdl::{Node, Scene, Value::*, Values};

const INFINITE: u32 = 0x5982_031d;
const HEMISPHERE: u32 = 0x60c1_0879;
const CAMERA: u32 = 0x28cd_8eeb;
const DATASET: u32 = 0x115e_1349;
const GRADIENT: u32 = 0x60a9_43fd;
const BLOOM: u32 = 0x54e6_a16b;
const CORRECT: u32 = 0x1265_a094;
const MH_EFFECT: u32 = 0x5a17_f498;

fn field<'a>(nodes: &'a [Node], parent: usize, key: &str) -> Option<&'a Node> {
    nodes
        .iter()
        .find(|n| n.kind >= 5 && n.parent as usize == parent && n.name == key)
}

fn group(nodes: &[Node], i: usize) -> Option<u32> {
    let Values::Bytes(v) = &field(nodes, i, "mGroup")?.values else {
        return None;
    };
    Some(u32::from_le_bytes(v.as_slice().try_into().ok()?))
}

fn copy(scene: &mut Scene, id: u32, name: &str, track: &Node) {
    let mut node = track.clone();
    node.name = name.into();
    node.parent = id;
    scene.push(node);
}

// 4U m03a08, m04a04 and m10a01 use 0.5. Their native GU counterparts
// m13a08, m14a04 and m25a01 use 0.9 even with the same flash peaks.
// Translate the common default only. Keep authored thresholds and curves.
fn convert_bloom(nodes: &mut [Node]) {
    for i in 0..nodes.len() {
        let n = &nodes[i];
        if (n.kind, n.ty) != (9, 12)
            || n.name != "mThrethold"
            || !matches!(n.times.as_slice(), [t] if t & 0x00ff_ffff == 0)
        {
            continue;
        }
        if !nodes
            .get(n.parent as usize)
            .is_some_and(|o| o.kind == 2 && o.class == BLOOM)
        {
            continue;
        }
        if let Values::Bytes(v) = &mut nodes[i].values
            && v.as_slice() == 0.5f32.to_le_bytes()
        {
            v.copy_from_slice(&0.9f32.to_le_bytes());
        }
    }
}

// StableShadow is a Switch renderer binding, absent from the 3DS scene.
// Keep the GU shadow camera and reference the generated PL01 object.
fn shadow(scene: &mut Scene, target: u32) {
    let s = scene.object("StableShadow", 16, 0x032c_e905);
    for (name, value) in [
        ("Move", Bool(true)),
        ("Draw", Bool(true)),
        ("Fix", Bool(false)),
        ("mDrawMode", Uint(1)),
        ("mDrawView", Uint(15)),
        ("mShadowGroup", Uint(0)),
        ("mShadowMapType", Uint(0)),
        ("mMapSize", Uint(1024)),
        ("mShadowViewDistance", Float(10000.)),
        ("mShadowDepthBias", Float(2.)),
        ("mShadowSlopeScaledDepthBias", Float(1.)),
        ("mShadowDistanceScaledDepthBias", Float(0.)),
        ("mShadowSlopeDepthBias", Float(0.)),
        ("mAlphaThreshold", Float(0.05)),
        ("mBackforwardViewDistance", Float(6000.)),
        ("mStandBy", Bool(false)),
        ("mMappedToLight", Bool(false)),
        ("mDClipEnable", Bool(false)),
        ("mDeferredShadow", Bool(false)),
        ("mManagedType", Uint(0)),
        ("mPriorityBias", Float(0.)),
        ("mVSMBlurType", Uint(0)),
        ("mDispersion", Float(1.)),
        ("mVarianceEpsilon", Float(0.0001)),
        ("mPmaxPower", Float(4.)),
        ("mPCFType", Uint(1)),
        ("mBorderGradation", Float(0.35)),
        ("mLightDir", Vector([0., 1., 0., 0.])),
        ("mTargetLightEnable", Bool(false)),
        ("mpTargetLight", Object(target)),
        ("mCascadeEnable", Bool(true)),
        ("mCascadeMode", Uint(3)),
        ("mSmoothCascade", Bool(false)),
        ("mShadowDistribution", Float(0.082)),
        ("mCascadeSplitCustomizeEnable", Bool(false)),
        ("mThreshold0", Float(0.083333)),
        ("mThreshold1", Float(0.25)),
    ] {
        scene.set(s, name, value);
    }
}

// Group 1 is shared on 3DS. GU needs player and monster objects, each
// with a primary, a neutral second slot, and its own hemisphere.
fn rig(scene: &mut Scene, src: &[Node], sun: usize, hemi: usize) -> Result<u32> {
    let first = scene.nodes.len() as u32;
    for (prefix, group, directional, hemisphere) in [
        ("PL", 0, 0x225f_e30d, 0x0a09_838d),
        ("EM", 1, INFINITE, HEMISPHERE),
    ] {
        for slot in 0..2 {
            let id = scene.object(
                &format!("{prefix}0{}-InfiniteLight", slot + 1),
                16,
                directional,
            );
            for name in ["Draw", "mDir"] {
                copy(
                    scene,
                    id,
                    name,
                    field(src, sun, name).with_context(|| format!("missing sun {name}"))?,
                );
            }
            scene.set(id, "mGroup", Uint(group));
            if slot == 0 {
                copy(
                    scene,
                    id,
                    "mColor",
                    field(src, sun, "mColor").context("missing sun color")?,
                );
                for (name, default) in [("mBalance", Float(0.)), ("ShadowGroup0", Float(1.))] {
                    if let Some(v) = field(src, sun, name) {
                        copy(scene, id, name, v);
                    } else {
                        scene.set(id, name, default);
                    }
                }
            } else {
                scene.set(id, "mColor", Vector([0.; 4]));
                scene.set(id, "mBalance", Float(0.));
                scene.set(id, "ShadowGroup0", Float(0.));
            }
            if group == 0 {
                scene.set(id, "mLightIndex", Byte(slot));
            }
        }
        let id = scene.object(&format!("{prefix}03-HemiSphereLight"), 16, hemisphere);
        scene.set(id, "mGroup", Uint(group));
        for name in ["Draw", "mColor", "mRevColor", "mDir"] {
            copy(
                scene,
                id,
                name,
                field(src, hemi, name).with_context(|| format!("missing hemisphere {name}"))?,
            );
        }
        for (name, default) in [
            ("mAttr", Uint(2)),
            ("mPriority", Uint(0)),
            ("mBalance", Float(0.)),
        ] {
            if let Some(v) = field(src, hemi, name) {
                copy(scene, id, name, v);
            } else {
                scene.set(id, name, default);
            }
        }
    }
    Ok(first)
}

fn dataset(
    scene: &mut Scene,
    id: u32,
    src: &[Node],
    index: usize,
    sun: usize,
    hemi: usize,
) -> Result<()> {
    for (key, owner, source) in [
        ("light1-inf1-Color", sun, "mColor"),
        ("light1-hemi-Color", hemi, "mColor"),
        ("light1-hemi-RevColor", hemi, "mRevColor"),
    ] {
        if field(src, index, key).is_none() {
            copy(
                scene,
                id,
                key,
                field(src, owner, source).context("missing light color")?,
            );
        }
    }
    for set in 1..=3 {
        let name = format!("light{set}-inf1-Balance");
        if field(src, index, &name).is_none() {
            if let Some(v) = field(src, sun, "mBalance") {
                copy(scene, id, &name, v);
            } else {
                scene.set(id, &name, Float(0.));
            }
        }
        for (suffix, default) in [("Balance", Float(0.)), ("Color", Vector([0.; 4]))] {
            let name = format!("light{set}-inf2-{suffix}");
            if field(src, index, &name).is_none() {
                scene.set(id, &name, default);
            }
        }
    }
    Ok(())
}

pub(super) fn convert(scene: &mut Scene) -> Result<()> {
    convert_bloom(&mut scene.nodes);
    if !scene
        .nodes
        .iter()
        .any(|o| o.kind == 2 && o.class == DATASET)
    {
        return Ok(());
    }
    let src = std::mem::take(&mut scene.nodes);
    ensure!(
        src.first().is_some_and(|n| n.kind == 1),
        "expected stage root"
    );
    let shared = |class| {
        src.iter()
            .enumerate()
            .position(|(i, o)| o.kind == 2 && o.class == class && group(&src, i) == Some(1))
            .context("missing group 1 light")
    };
    let sun = shared(INFINITE)?;
    let hemi = shared(HEMISPHERE)?;
    scene.push(src[0].clone());
    let target = rig(scene, &src, sun, hemi)?;
    let mut ids = vec![None; src.len()];
    ids[0] = Some(0);
    let mut references = Vec::new();
    for (i, node) in src.iter().enumerate().skip(1) {
        // The 3DS camera lights have no GU class. The second root holds
        // MhEffect surface tints which GU does not expose as scene tracks.
        if i == sun
            || i == hemi
            || (node.kind == 2 && node.class == CAMERA)
            || (node.kind == 3 && node.class == MH_EFFECT)
            || (node.kind == 4 && src.get(i + 1).is_some_and(|n| n.class == MH_EFFECT))
        {
            continue;
        }
        let mut out = node.clone();
        if node.kind >= 5 {
            ensure!((node.parent as usize) < i, "invalid light parent");
            let Some(parent) = ids[node.parent as usize] else {
                continue;
            };
            out.parent = parent;
        } else if node.class == DATASET {
            out.parent = 16;
        }
        let id = scene.push(out);
        ids[i] = Some(id);
        if node.kind == 12 {
            references.push(id);
        }
        if node.kind != 2 {
            continue;
        }
        match node.class {
            DATASET => dataset(scene, id, &src, i, sun, hemi)?,
            GRADIENT if field(&src, i, "Move").is_none() => scene.set(id, "Move", Bool(true)),
            CORRECT => {
                for (name, value) in [("mPass", Int(5)), ("mPriority", Uint(26000))] {
                    if field(&src, i, name).is_none() {
                        scene.set(id, name, value);
                    }
                }
            }
            INFINITE if group(&src, i) == Some(4) && field(&src, i, "mMode").is_none() => {
                scene.set(id, "mMode", Enum(2))
            }
            _ => {}
        }
    }
    for id in references {
        if let Values::Bytes(v) = &mut scene.nodes[id as usize].values {
            for key in v.chunks_exact_mut(4) {
                let old = u32::from_le_bytes((&*key).try_into()?) as usize;
                let new = ids
                    .get(old)
                    .copied()
                    .flatten()
                    .context("missing SDL object reference")?;
                key.copy_from_slice(&new.to_le_bytes());
            }
        }
    }
    shadow(scene, target);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_translate_the_static_bloom_default() -> Result<()> {
        for (class, times, input, expected) in [
            (BLOOM, vec![0x0300_0000], 0.5, 0.9),
            (BLOOM, vec![0], 0.45, 0.45),
            (BLOOM, vec![0], 0., 0.),
            (BLOOM, vec![32], 0.5, 0.5),
            (BLOOM, vec![0, 0x0300_0010], 0.5, 0.5),
            (CORRECT, vec![0], 0.5, 0.5),
        ] {
            let mut scene = Scene {
                hash: 0,
                duration: 60,
                flags: 0,
                nodes: vec![],
            };
            let id = scene.object("renamed filter", 16, class);
            scene.set(id, "mThrethold", Float(input));
            scene.nodes[1].times = times.clone();
            let bytes = |v: f32| v.to_le_bytes().repeat(times.len());
            scene.nodes[1].values = Values::Bytes(bytes(input));
            convert(&mut scene)?;
            assert_eq!(scene.nodes[1].times, times);
            let Values::Bytes(data) = &scene.nodes[1].values else {
                panic!()
            };
            assert_eq!(*data, bytes(expected));
        }
        Ok(())
    }
}
