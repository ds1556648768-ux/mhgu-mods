//! Attacks and model draws made by Doragyurosu's native callbacks, baked into its enemy ARC.
use anyhow::{Context, Result, ensure};
use mhfz_monster_port::{
    Blend, Combat, Extensions, LegacyStrikes, ModelParticle, ParticleCompiler, Rig, Vita,
};
use std::fmt::Write;

mod appearance;
mod behavior;
mod discharge;

fn main() -> Result<()> {
    mhfz_monster_port::run(Extensions {
        appearance: Some(appearance::build),
        behavior: Some(behavior::build),
        combat: Some(combat),
        prepare_particles: Some(|banks, _, _| {
            // 81F4B76E: the short controller changes child selector after frame 2.
            let bank = banks
                .iter()
                .find(|b| b.id == 164)
                .context("missing storm bank")?;
            let mut names = String::from("pub const BREATH_SPARKS:&[(u32,usize)]=&[");
            for (frame, child) in bank.child_keys(20)? {
                write!(names, "({frame},FX_164_{child}),")?;
            }
            names.push_str("];\n");
            Ok(names)
        }),
        particles: Some(draws),
        motion_effect_clips: &[136, 137, 143, 165, 166, 167],
        // 818DE2F0 / 818DF67A select the c banks for quest variant 9.
        sound_bank_suffix: "c",
        // 81D93642 uses alternate descriptor 0 (+4) for the same variant.
        motion_sound_table: Some(0),
        ..Default::default()
    })
}

fn combat(vita: &Vita<'_>, bindings: &mut String) -> Result<Combat> {
    // 81E5B856, 81E59578 and 81E68028 use different descriptor/geometry
    // pairs. The same numeric row in two classes is a different attack.
    // 81E5B856 multiplies +236 on both joint and world shapes.
    let body = LegacyStrikes::read(vita, 0x8276a8b0, 0x82c7b208)?.with_radius_scale(1.1);
    let ball = LegacyStrikes::read(vita, 0x82766794, 0x82c7b200)?;
    let storm = LegacyStrikes::read(vita, 0x8277174c, 0x82c7b2c8)?;
    let speed = f32::from_bits(vita.ptr(0x82774038 + 249 * 4)?);
    let gravity = f32::from_bits(vita.ptr(0x82774564 + 249 * 4)?);
    ensure!(speed > 0. && gravity < 0., "invalid shell 249 trajectory");
    writeln!(
        bindings,
        "pub const STORM_MOTION:(f32,f32)=({speed:?},{gravity:?});"
    )?;
    for (name, row) in [("SLIDE", 106), ("TRIPLE", 112)] {
        let track = vita.vector_track(vita.ptr(0x82c7b560 + row * 4)?)?;
        let [(0, [_, _, 0.]), (5, [_, _, reach]), (10, [_, _, end])] = track.as_slice() else {
            anyhow::bail!("unexpected beam track for class 62 row {row}");
        };
        ensure!(reach == end && *reach > 0., "invalid beam length");
        writeln!(bindings, "pub const {name}_REACH: f32 = {reach:?};")?;
    }
    let mut attacks = Vec::new();
    // Class 61 requests in 81D5C4E8 and the wake-up branch 81D511A0.
    for row in [
        4, 5, 6, 7, 21, 22, 24, 26, 28, 29, 30, 31, 35, 38, 42, 44, 47, 53, 54, 55, 57, 58, 59, 60,
        61, 62, 63, 67, 72, 74, 75, 76, 77, 78, 79, 80, 81, 82, 84, 85, 86,
    ] {
        let shell = body.strike(format!("SHELL_{row}"), row);
        attacks.push(match row {
            58 => shell.lasting(99),
            67 | 77 => shell.at_shell_joint(0),
            _ => shell,
        });
    }
    // Clip 110 launches the independent ball. Clip 168's row 250 has
    // zero radius and does not register a second contact.
    attacks.extend([
        ball.strike("LIGHTNING_BALL", 1).lasting(120),
        storm.strike("STORM_COLUMN", 249),
        storm.strike("STORM_LANE", 251).at_shell_joint(1),
        storm.strike("STORM_HEAD", 252),
        storm.strike("STORM_HEAD_AWAKE", 253),
    ]);
    // The mirror routes, 81D57A0E and the third strike of clip 167.
    for row in [2, 3, 27, 37, 52, 83, 87, 88] {
        attacks.push(body.strike(format!("SHELL_{row}"), row));
    }
    attacks.extend([
        storm.strike("SLIDE_BEAM", 106).lasting(126),
        storm.strike("TRIPLE_BEAM", 112).lasting(20),
        storm.strike("FAN_BOLT", 248),
    ]);
    Ok(Combat {
        hitzones: [2, 3],
        area_priority: 3,
        promoted_reactions: true, // 816B0A9E(95, 1) accepts quest variant 9.
        attacks,
    })
}

