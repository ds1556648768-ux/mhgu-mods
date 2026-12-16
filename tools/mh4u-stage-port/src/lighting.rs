//! Map 4U's shared light rig to GU's independent player and monster slots.
use anyhow::{Context, Result, ensure};
use mh4u_resource::sdl::{LightObject, light_objects};
use mhgu_resource::sdl::{
    StaticScene,
    Value::{self, *},
};

fn field(obj: &LightObject, key: &str) -> Option<Value> {
    obj.fields.iter().find(|(n, _)| n == key).map(|(_, v)| *v)
}

fn required(obj: &LightObject, key: &str) -> Result<Value> {
    field(obj, key).with_context(|| format!("missing {}.{key}", obj.name))
}

fn copy_fields(scene: &mut StaticScene, id: u32, obj: &LightObject) {
    for (name, value) in &obj.fields {
        scene.set(id, name, *value);
    }
}

// StableShadow is a Switch renderer binding, absent from the 3DS scene.
// Keep the GU shadow camera and reference the generated PL01 object.
fn shadow(scene: &mut StaticScene, target: u32) {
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

pub fn convert(data: &[u8]) -> Result<Vec<u8>> {
    let objects = light_objects(data)?;
    let find = |name: &str| {
        objects
            .iter()
            .find(|o| o.name == name)
            .with_context(|| format!("missing light node {name}"))
    };
    let sun = find("base01-InfiniteLight")?;
    let hemi = find("base01-HemiSphereLight")?;
    let dataset = find("StageDataSet")?;
    let mut scene = StaticScene::new();
    let mut target = None;
    let balance = field(sun, "mBalance").unwrap_or(Float(0.));
    // GU has two indexed directions per rig. CameraLight is view-relative
    // and has no GU class; don't substitute a second fixed world light.
    for (prefix, group, directional, hemisphere) in [
        ("PL", 0, 0x225f_e30d, 0x0a09_838d),
        ("EM", 1, sun.class, hemi.class),
    ] {
        for slot in 0..2 {
            let id = scene.object(
                &format!("{prefix}0{}-InfiniteLight", slot + 1),
                16,
                directional,
            );
            target.get_or_insert(id);
            scene.set(id, "Draw", required(sun, "Draw")?);
            scene.set(id, "mGroup", Uint(group));
            scene.set(
                id,
                "mColor",
                if slot == 0 {
                    required(sun, "mColor")?
                } else {
                    Vector([0.; 4])
                },
            );
            scene.set(id, "mBalance", if slot == 0 { balance } else { Float(0.) });
            scene.set(id, "ShadowGroup0", Float(if slot == 0 { 1. } else { 0. }));
            scene.set(id, "mDir", required(sun, "mDir")?);
            if group == 0 {
                scene.set(id, "mLightIndex", Enum(slot));
            }
        }
        let id = scene.object(&format!("{prefix}03-HemiSphereLight"), 16, hemisphere);
        scene.set(id, "Draw", required(hemi, "Draw")?);
        scene.set(id, "mGroup", Uint(group));
        scene.set(id, "mAttr", Uint(2));
        scene.set(id, "mPriority", Uint(0));
        for key in ["mColor", "mRevColor", "mDir"] {
            scene.set(id, key, required(hemi, key)?);
        }
        scene.set(id, "mBalance", field(hemi, "mBalance").unwrap_or(Float(0.)));
    }
    for key in ["MhFilter", "ColorFog", "BloomFilter", "ColorCorrectFilter"] {
        let obj = find(key)?;
        let id = scene.object(key, obj.layer, obj.class);
        if key == "MhFilter" && field(obj, "Move").is_none() {
            scene.set(id, "Move", Bool(true));
        }
        if key == "ColorCorrectFilter" {
            for (name, value) in [("mPass", Int(5)), ("mPriority", Uint(26000))] {
                if field(obj, name).is_none() {
                    scene.set(id, name, value);
                }
            }
        }
        copy_fields(&mut scene, id, obj);
        for element in &obj.elements {
            let idx = scene.element(id, &element.name, element.class);
            copy_fields(&mut scene, idx, element);
        }
    }
    let id = scene.object(&dataset.name, 16, dataset.class);
    copy_fields(&mut scene, id, dataset);
    for (name, value) in [
        ("light1-inf1-Color", required(sun, "mColor")?),
        ("light1-hemi-Color", required(hemi, "mColor")?),
        ("light1-hemi-RevColor", required(hemi, "mRevColor")?),
    ] {
        if field(dataset, name).is_none() {
            scene.set(id, name, value);
        }
    }
    for set in 1..=3 {
        for (suffix, value) in [
            ("inf1-Balance", balance),
            ("inf2-Balance", Float(0.)),
            ("inf2-Color", Vector([0.; 4])),
        ] {
            let name = format!("light{set}-{suffix}");
            if field(dataset, &name).is_none() {
                scene.set(id, &name, value);
            }
        }
    }
    ensure!(
        objects.iter().all(|o| matches!(
            o.name.as_str(),
            "base01-InfiniteLight"
                | "base01-HemiSphereLight"
                | "CameraLight"
                | "CameraLight-PL"
                | "MhFilter"
                | "ColorFog"
                | "BloomFilter"
                | "ColorCorrectFilter"
                | "StageDataSet"
        )),
        "unsupported 4U light object"
    );
    shadow(&mut scene, target.context("missing shadow target")?);
    scene.encode()
}
