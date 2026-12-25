use crate::{Gravity, asset, motion::Rig, source::Player, template};
use anyhow::{Context, Result};
use eldenring_motion_port::{
    HandClearance, Joint, Profile,
    pack::{Files, Model, Plan, Target, Templates},
};
use glam::{Mat3, Quat, Vec3};
use mhgu_resource::{
    arc::{self, Asset},
    hts::{self, ShapeGroups},
    model::skeleton::Skeleton,
};
use std::{fmt::Write, path::Path};

const STARSCOURGE_LENGTH: f32 = 201.;
const STARSCOURGE_RADIUS: f32 = 20.8;
const RUINS_LENGTH: f32 = 210.;
const RUINS_RADIUS: f32 = 22.0;

pub struct DrawTarget {
    pub hand: Joint,
    pub grip: Vec3,
    pub back: Vec3,
    pub wrist: Quat,
}

pub struct Blades {
    pub clearance: HandClearance,
    pub targets: [DrawTarget; 2],
    pub gravity: Gravity,
}

pub struct SingleBlade {
    pub clearance: HandClearance,
    pub target: DrawTarget,
}

// The part's origin is the weapon pivot. Infer its axes from the rigid MOD
// that GU will actually draw, including the FLVER node transforms.
struct Blade {
    to_weapon: Quat,
    scale: f32,
    centers: [Vec3; 5],
    vertices: Vec<Vec3>,
}

impl Blade {
    fn read(data: &[u8], target_length: f32) -> Result<Self> {
        let header = Skeleton::parse(data)?.header;
        let low = Vec3::from_slice(&header.bounds_min);
        let high = Vec3::from_slice(&header.bounds_max);
        let span = high - low;
        let mut axes = [0, 1, 2];
        axes.sort_by(|&i, &j| span[j].total_cmp(&span[i]));
        let [long, wide, _] = axes;
        let axis = Vec3::AXES[long] * if high[long] > -low[long] { 1. } else { -1. };
        let across = Vec3::AXES[wide];
        // encode_with_ids emits 28-byte vertices with a uniform position scale.
        let offset = header.vertices_offset as usize;
        let vertices = data[offset..offset + header.vertex_bytes as usize]
            .as_chunks::<28>()
            .0
            .iter()
            .map(|row| {
                let xyz = std::array::from_fn(|i| {
                    f32::from(u16::from_le_bytes([row[2 * i], row[2 * i + 1]]))
                });
                Vec3::from_array(xyz) * (span[long] / 32767.) + low
            })
            .collect::<Vec<_>>();
        let reach = high[long].max(-low[long]);
        // Use cross sections of the blade, excluding the grip and pommel.
        let centers = [0.19, 0.38, 0.57, 0.76, 0.95].map(|fraction| {
            let along = reach * fraction;
            let mut distance = f32::INFINITY;
            let mut center = Vec3::ZERO;
            for &v in &vertices {
                let delta = (v.dot(axis) - along).abs();
                if delta < distance {
                    distance = delta;
                    center = v;
                }
            }
            let (mut min, mut max) = (center, center);
            for &v in &vertices {
                if (v.dot(axis) - along).abs() <= distance + reach * 0.035 {
                    min = min.min(v);
                    max = max.max(v);
                }
            }
            let middle = (min + max) * 0.5;
            middle + axis * (along - middle.dot(axis))
        });
        // The curved tip trails the cutting edge. In the weapon frame it
        // bends toward -X, so the edge meets the ground before the point.
        let bend = centers[4] - centers[0];
        let across = if bend.dot(across) > 0. {
            -across
        } else {
            across
        };
        let to_weapon =
            Quat::from_mat3(&Mat3::from_cols(across, axis, across.cross(axis))).conjugate();
        Ok(Self {
            to_weapon,
            scale: target_length / span[long],
            centers,
            vertices,
        })
    }
}