type Scale = (u32, [f32; 3]);
type Color = (u32, u32);

fn model<'a>(
    bank: u16,
    object: u16,
    life: u16,
    scale: &'a [Scale],
    colors: &'a [Color],
    blend: Blend,
) -> ModelParticle<'a> {
    ModelParticle {
        bank,
        object,
        life,
        scale,
        colors,
        blend,
        motion: &[],
        camera_facing: false,
        uv_start: [0.; 2],
        uv_end: [0.; 2],
    }
}

fn tinted(vita: &Vita<'_>, alpha_track: u32, color: u32) -> Result<Vec<Color>> {
    vita.scalar_track(alpha_track)?
        .into_iter()
        .map(|(time, alpha)| {
            ensure!(
                (0.0..=1.0).contains(&alpha),
                "invalid opacity at {alpha_track:#x}"
            );
            let a = (alpha * (color >> 24) as f32).round() as u32;
            Ok((time, (color & 0xffffff) | a << 24))
        })
        .collect()
}

fn scrolling(vita: &Vita<'_>, address: u32) -> Result<(u16, [f32; 2])> {
    let keys = vita.scalar_track(address)?;
    let [(0, 0.), (end, v)] = keys.as_slice() else {
        anyhow::bail!("expected a linear V track at {address:#x}");
    };
    Ok((u16::try_from(*end)?, [0., *v]))
}

