use super::{Error, Files, Output, Result, Templates, gu};
use eldenring_resource::{
    flver::Flver,
    matbin::{Matbin, Value},
    tpf::{Dds, Tpf},
};
use mhgu_resource::{arc, mrl, tex};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

fn stem(path: &str) -> String {
    let base = path.rsplit(['/', '\\']).next().unwrap_or(path);
    base.rsplit_once('.')
        .map_or(base, |p| p.0)
        .to_ascii_lowercase()
}

#[derive(Debug, Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SurfaceBlend {
    Alpha,
    AddAlpha,
    Add,
}

impl From<SurfaceBlend> for mrl::SkinBlend {
    fn from(value: SurfaceBlend) -> Self {
        match value {
            SurfaceBlend::Alpha => Self::Alpha,
            SurfaceBlend::AddAlpha => Self::AddAlpha,
            SurfaceBlend::Add => Self::Add,
        }
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Surface {
    pub albedo: Option<String>,
    pub normal: Option<String>,
    pub specular: Option<String>,
    pub diffuse: Option<[f32; 4]>,
    pub cutout: bool,
    pub blend: Option<SurfaceBlend>,
    pub uv_scale: Option<[f32; 2]>,
    pub double_sided: Option<bool>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct Binding {
    pub source: String,
    pub target: String,
    pub definition: String,
    pub albedo: String,
    pub normal: Option<String>,
    pub specular: Option<String>,
    pub diffuse: [f32; 4],
    pub cutout: bool,
    pub blend: Option<SurfaceBlend>,
    pub double_sided: bool,
    pub uv_scale: [f32; 2],
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Usage {
    Albedo,
    Normal,
    Specular,
    Atlas(u32),
}

fn downscale_rgba(rgba: &mut Vec<u8>, w: &mut u32, h: &mut u32, max_dim: u32) {
    while (*w > max_dim || *h > max_dim) && (*w > 1 || *h > 1) {
        let (ow, oh) = (*w as usize, *h as usize);
        let (nw, nh) = ((ow / 2).max(1), (oh / 2).max(1));
        let mut out = Vec::with_capacity(nw * nh * 4);
        for y in 0..nh {
            for x in 0..nw {
                let mut sum = [0u32; 4];
                let mut count = 0u32;
                for sy in y * oh / nh..(y + 1) * oh / nh {
                    for sx in x * ow / nw..(x + 1) * ow / nw {
                        let p = &rgba[(sy * ow + sx) * 4..];
                        for k in 0..4 {
                            sum[k] += u32::from(p[k]);
                        }
                        count += 1;
                    }
                }
                for v in sum {
                    out.push(((v + count / 2) / count.max(1)) as u8);
                }
            }
        }
        *rgba = out;
        *w = nw as u32;
        *h = nh as u32;
    }
}

pub(super) struct Textures<'a> {
    sources: BTreeMap<String, &'a [u8]>,
    encoded: BTreeMap<(String, Usage), usize>,
    paths: Vec<String>,
}

impl<'a> Textures<'a> {
    pub fn new(files: &Files<'a>) -> Result<Self> {
        let mut sources = BTreeMap::new();
        for (name, bytes) in &files.0 {
            if name.ends_with(".tpf") {
                for texture in Tpf::parse(bytes)?.textures {
                    let key = stem(&texture.name);
                    if let Some(previous) = sources.insert(key.clone(), texture.data)
                        && previous != texture.data
                    {
                        return Err(Error::Duplicate(key));
                    }
                }
            }
        }
        for (name, bytes) in &files.0 {
            if name.ends_with(".dds") {
                sources.insert(stem(name), *bytes);
            }
        }
        Ok(Self {
            sources,
            encoded: BTreeMap::new(),
            paths: vec![],
        })
    }

    pub(super) fn lookup(&self, name: &str) -> Option<String> {
        let key = stem(name);
        if self.sources.contains_key(&key) {
            return Some(key);
        }
        let low = format!("{key}_l");
        self.sources.contains_key(&low).then_some(low)
    }

    /// Parts can have a generic material name and empty FLVER sampler paths.
    /// The bracketed identifier in P[part]_shader.mtd names the TPF set.
    fn part_albedo(&self, definition: &str) -> Option<String> {
        let name = stem(definition);
        let (part, _) = name.strip_prefix("p[")?.split_once(']')?;
        self.lookup(&format!("{part}_a"))
    }

    fn bind(&mut self, name: &str, usage: Usage, out: &mut Output) -> Result<usize> {
        let key = self
            .lookup(name)
            .ok_or_else(|| Error::Missing(format!("DDS {name}")))?;
        if let Some(&i) = self.encoded.get(&(key.clone(), usage)) {
            return Ok(i);
        }
        let dds = Dds::parse(self.sources[&key])?;
        let (mut w, mut h) = (dds.header.width, dds.header.height);
        let mut rgba = dds.rgba8()?;
        if let Usage::Atlas(max_dim) = usage
            && max_dim > 0
        {
            downscale_rgba(&mut rgba, &mut w, &mut h, max_dim);
        }
        if usage == Usage::Normal {
            for p in rgba.as_chunks_mut::<4>().0 {
                let [x, y] = [p[0], p[1]].map(|c| c as f32 / 127.5 - 1.);
                p[2] = ((1. - x * x - y * y).max(0.).sqrt() * 127.5 + 127.5).round() as u8;
                p[3] = 255;
            }
        } else if usage == Usage::Specular {
            for p in rgba.as_chunks_mut::<4>().0 {
                *p = [p[0], p[0], p[0], 255]
            }
        }
        let tex = gu(match usage {
            Usage::Atlas(_) => tex::rgba8_unmipped(w, h, &rgba),
            Usage::Normal | Usage::Specular => tex::rgba8_with_mask(w, h, &rgba),
            Usage::Albedo => tex::rgba8(w, h, &rgba),
        })?;
        let i = self.paths.len();
        self.paths
            .push(out.push(&format!("t{i}"), arc::TEXTURE, tex));
        self.encoded.insert((key, usage), i);
        Ok(i)
    }

    pub fn atlas_capped(&mut self, name: &str, max_dim: u32, out: &mut Output) -> Result<String> {
        let i = self.bind(name, Usage::Atlas(max_dim), out)?;
        Ok(self.paths[i].clone())
    }

    /// FLVER per-mesh overrides take precedence over material defaults.
    fn resolve(
        &self,
        f: &Flver<'_>,
        index: usize,
        double_sided: bool,
        files: &Files<'_>,
        settings: &Surface,
    ) -> Result<Binding> {
        let mat = &f.materials[index];
        let source = f.name(mat.name_offset)?;
        let definition = f.name(mat.definition_offset)?;
        let file = format!("{}.matbin", stem(&definition));
        let material = files
            .0
            .get(&file)
            .map(|data| Matbin::parse(data))
            .transpose()?;
        let mut slots = Vec::new();
        for tex in f.material_textures(mat)? {
            let sampler = f.name(tex.sampler_offset)?;
            let mut path = f.name(tex.path_offset)?;
            if path.is_empty()
                && let Some(s) = material
                    .as_ref()
                    .and_then(|m| m.samplers.iter().find(|s| s.name == sampler))
            {
                path.clone_from(&s.path)
            }
            if !path.is_empty() {
                slots.push((sampler.to_ascii_lowercase(), path, tex.scale));
            }
        }
        if let Some(m) = &material {
            for s in &m.samplers {
                if !s.path.is_empty()
                    && !slots
                        .iter()
                        .any(|(n, _, _)| n.eq_ignore_ascii_case(&s.name))
                {
                    slots.push((s.name.to_ascii_lowercase(), s.path.clone(), [1.; 2]));
                }
            }
        }
        let sampler = |labels: &[&str]| {
            slots.iter().find_map(|(k, path, scale)| {
                if labels.iter().any(|l| k.contains(l)) {
                    self.lookup(path).map(|n| (n, *scale))
                } else {
                    None
                }
            })
        };
        let mut base = source.rsplit('#').next().unwrap_or(&source);
        let mut by_name = None;
        while base.contains('_') {
            if let Some(tex) = self.lookup(&format!("{base}_a")) {
                by_name = Some(tex);
                break;
            }
            base = base.rsplit_once('_').unwrap().0;
        }
        let albedo_slot = sampler(&["albedo", "diffuse", "basecolor"]);
        let uv_scale = settings
            .uv_scale
            .or_else(|| albedo_slot.as_ref().map(|s| s.1))
            .unwrap_or([1.; 2]);
        let albedo = settings
            .albedo
            .clone()
            .or_else(|| albedo_slot.map(|s| s.0))
            .or(by_name)
            .or_else(|| self.part_albedo(&definition))
            .ok_or_else(|| Error::Missing(format!("albedo for {source} ({definition})")))?;
        let key = stem(&albedo);
        let prefix = key.trim_end_matches("_l").strip_suffix("_a");
        let normal = settings
            .normal
            .clone()
            .or_else(|| sampler(&["normal", "bump"]).map(|s| s.0))
            .or_else(|| prefix.and_then(|p| self.lookup(&format!("{p}_n"))));
        let specular = settings
            .specular
            .clone()
            .or_else(|| sampler(&["specular", "metallic"]).map(|s| s.0))
            .or_else(|| prefix.and_then(|p| self.lookup(&format!("{p}_m"))));
        let diffuse = settings
            .diffuse
            .or_else(|| {
                material.as_ref()?.params.iter().find_map(|p| {
                    if matches!(
                        p.name.to_ascii_lowercase().as_str(),
                        "g_diffusecolor" | "g_albedocolor" | "g_basecolor"
                    ) && let Value::Float(v) = &p.value
                        && v.len() >= 3
                    {
                        Some([v[0], v[1], v[2], v.get(3).copied().unwrap_or(1.)])
                    } else {
                        None
                    }
                })
            })
            .unwrap_or([1.; 4]);
        Ok(Binding {
            source,
            target: format!("er_{index:03}"),
            definition,
            albedo,
            normal,
            specular,
            diffuse,
            cutout: settings.cutout,
            blend: settings.blend,
            double_sided: settings.double_sided.unwrap_or(double_sided),
            uv_scale,
        })
    }
}

impl Textures<'_> {
    pub fn materials(
        &mut self,
        f: &Flver<'_>,
        used: &BTreeMap<u32, bool>,
        settings: &BTreeMap<String, Surface>,
        files: &Files<'_>,
        templates: &Templates,
        out: &mut Output,
    ) -> Result<Vec<Binding>> {
        let mut materials = vec![];
        let mut bindings = vec![];
        let mut blends = BTreeMap::new();
        let mut maps = mrl::SkinMaps::new(&templates.normal);
        let mut black = None;
        for (&source, &double_sided) in used {
            let m = f
                .materials
                .get(source as usize)
                .ok_or_else(|| Error::Invalid(format!("FLVER material {source}")))?;
            let name = f.name(m.name_offset)?;
            let default = Surface::default();
            let surface = settings
                .get(&name)
                .or_else(|| settings.get("*"))
                .unwrap_or(&default);
            let mut b = self.resolve(f, source as usize, double_sided, files, surface)?;
            let index = materials.len() as u32;
            if let Some(mode) = b.blend {
                blends.insert(index, mode.into());
                if b.normal.take().is_some() {
                    out.index.notes.push(format!(
                        "{} uses blended skin without a normal sampler",
                        b.source
                    ));
                }
            }
            let albedo = self.bind(&b.albedo, Usage::Albedo, out)?;
            let specular = if let Some(key) = &b.specular {
                self.bind(key, Usage::Specular, out)?
            } else if let Some(id) = black {
                id
            } else {
                let id = self.paths.len();
                self.paths.push(out.push(
                    "no_spec",
                    arc::TEXTURE,
                    gu(tex::rgba8(1, 1, &[0, 0, 0, 255]))?,
                ));
                black = Some(id);
                id
            };
            if let Some(key) = &b.normal {
                let normal = self.bind(key, Usage::Normal, out)?;
                maps.normal.insert(
                    index,
                    mrl::NormalMappedSkin {
                        normal,
                        specular,
                        diffuse: b.diffuse,
                        double_sided: b.double_sided,
                    },
                );
            } else {
                maps.double_sided.insert(index, b.double_sided);
                maps.specular.insert(index, specular);
                maps.diffuse.insert(index, b.diffuse);
            }
            materials.push(mrl::Material {
                name: b.target.clone(),
                albedo,
                cutout: b.cutout,
            });
            bindings.push(b);
        }
        let mrl = gu(mrl::encode_skin_with_maps(
            &templates.skin,
            &self.paths,
            &materials,
            0,
            &blends,
            None,
            Some(&maps),
        ))?;
        out.push("model", arc::MATERIAL, mrl);
        Ok(bindings)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn part_definition_selects_its_own_texture_set() {
        let mut files = Files::default();
        files.insert("wp_a_0454_a.dds", b"paired").unwrap();
        files.insert("wp_a_0455_a_l.dds", b"other").unwrap();
        let textures = Textures::new(&files).unwrap();
        for (name, expected) in [
            (r"Parts\P[WP_A_0454]_metal.mtd", Some("wp_a_0454_a")),
            ("p[WP_A_0455]_metal.mtd", Some("wp_a_0455_a_l")),
            ("P[WP_A_0456]_metal.mtd", None),
        ] {
            assert_eq!(textures.part_albedo(name).as_deref(), expected);
        }
    }
}