fn weapon_templates(root: &Path) -> Result<Templates> {
    Ok(Templates {
        skin: template(
            root,
            "weapon/w00/005.arc",
            arc::MATERIAL,
            r"weapon\w00\two005\two005",
        )?,
        normal: template(
            root,
            "enemy/em023_00.arc",
            arc::MATERIAL,
            r"enemy\em023\em023_00\mod\em023_00",
        )?,
        particles: None,
    })
}

pub fn bake_starscourge(
    source: &Player,
    root: &Path,
    rig: &Rig,
    assets: &mut Vec<Asset>,
    generated: &mut String,
) -> Result<Blades> {
    let mut files = Files::default();
    for (name, data) in &source.starscourge_parts {
        files.insert(name, data)?;
    }
    let templates = weapon_templates(root)?;
    let plan = Plan {
        name: "tarnished".into(),
        scale: Some(rig.scale),
        model: Some(Model {
            file: "wp_a_0454.flver".into(),
            hunter: false,
            sockets_only: false,
            pivot: None,
            meshes: vec![],
            materials: Default::default(),
        }),
        effects: vec![],
        sounds: vec![],
        timelines: vec![],
        combat: None,
    };
    let (bytes, index) = plan.build(
        &files,
        Target {
            hunter: None,
            profile: &Profile::default(),
            templates: &templates,
            motion: None,
        },
    )?;
    let geometry = index.geometry.context("missing Starscourge blade geometry")?;
    println!(
        "{} · {} vertices · {} triangles",
        geometry.file, geometry.vertices, geometry.triangles
    );
    // The paired weapon uses one blade in each hand. Keep separate GU model
    // instances so both wrist sockets can animate independently.
    for entry in arc::entries(&bytes)? {
        let data = entry.unpack()?;
        if matches!(entry.kind, arc::MODEL | arc::MATERIAL) {
            assets.push(asset(r"er\tarnished\offhand", entry.kind, data.clone()));
        }
        assets.push(asset(entry.name, entry.kind, data));
    }
    let blade = Blade::read(
        &assets
            .iter()
            .find(|a| a.name == geometry.path && a.kind == arc::MODEL)
            .context("missing converted Starscourge blade")?
            .data,
        STARSCOURGE_LENGTH,
    )?;
    let spark = index
        .sockets
        .iter()
        .find(|s| s.id == 110)
        .map(|s| Vec3::from_array(s.position))
        .context("missing wp_a_0454 dummy 110")?;
    let mut groups = vec![];
    let mut edges = vec![];
    let mut wrist_meshes = [Vec::new(), Vec::new()];
    let mut back = String::new();
    // Both tips curl inward. At the crossing the blades occupy 6.46 units
    // of depth. Use the very same back sockets to position the hands.
    let tilt = Quat::from_rotation_x(4f32.to_radians());
    writeln!(generated, "pub const GRIPS: [Socket; 2] = [")?;
    let [main, offhand] = [0, 1].map(|i| -> Result<DrawTarget> {
        let grip = &rig.hands[i];
        // R_Weapon points along +Y. L_Weapon has the opposite longitudinal axis.
        let hand = if i == 0 {
            Quat::IDENTITY
        } else {
            Quat::from_rotation_x(std::f32::consts::PI)
        };
        let rotation = (grip.rotation * hand * blade.to_weapon).normalize();
        let position = |v: Vec3| grip.position + rotation * (v * blade.scale);
        wrist_meshes[i] = blade.vertices.iter().copied().map(position).collect();
        writeln!(
            generated,
            "Socket {{ joint: {}, offset: {:?}, rotation: {:?}, scale: {:?}, blend_motion: false }},",
            grip.hand.id(),
            grip.position.to_array(),
            rotation.to_array(),
            blade.scale
        )?;
        edges.push(position(spark).to_array());
        let centers = blade.centers.map(|p| position(p).to_array());
        groups.push(
            centers
                .windows(2)
                .map(|p| hts::shape(grip.hand.id().into(), STARSCOURGE_RADIUS, p[0], Some(p[1])))
                .collect::<Vec<_>>(),
        );
        let side = if i == 0 { 1f32 } else { -1. };
        let turn = Quat::from_rotation_z((-side * 143.).to_radians());
        let mirror = if i == 0 {
            Quat::from_rotation_y(std::f32::consts::PI)
        } else {
            Quat::IDENTITY
        };
        let q = (tilt * turn * mirror * blade.to_weapon).normalize();
        let at = [-27. * side, 47., -22. - 7.5 * i as f32];
        writeln!(
            back,
            "Socket {{ joint: 2, offset: {at:?}, rotation: {:?}, scale: {:?}, blend_motion: false }},",
            q.to_array(),
            blade.scale * 0.73
        )?;
        Ok(DrawTarget {
            hand: grip.hand,
            grip: grip.position,
            back: at.into(),
            wrist: (q * rotation.conjugate()).normalize(),
        })
    });
    writeln!(generated, "];")?;
    writeln!(generated, "pub const EDGES: [[f32; 3]; 2] = {edges:?};")?;
    writeln!(generated, "pub const BACK: [Socket; 2] = [\n{back}];")?;
    groups.push(groups.concat());
    // AtkParam_PC 300405900–904 share a center (radii 2, 4, 6, 8, 10).
    // Bullet 2205 reaches 5. Both use player units, independent of blade size.
    let gravity = Gravity {
        pull: 10. * rig.scale,
        shock: 5. * rig.scale,
    };
    writeln!(
        generated,
        "pub const PULL_RADIUS: f32 = {:?};",
        gravity.pull
    )?;
    writeln!(
        generated,
        "pub const SHOCK_RADIUS: f32 = {:?};",
        gravity.shock
    )?;
    for radius in [gravity.pull, gravity.shock] {
        groups.push(vec![hts::shape(0, radius, [0.; 3], None)]);
    }
    assets.push(asset(
        r"er\tarnished\starscourge",
        hts::KIND,
        ShapeGroups::new(groups).encode()?,
    ));
    let [right, left] = wrist_meshes;
    Ok(Blades {
        gravity,
        targets: [main?, offhand?],
        clearance: HandClearance {
            right,
            left,
            // Leave room for the guard, gauntlets and helmet.
            wrist_height: 24.,
            head_radius: 22.5,
        },
    })
}