fn draws(compiler: &mut ParticleCompiler, rig: &Rig, vita: Option<&Vita<'_>>) -> Result<String> {
    let vita = vita.context("Doragyurosu's model draw callbacks require --vita")?;
    let mut names = String::new();
    // 81D5F9F2 selects from ten pointer-table entries for clip 122.
    names.push_str("pub const FX_JOINT_GROUPS: &[&[(i16, [f32; 3])]] = &[\n");
    for i in 0..10 {
        let points = vita.joint_group(vita.ptr(0x82c74e40 + 4 * i)?, rig)?;
        ensure!(!points.is_empty(), "empty Doragyurosu joint group {i}");
        writeln!(names, "&{points:?},")?;
    }
    names.push_str("];\n");

    // 81E59DD8 writes the room colour to both material RGB terms and
    // the shared tint. FMOD 41 disables the latter. All quests use room 246.
    let arena = vita.area_color(246)?;
    compiler.set_material_rgb(0, 41, arena)?;
    let mut emit = |name: &str, particle: ModelParticle<'_>| -> Result<String> {
        let symbol = format!("FX_COMMON_{name}");
        let route = compiler.model_particle(particle)?;
        writeln!(names, "pub const {symbol}:usize={route};")?;
        Ok(symbol)
    };
    // 81FF1CE8 selector 65 and selector 68 are the flash and trailing black meshes.
    let flash_scale = vita.vector_track(0x82c956f0)?;
    let flash_colors = vita.color_track(0x82c95714)?;
    emit(
        "2",
        ModelParticle {
            camera_facing: true,
            ..model(1, 2, 5, &flash_scale, &flash_colors, Blend::ReverseSubtract)
        },
    )?;
    let trail_scale = vita.vector_track(0x82c9581c)?;
    let trail_colors = vita.color_track(0x82c95840)?;
    let (life, uv_end) = scrolling(vita, 0x82c95854)?;
    let trail_meshes = vita
        .at(0x82c95868)?
        .get(..3)
        .context("short trail mesh table")?;
    let mut trails = Vec::new();
    for &mesh in trail_meshes {
        trails.push(emit(
            &mesh.to_string(),
            ModelParticle {
                uv_end,
                ..model(
                    1,
                    mesh.into(),
                    life,
                    &trail_scale,
                    &trail_colors,
                    Blend::Alpha,
                )
            },
        )?);
    }

    emit(
        "41",
        model(0, 41, 121, &[(0, [1.; 3])], &[(0, arena)], Blend::Alpha),
    )?;

    // 81FA8C38 draws each fragment using the live pose from 81FA36BE.
    emit(
        "73",
        model(
            0,
            73,
            151,
            &[(0, [1.; 3])],
            &[(0, 0xffffffff)],
            Blend::Alpha,
        ),
    )?;

    // 81E596E0 supplies a translation, scale and alpha track for each impact.
    for (mesh, life, position, scale, alpha) in [
        (74, 22, 0x82766798, 0x827667cc, 0x82766800),
        (139, 12, 0x8276681c, 0x82766850, 0x82766884),
    ] {
        emit(
            &mesh.to_string(),
            ModelParticle {
                motion: &vita.vector_track(position)?,
                camera_facing: mesh == 74,
                ..model(
                    0,
                    mesh,
                    life,
                    &vita.vector_track(scale)?,
                    &tinted(vita, alpha, arena)?,
                    Blend::Alpha,
                )
            },
        )?;
    }

    // 81D578E4 submits selectors 6 and 7. The former samples a five-byte mesh table.
    let arc_scale = vita.vector_track(0x82c93aec)?;
    let arc_colors = vita.color_track(0x82c93b48)?;
    let (life, uv_end) = scrolling(vita, 0x82c93b64)?;
    let arc_meshes = vita
        .at(0x82c93b78)?
        .get(..5)
        .context("short arc mesh table")?;
    let mut arcs = Vec::new();
    for &mesh in arc_meshes {
        arcs.push(emit(
            &format!("ARC_{mesh}"),
            ModelParticle {
                uv_end,
                ..model(
                    1,
                    mesh.into(),
                    life,
                    &arc_scale,
                    &arc_colors,
                    Blend::ReverseSubtract,
                )
            },
        )?);
    }
    emit(
        "ARC_GLOW",
        ModelParticle {
            camera_facing: true,
            ..model(
                1,
                2,
                18,
                &vita.vector_track(0x82c93ba4)?,
                &vita.color_track(0x82c93c00)?,
                Blend::ReverseSubtract,
            )
        },
    )?;

    // Selector 31 passes the 82C94630 scale and the 82C94654 area-tint alpha track.
    emit(
        "BALL_LAUNCH",
        model(
            1,
            10,
            8,
            &vita.vector_track(0x82c94630)?,
            &tinted(vita, 0x82c94654, arena)?,
            Blend::ReverseSubtract,
        ),
    )?;

    // 81E5C278 issues three draws at the live bolt head. The two billboards
    // and the current black mesh last one tick and the texture phase follows shell age.
    for (name, mesh, scale, color) in [
        ("BOLT_CORE", 5, 1.04, 0xff404020),
        ("BOLT_GLOW", 2, 1.95, 0x8000ffff),
    ] {
        emit(
            name,
            ModelParticle {
                camera_facing: true,
                ..model(
                    1,
                    mesh,
                    1,
                    &[(0, [scale; 3])],
                    &[(0, color)],
                    Blend::ReverseSubtract,
                )
            },
        )?;
    }
    writeln!(
        names,
        "pub const BOLT_TRAILS: &[usize] = &[{}];",
        trails.join(", ")
    )?;
    writeln!(
        names,
        "pub const ATTACK_ARCS: &[usize] = &[{}];",
        arcs.join(", ")
    )?;
    for mesh in [17, 16] {
        let mut routes = [0; 6];
        for (phase, route) in routes.iter_mut().enumerate() {
            let uv = [0., 0.23 * phase as f32 / 6.];
            *route = compiler.model_particle(ModelParticle {
                uv_start: uv,
                uv_end: uv,
                ..model(
                    1,
                    mesh,
                    1,
                    &[(0, [0.52; 3])],
                    &[(0, 0xff000000)],
                    Blend::Alpha,
                )
            })?;
        }
        writeln!(
            names,
            "pub const FX_COMMON_BOLT_ARC_{mesh}:[usize;6]={routes:?};"
        )?;
    }
    discharge::append(compiler, vita, &mut names)?;
    Ok(names)
}
