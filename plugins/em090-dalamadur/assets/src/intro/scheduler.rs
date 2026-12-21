use super::*;
use mhgu_resource::sdl::{Node, Scene, Value, Values};

const ACTOR: u32 = 0x7d91_4bd3;
const MATERIAL: u32 = 0x230a_9eb3;
const PLAYER: u32 = 0x2f53_a89a;

// rEventActorTbl is absent from GU. The first eight bytes of each
// 44-byte row give a float scene time and a visibility byte. FFFF
// keeps the current clip (in particular Shah's frame 1990 reveal).
struct Actor {
    draw: Vec<(u32, bool)>,
    motion: Vec<(u32, u32)>,
}

impl Actor {
    fn parse(files: &[m4::Asset], tag: &str, name: &str) -> Result<Self> {
        let evt = &m4::find_asset(
            files,
            &format!(r"event\{tag}\evt\{tag}_{name}"),
            0x6086_9a71,
        )?
        .data;
        let lmt =
            &m4::find_asset(files, &format!(r"event\{tag}\list\{name}"), m4::MOTION_LIST)?.data;
        ensure!(
            evt.starts_with(b"EVT\0\x01") && evt.len() >= 8 && lmt.len() >= 8,
            "bad event actor {name}"
        );
        let count = u16::from_le_bytes(evt[6..8].try_into()?) as usize;
        ensure!(
            count >= 2 && evt.len() == 8 + 44 * count,
            "short EVT {name}"
        );
        let mut draw = Vec::new();
        let mut motion = Vec::new();
        let mut last = None;
        for (i, row) in evt[8..].chunks_exact(44).enumerate() {
            let time = f32::from_le_bytes(row[..4].try_into()?);
            if i + 1 == count {
                ensure!(time == -1., "missing EVT end");
                break;
            }
            ensure!(
                time.is_finite() && time >= 0. && time.fract() == 0. && row[4] <= 1,
                "bad EVT {name}"
            );
            let t = time as u32;
            ensure!(last.map_or(t == 0, |p| t > p), "out-of-order EVT");
            last = Some(t);
            draw.push((t, row[4] != 0));
            let clip = u16::from_le_bytes(row[8..10].try_into()?);
            if clip != 0xffff {
                let slot = clip & 0xff;
                let p = 8 + 4 * slot as usize;
                ensure!(
                    clip >> 8 == 15
                        && slot < u16::from_le_bytes(lmt[6..8].try_into()?)
                        && p + 4 <= lmt.len(),
                    "bad EVT motion"
                );
                if lmt[p..p + 4] != [0; 4] {
                    motion.push((t, u32::from(clip)));
                } else {
                    ensure!(row[4] == 0, "visible actor with missing clip {name}/{slot}");
                }
            }
        }
        ensure!(!motion.is_empty(), "missing EVT motion list");
        Ok(Self { draw, motion })
    }
}

fn track(
    scene: &mut Scene,
    parent: u32,
    name: &str,
    kind: u8,
    ty: u8,
    times: Vec<u32>,
    data: Vec<u8>,
) {
    scene.push(Node {
        name: name.into(),
        kind,
        ty,
        parent,
        class: 0,
        times,
        values: Values::Bytes(data),
    });
}

fn resource(scene: &mut Scene, parent: u32, name: &str, slot: u32, kind: u32, path: &str) {
    let mut bytes = kind.to_le_bytes().to_vec();
    bytes.extend_from_slice(path.as_bytes());
    scene.push(Node {
        name: name.into(),
        kind: 13,
        ty: 128,
        parent,
        class: slot,
        times: vec![0],
        values: Values::Strings(vec![bytes]),
    });
}

