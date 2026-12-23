use super::{
    Error, Files, Output, Result, Surface, Target, gu,
    material::{Binding, Textures},
};
use crate::{
    Joint,
    hunter::Joints,
    retarget::{alignment, leg_scale, rotation, vector},
};
use eldenring_resource::flver::{Flver, Mesh, Vertex};
use glam::{Mat4, Quat, Vec2, Vec3};
use mhgu_resource::{
    arc,
    model::{self, Bone, MeshGroup},
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Model {
    pub file: String,
    #[serde(default)]
    pub hunter: bool,
    /// Use this FLVER joint as a rigid mesh's origin and local axes.
    pub pivot: Option<String>,
    #[serde(default)]
    pub sockets_only: bool,
    #[serde(default)]
    pub meshes: Vec<usize>,
    #[serde(default)]
    pub materials: BTreeMap<String, Surface>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct Geometry {
    pub file: String,
    pub pivot: Option<String>,
    pub hunter: bool,
    pub path: String,
    pub meshes: Vec<usize>,
    pub vertices: usize,
    pub triangles: usize,
    pub materials: Vec<Binding>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Socket {
    pub id: i16,
    pub joint: u16,
    pub position: [f32; 3],
    pub forward: [f32; 3],
    pub up: [f32; 3],
}

#[derive(Clone, Copy)]
struct Link {
    bone: u8,
    origin: Vec3,
    bind: Vec3,
    rotation: Quat,
}

impl Link {
    fn point(self, p: Vec3, scale: f32) -> Vec3 {
        self.bind + self.rotation * vector(p - self.origin) * scale
    }
    fn dir(self, v: Vec3) -> Vec3 {
        self.rotation * vector(v)
    }
}

struct Rig {
    scale: f32,
    world: Vec<Mat4>,
    links: Vec<Option<Link>>,
    bones: Vec<Bone>,
    ids: Vec<u8>,
    rigid: Option<Link>,
}

impl Rig {
    fn new(f: &Flver<'_>, target: &Target<'_>, model: &Model, scale: Option<f32>) -> Result<Self> {
        let world = f.world_matrices()?;
        let names = f
            .nodes
            .iter()
            .map(|n| f.name(n.name_offset))
            .collect::<std::result::Result<Vec<_>, _>>()?;
        let locate = |name: &str| {
            names
                .iter()
                .position(|v| v.eq_ignore_ascii_case(name))
                .ok_or_else(|| Error::Missing(format!("FLVER node {name}")))
        };
        if !model.hunter {
            let pivot = match &model.pivot {
                Some(name) => world[locate(name)?],
                None => Mat4::IDENTITY,
            };
            let (_, basis, origin) = pivot.to_scale_rotation_translation();
            return Ok(Self {
                scale: scale.unwrap_or(100.),
                world,
                links: vec![],
                rigid: Some(Link {
                    bone: 0,
                    origin,
                    bind: Vec3::ZERO,
                    rotation: rotation(basis).normalize().conjugate(),
                }),
                ids: vec![0],
                bones: vec![Bone {
                    parent: None,
                    local: Mat4::IDENTITY,
                    world: Mat4::IDENTITY,
                }],
            });
        }
        let body = target
            .hunter
            .ok_or_else(|| Error::Missing("hunter body MOD".into()))?;
        if model.pivot.is_some() {
            return Err(Error::Invalid("pivot requires a rigid model".into()));
        }
        let mut points = Joints([Vec3::ZERO; 19]);
        let mut nodes = Joints([0usize; 19]);
        for j in Joint::ALL {
            let name = target
                .profile
                .bones
                .get(&j)
                .map_or(j.source_name(), String::as_str);
            let i = locate(name)?;
            nodes[j] = i;
            points[j] = world[i].w_axis.truncate();
        }
        let scale = match scale {
            Some(v) => v,
            None => leg_scale(body, &points)?,
        };
        let align = alignment(body, &points)?;
        let mut links = vec![None; world.len()];
        let mut bones: Vec<Bone> = vec![];
        for j in Joint::ALL {
            let parent = j.parent();
            let parent_world = parent.map_or(Mat4::IDENTITY, |p| bones[p as usize].world);
            let bind = parent_world.transform_point3(body.offset(j));
            let matrix = Mat4::from_rotation_translation(body.bind[j], bind);
            bones.push(Bone {
                parent: parent.map(|p| p as u8),
                local: parent_world.inverse() * matrix,
                world: matrix,
            });
            links[nodes[j]] = Some(Link {
                bone: j as u8,
                origin: points[j],
                bind,
                rotation: align[j].conjugate(),
            });
        }
        for i in 0..links.len() {
            let mut mapped = i;
            while links[mapped].is_none() && f.nodes[mapped].parent >= 0 {
                mapped = f.nodes[mapped].parent as usize;
            }
            links[i] = links[mapped];
        }
        Ok(Self {
            scale,
            world,
            links,
            bones,
            ids: Joint::ALL.map(Joint::id).to_vec(),
            rigid: None,
        })
    }

    fn link(&self, node: usize) -> Result<Link> {
        if let Some(link) = self.rigid {
            return Ok(link);
        }
        self.links
            .get(node)
            .copied()
            .flatten()
            .ok_or_else(|| Error::Missing(format!("mapped FLVER ancestor for node {node}")))
    }

    fn sockets(&self, f: &Flver<'_>, out: &mut Output) -> Result<()> {
        for d in &f.dummies {
            let parent = if d.parent < 0 {
                Mat4::IDENTITY
            } else {
                *self
                    .world
                    .get(d.parent as usize)
                    .ok_or_else(|| Error::Invalid(format!("dummy {} parent", d.id)))?
            };
            let pos = parent.transform_point3(Vec3::from_array(d.position));
            let forward = parent.transform_vector3(Vec3::from_array(d.forward));
            let up = parent.transform_vector3(Vec3::from_array(d.up));
            let node = if d.use_attach != 0 && d.attach >= 0 {
                d.attach
            } else {
                d.parent
            };
            let socket = if self.rigid.is_none()
                && self.links.get(node as usize).is_none_or(Option::is_none)
            {
                // An unbound world-space dummy follows the actor, not the pelvis.
                Socket {
                    id: d.id,
                    joint: 255,
                    position: (vector(pos) * self.scale).to_array(),
                    forward: vector(forward).normalize_or_zero().to_array(),
                    up: vector(up).normalize_or_zero().to_array(),
                }
            } else {
                let link = self.link(node as usize)?;
                let inverse = self.bones[link.bone as usize].world.inverse();
                let local = |v| {
                    inverse
                        .transform_vector3(link.dir(v))
                        .normalize_or_zero()
                        .to_array()
                };
                Socket {
                    id: d.id,
                    joint: if self.rigid.is_some() {
                        0x4000
                    } else {
                        self.ids[link.bone as usize].into()
                    },
                    position: inverse
                        .transform_point3(link.point(pos, self.scale))
                        .to_array(),
                    forward: local(forward),
                    up: local(up),
                }
            };
            out.index.sockets.push(socket);
        }
        Ok(())
    }

    fn vertex(&self, mesh: &Mesh, palette: &[u32], v: Vertex, uv: Vec2) -> Result<model::Vertex> {
        let node = |i: usize| -> Result<usize> {
            if palette.is_empty() {
                return Ok(i);
            }
            palette
                .get(i)
                .map(|&j| j as usize)
                .ok_or_else(|| Error::Invalid(format!("bone palette index {i}")))
        };
        let mut position = Vec3::ZERO;
        let mut normal = Vec3::ZERO;
        let mut tangent = Vec3::ZERO;
        let mut bones = [0; 4];
        let mut weights = [0.; 4];
        let mut total = 0.;
        let mut add = |link: Link, w: f32, p: Vec3, n: Vec3, t: Vec3| {
            position += link.point(p, self.scale) * w;
            normal += link.dir(n) * w;
            tangent += link.dir(t) * w;
            let k = (0..4)
                .find(|&k| weights[k] == 0. || bones[k] == link.bone)
                .unwrap();
            bones[k] = link.bone;
            weights[k] += w;
            total += w;
        };
        let t = v.tangent.truncate();
        if mesh.weighted == 0 {
            let index = if v.normal_w < 0 || v.normal_w == 255 {
                mesh.node as usize
            } else {
                node(v.normal_w as usize)?
            };
            let matrix = self.world.get(index).copied().unwrap_or(Mat4::IDENTITY);
            add(
                self.link(index)?,
                1.,
                matrix.transform_point3(v.position),
                matrix.inverse().transpose().transform_vector3(v.normal),
                matrix.transform_vector3(t),
            );
        } else if self.rigid.is_some() || v.weights.iter().all(|&w| w == 0.) {
            add(self.link(mesh.node as usize)?, 1., v.position, v.normal, t);
        } else {
            for (w, id) in v.weights.into_iter().zip(v.indices) {
                if w > 0. {
                    add(self.link(node(id.into())?)?, w, v.position, v.normal, t)
                }
            }
        }
        if total <= 0. || !position.is_finite() {
            return Err(Error::Invalid("invalid skin weights or position".into()));
        }
        let normal = normal.normalize_or_zero();
        let tangent = tangent.normalize_or_zero();
        Ok(model::Vertex {
            position: position / total,
            normal,
            tangent,
            bitangent: normal.cross(tangent) * -v.tangent.w,
            uv: v.uv[0] * uv,
            bones,
            weights: weights.map(|w| w / total),
        })
    }
}

impl Model {
    pub(super) fn build(
        &self,
        files: &Files<'_>,
        target: &Target<'_>,
        scale: Option<f32>,
        textures: &mut Textures<'_>,
        out: &mut Output,
    ) -> Result<()> {
        let f = Flver::parse(files.get(&self.file)?)?;
        let rig = Rig::new(&f, target, self, scale)?;
        out.index.units_per_source_unit = rig.scale;
        rig.sockets(&f, out)?;
        if self.sockets_only {
            return Ok(());
        }
        let meshes: Vec<_> = if self.meshes.is_empty() {
            (0..f.meshes.len()).collect()
        } else {
            self.meshes.clone()
        };
        let mut used = BTreeMap::new();
        let mut draws = vec![];
        for &i in &meshes {
            let mesh = f
                .meshes
                .get(i)
                .ok_or_else(|| Error::Invalid(format!("FLVER mesh {i}")))?;
            let faces = f
                .face_sets(mesh)?
                .into_iter()
                .filter(|s| s.is_primary() && s.index_count != 0)
                .collect::<Vec<_>>();
            if faces.is_empty() {
                return Err(Error::Missing(format!("primary face set for mesh {i}")));
            }
            let double_sided = faces.iter().any(|f| f.cull_backfaces == 0);
            *used.entry(mesh.material).or_insert(false) |= double_sided;
            draws.push((mesh, faces));
        }
        let bindings =
            textures.materials(&f, &used, &self.materials, files, target.templates, out)?;
        let slots: BTreeMap<_, _> = used.keys().copied().zip(0u32..).collect();
        let mut objects = vec![];
        let mut triangles = 0;
        let mut count = 0;
        for (mesh, faces) in draws {
            let mat = slots[&mesh.material];
            let uv = Vec2::from_array(bindings[mat as usize].uv_scale);
            let palette = f.bone_indices(mesh)?;
            let vertices = f
                .vertices(mesh)?
                .into_iter()
                .map(|v| rig.vertex(mesh, &palette, v, uv))
                .collect::<Result<Vec<_>>>()?;
            if vertices.len() > 65535 {
                return Err(Error::Invalid("mesh exceeds GU draw size".into()));
            }
            let mut indices = vec![];
            for face in faces {
                for [a, b, c] in f.triangles(face, vertices.len())? {
                    // Reflecting Z reverses the winding. Restart between independent triangles.
                    indices.extend([a as u16, c as u16, b as u16, u16::MAX]);
                    triangles += 1;
                }
            }
            indices.pop();
            count += vertices.len();
            objects.push(MeshGroup {
                vertices,
                strips: BTreeMap::from([(mat, indices)]),
            });
        }
        let names = bindings
            .iter()
            .map(|m| m.target.clone())
            .collect::<Vec<_>>();
        let model = gu(model::encode_with_ids(
            &rig.bones, &objects, &names, &rig.ids,
        ))?;
        let path = out.push("model", arc::MODEL, model);
        out.index.geometry = Some(Geometry {
            file: self.file.clone(),
            hunter: self.hunter,
            pivot: self.pivot.clone(),
            path,
            meshes,
            vertices: count,
            triangles,
            materials: bindings,
        });
        Ok(())
    }
}
