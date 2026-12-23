//! Frontier curves compiled to GU EFL model particles. No playback code is
//! embedded in the plugin: A9958C/A9A280 animate model particles, AFB2BC and
//! AF938C evaluate their vector/colour keys, and AEDE08 owns their lifetime.
mod tracks;
mod wide;
use super::{
    MeshDraw, half,
    sheet::{Sheet, TileSheet},
};
use anyhow::{Context, Result, ensure};
use mhgu_resource::arc::{self, Asset};
use std::collections::{BTreeMap, BTreeSet};

const EFL: u32 = 0x6d5ae854;
const PEL: u32 = 0x5a525c16;
const STAGE_LIGHT_GROUP: u32 = 0x04;
const FACE_CAMERA_ALONG_Z: u8 = 1 << 2;
pub const CAMERA_DEPTH_ALONG_VIEW: u8 = 1 << 3;
const MESH_WINDOW: u8 = 1 << 4;
const NO_FOG: u8 = 1 << 5;
const NO_DEPTH_WRITE: u8 = 1 << 6;
const SINGLE_FALLBACK: u8 = 1 << 7;
// +119 bits 0 and 1 remain the FZR birth and wide-track flags.
const FIXED_TINT: u8 = 1 << 4;
const MATERIAL_LIGHT: u8 = 1 << 5;
pub type V3 = [f32; 3];
pub type Keys = Vec<(u32, V3)>;

fn word(b: &[u8], p: usize) -> u32 {
    u32::from_le_bytes(b[p..p + 4].try_into().unwrap())
}
pub fn argb_as_rgba(argb: u32) -> [u8; 4] {
    let [alpha, red, green, blue] = argb.to_be_bytes();
    [red, green, blue, alpha]
}
fn put(b: &mut [u8], p: usize, n: u32) {
    b[p..p + 4].copy_from_slice(&n.to_le_bytes());
}
fn short(b: &mut [u8], p: usize, n: u16) {
    b[p..p + 2].copy_from_slice(&n.to_le_bytes());
}
fn float(b: &mut [u8], p: usize, n: f32) {
    put(b, p, n.to_bits());
}
fn vec(b: &[u8], p: usize) -> V3 {
    core::array::from_fn(|i| f32::from_bits(word(b, p + i * 4)))
}
fn append(b: &mut Vec<u8>, data: &[u8]) -> usize {
    b.resize(b.len().next_multiple_of(16), 0);
    let p = b.len();
    b.extend(data);
    p
}
fn particle_block(data: &mut Vec<u8>, slot: usize, kind: u8, block: &[u8]) {
    let offset = append(data, block) as u32;
    put(data, slot, (offset << 8) | u32::from(kind));
}

impl MeshDraw {
    fn write(&self, efl: &mut Vec<u8>, delay: u32) -> Result<()> {
        let model = 48 + (word(efl, 52) >> 8) as usize;
        let params = &mut efl[model..];
        ensure!(
            params[80..119].contains(&0),
            "model path overlaps draw flags"
        );
        params[136..139].copy_from_slice(b"FZF");
        if !self.fog {
            params[139] |= NO_FOG;
        }
        if self.lights == 0 && self.runtime_tint {
            return Ok(());
        }
        if self.lights != 0 {
            // A9AF40 passes model +8 to C9016C. A zero mask excludes both
            // the stage ambient (BD0DAC) and directional lights (BD25BC).
            put(params, 8, STAGE_LIGHT_GROUP);
            params[119] |= self.lights << 2;
        }
        if !self.runtime_tint {
            params[119] |= FIXED_TINT;
            // GU can cull zero-alpha nodes in A956D8 before our draw callback.
            // Keep the hidden lead-in inserted by delay_visible_keys, but
            // neutralize both RGBA endpoints of every authored colour key.
            let offset = usize::from(half(params, 66)?);
            let curve = &mut params[offset..];
            let end = 4 + usize::from(curve[0]) * 12;
            for key in curve[4..end].as_chunks_mut::<12>().0 {
                if word(key, 0) >= delay {
                    key[4..].fill(255);
                }
            }
        }
        if !self.lighting.is_empty() {
            // B5C5CC copies the entire EFL payload. Append the table after
            // the joint so no GU curve, wide spread or joint offset moves.
            ensure!(
                params[80..112].contains(&0),
                "model path overlaps light table"
            );
            params[119] |= MATERIAL_LIGHT;
            let offset = u16::try_from(params.len())?;
            short(params, 112, offset);
            efl.extend(u32::try_from(self.lighting.len())?.to_le_bytes());
            for &value in self.lighting.iter().flatten().flatten() {
                efl.extend(value.to_le_bytes());
            }
            let size = u32::try_from(efl.len() - 48)?;
            put(efl, 8, size);
        }
        Ok(())
    }
}

fn color_keys(
    model: &mut Vec<u8>,
    mut keys: Vec<(u32, [u8; 4])>,
    delay: u32,
    repeat: bool,
) -> Result<()> {
    ensure!(!keys.is_empty(), "empty EFL colour curve");
    delay_visible_keys(&mut keys, delay);
    ensure!(keys.len() < 256, "too many EFL colour keys");
    let offset = model.len().try_into()?;
    short(model, 66, offset);
    model.extend((keys.len() as u32 | 0x200 | if repeat { 0x40000000 } else { 0 }).to_le_bytes());
    for (time, rgba) in keys {
        model.extend(time.to_le_bytes());
        model.extend(rgba);
        model.extend(rgba);
    }
    Ok(())
}

fn vector_keys(
    b: &mut Vec<u8>,
    keys: &[(u32, V3)],
    random: V3,
    repeat: bool,
    proportional: bool,
) -> Result<u16> {
    ensure!(
        !keys.is_empty() && keys.len() < 256,
        "invalid EFL vector curve"
    );
    let p = b.len();
    b.extend(((keys.len() as u32) | if repeat { 0x40000000 } else { 0 }).to_le_bytes());
    for &(t, value) in keys {
        b.extend(t.to_le_bytes());
        for (v, r) in value.into_iter().zip(random) {
            let r = if proportional { v * r } else { r };
            b.extend((v - r).to_le_bytes());
            b.extend((r * 2.).to_le_bytes());
        }
    }
    Ok(p.try_into()?)
}
pub fn sample(keys: &[(u32, V3)], t: u32) -> V3 {
    let mut prev = keys[0];
    for &(frame, value) in &keys[1..] {
        if t <= frame {
            let w = (t.saturating_sub(prev.0) as f32 / (frame - prev.0) as f32).min(1.);
            return core::array::from_fn(|i| prev.1[i] + w * (value[i] - prev.1[i]));
        }
        prev = (frame, value);
    }
    prev.1
}

// 81F4784A samples a short definition's vector at the current 30 Hz tick.
// GU draws the intervening 60 Hz frame too.
fn short_vector_samples(keys: &[(u32, V3)], rate: f32, life: u16, looping: bool) -> Keys {
    let mut samples = Vec::new();
    let period = (keys.last().unwrap().0 as f32 * rate) as u32;
    for frame in 0..=u32::from(life) {
        let mut tick = frame & !1;
        if looping {
            tick %= period.max(1);
        }
        let age = tick as f32 / rate;
        let next = keys.partition_point(|&(time, _)| (time as f32) < age);
        let value = match next {
            0 => keys[0].1,
            n if n == keys.len() => keys[n - 1].1,
            n => {
                let (a, from) = keys[n - 1];
                let (b, to) = keys[n];
                let t = (age - a as f32) / (b - a) as f32;
                core::array::from_fn(|i| from[i] + t * (to[i] - from[i]))
            }
        };
        samples.push((frame, value));
    }
    samples
}

// GU integrates velocity. Two adjacent keys around each slope change preserve
// a linear position segment without using a key for every frame of a long life.
fn travel_steps(keys: &[(u32, V3)], delay: u32, end: u32, repeat: bool) -> Vec<(u32, glam::Vec3)> {
    let mut steps = vec![(0, glam::Vec3::ZERO)];
    let mut set = |t: u32, v| {
        if t <= end {
            let last = steps.last_mut().unwrap();
            if last.0 == t {
                last.1 = v;
            } else if last.1 != v {
                steps.push((t, v));
            }
        }
    };
    for &[(a, from), (b, to)] in keys.array_windows() {
        if b > a {
            set(
                delay + a,
                (glam::Vec3::from(to) - glam::Vec3::from(from)) / (b - a) as f32,
            );
        }
    }
    set(delay + keys.last().unwrap().0, glam::Vec3::ZERO);
    if repeat {
        let first = steps[0].1;
        if steps.last().unwrap().0 == end {
            steps.last_mut().unwrap().1 = first;
        } else {
            steps.push((end, first));
        }
    }
    let mut out = vec![steps[0]];
    for &[(a, prev), (b, v)] in steps.array_windows() {
        if b > a + 1 {
            out.push((b - 1, prev));
        }
        out.push((b, v));
    }
    out
}