fn enemy(
    scene: &mut Scene,
    actor: &Actor,
    tag: &str,
    name: &str,
    model: &str,
    head: Option<u32>,
) -> u32 {
    let root = scene.object(name, 4, ACTOR);
    scene.set(root, "Move", Value::Bool(true));
    track(
        scene,
        root,
        "Draw",
        11,
        3,
        actor.draw.iter().map(|&(t, _)| t).collect(),
        actor.draw.iter().map(|&(_, on)| on as u8).collect(),
    );
    scene.set(root, "mDrawMode", Value::Uint(1));
    resource(scene, root, "mpModel", 0, arc::MODEL, model);
    resource(
        scene,
        root,
        "mpMotionList",
        15,
        arc::MOTION,
        &format!(r"event\{tag}\list\{name}"),
    );
    scene.set(
        root,
        "mLightGroup",
        Value::Uint(if tag == "d0802" { 0x3000 } else { 0x1000 }),
    );
    scene.set(root, "mLODType", Value::Enum(1));
    let layer = scene.push(Node {
        name: "mMotion".into(),
        kind: 5,
        ty: 1,
        parent: root,
        class: 0,
        times: vec![],
        values: Values::Bytes(vec![]),
    });
    track(
        scene,
        layer,
        "mMotionNoHex",
        6,
        6,
        actor.motion.iter().map(|&(t, _)| t).collect(),
        actor
            .motion
            .iter()
            .flat_map(|&(_, id)| id.to_le_bytes())
            .collect(),
    );
    track(
        scene,
        layer,
        "mFrame",
        9,
        12,
        actor.motion.iter().map(|&(t, _)| t | 0x01000000).collect(),
        vec![0; 4 * actor.motion.len()],
    );
    scene.set(layer, "mSpeed", Value::Float(0.));
    scene.set(layer, "mAttr", Value::Uint(0x20f4));
    if let Some(id) = head {
        scene.set(root, "mpParent", Value::Object(id));
        scene.set(root, "mParentNo", Value::Enum(0));
        scene.set(root, "mParentFlags", Value::Uint(1));
    }
    let groups: &[u32] = if head.is_none() {
        &[0, 4, 6, 8, 11, 100, 101, 102, 103, 104]
    } else {
        &[1, 16, 18, 20, 107]
    };
    for id in (0..=25).chain(100..=108).chain(30..=45) {
        scene.set(root, "PartsDisp", Value::Bool(groups.contains(&id)));
        scene.nodes.last_mut().unwrap().class = id;
    }
    root
}

// uFestActorModel inherits uFestaChar's 539D78 sound update. Initialize
// its first sequence slot and the slot selected by bank 15 (4D5E90).
fn actor_sound(scene: &mut Scene, root: u32, tag: &str, body: &str, target: &str) {
    let control = scene.push(Node {
        name: "mSndSeqCtrl".into(),
        kind: 5,
        ty: 1,
        parent: root,
        class: 0,
        times: vec![],
        values: Values::Bytes(vec![]),
    });
    for slot in [0, 4] {
        resource(
            scene,
            control,
            "Sequence",
            slot,
            sound::GU_MSS_KIND,
            &format!(r"sound\call\demo\em\{tag}_{body}"),
        );
    }
    resource(
        scene,
        control,
        "Request",
        0,
        sound::GU_SRQR_KIND,
        &format!(r"sound\se\em\{target}\snd_{target}"),
    );
}