pub fn bake_ruins(
    source: &Player,
    root: &Path,
    rig: &Rig,
    assets: &mut Vec<Asset>,
    generated: &mut String,
) -> Result<SingleBlade> {
    let mut files = Files::default();
    for (name, data) in &source.ruins_parts {
        files.insert(name, data)?;
    }
    let templates = weapon_templates(root)?;
    let plan = Plan {
        name: "tarnished_ruins".into(),
        scale: Some(rig.scale),
        model: Some(Model {
            file: "wp_a_0623.flver".into(),
            hunter: false,
            sockets_only: false,
            pivot: None,
            meshes: vec![],
            materials: Default::default(),
        }),
        effects: vec![],
        sounds: vec![],
        timelines: vec![],
        combat: None,
    };
    let (bytes, index) = plan.build(
        &files,
        Target {
            hunter: None,
            profile: &Profile::default(),
            templates: &templates,
            motion: None,
        },
    )?;
    let geometry = index.geometry.context("missing Ruins Greatsword geometry")?;
    println!(
        "{} · {} vertices · {} triangles",
        geometry.file, geometry.vertices, geometry.triangles
    );
    for entry in arc::entries(&bytes)? {
        assets.push(asset(entry.name, entry.kind, entry.unpack()?));
    }
    let blade = Blade::read(
        &assets
            .iter()
            .find(|a| a.name == geometry.path && a.kind == arc::MODEL)
            .context("missing converted Ruins Greatsword blade")?
            .data,
        RUINS_LENGTH,
    )?;
    let spark = index
        .sockets
        .iter()
        .find(|s| s.id == 110)
        .map(|s| Vec3::from_array(s.position))
        .context("missing wp_a_0623 dummy 110")?;
    let grip = &rig.hands[0];
    let rotation = (grip.rotation * blade.to_weapon).normalize();
    let position = |v: Vec3| grip.position + rotation * (v * blade.scale);
    let right_mesh: Vec<Vec3> = blade.vertices.iter().copied().map(position).collect();
    let edge = position(spark).to_array();
    let centers = blade.centers.map(|p| position(p).to_array());
    let blade_group = centers
        .windows(2)
        .map(|p| hts::shape(grip.hand.id().into(), RUINS_RADIUS, p[0], Some(p[1])))
        .collect::<Vec<_>>();

    // Single colossal sword mounted diagonally across the back on chest joint 2.
    let tilt = Quat::from_rotation_x(4f32.to_radians());
    let turn = Quat::from_rotation_z((-145f32).to_radians());
    let mirror = Quat::from_rotation_y(std::f32::consts::PI);
    let back_rot = (tilt * turn * mirror * blade.to_weapon).normalize();
    let back_pos = [-26., 48., -23.];
    let back_scale = blade.scale * 0.78;

    writeln!(
        generated,
        "pub const GRIPS: [Socket; 2] = [\n\
         Socket {{ joint: {}, offset: {:?}, rotation: {:?}, scale: {:?}, blend_motion: false }},\n\
         Socket {{ joint: {}, offset: {:?}, rotation: {:?}, scale: {:?}, blend_motion: false }},\n\
         ];",
        grip.hand.id(),
        grip.position.to_array(),
        rotation.to_array(),
        blade.scale,
        grip.hand.id(),
        grip.position.to_array(),
        rotation.to_array(),
        blade.scale,
    )?;
    writeln!(generated, "pub const EDGES: [[f32; 3]; 1] = [{edge:?}];")?;
    writeln!(
        generated,
        "pub const BACK: [Socket; 2] = [\n\
         Socket {{ joint: 2, offset: {back_pos:?}, rotation: {:?}, scale: {:?}, blend_motion: false }},\n\
         Socket {{ joint: 2, offset: {back_pos:?}, rotation: {:?}, scale: {:?}, blend_motion: false }},\n\
         ];",
        back_rot.to_array(),
        back_scale,
        back_rot.to_array(),
        back_scale,
    )?;

    // Bullet 2278 (Charged R2) radius = 0.80 m (padded to 1.0 m in GU for reliable hit feel).
    // Bullet 3011..3009 (Wave of Destruction) radius = 2.00 m.
    let heavy_wave_radius = 1.0 * rig.scale;
    let skill_wave_radius = 2.0 * rig.scale;
    writeln!(
        generated,
        "pub const HEAVY_WAVE_RADIUS: f32 = {:?};",
        heavy_wave_radius
    )?;
    writeln!(
        generated,
        "pub const SKILL_WAVE_RADIUS: f32 = {:?};",
        skill_wave_radius
    )?;
    let groups = vec![
        blade_group,
        vec![hts::shape(0, heavy_wave_radius, [0.; 3], None)],
        vec![hts::shape(0, skill_wave_radius, [0.; 3], None)],
    ];
    assets.push(asset(
        r"er\tarnished\ruins",
        hts::KIND,
        ShapeGroups::new(groups).encode()?,
    ));
    Ok(SingleBlade {
        target: DrawTarget {
            hand: grip.hand,
            grip: grip.position,
            back: back_pos.into(),
            wrist: (back_rot * rotation.conjugate()).normalize(),
        },
        clearance: HandClearance {
            right: right_mesh,
            left: Vec::new(),
            wrist_height: 24.,
            head_radius: 22.5,
        },
    })
}