// Keep scale and colour at zero until the delayed emission starts.
fn delay_visible_keys<T: Default + Copy>(keys: &mut Vec<(u32, T)>, delay: u32) {
    if delay == 0 {
        return;
    }
    // Frontier clamps to the first value from birth, even if its key is later.
    if keys[0].0 != 0 {
        keys.insert(0, (0, keys[0].1));
    }
    for (frame, _) in keys.iter_mut() {
        *frame += delay;
    }
    if delay > 1 {
        keys.insert(0, (delay - 1, T::default()));
    }
    keys.insert(0, (0, T::default()));
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum UvSampling {
    Linear,
    Repeat,
    Stepped,
    Tiles,
}

// 81F4BAA4 / 81F4EE34 use 81F4784A once every two frames. A transition
// between adjacent ticks never samples an intermediate point in the atlas.
// Longer spans with identical endpoints are holds, not scrolling.
fn discrete_uv_track(keys: &[(u32, V3)]) -> bool {
    keys.windows(2).all(|pair| {
        let (start, a) = pair[0];
        let (end, b) = pair[1];
        a[..2] == b[..2] || (start % 2 == 0 && start.checked_add(2) == Some(end))
    })
}

fn primary_uv(
    model: &mut Vec<u8>,
    sheet: Option<&Sheet>,
    speed: [f32; 2],
    origin: [f32; 2],
    offsets: &[(u32, V3)],
    sampling: UvSampling,
    delay: u32,
) -> Result<()> {
    if sheet.is_none() && offsets.is_empty() && speed == [0.; 2] && origin == [0.; 2] {
        return Ok(());
    }
    let mut uv = [0; 64];
    float(&mut uv, 32, 1.);
    if let Some(sheet) = sheet {
        for axis in 0..2 {
            let offsets = sheet.uv_offsets();
            ensure!(offsets.len() < 256, "too many primary UV keys");
            put(&mut uv, 48 + axis * 4, model.len().try_into()?);
            // GU's stepped primary UV keys disable interpolation between tiles.
            model.extend((0x18000000 | offsets.len() as u32).to_le_bytes());
            for (age, offset) in offsets.enumerate() {
                model.extend((delay + age as u32).to_le_bytes());
                model.extend(offset[axis].to_le_bytes());
                model.extend(0f32.to_le_bytes());
            }
        }
    } else if !offsets.is_empty() {
        ensure!(offsets.len() < 256, "too many primary UV keys");
        for axis in 0..2 {
            put(&mut uv, 48 + axis * 4, model.len().try_into()?);
            let flags = match sampling {
                UvSampling::Linear => 0,
                UvSampling::Repeat => 0x40000000,
                _ => 0x18000000,
            };
            model.extend((offsets.len() as u32 | flags).to_le_bytes());
            for &(age, value) in offsets {
                model.extend((delay + age).to_le_bytes());
                model.extend(value[axis].to_le_bytes());
                model.extend(0f32.to_le_bytes());
            }
        }
    } else {
        // A6B824 initializes primary UVs; A6BC0C advances them per EFL frame.
        for (axis, speed) in speed.into_iter().enumerate() {
            float(&mut uv, axis * 8, origin[axis] - (delay as f32) * speed);
            float(&mut uv, 16 + axis * 8, speed);
        }
    }
    let offset = append(model, &uv).try_into()?;
    short(model, 308, offset);
    Ok(())
}

// 81F46CE6 binds these six tables from the same directory. Keep integer
// tracks distinct from colour keys even though both records are 16 bytes.
struct BankTables<'a> {
    emitters: &'a [[u8; 112]],
    vectors: &'a [[u8; 24]],
    colors: &'a [[u8; 16]],
    integers: &'a [[u8; 16]],
    short: &'a [[u8; 56]],
    wide: &'a [[u8; 140]],
}

impl<'a> BankTables<'a> {
    fn parse(data: &'a [u8]) -> Result<Self> {
        fn take<'a, const N: usize>(tail: &mut &'a [u8], count: u16) -> Result<&'a [[u8; N]]> {
            let (rows, rest) = tail
                .split_at_checked(usize::from(count) * N)
                .context("truncated effect table")?;
            *tail = rest;
            Ok(rows.as_chunks::<N>().0)
        }
        ensure!(half(data, 0)? >= 4, "unsupported Frontier effect bank");
        let mut tail = data.get(28..).context("short effect bank")?;
        Ok(Self {
            emitters: take(&mut tail, half(data, 2)?)?,
            vectors: take(&mut tail, half(data, 4)?)?,
            colors: take(&mut tail, half(data, 6)?)?,
            integers: take(&mut tail, half(data, 8)?)?,
            short: take(&mut tail, half(data, 10)?)?,
            wide: take(&mut tail, half(data, 12)?)?,
        })
    }

    fn definitions(&self, wide: bool) -> impl Iterator<Item = &'a [u8]> {
        let short = if wide { &[] } else { self.short };
        let long = if wide { self.wide } else { &[] };
        short
            .iter()
            .map(|d| d.as_slice())
            .chain(long.iter().map(|d| d.as_slice()))
    }
}

/// A short definition whose child keys can be driven by one periodic clock.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ChildLoop {
    pub selector: u16,
    pub delay: u32,
    pub interval: u32,
    pub life: u32,
    pub offset: V3,
}

#[derive(Clone, Debug)]
pub struct MonsterEmitter {
    pub repeat_interval: Option<u32>,
    pub children: Vec<ChildLoop>,
    pub single_pass_fallback: bool,
}

/// 81F482A4 groups rows by selector. FFFF restarts the parent after the last
/// delay, including in mixed groups. A child track does not restart its parent.
pub fn monster_emitters(data: &[u8]) -> Result<BTreeMap<u16, MonsterEmitter>> {
    let bank = BankTables::parse(data)?;
    #[derive(Default)]
    struct Group<'a> {
        draw: bool,
        repeat: bool,
        last: u32,
        controllers: Vec<(&'a [u8], &'a [u8])>,
    }
    let mut groups = BTreeMap::<u16, Group>::new();
    for row in bank.emitters {
        let group = groups.entry(half(row, 80)?).or_default();
        group.last = group.last.max(u32::from(half(row, 78)?));
        let definition = half(row, 76)?;
        if definition == u16::MAX {
            group.repeat = true;
            continue;
        }
        group.draw = true;
        if word(row, 84) & 1 == 0 {
            // 81F46CE6 binds short +36 to the integer key table.
            for def in bank.short {
                if half(def, 4)? == definition && half(def, 36)? != 0 {
                    group.controllers.push((row, def));
                }
            }
        }
    }
    let mut result = BTreeMap::new();
    for (&selector, group) in &groups {
        if !group.draw {
            continue;
        }
        // 81F4B76E runs once per controller. Preserve row and definition
        // order, including two controllers that target the same child.
        let mut children = Vec::new();
        for &(row, def) in &group.controllers {
            if let Some(child) = child_loop(row, def, bank.integers)?
                && groups.get(&child.selector).is_some_and(|g| g.draw)
            {
                children.push(child);
            }
        }
        result.insert(
            selector,
            MonsterEmitter {
                repeat_interval: group.repeat.then_some((group.last + 2).next_multiple_of(2)),
                children,
                single_pass_fallback: false,
            },
        );
    }
    Ok(result)
}

/// Read one non-looping short controller whose child selector varies over time.
/// Keep the parent route in the catalogue, just like fixed-period controllers.
pub fn monster_child_keys(data: &[u8], selector: u16) -> Result<Vec<(u32, u16)>> {
    let bank = BankTables::parse(data)?;
    let mut result = Vec::new();
    for row in bank.emitters {
        if half(row, 80)? != selector || word(row, 84) & 1 != 0 {
            continue;
        }
        let definition = half(row, 76)?;
        for def in bank.short {
            let track = half(def, 36)?;
            if half(def, 4)? != definition || track == 0 {
                continue;
            }
            let rate = f32::from_bits(word(row, 92));
            ensure!(
                half(row, 88)? == 1 && (rate == 1. || rate < 0.01),
                "unsupported child rate"
            );
            let delay = u32::from(half(row, 78)?);
            let life = u32::from(half(def, 12)?);
            let mut last = None;
            for k in bank.integers {
                if half(k, 6)? != track {
                    continue;
                }
                let frame = word(k, 0);
                ensure!(
                    last.is_none_or(|t| frame > t) && half(k, 4)? == 1,
                    "unsupported child key"
                );
                last = Some(frame);
                if frame < life {
                    result.push((delay + frame, u16::try_from(word(k, 8) & !0x8000)?));
                }
            }
            ensure!(
                last.is_some_and(|t| t >= life),
                "missing or looping child track {track}"
            );
        }
    }
    ensure!(!result.is_empty(), "missing child keys for {selector}");
    result.sort_by_key(|k| k.0);
    Ok(result)
}

// 81F4B76E tests key time against age modulo the last key's time. Only
// collapse the track when a fixed interval reproduces every emission.
fn child_loop(row: &[u8], def: &[u8], keys: &[[u8; 16]]) -> Result<Option<ChildLoop>> {
    let track = half(def, 36)?;
    let rate = f32::from_bits(word(row, 92));
    if half(row, 88)? != 1
        || !(rate == 1. || rate < 0.01)
        || half(def, 14)? != 0
        || vec(row, 12) != [0.; 3]
    {
        return Ok(None);
    }
    let mut keys = keys
        .iter()
        .filter(|k| u16::from_le_bytes([k[6], k[7]]) == track);
    let first = keys
        .next()
        .with_context(|| format!("missing child track {track}"))?;
    let Some(next) = keys.next() else {
        return Ok(None);
    };
    let interval = word(next, 0);
    let child = word(first, 8);
    if word(first, 0) != 0
        || half(first, 4)? & 1 == 0
        || interval == 0
        || !std::iter::once(next)
            .chain(keys)
            .enumerate()
            .all(|(i, key)| {
                interval.checked_mul(i as u32 + 1) == Some(word(key, 0)) && word(key, 8) == child
            })
    {
        return Ok(None);
    }
    // 81F4B6BA copies bit 15 to a separate flag before comparing selectors.
    let Ok(selector) = u16::try_from(child & !0x8000) else {
        return Ok(None);
    };
    let offset = vec(row, 0);
    ensure!(
        offset.iter().all(|x| x.is_finite()),
        "nonfinite child offset"
    );
    Ok(Some(ChildLoop {
        offset,
        selector,
        delay: u32::from(half(row, 78)?),
        interval,
        life: u32::from(half(def, 12)?),
    }))
}