fn hunter(scene: &mut Scene, actor: &Actor, id: u32, lmt: &[u8]) -> Result<()> {
    // 27A014: target 60 selects sPlayer event slot 3 + ActorId.
    // An empty slot is ignored when fewer participants enter the quest.
    let root = scene.object(&format!("Player_{id}"), 11, PLAYER);
    scene.set(root, "ActorTarget", Value::Uint(60));
    scene.set(root, "ActorId", Value::Uint(id));
    let times: Vec<_> = actor.motion.iter().map(|&(t, _)| t | 0x02000000).collect();
    track(
        scene,
        root,
        "ActorMotionStartFrame",
        6,
        6,
        times.clone(),
        vec![0; 4 * actor.motion.len()],
    );
    scene.set(root, "ActorMotionHokanFrame", Value::Uint(0));
    track(
        scene,
        root,
        "ActorMotionNo",
        6,
        6,
        times,
        actor
            .motion
            .iter()
            .flat_map(|&(_, id)| id.to_le_bytes())
            .collect(),
    );
    scene.set(root, "ActorPos", Value::Vector([0.; 4]));
    scene.set(root, "ActorDir", Value::Int(0));
    track(
        scene,
        root,
        "ActorVisibleFlag",
        11,
        3,
        actor.draw.iter().map(|&(t, _)| t).collect(),
        actor.draw.iter().map(|&(_, on)| on as u8).collect(),
    );
    scene.set(root, "ActorWeaponVisibleFlag", Value::Bool(false));

    // The event actor consumes the flag in 279F84 and clears it. Convert
    // group-2 rising edges to one-shot keys, including repeated selectors.
    let spans = effect::extract_lmt_effect_spans(lmt, 15)?;
    let mut events = Vec::new();
    for &(start, motion) in &actor.motion {
        for span in spans.iter().filter(|s| u32::from(s.clip_id) == motion) {
            let t = start + u32::from(span.start_frame);
            if actor
                .draw
                .iter()
                .rev()
                .find(|&&(time, _)| time <= t)
                .is_some_and(|&(_, draw)| draw)
            {
                events.push((t, u32::from(span.mef_key)));
            }
        }
    }
    if !events.is_empty() {
        ensure!(
            events.windows(2).all(|p| p[0].0 < p[1].0),
            "overlapping player effects"
        );
        let times: Vec<_> = events.iter().map(|&(t, _)| t | 0x02000000).collect();
        track(
            scene,
            root,
            "EffectUniqueID",
            6,
            6,
            times.clone(),
            events
                .iter()
                .flat_map(|&(_, key)| key.to_le_bytes())
                .collect(),
        );
        track(
            scene,
            root,
            "EffectCreateFlag",
            11,
            3,
            times,
            vec![1; events.len()],
        );
    }
    Ok(())
}

// The source scheduler writes every camera cut to the prop actor even
// when the actor is hidden and that motion bank has no corresponding row.
// Filter the same keys out of both the clip and its frame-reset track.
fn prop_motion(src: &Scene, files: &[m4::Asset], node: &mut Node) -> Result<()> {
    let child = |parent, name: &str| {
        src.nodes
            .iter()
            .find(|n| n.parent == parent && n.name == name)
            .with_context(|| format!("missing {name} on scene actor"))
    };
    let actor = src.nodes[node.parent as usize].parent;
    let Values::Strings(keys) = &child(actor, "mpMotionList")?.values else {
        anyhow::bail!("missing LMT")
    };
    let path = std::str::from_utf8(&keys[0][4..])?;
    let lmt = &m4::find_asset(files, path, m4::MOTION_LIST)?.data;
    let slots = u16::from_le_bytes(lmt[6..8].try_into()?) as usize;
    let clips = child(node.parent, "mMotionNoHex")?;
    let Values::Bytes(ids) = &clips.values else {
        anyhow::bail!("missing clip list")
    };
    let Values::Bytes(rows) = &mut node.values else {
        anyhow::bail!("invalid motion track")
    };
    ensure!(
        8 + slots * 4 <= lmt.len() && clips.times.len() == node.times.len(),
        "mismatched prop keys"
    );
    let mut out = Vec::new();
    let mut times = Vec::new();
    for (i, bytes) in ids.chunks_exact(4).enumerate() {
        let clip = u32::from_le_bytes(bytes.try_into()?);
        let slot = (clip & 255) as usize;
        ensure!(
            clip >> 8 == 15 && clips.times[i] & 0xffffff == node.times[i] & 0xffffff,
            "bad prop clip"
        );
        if slot < slots && lmt[8 + slot * 4..12 + slot * 4] != [0; 4] {
            times.push(node.times[i]);
            out.extend_from_slice(&rows[i * 4..i * 4 + 4]);
        }
    }
    ensure!(!times.is_empty(), "no playable clips in {path}");
    *rows = out;
    node.times = times;
    Ok(())
}

const SHADOW: u32 = 0x26f8_6feb;

fn shadow_property(node: &mut Node) -> Result<()> {
    match node.name.as_str() {
        "mShadowDepthScale" => node.name = "mShadowSlopeScaledDepthBias".into(),
        "mShadowViewSize" => {
            // 4U 3865F8 uses two distances on the view ray and writes
            // 2 / ((far-near) * sqrt(2)) on both projection axes. GU
            // 9788B4 takes the reciprocals of the two half-extents.
            let Values::Bytes(values) = &mut node.values else {
                anyhow::bail!("invalid shadow distances")
            };
            ensure!(node.kind == 8 && node.ty == 21, "invalid shadow vector");
            for row in values.chunks_exact_mut(16) {
                let far = f32::from_le_bytes(row[..4].try_into()?);
                let near = f32::from_le_bytes(row[4..8].try_into()?);
                let half = (far - near) * std::f32::consts::FRAC_1_SQRT_2;
                ensure!(half.is_finite() && half > 0., "empty shadow volume");
                row[..4].copy_from_slice(&half.to_le_bytes());
                row[4..8].copy_from_slice(&half.to_le_bytes());
            }
        }
        _ => {}
    }
    Ok(())
}