// A9958C copies this selector into each particle. B007FC selects the
// corresponding blend state instead of using the material's blend state.
#[repr(u32)]
#[derive(Clone, Copy)]
pub enum Blend {
    Additive = 0,
    Alpha = 1,
    ReverseSubtract = 6, // BSBlendRevSubBlendAlpha
}

impl Blend {
    fn from_frontier(mode: u8) -> Self {
        // FZ HD 113CEBFA / 113D3329 use the same alpha factors for modes
        // 0 and 2. Mode 2 changes the blend operation to reverse subtract.
        match mode {
            1 => Self::Additive,
            2 => Self::ReverseSubtract,
            _ => Self::Alpha,
        }
    }
}

#[repr(u32)]
#[derive(Clone, Copy)]
pub enum Facing {
    World = 0,
    Camera = 1,
    CameraYaw = 3,
    CameraPosition = 13,
    CameraAlongZ,
    CameraWithLocalTravel,
}

impl Facing {
    fn from_frontier(flags: u32) -> Self {
        // HD 113CEA0A (short definitions) and 113D3133 (wide) apply the
        // inverse view rotation or its yaw-only basis after local rotation.
        if flags & 1 != 0 {
            Self::Camera
        } else if flags & 2 != 0 {
            Self::CameraYaw
        } else {
            Self::World
        }
    }
}

#[repr(u32)]
#[derive(Clone, Copy)]
pub enum EulerOrder {
    LocalXyz = 0,
    Legacy = 4,
}

#[derive(Clone)]
pub struct Layer {
    pub mesh: u16,
    pub frames_per_second: f32,
    pub blend: Blend,
    pub delay: u16,
    pub life: u16,
    pub count: u16,
    pub position: V3,
    pub spread: V3,
    pub rotation: Keys,
    pub rotation_range: V3,
    pub proportional_rotation: bool,
    pub scale: Keys,
    pub scale_range: V3,
    pub movement: Keys,
    pub repeat_movement: bool,
    pub color: Vec<(u32, [u8; 4])>,
    pub repeat_color: bool,
    pub uv_speed: [f32; 2],
    pub uv_origin: [f32; 2],
    pub uv_keys: Keys,
    pub uv_sampling: UvSampling,
    pub pulse: bool,
    pub rotation_order: EulerOrder,
    pub facing: Facing,
    pub inherit_joint_rotation: bool,
    pub camera_depth: Keys,
    pub draw_flags: u8,
    pub soft_particle: f32,
    pub shared_scale: bool,
    pub wide_spread: Vec<[V3; 3]>,
    pub window: Option<(u16, u16, u16)>,
}

impl Layer {
    // GU AFB2BC and AF7958 read an 8-bit key count. For a long wide layer
    // keep one velocity per 81F4F9B6 update instead of duplicating it on
    // the intervening frame. Only fixed meshes with no other clocks qualify.
    fn fit_wide_travel(&mut self) {
        let life = u32::from(self.life);
        if life < 255
            || !self.delay.is_multiple_of(2)
            || self.rotation.len() != 1
            || travel_steps(&self.movement, 0, life, false).len() < 256
        {
            return;
        }
        self.frames_per_second = 30.;
        self.life = self.life.div_ceil(2);
        self.delay /= 2;
        for (time, _) in self.movement.iter_mut().chain(&mut self.scale) {
            *time /= 2;
        }
        // Colour keys can fall between ticks. Sample the linear envelope
        // at each source update, including the two sides of an odd key.
        self.color = (0..=life)
            .step_by(2)
            .map(|frame| {
                let next = self.color.partition_point(|&(time, _)| time < frame);
                let rgba = match next {
                    0 => self.color[0].1,
                    i if i == self.color.len() => self.color[i - 1].1,
                    i => {
                        let (a, from) = self.color[i - 1];
                        let (b, to) = self.color[i];
                        let t = (frame - a) as f32 / (b - a) as f32;
                        core::array::from_fn(|j| {
                            (f32::from(from[j]) * (1. - t) + f32::from(to[j]) * t) as u8
                        })
                    }
                };
                (frame / 2, rgba)
            })
            .collect();
    }

    // The legacy common effects use the hunter's 30 Hz clock.
    pub fn legacy(mesh: u16, life: u16) -> Self {
        Self {
            mesh,
            frames_per_second: 30.,
            blend: Blend::Additive,
            delay: 0,
            life,
            count: 1,
            position: [0.; 3],
            spread: [0.; 3],
            rotation: vec![(0, [0.; 3])],
            rotation_range: [0.; 3],
            proportional_rotation: false,
            scale: vec![(0, [1.; 3])],
            scale_range: [0.; 3],
            movement: vec![(0, [0.; 3])],
            repeat_movement: false,
            color: vec![(0, [255; 4])],
            repeat_color: false,
            uv_speed: [0.; 2],
            uv_origin: [0.; 2],
            uv_keys: Vec::new(),
            uv_sampling: UvSampling::Linear,
            pulse: false,
            rotation_order: EulerOrder::Legacy,
            facing: Facing::World,
            inherit_joint_rotation: false,
            camera_depth: Vec::new(),
            draw_flags: 0,
            soft_particle: 0.,
            shared_scale: false,
            wide_spread: Vec::new(),
            window: None,
        }
    }
}

#[derive(Clone, Copy)]
pub struct ModelParticle<'a> {
    pub bank: u16,
    pub object: u16,
    pub life: u16,
    pub scale: &'a [(u32, [f32; 3])],
    pub motion: &'a [(u32, [f32; 3])],
    pub colors: &'a [(u32, u32)],
    pub blend: Blend,
    pub camera_facing: bool,
    pub uv_start: [f32; 2],
    pub uv_end: [f32; 2],
}

// 81F4E4C2 (short) and 81F4FF30 (wide) test the current mesh key against
// the local object count. Out-of-range IDs address effect.bin unchanged.
fn monster_mesh_id(count: usize, bank: u16, id: u16) -> Result<u16> {
    ensure!(id < 0x8000, "object bank mesh ID exceeds split namespace");
    match bank {
        1 if usize::from(id) < count => Ok(id),
        0 | 1 => Ok(0x8000 | id),
        _ => anyhow::bail!("unmapped object bank {bank}"),
    }
}