// 3B1668 uses centered coordinates on the 400 by 240 top screen.
// GU 8BBA0C exposes normalized mCenter, a signed mBlurWidth and mColor
// with alpha. Approximate the 3DS two-tap passes with one GU pass.
const RADIAL: u32 = 0x11ed_abfe;
fn radial_property(node: &mut Node) -> Result<bool> {
    if node.name == "mpAlphaMap" {
        node.name = "MaskTexture".into();
        return Ok(true);
    }
    let Values::Bytes(values) = &mut node.values else {
        anyhow::bail!("bad radial track")
    };
    match node.name.as_str() {
        "mBlendColor" => {
            let white: Vec<_> = [1.0f32, 1., 1., 0.]
                .into_iter()
                .flat_map(f32::to_le_bytes)
                .collect();
            ensure!(values == &white, "animated radial tint");
            return Ok(false);
        }
        "mBlendRate" => {
            let mut keys = Vec::new();
            for rate in values.chunks_exact(4) {
                keys.extend([1.0f32, 1., 1.].into_iter().flat_map(f32::to_le_bytes));
                keys.extend_from_slice(rate);
            }
            *values = keys;
            node.kind = 8;
            node.ty = 21;
            node.name = "mColor".into();
        }
        "mCenterPos" => {
            for key in values.chunks_exact_mut(16) {
                let x = f32::from_le_bytes(key[..4].try_into()?);
                let y = f32::from_le_bytes(key[4..8].try_into()?);
                key[..4].copy_from_slice(&(0.5 + x / 400.).to_le_bytes());
                key[4..8].copy_from_slice(&(0.5 - y / 240.).to_le_bytes());
            }
            node.ty = 21;
            node.name = "mCenter".into();
        }
        "mSampleCount" => {
            ensure!(
                values.as_slice() == 3u32.to_le_bytes(),
                "unexpected radial passes"
            );
            *values = 8u32.to_le_bytes().to_vec();
            node.name = "mSamples".into();
        }
        "mBias" => {
            let mut keys = Vec::new();
            for bias in values.chunks_exact(16) {
                ensure!(bias[..4] == bias[4..8], "anisotropic radial bias");
                keys.extend((-f32::from_le_bytes(bias[..4].try_into()?)).to_le_bytes());
            }
            *values = keys;
            node.kind = 9;
            node.ty = 12;
            node.name = "mBlurWidth".into();
        }
        "mPriority" | "mPass" | "Draw" => {}
        _ => anyhow::bail!("unexpected radial track {}", node.name),
    }
    Ok(true)
}

pub(super) fn convert(
    src: &Scene,
    files: &[m4::Asset],
    tag: &str,
    body: &str,
    tail: &str,
    target: &str,
) -> Result<Scene> {
    let mut scene = Scene {
        hash: src.hash,
        duration: src.duration,
        flags: src.flags,
        nodes: Vec::new(),
    };
    let mut remap = vec![None; src.nodes.len()];
    let mut actor_targets = Vec::new();
    for (i, original) in src.nodes.iter().enumerate() {
        let mut n = original.clone();
        match n.kind {
            1 | 4 => {}
            2 => match n.class {
                0x6ae2_7f28 => n.parent = 13,
                0x4465_c31a | 0x4ce3_c431 => {
                    n.class = ACTOR;
                    n.parent = 4;
                }
                0x45a4_68ee => n.parent = 4,
                MATERIAL => n.parent = 4,
                // Native uEffect accepts the same resource, transforms,
                // generator mask, restart and finish tracks as uMhEffect.
                0x290d_8d12 => n.class = 0x5ccd_ea6a,
                // The scheduler pauses gameplay's postprocessing layer 22.
                // Keep the cutscene lights, fog, bloom, DOF and fades live.
                0x5982_031d | 0x60c1_0879 | 0x49a4_3f8e | 0x2ed1_a340 => {}
                0x19e8_a182 | 0x60a9_43fd | 0x54e6_a16b | 0x1265_a094 | 0x14a4_cc49
                | 0x11a7_e0d4 | RADIAL => n.parent = 4,
                SHADOW => n.parent = 4,
                // Streams use the event bank.
                0x13ec_1287 => continue,
                _ => anyhow::bail!("unknown scene class {:#x}", n.class),
            },
            3 => {
                ensure!(n.name == "Camera", "unknown camera target");
                n.class = 0x1f4a_1bb7;
            }
            _ => {
                let Some(parent) = remap[n.parent as usize] else {
                    continue;
                };
                if src.nodes[n.parent as usize].class == SHADOW {
                    shadow_property(&mut n)?;
                }
                if src.nodes[n.parent as usize].class == RADIAL && !radial_property(&mut n)? {
                    continue;
                }
                match n.name.as_str() {
                    "mDepthLevel" => continue, // stereoscopic display only
                    "mJimenType" => {
                        // All 17 event keys select dry ground. GU 9BE8C4
                        // tests the material bitmask at uEffect + 460.
                        ensure!(
                            n.times == [0] && matches!(&n.values, Values::Bytes(v) if v == &[0; 4]),
                            "unexpected event surface"
                        );
                        n.name = "mMaterialFlag".into();
                        n.ty = 6;
                        n.values =
                            Values::Bytes(effect::surface_mask(0, 0)?.to_le_bytes().to_vec());
                    }
                    "mNearLimite" => n.name = "mNearBlurLimit".into(),
                    "mFarLimite" => n.name = "mFarBlurLimit".into(),
                    "mDOFColor" => n.name = "mGradateColor".into(),
                    "mMotionNoHex" | "mFrame" if src.nodes[n.parent as usize].name == "mMotion" => {
                        prop_motion(src, files, &mut n)?
                    }
                    _ => {}
                }
                n.parent = parent;
                if n.kind == 12 {
                    let Values::Bytes(bytes) = &mut n.values else {
                        anyhow::bail!("invalid object reference")
                    };
                    for ptr in bytes.chunks_exact_mut(4) {
                        let index = u32::from_le_bytes(ptr[..].try_into()?) as usize;
                        if index == 0 && n.name == "mpTarget" {
                            actor_targets.push((
                                scene.nodes.len(),
                                src.nodes[original.parent as usize].name.starts_with(tail),
                            ));
                        } else {
                            let mapped: u32 =
                                remap[index].context("unresolved scheduler reference")?;
                            ptr.copy_from_slice(&mapped.to_le_bytes());
                        }
                    }
                }
            }
        }
        let radial = n.kind == 2 && n.class == RADIAL;
        let shadow = n.kind == 2 && n.class == SHADOW;
        let id = scene.push(n);
        remap[i] = Some(id);
        if shadow {
            scene.set(id, "mMappedToLight", Value::Bool(false));
            scene.set(id, "mTargetLightEnable", Value::Bool(false));
        }
        if radial {
            scene.set(id, "mBlendStateType", Value::Uint(1));
        }
    }
    let model = format!(r"enemy\{target}\mod\{target}");
    let mut head = None;
    for name in [body, tail] {
        let name = format!("{name}_00");
        let actor = Actor::parse(files, tag, &name)?;
        let id = enemy(&mut scene, &actor, tag, &name, &model, head);
        for &(node, rear) in &actor_targets {
            if rear == head.is_some() {
                scene.nodes[node].values = Values::Bytes(id.to_le_bytes().to_vec());
            }
        }
        if head.is_none() {
            actor_sound(&mut scene, id, tag, body, target);
            head = Some(id);
        }
    }
    for p in 0..4 {
        let actor = Actor::parse(files, tag, &format!("pl000_0{p}"))?;
        let lmt = m4::find_asset(
            files,
            &format!(r"event\{tag}\list\pl000_0{p}"),
            m4::MOTION_LIST,
        )?;
        hunter(&mut scene, &actor, p, &lmt.data)?;
    }
    Ok(scene)
}