pub struct Compiler {
    common: Vec<u8>,
    model_flags: u32,
    joint: Vec<u8>,
    proof: [u8; 160],
    rows: Vec<u8>,
    count: u16,
    list_start: u16,
    routes: Vec<u8>,
    assets: Vec<Asset>,
    mesh_layers: BTreeMap<usize, Vec<(usize, u32)>>,
    material_colors: BTreeMap<usize, V3>,
    pub meshes: BTreeSet<usize>,
    pub sheets: Vec<Sheet>,
    pub tile_sheets: Vec<TileSheet>,
    pub dust_color: [u8; 3],
    namespace: String,
    monster_objects: Option<usize>,
    native_delay: bool,
    monster: Option<MonsterEmitter>,
}
impl Compiler {
    pub fn new(weapon: &[arc::Entry<'_>], mut proof: [u8; 160], namespace: &str) -> Result<Self> {
        let efl = weapon
            .iter()
            .find(|e| e.kind == EFL && e.name == r"effect\pl\w00\w00_000")
            .context("missing native model-particle template")?
            .unpack()?;
        ensure!(
            efl.starts_with(b"EFL\0\x06\x03\x12\x20"),
            "unexpected EFL version"
        );
        let data = &efl[48..];
        ensure!(word(data, 4) & 255 == 5, "expected a native model particle");
        let c = (word(data, 0) >> 8) as usize;
        ensure!(
            word(data, c) == word(&proof, 72),
            "EFL and PEL generator masks differ"
        );
        let m = (word(data, 4) >> 8) as usize;
        // GU reads a joint-offset table immediately after the particle list.
        // The first retail joint is an identity transform with no curves.
        let lists = usize::from(half(&efl, 16)?);
        let j = word(data, lists * 16) as usize;
        ensure!(
            data[j + 104..j + 112] == [0; 8],
            "expected a native joint without external curves"
        );
        proof[..32].fill(0);
        for i in 0..3 {
            float(&mut proof, 32 + i * 4, 1.);
        }
        proof[54] = 0; // native parent/joint attachment
        proof[56] = 2; // world orientation, independent of joint rotation
        proof[58] = 0; // end with child particles
        Ok(Self {
            common: data[c..c + 192].to_vec(),
            model_flags: word(
                data.get(m..m + 320)
                    .context("short native model particle")?,
                0,
            ) & 0x00ff_ffff,
            joint: data[j..j + 112].to_vec(),
            proof,
            rows: vec![],
            count: 0,
            list_start: 0,
            routes: vec![],
            assets: vec![],
            mesh_layers: BTreeMap::new(),
            material_colors: BTreeMap::new(),
            meshes: BTreeSet::new(),
            sheets: Vec::new(),
            tile_sheets: Vec::new(),
            // Area 0 fallback for conversion without the Vita palette.
            dust_color: [126, 118, 109],
            namespace: namespace.to_owned(),
            monster_objects: None,
            native_delay: namespace == "frontier_ms",
            monster: None,
        })
    }
    fn layer(&mut self, mut layer: Layer, sheet: Option<Sheet>) -> Result<()> {
        self.meshes.insert(usize::from(layer.mesh));
        let id = self.count;
        self.count = self
            .count
            .checked_add(1)
            .context("too many effect layers")?;
        let path = format!(r"effect\{}\e{id}", self.namespace);
        // One particle directory entry, followed by one joint offset.
        let mut data = vec![0; 20];
        let mut common = self.common.clone();
        // One native emission, with no LOD thinning of required feedback.
        put(&mut common, 8, word(&self.common, 8) | 4);
        if let Some(interval) = self
            .monster
            .as_ref()
            .and_then(|emitter| emitter.repeat_interval)
        {
            ensure!(interval >= 1, "repeat_interval must be >= 1");
            let max_live = (u32::from(layer.life).div_ceil(interval) + 1) * u32::from(layer.count);
            short(&mut common, 12, u16::try_from(max_live)?);
            put(&mut common, 72, layer.count.into());
            put(&mut common, 76, 0);
            put(&mut common, 80, 1);
            put(&mut common, 84, interval - 1);
        } else {
            short(&mut common, 12, layer.count);
            put(&mut common, 72, layer.count.into());
            put(&mut common, 76, 1);
            put(&mut common, 80, 1);
            put(&mut common, 84, 0);
        }
        // Native box emission, independently randomized per particle.
        common[120] = u8::from(layer.spread != [0.; 3]);
        for (i, range) in layer.spread.into_iter().enumerate() {
            float(&mut common, 96 + i * 8, range);
            float(&mut common, 100 + i * 8, 0.);
        }
        particle_block(&mut data, 0, 0, &common);
        let mut model = vec![0; 320];
        put(&mut model, 0, self.model_flags | (layer.blend as u32) << 24);
        float(&mut model, 28, 1.);
        float(&mut model, 32, 1.);
        float(&mut model, 40, 1.);
        let mesh = if let Some(sheet) = &sheet {
            sheet.path(&self.namespace)
        } else if layer.uv_sampling == UvSampling::Tiles {
            let tiles = TileSheet::new(id, layer.mesh, &mut layer.uv_keys)?;
            let path = tiles.path(&self.namespace);
            self.tile_sheets.push(tiles);
            path
        } else {
            format!(r"effect\{}\m{}", self.namespace, layer.mesh)
        };
        model[80..80 + mesh.len()].copy_from_slice(mesh.as_bytes());
        let (native_facing, draw_flags) = match layer.facing {
            Facing::CameraWithLocalTravel => (Facing::Camera, layer.draw_flags),
            Facing::CameraAlongZ => (Facing::World, layer.draw_flags | FACE_CAMERA_ALONG_Z),
            facing => (facing, layer.draw_flags),
        };
        if layer.shared_scale || layer.window.is_some() || !layer.wide_spread.is_empty() {
            // Share birth samples between consecutive EFLs of a single
            // source particle. The suffix stays inside the NUL-padded name.
            ensure!(mesh.len() < 34, "FX path overlaps birth parameters");
            model[116..119].copy_from_slice(b"FZR");
            model[119] = u8::from(layer.shared_scale);
            if let Some((first, index, count)) = layer.window {
                let group = self
                    .namespace
                    .bytes()
                    .fold(0u32, |h, b| h.wrapping_mul(31).wrapping_add(u32::from(b)));
                put(&mut model, 120, (group << 16) | u32::from(first));
                short(&mut model, 124, index);
                short(&mut model, 126, count);
            }
        }
        if draw_flags != 0 || layer.soft_particle > 0. || !layer.wide_spread.is_empty() {
            // Private fields after the NUL-terminated model path and FZD1 data.
            ensure!(mesh.len() < 39, "model name overlaps Frontier draw fields");
            model[136..139].copy_from_slice(b"FZF");
            model[139] = draw_flags;
            float(&mut model, 140, layer.soft_particle);
        }
        // A949F8 reads the Euler order and axis 6 disables travel alignment.
        put(
            &mut model,
            256,
            0x60 | layer.rotation_order as u32 | (native_facing as u32) << 8,
        );
        // Delayed PAC layers must start all curves at birth. GU can
        // retire a zero-scale model before its visible envelope begins.
        let native_delay = self.monster.is_some()
            || self.native_delay
            || layer.repeat_movement
            || draw_flags & MESH_WINDOW != 0;
        let delay = if native_delay {
            0
        } else {
            u32::from(layer.delay)
        };
        let depth = &layer.camera_depth;
        if depth.iter().any(|&(_, v)| v[2] != 0.) {
            // A956D8 moves the final model origin along the camera-to-particle ray.
            if draw_flags & CAMERA_DEPTH_ALONG_VIEW != 0 {
                float(&mut model, 272, depth[0].1[2]);
            } else {
                put(&mut model, 268, 1 << 28);
                float(&mut model, 272, -depth[0].1[2]);
            }
            if depth.len() > 1 {
                // The native model name ends at its NUL. The private suffix
                // locates the depth keys without altering the model path.
                ensure!(mesh.len() < 48, "model name overlaps its depth keys");
                model[128..132].copy_from_slice(b"FZD1");
                let offset = model.len() as u32;
                put(&mut model, 132, offset);
                model.extend((depth.len() as u32).to_le_bytes());
                for &(frame, value) in depth {
                    model.extend((frame + delay).to_le_bytes());
                    model.extend((-value[2]).to_le_bytes());
                }
            }
        }
        // Signed ranges become native [minimum, width] random curves.
        for (frame, _) in &mut layer.rotation {
            *frame += delay;
        }
        let rot = vector_keys(
            &mut model,
            &layer.rotation,
            layer.rotation_range,
            false,
            layer.proportional_rotation,
        )?;
        short(&mut model, 304, rot);
        delay_visible_keys(&mut layer.scale, delay);
        // Random scale is factored into each authored key, not resampled per frame.
        let sc = vector_keys(
            &mut model,
            &layer.scale,
            layer.scale_range,
            layer.pulse,
            true,
        )?;
        short(&mut model, 306, sc);
        if sheet.is_some() {
            layer.color = vec![(0, [255; 4])];
        }
        color_keys(&mut model, layer.color, delay, layer.repeat_color)?;
        primary_uv(
            &mut model,
            sheet.as_ref(),
            layer.uv_speed,
            layer.uv_origin,
            &layer.uv_keys,
            layer.uv_sampling,
            delay,
        )?;
        wide::encode(
            &mut model,
            &layer.wide_spread,
            delay,
            layer.frames_per_second == 30.,
        )?;
        self.sheets.extend(sheet);
        particle_block(&mut data, 4, 5, &model);
        // Native lifetime envelope; the authored colour curve supplies alpha.
        let duration = delay + u32::from(layer.life);
        let mut life = vec![0; 16];
        put(&mut life, 4, duration);
        particle_block(&mut data, 8, 0x12, &life);
        let moving = layer.movement.iter().any(|&(_, v)| v != [0.; 3]);
        let mut movement = vec![0; 128];
        put(&mut movement, 0, 4);
        if moving {
            let vertical = layer
                .movement
                .iter()
                .all(|&(_, v)| v[0] == 0. && v[2] == 0.);
            let mut directions = vec![(0, [0.; 3])];
            let mut speeds = Vec::new();
            // GU 9BD8E0 rotates the chosen axis, then A64DD8 applies speed.
            put(&mut movement, 4, if vertical { 2 << 8 } else { 0 });
            let repeat = layer.repeat_movement;
            let sparse = repeat || duration >= 255;
            let velocities = if sparse {
                let end = if repeat {
                    layer.movement.last().unwrap().0
                } else {
                    duration
                };
                travel_steps(&layer.movement, delay, end, repeat)
            } else {
                (0..=duration)
                    .map(|t| {
                        let age = t.saturating_sub(delay);
                        let delta = if t < delay {
                            glam::Vec3::ZERO
                        } else {
                            glam::Vec3::from(sample(&layer.movement, age + 1))
                                - glam::Vec3::from(sample(&layer.movement, age))
                        };
                        (t, delta)
                    })
                    .collect()
            };
            for (t, delta) in velocities {
                let speed = if vertical { delta.y } else { delta.length() };
                if !vertical && speed > 0. {
                    let angles = [
                        0.,
                        (-delta.z / speed).clamp(-1., 1.).asin(),
                        delta.y.atan2(delta.x),
                    ];
                    if t == 0 {
                        directions[0].1 = angles;
                    } else {
                        directions.push((t, angles));
                    }
                }
                if sparse && !vertical && speed == 0. && t != 0 {
                    directions.push((t, directions.last().unwrap().1));
                }
                speeds.push((t, speed));
            }
            let direction = vector_keys(&mut movement, &directions, [0.; 3], repeat, false)?;
            short(&mut movement, 56, direction);
            let offset: u16 = movement.len().try_into()?;
            ensure!(speeds.len() < 256, "too many EFL travel keys");
            movement
                .extend((speeds.len() as u32 | if repeat { 0x40000000 } else { 0 }).to_le_bytes());
            for (t, speed) in speeds {
                movement.extend(t.to_le_bytes());
                movement.extend(speed.to_le_bytes());
                movement.extend(0f32.to_le_bytes());
            }
            short(&mut movement, 58, offset);
        }
        particle_block(&mut data, 12, u8::from(moving), &movement);
        // The PEL supplies the event's world transform. AEB390 reads this
        // local translation, so the five uppercut emitters turn with the swing.
        let mut joint = self.joint.clone();
        if native_delay {
            // AEB390 loads the initial wait and A5ABC4 counts it before birth.
            put(&mut joint, 100, u32::from(layer.delay));
        }
        if matches!(layer.facing, Facing::Camera | Facing::CameraYaw)
            && draw_flags & CAMERA_DEPTH_ALONG_VIEW == 0
        {
            // GU joint mode 2 transforms the origin by the parent but keeps
            // the local basis. Inheriting yaw here would turn billboards edge-on.
            put(&mut joint, 0, (word(&self.joint, 0) & !0xf000) | 0x2000);
        }
        for (axis, value) in layer.position.into_iter().enumerate() {
            float(&mut joint, 32 + axis * 4, value);
        }
        let j = append(&mut data, &joint);
        put(&mut data, 16, j.try_into()?);
        let mut efl = vec![0; 48];
        efl[..4].copy_from_slice(b"EFL\0");
        put(&mut efl, 4, 0x20120306);
        put(&mut efl, 8, data.len().try_into()?);
        float(&mut efl, 12, layer.frames_per_second);
        short(&mut efl, 16, 1);
        short(&mut efl, 18, 1);
        put(&mut efl, 20, 0x100);
        efl.extend(data);
        self.mesh_layers
            .entry(usize::from(layer.mesh))
            .or_default()
            .push((self.assets.len(), delay));
        self.assets.push(Asset {
            name: path.clone(),
            kind: EFL,
            data: efl,
        });
        self.rows.push(path.len().try_into()?);
        self.rows.extend(path.bytes());
        self.rows.push(0);
        let mut proof = self.proof;
        // 31C3A8 property 7 supplies the orientation mode to 31D92C.
        // Mode 0 uses the current joint rotation on every live update.
        if layer.inherit_joint_rotation {
            proof[56] = 0;
        }
        short(&mut proof, 48, id - self.list_start);
        self.rows.extend(proof);
        Ok(())
    }
    fn mesh_track(&mut self, layer: Layer, keys: &[(u32, u16)]) -> Result<()> {
        ensure!(
            layer.count == 1,
            "animated mesh emitter has multiple particles"
        );
        // Keep the authored ranges. A9958C samples them at birth using
        // one seed for all model windows belonging to this particle.
        let first_layer = self.count;
        let count = u16::try_from(keys.len())?;
        let life = u32::from(layer.life);
        for (i, &(start, mesh)) in keys.iter().enumerate() {
            let end = keys.get(i + 1).map_or(life, |&(time, _)| time);
            let mut window = layer.clone();
            window.mesh = mesh;
            window.draw_flags |= MESH_WINDOW;
            window.window = Some((first_layer, i as u16, count));
            // A94C10 first draws at age 1 and still draws at age == life.
            // Convert FZ [start,end) to GU (start,end] without an overlap.
            window.life = end.try_into()?;
            if start != 0 {
                let first = start + 1;
                let scale = sample(&window.scale, first);
                window.scale.retain(|&(time, _)| time > first);
                window
                    .scale
                    .splice(..0, [(0, [0.; 3]), (start, [0.; 3]), (first, scale)]);
            }
            self.layer(window, None)?;
        }
        Ok(())
    }

    /// Mark the first layer of a custom route.
    pub fn layer_count(&self) -> u16 {
        self.count
    }

    pub fn add_layer(&mut self, layer: Layer) -> Result<()> {
        self.layer(layer, None)
    }

    /// Complete a custom route from the layers appended since the marked index.
    pub fn route(&mut self, start: u16) {
        self.routes.extend(start.to_le_bytes());
        self.routes.extend((self.count - start).to_le_bytes());
    }
    /// Split local monster models and shared effect.bin models at output ID 0x8000.
    pub fn use_monster_meshes(&mut self, count: usize) {
        self.monster_objects = Some(count);
    }

    fn mesh_id(&self, bank: u16, id: u16) -> Result<u16> {
        match self.monster_objects {
            None => {
                ensure!(bank == 0, "unmapped object bank {bank}");
                Ok(id)
            }
            Some(count) => monster_mesh_id(count, bank, id),
        }
    }

    pub fn bank(&mut self, data: &[u8], bank: u16, selectors: &[u16]) -> Result<()> {
        self.moving_bank(data, bank, selectors, 0.)
    }

    /// Compile every authored mesh switch at the Frontier monster emitter's tick rate.
    pub fn monster_emitter(
        &mut self,
        data: &[u8],
        bank: u16,
        selector: u16,
        emitter: MonsterEmitter,
    ) -> Result<()> {
        let previous = self.monster.replace(emitter);
        let result = self.bank(data, bank, &[selector]);
        self.monster = previous;
        result
    }

    pub fn with_native_delay(&mut self, emit: impl FnOnce(&mut Self) -> Result<()>) -> Result<()> {
        let previous = std::mem::replace(&mut self.native_delay, true);
        let result = emit(self);
        self.native_delay = previous;
        result
    }

    pub fn delayed_bank(&mut self, data: &[u8], bank: u16, selectors: &[u16]) -> Result<()> {
        self.with_native_delay(|fx| fx.bank(data, bank, selectors))
    }

    /// Schedule the second route separately so it can sample its own anchor.
    pub fn split_delayed_bank(
        &mut self,
        data: &[u8],
        bank: u16,
        selector: u16,
        lead: u16,
    ) -> Result<()> {
        self.with_native_delay(|fx| {
            fx.bank_layers(data, bank, &[selector], 0., &[], 0..=lead - 1)?;
            fx.bank_layers(data, bank, &[selector], 0., &[], lead..=u16::MAX)
        })
    }

    pub fn delayed_bank_with_offsets(
        &mut self,
        data: &[u8],
        bank: u16,
        selector: u16,
    ) -> Result<Vec<u8>> {
        let first = self.assets.len();
        self.delayed_bank(data, bank, &[selector])?;
        let mut offsets = Vec::new();
        for asset in &mut self.assets[first..] {
            // Separate the EFL joint translation from its inherited orientation.
            let body = &mut asset.data[48..];
            let origin = word(body, 16) as usize + 32;
            let position = &mut body[origin..origin + 12];
            offsets.extend_from_slice(position);
            position.fill(0);
        }
        Ok(offsets)
    }

    pub fn moving_bank(
        &mut self,
        data: &[u8],
        bank: u16,
        selectors: &[u16],
        forward_per_tick: f32,
    ) -> Result<()> {
        self.bank_layers(data, bank, selectors, forward_per_tick, &[], 0..=u16::MAX)
    }

    // Combine repeated emissions on the same joint into one native route.
    pub fn staggered_bank(
        &mut self,
        data: &[u8],
        bank: u16,
        selector: u16,
        emissions: &[(u16, V3)],
    ) -> Result<()> {
        self.bank_layers(data, bank, &[selector], 0., emissions, 0..=u16::MAX)
    }

    fn bank_layers(
        &mut self,
        data: &[u8],
        bank: u16,
        selectors: &[u16],
        forward_per_tick: f32,
        emissions: &[(u16, V3)],
        delays: core::ops::RangeInclusive<u16>,
    ) -> Result<()> {
        let tables = BankTables::parse(data)?;
        let vectors = tables.vectors;
        let vector_curve = |id, initial, time_scale: f32| -> Keys {
            let mut keys: Keys = vectors
                .iter()
                .skip_while(|k| u16::from(k[18]) != id)
                .take_while(|k| u16::from(k[18]) == id)
                .map(|k| ((word(k, 12) as f32 * time_scale) as u32, vec(k, 0)))
                .collect();
            if keys.is_empty() {
                keys.push((0, initial));
            }
            keys
        };
        for &selector in selectors {
            let first = self.count;
            for row in tables.emitters {
                let delay = half(row, 78)?;
                if half(row, 80)? != selector || !delays.contains(&delay) {
                    continue;
                }
                let before = self.count;
                let definition = half(row, 76)?;
                if definition == u16::MAX {
                    continue;
                }
                let emitter_flags = word(row, 84);
                let wide = emitter_flags & 1 != 0;
                let rotation_offset = vec(row, 24);
                let base_scale = vec(row, 48);
                let scale_spread = vec(row, 60);
                // 81F482A4 passes row+92 to the child. 113CCAF0 and
                // 113CDE18 use the same multiplier for key times and lifetime.
                let rate = f32::from_bits(word(row, 92));
                let time_scale = if rate >= 0.01 { rate } else { 1. };
                for def in tables.definitions(wide) {
                    if half(def, 4)? != definition {
                        continue;
                    }
                    let source_bank = half(def, 6)?;
                    // 113CFE32 evaluates the short definition's local rotation
                    // curve in degrees. Other rotation curves use radians.
                    let local_rotation_id = if wide { 0 } else { half(def, 38)? };
                    let rotation_id = if local_rotation_id != 0 {
                        local_rotation_id
                    } else {
                        half(def, 16)?
                    };
                    let source_life = half(def, 12)?;
                    if bank == 4037 && matches!(selector, 45 | 93) && source_life == 0 {
                        // 81F4F9B6 expires this layer before its first draw.
                        continue;
                    }
                    let life = ((f32::from(source_life) * time_scale).ceil() as u16).max(1);
                    // 81F4784A samples the local curve once per Frontier tick. Preserve
                    // the held pose and fractional key times on the pierce and sprint slash.
                    let tick_rotation = self.namespace == "frontier_sa"
                        || matches!((bank, selector), (4010, 10 | 12 | 13 | 38) | (4038, 5));
                    let mut rotation = if tick_rotation && local_rotation_id != 0 {
                        let keys = vector_curve(rotation_id, [0.; 3], 1.);
                        let looping = vectors
                            .iter()
                            .find(|key| u16::from(key[18]) == rotation_id)
                            .is_some_and(|key| key[16] & 1 != 0);
                        short_vector_samples(&keys, time_scale, life, looping)
                    } else {
                        vector_curve(rotation_id, [0.; 3], time_scale)
                    };
                    if bank == 4037
                        && local_rotation_id != 0
                        && vectors
                            .iter()
                            .find(|key| u16::from(key[18]) == local_rotation_id)
                            .is_some_and(|key| key[16] & 1 != 0)
                    {
                        // AFB2BC interpolates a repeating curve's final segment back to
                        // its first value. Keep the authored full turns as an unwrapped ramp.
                        let [(0, start), (period, end)] = rotation.as_mut_slice() else {
                            anyhow::bail!("expected a two-key magnetic effect rotation");
                        };
                        ensure!(*period != 0, "zero magnetic rotation period");
                        let cycles = f32::from(life) / *period as f32;
                        for (&from, to) in start.iter().zip(end) {
                            let turn = *to - from;
                            ensure!(
                                turn % 360. == 0.,
                                "magnetic rotation must loop by a whole turn"
                            );
                            *to = from + turn * cycles;
                        }
                        *period = u32::from(life);
                    }
                    for (_, angles) in &mut rotation {
                        if local_rotation_id != 0 {
                            *angles = angles.map(f32::to_radians);
                        }
                        for (angle, offset) in angles.iter_mut().zip(rotation_offset) {
                            *angle += offset;
                        }
                    }
                    let ck = half(def, if wide { 110 } else { 32 })?;
                    let mut color: Vec<_> = tables
                        .colors
                        .iter()
                        .skip_while(|k| u16::from(k[6]) != ck)
                        .take_while(|k| u16::from(k[6]) == ck)
                        // Source 113CCAF0 reads R,G,B,A at offsets 8..11.
                        // GU's native colour curve has the same byte order.
                        .map(|k| {
                            (
                                (word(k, 0) as f32 * time_scale) as u32,
                                [k[8], k[9], k[10], k[11]],
                            )
                        })
                        .collect();
                    if color.is_empty() {
                        color.push((0, [255; 4]));
                    }
                    // 113D1B30 / 113D0690 advance UV once per two bank frames.
                    let uv_mode = def[if wide { 108 } else { 22 }];
                    let mut uv_origin = [0.; 2];
                    let mut uv_keys = Vec::new();
                    let mut uv_sampling = UvSampling::Linear;
                    let scroll_axes = match uv_mode {
                        0 => [false, false],
                        1 => [true, true],
                        2 => [true, false],
                        3 => [false, true],
                        4..=6 if wide || uv_mode <= 5 => {
                            uv_sampling = UvSampling::Stepped;
                            // HD 113D1CF0 / 113D1DC0 / 113D1E45 step a tiled
                            // texture over the authored, time-scaled period. Vita
                            // 81F4BAA4 modes 4/5 read the short definition at +24/+28.
                            let (tiles, period) = if wide {
                                (u32::from(half(def, 112)?), f32::from(half(def, 114)?))
                            } else {
                                (word(def, 24), word(def, 28) as i32 as f32)
                            };
                            ensure!(tiles > 0, "empty UV atlas");
                            let span = ((period * time_scale) as u32).max(1);
                            let dwell = span / tiles;
                            ensure!(dwell > 0, "zero UV atlas tile duration");
                            let side = if uv_mode == 4 { tiles.isqrt() } else { tiles };
                            for frame in (0..=u32::from(life)).step_by(2) {
                                let index = frame / dwell;
                                let tile = index % tiles;
                                let [x, y] = match uv_mode {
                                    4 if !wide => [index % side, tile / side],
                                    4 => [tile % side, tile / side],
                                    5 => [tile, 0],
                                    _ => [0, tile],
                                };
                                let value = [x as f32 / side as f32, y as f32 / side as f32, 0.];
                                if uv_keys.last().is_none_or(|&(_, prior)| prior != value) {
                                    uv_keys.push((frame, value));
                                }
                            }
                            [false, false]
                        }
                        7 => {
                            // 113D0A17 (short) and 81F4EE34 (wide) sample a vector UV track.
                            let id = if wide {
                                half(def, 112)?
                            } else {
                                word(def, 24).try_into()?
                            };
                            let keys = vector_curve(id, [0.; 3], time_scale);
                            let [u, v, _] = keys[0].1;
                            if keys.iter().all(|(_, p)| p[..2] == [u, v]) {
                                uv_origin = [u, v];
                            } else {
                                if self.monster.is_some() && discrete_uv_track(&keys) {
                                    uv_sampling = UvSampling::Tiles;
                                }
                                uv_keys = keys;
                            }
                            [false, false]
                        }
                        mode if wide => anyhow::bail!("unsupported wide Frontier UV mode {mode}"),
                        mode => anyhow::bail!("unsupported Frontier UV mode {mode}"),
                    };
                    let mut uv_speed = [0.; 2];
                    for (axis, enabled) in scroll_axes.into_iter().enumerate() {
                        if !enabled {
                            continue;
                        }
                        let period = if wide {
                            let period = half(def, 112 + 2 * axis)?;
                            ensure!(period != 0, "zero wide UV scroll period");
                            f32::from(period)
                        } else {
                            let period = word(def, 24 + 4 * axis) as i32;
                            ensure!(period != 0, "zero UV scroll period");
                            period as f32
                        };
                        uv_speed[axis] = 0.5 / (period * time_scale);
                    }
                    let mesh = self.mesh_id(source_bank, half(def, 8)?)?;
                    let flags = word(def, 0);
                    let movement_id = half(def, 14)?;
                    // 81F4D5BC restores the emitter origin before adding
                    // the short definition's sampled local displacement.
                    let absolute_motion = !wide;
                    // 81F4DD32 and 113D20E0 replace only RGB with the map dust colour.
                    if flags & 0x40 != 0 {
                        for (_, [r, g, b, _]) in &mut color {
                            [*r, *g, *b] = self.dust_color;
                        }
                    }
                    let long_short = self.monster.is_some() && !wide && life >= 255;
                    let repeat_period = |id| {
                        if !long_short || id == 0 {
                            return None;
                        }
                        let mut keys = vectors.iter().filter(|k| u16::from(k[18]) == id);
                        let first = keys.next()?;
                        if first[16] & 1 == 0 {
                            return None;
                        }
                        let period =
                            ((word(keys.next_back()?, 12) as f32 * time_scale) as u16).max(1);
                        // 81F4784A samples at even ticks. An odd period needs two cycles.
                        period.checked_mul(1 + period % 2)
                    };
                    let movement_period = repeat_period(movement_id);
                    let scale_id = if wide { 0 } else { half(def, 18)? };
                    let scale_period = repeat_period(scale_id);
                    let mut wide_spread = Vec::new();
                    let (movement, scale) = if wide {
                        let multipliers = [movement_id, rotation_id, half(def, 18)?]
                            .map(|id| vector_curve(id, [1.; 3], time_scale));
                        let curves = wide::integrate(
                            def,
                            life,
                            base_scale,
                            rotation_offset,
                            multipliers.each_ref(),
                        )?;
                        rotation = curves.rotation;
                        wide_spread = curves.spread;
                        (curves.movement, curves.scale)
                    } else {
                        let scale = if let Some(period) = scale_period {
                            short_vector_samples(
                                &vector_curve(scale_id, [1.; 3], 1.),
                                time_scale,
                                period,
                                true,
                            )
                        } else {
                            vector_curve(scale_id, [1.; 3], time_scale)
                        }
                        .into_iter()
                        .map(|(t, v)| (t, core::array::from_fn(|i| v[i] * base_scale[i])))
                        .collect();
                        let movement = if let Some(period) = movement_period {
                            short_vector_samples(
                                &vector_curve(movement_id, [0.; 3], 1.),
                                time_scale,
                                period,
                                true,
                            )
                        } else if matches!(bank, 4016..=4019) && movement_id != 0 {
                            let keys = vector_curve(movement_id, [0.; 3], 1.);
                            let looping = vectors
                                .iter()
                                .find(|key| u16::from(key[18]) == movement_id)
                                .is_some_and(|key| key[16] & 1 != 0);
                            short_vector_samples(&keys, time_scale, life, looping)
                        } else {
                            vector_curve(movement_id, [0.; 3], time_scale)
                        };
                        (movement, scale)
                    };
                    // 81E98634 moves the parent of the vacuum ring. A GU world
                    // emitter samples its anchor once, so add the parent's travel.
                    let movement = if forward_per_tick != 0. {
                        (0..=u32::from(life))
                            .map(|frame| {
                                let mut offset = sample(&movement, frame);
                                offset[2] += forward_per_tick * (frame / 2) as f32;
                                (frame, offset)
                            })
                            .collect()
                    } else {
                        movement
                    };
                    let mut position = vec(row, 0);
                    if absolute_motion {
                        // 113CF31B samples the absolute offset. GU travel
                        // integrates deltas, so seed the emitter at its first key.
                        for (origin, offset) in position.iter_mut().zip(movement[0].1) {
                            *origin += offset;
                        }
                    }
                    // Keep the existing shockwave and ready atlases. The other
                    // bank layers use native colour keys like the other weapons.
                    let sheet = (bank == 4022 && matches!(selector, 5 | 6 | 10 | 16 | 21))
                        .then(|| Sheet::new(self.count, mesh, life, &color, uv_speed));
                    let facing = match Facing::from_frontier(flags) {
                        // Only horizontal travel needs actor yaw. Pure vertical
                        // travel retains the inverse view rotation (81F4E4C2).
                        Facing::Camera
                            if movement.iter().any(|(_, [x, _, z])| *x != 0. || *z != 0.) =>
                        {
                            Facing::CameraPosition
                        }
                        facing => facing,
                    };
                    let camera_depth = if !wide {
                        vector_curve(half(def, 34)?, [0.; 3], time_scale)
                    } else {
                        Vec::new()
                    };
                    let layer = Layer {
                        mesh,
                        // 113CE033 advances two bank frames per 30 Hz simulation tick.
                        frames_per_second: 60.,
                        blend: Blend::from_frontier(def[if wide { 107 } else { 21 }]),
                        delay: delay - delays.start(),
                        life,
                        count: half(row, 88)?,
                        position,
                        spread: vec(row, 12),
                        rotation,
                        rotation_range: vec(row, 36),
                        proportional_rotation: false,
                        scale,
                        scale_range: core::array::from_fn(|i| {
                            if base_scale[i] == 0. {
                                0.
                            } else {
                                scale_spread[i] / base_scale[i]
                            }
                        }),
                        movement,
                        repeat_movement: movement_period.is_some(),
                        color,
                        repeat_color: false,
                        uv_speed,
                        uv_origin,
                        uv_keys,
                        uv_sampling,
                        pulse: scale_period.is_some(),
                        // FZ 81F4E4C2 and 81F4FF30 apply local X, Y, Z in sequence.
                        rotation_order: EulerOrder::LocalXyz,
                        facing,
                        // FZ 817BD7A0 mode 0 takes the live joint basis for the
                        // attached 4014/4015 (w12) and 4022 (w00) motion effects.
                        // 81216E36, 81E70430 and 811F5D2E also use joint bases.
                        inherit_joint_rotation: matches!(
                            (bank, selector),
                            (4010, 12 | 13)
                                | (4014, 2 | 3)
                                | (4015, 4 | 13)
                                | (4022, 9 | 12)
                                | (4016..=4019, 8)
                                | (4023, 5)
                                | (4007, 8..=10)
                        ),
                        camera_depth,
                        // 81F482A4 bit 1 shares the scale variate across axes.
                        // 81F4E4C2 / 81F4FF30 disable depth writes for flag 0x20.
                        wide_spread,
                        shared_scale: emitter_flags & 2 != 0 && scale_spread != [0.; 3],
                        window: None,
                        draw_flags: (emitter_flags as u8 >> 2) & 3
                            | if flags & 0x20 != 0 { NO_DEPTH_WRITE } else { 0 }
                            | if self
                                .monster
                                .as_ref()
                                .is_some_and(|e| e.single_pass_fallback)
                            {
                                SINGLE_FALLBACK
                            } else {
                                0
                            },
                        // 113CEC2B / 113D3354. Preserve the threshold even for dense volleys.
                        soft_particle: f32::from_bits(word(def, if wide { 128 } else { 40 })),
                    };
                    let keys = tracks::mesh_windows(
                        tables.integers,
                        half(def, 10)?,
                        mesh,
                        time_scale,
                        life,
                        |id| self.mesh_id(source_bank, id),
                    )?;
                    if !emissions.is_empty() {
                        ensure!(
                            sheet.is_none() && keys.len() == 1,
                            "staggered layers need a fixed mesh"
                        );
                        for &(delay, offset) in emissions {
                            let mut layer = layer.clone();
                            layer.delay = layer
                                .delay
                                .checked_add(delay)
                                .context("effect delay overflow")?;
                            for (position, offset) in layer.position.iter_mut().zip(offset) {
                                *position += offset;
                            }
                            self.layer(layer, None)?;
                        }
                    } else if keys.len() > 1 {
                        ensure!(sheet.is_none(), "animated mesh with an atlas");
                        for _ in 0..layer.count {
                            self.mesh_track(
                                Layer {
                                    count: 1,
                                    ..layer.clone()
                                },
                                &keys,
                            )?;
                        }
                    } else {
                        let mut layer = Layer {
                            mesh: keys[0].1,
                            ..layer
                        };
                        if wide
                            && uv_mode == 0
                            && sheet.is_none()
                            && forward_per_tick == 0.
                            && self
                                .monster
                                .as_ref()
                                .is_some_and(|e| e.repeat_interval.is_none())
                        {
                            layer.fit_wide_travel();
                        }
                        self.layer(layer, sheet)?;
                    }
                }
                ensure!(
                    self.count > before,
                    "missing definition for emitter {selector}"
                );
            }
            ensure!(self.count > first, "missing Frontier emitter {selector}");
            self.route(first);
        }
        Ok(())
    }

    /// Encode one callback-drawn model as a GU particle and return its route index.
    pub fn model_particle(&mut self, mesh: ModelParticle<'_>) -> Result<usize> {
        self.model_particle_with_tracks(mesh, &[], &[], false, 0.)
    }

    /// Callback meshes can rotate locally and finish scrolling before their last draw.
    pub fn model_particle_with_tracks(
        &mut self,
        mesh: ModelParticle<'_>,
        rotation: &[(u32, [f32; 3])],
        uv: &[(u32, [f32; 3])],
        yaw_only: bool,
        view_depth: f32,
    ) -> Result<usize> {
        let route = self.routes.len() / 4;
        ensure!(
            mesh.life > 0 && !mesh.scale.is_empty() && !mesh.colors.is_empty(),
            "model particle needs a lifetime, scale and colour"
        );
        let first = self.count;
        ensure!(
            mesh.object < 0x8000,
            "shell mesh ID exceeds split namespace"
        );
        let mut layer = Layer::legacy(self.mesh_id(mesh.bank, mesh.object)?, mesh.life);
        layer.scale = mesh.scale.to_vec();
        if !mesh.motion.is_empty() {
            layer.movement = mesh.motion.to_vec();
        }
        if !rotation.is_empty() {
            layer.rotation = rotation.to_vec();
        }
        if view_depth != 0. {
            layer.draw_flags |= CAMERA_DEPTH_ALONG_VIEW;
            layer.camera_depth = vec![(0, [0., 0., view_depth])];
        }
        if yaw_only {
            layer.facing = Facing::CameraYaw;
        } else if mesh.camera_facing {
            layer.facing = Facing::Camera;
        }
        if !uv.is_empty() {
            layer.uv_keys = uv.to_vec();
        } else if mesh.uv_start == mesh.uv_end {
            layer.uv_origin = mesh.uv_start;
        } else {
            layer.uv_keys = [(0, mesh.uv_start), (u32::from(mesh.life), mesh.uv_end)]
                .map(|(t, [u, v])| (t, [u, v, 0.]))
                .to_vec();
        }
        layer.color = mesh
            .colors
            .iter()
            .map(|&(frame, color)| (frame, argb_as_rgba(color)))
            .collect();
        // GU holds the last key until the particle expires.
        fn trim_held_tail<T: PartialEq>(keys: &mut Vec<(u32, T)>) {
            while keys.len() >= 2 && keys[keys.len() - 2].1 == keys[keys.len() - 1].1 {
                keys.pop();
            }
        }
        trim_held_tail(&mut layer.scale);
        trim_held_tail(&mut layer.color);
        layer.blend = mesh.blend;
        self.layer(layer, None)?;
        self.route(first);
        Ok(route)
    }

    /// Model callbacks may replace the diffuse and ambient RGB of a whole
    /// object in this bank. Neither alpha nor the shared tint changes.
    pub fn set_material_rgb(&mut self, bank: u16, object: u16, argb: u32) -> Result<()> {
        let mesh = usize::from(self.mesh_id(bank, object)?);
        let [r, g, b, _] = argb_as_rgba(argb);
        let rgb = [r, g, b].map(|v| f32::from(v) / 255.);
        ensure!(
            *self.material_colors.entry(mesh).or_insert(rgb) == rgb,
            "conflicting material overrides for FX mesh {mesh}"
        );
        Ok(())
    }

    pub(super) fn material_rgb(&self, id: usize) -> Option<V3> {
        self.material_colors.get(&id).copied()
    }

    // A layer can address a generated sheet or one window of a mesh track.
    // Resolve by its original bank-qualified object, never by the final path.
    pub(super) fn bind_mesh(&mut self, id: usize, draw: &MeshDraw) -> Result<()> {
        if draw.fog && draw.lights == 0 && draw.runtime_tint {
            return Ok(());
        }
        for &(index, delay) in self.mesh_layers.get(&id).into_iter().flatten() {
            draw.write(&mut self.assets[index].data, delay)
                .with_context(|| format!("FX mesh {id}, layer {index}"))?;
        }
        Ok(())
    }

    /// Drain the current PEL. Further selectors start at zero without
    /// duplicating the mesh bank or losing the EFL shading fixups.
    pub fn take_list(&mut self, name: &str) -> Asset {
        let mut pel = b"PEL\0".to_vec();
        for n in [15u32, 0, u32::from(self.count - self.list_start)] {
            pel.extend(n.to_le_bytes());
        }
        self.list_start = self.count;
        pel.append(&mut self.rows);
        pel.extend(0u32.to_le_bytes());
        Asset {
            name: format!(r"effect\{}\{name}", self.namespace),
            kind: PEL,
            data: pel,
        }
    }

    pub fn finish(mut self) -> (Vec<Asset>, Vec<u8>) {
        if self.list_start == 0 || self.list_start < self.count {
            let pel = self.take_list("particles");
            self.assets.push(pel);
        }
        (self.assets, self.routes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_lit_meshes_request_gu_stage_lights() -> Result<()> {
        for lights in [0, 1, 3] {
            let model = 80;
            let mut efl = vec![0; model + 320];
            put(&mut efl, 52, ((model - 48) as u32) << 8 | 5);
            MeshDraw {
                lights,
                runtime_tint: true,
                fog: true,
                lighting: vec![],
            }
            .write(&mut efl, 0)?;
            assert_eq!(word(&efl, model + 8), if lights == 0 { 0 } else { 4 });
            assert_eq!(efl[model + 119], lights << 2);
        }
        Ok(())
    }

    #[test]
    fn light_table_coexists_with_birth_wide_camera_and_depth_fields() -> Result<()> {
        let model = 80;
        let mut efl = vec![0; model + 512];
        put(&mut efl, 52, ((model - 48) as u32) << 8 | 5);
        put(&mut efl, 64, 432);
        let params = &mut efl[model..];
        short(params, 66, 400);
        put(params, 400, 0x201);
        params[408..416].fill(255);
        short(params, 114, 320);
        params[116..120].copy_from_slice(b"FZR\x03");
        params[120..128].copy_from_slice(&[4, 5, 6, 7, 1, 0, 2, 0]);
        params[128..132].copy_from_slice(b"FZD1");
        put(params, 132, 352);
        params[136..139].copy_from_slice(b"FZF");
        params[139] = MESH_WINDOW | NO_DEPTH_WRITE | 3;
        float(params, 140, 0.03);
        let original = efl.clone();
        let draw = MeshDraw {
            lights: 3,
            runtime_tint: false,
            fog: false,
            lighting: vec![[[0.5; 3], [1.; 3]], [[0.3; 3], [1.; 3]]],
        };
        draw.write(&mut efl, 0)?;
        assert_eq!(word(&efl, 8) as usize, efl.len() - 48);
        assert_eq!(word(&efl, 64), 432);
        let params = &efl[model..];
        assert_eq!(word(params, 8), 4);
        assert_eq!(half(params, 112)?, 512);
        assert_eq!(params[114..119], original[model + 114..model + 119]);
        assert_eq!(params[119], 3 | 3 << 2 | FIXED_TINT | MATERIAL_LIGHT);
        assert_eq!(params[120..139], original[model + 120..model + 139]);
        assert_eq!(params[139], MESH_WINDOW | NO_DEPTH_WRITE | NO_FOG | 3);
        assert_eq!(params[140..512], original[model + 140..]);
        assert_eq!(word(params, 512), 2);
        assert_eq!(vec(params, 516), [0.5; 3]);
        assert_eq!(vec(params, 540), [0.3; 3]);
        Ok(())
    }

    #[test]
    fn fixed_tint_preserves_delayed_birth_but_replaces_zero_alpha_keys() -> Result<()> {
        let model = 80;
        let mut efl = vec![0; model];
        put(&mut efl, 52, ((model - 48) as u32) << 8 | 5);
        let mut params = vec![0; 320];
        color_keys(
            &mut params,
            vec![(0, [25, 100, 0, 0]), (8, [75; 4])],
            4,
            false,
        )?;
        efl.extend(params);
        MeshDraw {
            lights: 0,
            runtime_tint: false,
            fog: true,
            lighting: vec![],
        }
        .write(&mut efl, 4)?;
        assert_eq!(word(&efl, model + 8), 0);
        assert_eq!(efl[model + 119], FIXED_TINT);
        let curve = &efl[model + 320..];
        assert_eq!(word(curve, 0), 0x204);
        for (key, frame) in curve[4..].as_chunks::<12>().0.iter().zip([0, 3, 4, 12]) {
            assert_eq!(word(key, 0), frame);
            assert_eq!(key[4..], [if frame < 4 { 0 } else { 255 }; 8]);
        }
        Ok(())
    }

    #[test]
    fn uv_holds_and_adjacent_tick_changes_do_not_turn_scrolls_into_tiles() {
        let a = [0.; 3];
        let b = [0.25, 0., 0.];
        assert!(discrete_uv_track(&[(0, a), (2, b), (4, a)]));
        assert!(discrete_uv_track(&[(0, a), (6, a), (8, b)]));
        assert!(!discrete_uv_track(&[(0, a), (36, b)]));
        assert!(!discrete_uv_track(&[(0, a), (1, a), (3, b)]));
    }

    #[test]
    fn discover_parent_and_child_clocks_independently() -> Result<()> {
        // One child controller, one drawable child mixed with a repeat
        // marker, and one marker-only selector. No monster-specific IDs.
        let mut data = vec![0; 28 + 4 * 112 + 3 * 16 + 2 * 56];
        for (i, value) in [4, 4, 0, 0, 3, 2, 0].into_iter().enumerate() {
            short(&mut data, i * 2, value);
        }
        for (i, (selector, def, delay)) in [
            (70, 1, 12),
            (71, 2, 6),
            (71, u16::MAX, 9),
            (72, u16::MAX, 0),
        ]
        .into_iter()
        .enumerate()
        {
            let row = &mut data[28 + i * 112..];
            short(row, 76, def);
            short(row, 78, delay);
            short(row, 80, selector);
            short(row, 88, 1);
        }
        let keys = 28 + 4 * 112;
        for (i, time) in [0, 8, 16].into_iter().enumerate() {
            let key = &mut data[keys + i * 16..];
            put(key, 0, time);
            short(key, 4, 1);
            short(key, 6, 0x107);
            put(key, 8, 71);
        }
        let def = keys + 3 * 16;
        short(&mut data, def + 4, 1);
        short(&mut data, def + 12, 200);
        short(&mut data, def + 36, 0x107);
        short(&mut data, def + 56 + 4, 2);
        let emitters = monster_emitters(&data)?;
        assert_eq!(emitters.len(), 2);
        assert_eq!(emitters[&70].repeat_interval, None);
        assert_eq!(emitters[&71].repeat_interval, Some(12));
        assert_eq!(
            emitters[&70].children,
            [ChildLoop {
                offset: [0.; 3],
                selector: 71,
                delay: 12,
                interval: 8,
                life: 200,
            }]
        );

        // A missing row in this bank does not invalidate the parent.
        for (selector, expected) in [(73, None), (0x8047, Some(71))] {
            let mut other = data.clone();
            for i in 0..3 {
                put(&mut other, keys + i * 16 + 8, selector);
            }
            let parent = &monster_emitters(&other)?[&70];
            assert_eq!(parent.children.first().map(|c| c.selector), expected);
        }

        // A changing selector, nonuniform spacing, a scaled clock, or two
        // controllers must never be flattened into one child loop.
        for (at, value) in [
            (keys + 16 + 8, 73),
            (keys + 32, 18),
            (28 + 92, 0.5f32.to_bits()),
        ] {
            let mut other = data.clone();
            put(&mut other, at, value);
            assert!(monster_emitters(&other)?[&70].children.is_empty());
        }
        short(&mut data, 28 + 112 + 76, 1);
        short(&mut data, 28 + 112 + 80, 70);
        short(&mut data, 28 + 2 * 112 + 76, 2); // keep selector 71 drawable
        float(&mut data, 28 + 112 + 4, 20.);
        let children = &monster_emitters(&data)?[&70].children;
        assert_eq!(children.len(), 2);
        assert_eq!(children[0].delay, 12);
        assert_eq!(children[1].delay, 6);
        assert_eq!(children[1].offset, [0., 20., 0.]);
        Ok(())
    }

    #[test]
    fn object_bank_is_resolved_for_each_mesh_key() -> Result<()> {
        assert_eq!(monster_mesh_id(93, 1, 92)?, 92);
        assert_eq!(monster_mesh_id(93, 1, 93)?, 0x8000 | 93);
        assert_eq!(monster_mesh_id(93, 1, 244)?, 0x8000 | 244);
        assert_eq!(monster_mesh_id(93, 0, 12)?, 0x8000 | 12);
        assert!(monster_mesh_id(93, 1, 0x8000).is_err());
        assert!(monster_mesh_id(93, 2, 12).is_err());
        Ok(())
    }

    #[test]
    fn wide_particle_preserves_every_source_tick_when_travel_overflows() {
        let mut def = [0; 140];
        float(&mut def, 24, 100.);
        float(&mut def, 28, 50.);
        float(&mut def, 92, 10.);
        let mut layer = Layer::legacy(43, 500);
        layer.frames_per_second = 60.;
        layer.delay = 48;
        layer.color = vec![(0, [0; 4]), (75, [150; 4]), (150, [0; 4])];
        let w = wide::integrate(&def, 500, [1.; 3], [0.; 3], [&vec![(0, [1.; 3])]; 3]).unwrap();
        (layer.movement, layer.scale) = (w.movement, w.scale);
        let source = layer.movement.clone();
        assert!(travel_steps(&source, 0, 500, false).len() > 255);
        layer.fit_wide_travel();
        assert_eq!(
            (layer.frames_per_second, layer.delay, layer.life),
            (30., 24, 250)
        );
        assert_eq!(layer.color[37], (37, [148; 4]));
        assert_eq!(layer.color[38], (38, [148; 4]));
        for (t, position) in source {
            assert_eq!(sample(&layer.movement, t / 2), position);
        }
        assert_eq!(layer.scale.last().unwrap().0, 250);
        assert_eq!(travel_steps(&layer.movement, 0, 250, false).len(), 251);
    }

    #[test]
    fn long_travel_keeps_breakpoints_and_holds_the_last_position() {
        let positions = [
            (0, [0.; 3]),
            (4, [0., 140., 0.]),
            (10, [0., 138., 0.]),
            (300, [40., 115., 0.]),
        ];
        let keys: Keys = travel_steps(&positions, 2, 3002, false)
            .into_iter()
            .map(|(t, v)| (t, v.to_array()))
            .collect();
        assert!(keys.len() < 10);
        let mut pos = glam::Vec3::ZERO;
        for frame in 0u32..=3002 {
            let expected = sample(&positions, frame.saturating_sub(2));
            assert!(pos.distance(expected.into()) < 0.002, "frame {frame}");
            pos += glam::Vec3::from(sample(&keys, frame));
        }
    }

    #[test]
    fn repeating_travel_returns_to_its_origin_at_the_original_period() {
        let positions = [
            (0, [-5., 6., 0.]),
            (2, [8., -12., 0.]),
            (4, [-10., 15., 0.]),
            (6, [5., -5., 0.]),
            (8, [-7., 5., 0.]),
        ];
        let poses = short_vector_samples(&positions, 1., 8, true);
        let keys: Keys = travel_steps(&poses, 0, 8, true)
            .into_iter()
            .map(|(t, v)| (t, v.to_array()))
            .collect();
        assert_eq!(keys.last(), Some(&(8, keys[0].1)));
        let mut pos = glam::Vec3::from(poses[0].1);
        for frame in 0..=3000 {
            assert_eq!(pos.to_array(), poses[frame % 8].1);
            pos += glam::Vec3::from(sample(&keys, (frame % 8) as u32));
        }
    }
}
