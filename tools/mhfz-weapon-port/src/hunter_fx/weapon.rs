//! Custom hunter effects and equipment-specific particle routes.
use anyhow::Result;
use mhfz_resource::effects::native::{
    Blend, CAMERA_DEPTH_ALONG_VIEW, Compiler, EulerOrder, Facing, Layer, UvSampling, V3,
    argb_as_rgba, sample,
};

pub(super) const CHARGE_AURA_MESH: u16 = 66;

fn word(data: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(data[offset..offset + 4].try_into().unwrap())
}

pub(super) fn charge(fx: &mut Compiler) -> Result<()> {
    let first = fx.layer_count();
    for kind in 0..2 {
        for mirrored in [false, true] {
            let rate = [364., 127.][kind] * core::f32::consts::TAU / 65536.;
            let y = if mirrored { core::f32::consts::PI } else { 0. };
            fx.add_layer(Layer {
                // FZ 81FCADFA draws the m66 sprite with source-alpha addition.
                blend: [Blend::Additive, Blend::Alpha][kind],
                rotation: vec![(0, [0., y, 0.]), (600, [0., y, 600. * rate])],
                rotation_range: [0., 0., core::f32::consts::PI],
                scale: if kind == 0 {
                    vec![(0, [2., 2., 1.]), (2, [3., 3., 1.]), (4, [2., 2., 1.])]
                } else {
                    vec![(0, [2., 2., 1.]), (90, [5., 5., 1.])]
                },
                color: if kind == 0 {
                    vec![
                        (0, [0; 4]),
                        (30, [255, 192, 64, 96]),
                        (90, [255, 192, 64, 96]),
                    ]
                } else {
                    vec![(0, [224, 32, 32, 0]), (90, [224, 32, 32, 96])]
                },
                pulse: kind == 0,
                facing: Facing::Camera,
                ..Layer::legacy([CHARGE_AURA_MESH, 72][kind], 600)
            })?;
        }
    }
    fx.route(first);
    for level in 1..=4 {
        let first = fx.layer_count();
        let factor = 0.5 + 0.25 * level as f32;
        for kind in 0..2 {
            let scale: &[(u32, f32)] = if kind == 0 {
                &[(0, 6.), (3, 3.), (12, 2.)]
            } else {
                &[(0, 0.2), (2, 1.), (8, 1.5)]
            };
            fx.add_layer(Layer {
                blend: [Blend::Additive, Blend::Alpha][kind],
                rotation_range: if kind == 0 {
                    [0., 0., core::f32::consts::PI]
                } else {
                    [0.; 3]
                },
                scale: scale
                    .iter()
                    .map(|&(t, s)| (t, [s * factor, s * factor, factor]))
                    .collect(),
                color: vec![
                    (0, [255, 176, 176, 255]),
                    (if kind == 0 { 3 } else { 2 }, [255, 176, 176, 255]),
                    (if kind == 0 { 12 } else { 8 }, [64, 0, 0, 16]),
                ],
                facing: Facing::Camera,
                ..Layer::legacy([CHARGE_AURA_MESH, 88][kind], [12, 8][kind])
            })?;
        }
        fx.route(first);
    }
    Ok(())
}

// FZ family 41. Types 0, 4 and 17 use meshes 827BFD4C, lifetimes
// 827BFD58 and delays 827BFD64. Type 4 omits layers 3 and 5–7.
pub(super) fn charged_slash(fx: &mut Compiler) -> Result<()> {
    sword_flash(fx, 4)
}

pub(super) fn sword_flash(fx: &mut Compiler, kind: u8) -> Result<()> {
    let blue = kind == 17;
    let bright = if blue { [128, 128, 255, 255] } else { [255; 4] };
    let fade = |mut color: [u8; 4]| {
        color[3] = 0;
        color
    };
    let middle = if blue {
        [128, 0, 255, 16]
    } else {
        [255, 0, 0, 16]
    };
    let dark = if blue { [128, 0, 0, 16] } else { middle };
    let first = fx.layer_count();
    for (mesh, delay, life, scales, colors) in [
        (
            81,
            0,
            6,
            &[(0, 1.), (6, 5.)][..],
            &[(0, bright), (6, fade(bright))][..],
        ),
        (
            81,
            2,
            12,
            &[(0, 2.), (12, 0.5)][..],
            &[(0, bright), (4, middle), (12, [0; 4])][..],
        ),
        (
            66,
            4,
            10,
            &[(0, 10.), (4, 4.), (10, 1.)][..],
            &[(0, bright), (6, dark), (10, [0; 4])][..],
        ),
        (
            88,
            2,
            6,
            &[(0, 0.5), (6, 1.2)][..],
            &[(0, [0, 0, 0, 255]), (4, [0, 0, 0, 255]), (6, [0; 4])][..],
        ),
    ] {
        if kind == 4 && mesh == 88 {
            continue;
        }
        let mut flash = Layer::legacy(mesh, life);
        flash.delay = delay;
        if mesh == 88 {
            flash.blend = Blend::Alpha;
        }
        flash.facing = Facing::Camera;
        flash.scale = scales.iter().map(|&(t, s)| (t, [s, s, 1.])).collect();
        flash.color = colors.to_vec();
        if mesh == 66 {
            flash.rotation_range[2] = core::f32::consts::PI;
        }
        fx.add_layer(flash)?;
    }
    fx.route(first);
    let first = fx.layer_count();
    let mut ring = Layer::legacy(42, 4);
    ring.delay = if kind == 4 { 2 } else { 5 };
    ring.scale = vec![(0, [4., 1., 4.]), (4, [12., 1., 12.])];
    ring.color = vec![
        (0, [bright[0], bright[1], bright[2], 128]),
        (4, fade(bright)),
    ];
    fx.add_layer(ring)?;
    fx.route(first);
    if kind != 4 {
        for delay in [5, 9, 13] {
            for direction in [1., -1.] {
                let first = fx.layer_count();
                let mut streak = Layer::legacy(38, 8);
                streak.delay = delay;
                // Source 81FC9E0A truncates (5461 + rand12) / 8, giving a
                // speed of 682..1194 angle units/tick, with a separate sign bit.
                let mean = 938. * core::f32::consts::TAU / 65536.;
                streak.rotation.push((8, [0., 0., 8. * direction * mean]));
                streak.proportional_rotation = true;
                streak.rotation_range[2] = direction * 256. / 938.;
                streak.scale = vec![(0, [4., 4., 1.]), (8, [6., 6., 1.])];
                streak.color = vec![
                    (
                        0,
                        if blue {
                            [0, 0, 255, 128]
                        } else {
                            [255, 0, 0, 128]
                        },
                    ),
                    (8, [0; 4]),
                ];
                fx.add_layer(streak)?;
                fx.route(first);
            }
        }
    }
    Ok(())
}

// 816F00C2 / 816F00D4: a guarded hunter contact starts families 2:0 and 16:6.
pub(super) fn guard_impact(fx: &mut Compiler) -> Result<()> {
    let first = fx.layer_count();
    // 81F86288 counts -4, -2, 0, 2..30. From 16 onward the origin
    // drops four units each tick. 81F867C0 draws each mesh twice, turning
    // the second copy by pi around local Z after orienting toward the hit.
    for mesh in 1..=15u16 {
        for roll in [0., core::f32::consts::PI] {
            let mut spray = Layer::legacy(mesh, 1);
            spray.delay = mesh + 1;
            spray.position[1] = -4. * f32::from(mesh.saturating_sub(7));
            spray.rotation[0].1[2] = roll;
            fx.add_layer(spray)?;
        }
    }
    fx.route(first);

    // 827B9932[6] / 81F9FA5A: two ticks of independently selected
    // flashes over a five-tick glow. Both stay at the world contact.
    let first = fx.layer_count();
    let mut glow = Layer::legacy(21, 5);
    glow.facing = Facing::Camera;
    glow.draw_flags = CAMERA_DEPTH_ALONG_VIEW;
    glow.camera_depth = vec![(0, [0., 0., 20.])];
    glow.scale = vec![
        (0, [1.; 3]),
        (1, [1.; 3]),
        (2, [3., 3., 1.]),
        (5, [4., 4., 1.]),
    ];
    // Vita truncates the fading alpha; GU's linear colour curve rounds tick 4 up.
    glow.color = vec![
        (0, [255; 4]),
        (2, [255; 4]),
        (3, [255, 255, 255, 187]),
        (4, [255, 255, 255, 118]),
        (5, [255, 255, 255, 51]),
    ];
    fx.add_layer(glow)?;
    fx.route(first);
    for delay in 0..2 {
        for mesh in 32..=34 {
            let first = fx.layer_count();
            let mut flash = Layer::legacy(mesh, 1);
            flash.delay = delay;
            flash.facing = Facing::Camera;
            flash.draw_flags = CAMERA_DEPTH_ALONG_VIEW;
            flash.camera_depth = vec![(0, [0., 0., 15.])];
            flash.rotation_range[2] = core::f32::consts::PI;
            let size = f32::from(delay + 1);
            flash.scale = vec![(0, [size, size, 1.])];
            fx.add_layer(flash)?;
            fx.route(first);
        }
    }
    Ok(())
}

pub(super) fn parry_impact(fx: &mut Compiler) -> Result<()> {
    // 81F86288 starts at -4, advances two units/tick, and draws meshes
    // 1..15 once each after crossing zero (81F867C0, subtype 13).
    let first = fx.layer_count();
    for mesh in 1..=15 {
        let mut layer = Layer::legacy(mesh, 1);
        layer.delay = mesh + 1;
        layer.scale = vec![(0, [1.5; 3])];
        layer.color = vec![(0, [255, 128, 128, 255])];
        layer.facing = Facing::Camera;
        fx.add_layer(layer)?;
    }
    // 81FA1032 subtype 17 chooses a spark variant again on each of two
    // ticks. Runtime selects one route per tick. The ray is independent.
    let mut ray = Layer::legacy(21, 5);
    ray.scale = vec![
        (0, [0.; 3]),
        (1, [1.5; 3]),
        (2, [4.5, 4.5, 1.5]),
        (5, [6., 6., 1.5]),
    ];
    ray.color = vec![
        (0, [255, 128, 128, 0]),
        (1, [255, 128, 128, 255]),
        (2, [255, 128, 128, 255]),
        (5, [255, 128, 128, 51]),
    ];
    ray.camera_depth = vec![(0, [0., 0., 20.])];
    ray.position[1] = 10.;
    ray.spread = [2.; 3];
    fx.add_layer(ray)?;
    fx.route(first);
    for delay in 0..2 {
        for mesh in 32..=34 {
            let first = fx.layer_count();
            let mut spark = Layer::legacy(mesh, 1);
            spark.delay = delay;
            spark.facing = Facing::Camera;
            spark.rotation_range[2] = core::f32::consts::PI;
            let size = 1.5 * f32::from(delay + 1);
            spark.scale = vec![(0, [size, size, 1.5])];
            spark.color = vec![(0, [255, 128, 128, 255])];
            spark.camera_depth = vec![(0, [0., 0., 15.])];
            spark.position[1] = 10.;
            spark.spread = [2.; 3];
            fx.add_layer(spark)?;
            fx.route(first);
        }
    }
    Ok(())
}

fn surface_spray(fx: &mut Compiler, size: f32, soft_particle: f32) -> Result<()> {
    let white = [255; 4];
    // 81F90ADA type 5: six surface sprites, alternating a four-tick delay.
    for i in 0..6 {
        let mut surface = Layer::legacy(26, 20);
        surface.facing = Facing::Camera;
        surface.blend = Blend::Alpha;
        surface.soft_particle = soft_particle;
        surface.delay = 4 * (i % 2);
        surface.spread = [5.12 * size * f32::from(i), 0., 5.12 * size * f32::from(i)];
        surface.scale = [
            (0, 1.3, 0.7),
            (1, 1.3, 0.7),
            (4, 2.28, 2.28),
            (9, 2.88, 2.8),
            (13, 3.46, 2.9),
            (20, 3.9, 2.75),
        ]
        .map(|(t, x, y)| (t, [size * x, size * y, size]))
        .to_vec();
        surface.color = vec![(0, white), (9, white), (20, [255, 255, 255, 25])];
        fx.add_layer(surface)?;
    }
    Ok(())
}

pub(super) fn footfalls(fx: &mut Compiler, soft_particle: f32) -> Result<()> {
    let first = fx.layer_count();
    surface_spray(fx, 0.45, soft_particle)?;
    fx.route(first);
    // 81F9A86C uses common mesh 74. Normal contacts create one
    // particle, while type 7 (a full-body slide) creates five.
    contact_dust(fx, 1, soft_particle)?;
    contact_dust(fx, 5, soft_particle)
}

pub(super) fn sharpen(fx: &mut Compiler) -> Result<()> {
    // The contact cues share Frontier spark meshes at the wrist.
    let first = fx.layer_count();
    for (mesh, speed, up) in [(32, -8., 9.), (33, 7., 11.), (34, 2., 14.)] {
        let mut spark = Layer::legacy(mesh, 7);
        spark.facing = Facing::Camera;
        spark.rotation_range[2] = core::f32::consts::PI;
        spark.scale = vec![(0, [0.8; 3]), (7, [0.35; 3])];
        spark.color = vec![(0, [255, 209, 136, 255]), (7, [255, 143, 44, 0])];
        spark.movement = (0..=7)
            .map(|tick| {
                let t = tick as f32;
                (tick, [t * speed, t * (up - t), t * 5.])
            })
            .collect();
        fx.add_layer(spark)?;
    }
    fx.route(first);

    // FZ family 21 in 81F994F8 / 81F9A86C. Six layers use the
    // scale and alpha tables at 82C86650–82C86808.
    let first = fx.layer_count();
    let scales: [&[(u32, f32, f32)]; 6] = [
        &[(0, 0.75, 0.75), (6, 2.4, 2.4), (14, 3.5, 3.5)],
        &[(0, 2., 2.), (5, 10., 10.), (16, 12., 12.)],
        &[(0, 3., 3.), (9, 3., 3.), (16, 0., 0.)],
        &[(0, 7.5, 7.5), (4, 7.5, 7.5), (9, 4.5, 4.5), (16, 0., 0.)],
        &[(0, 1., 2.), (4, 0.75, 20.), (13, 0.4, 18.)],
        &[(0, 2., 1.), (4, 20., 0.75), (13, 18., 0.4)],
    ];
    let opacity = [
        (6, 14, 26),
        (5, 16, 26),
        (9, 16, 0),
        (9, 16, 0),
        (6, 13, 0),
        (6, 13, 0),
    ];
    fx.with_native_delay(|fx| {
        for (i, (scale, (hold, end, alpha))) in scales.into_iter().zip(opacity).enumerate() {
            let mut layer = Layer::legacy(if i == 0 { 65 } else { 64 }, end as u16);
            // 81F99FA4 starts the last layer at -2. All six layers share
            // the generator's angle; independent ranges break the cross.
            layer.delay = if i == 5 { 2 } else { 0 };
            let size = if i == 0 { 2. } else { 1. };
            layer.scale = scale
                .iter()
                .map(|&(t, x, y)| (t, [x * size, y * size, size]))
                .collect();
            layer.color = vec![
                (0, [191, 191, 255, 255]),
                (hold, [191, 191, 255, 255]),
                (end, [191, 191, 255, alpha]),
            ];
            layer.facing = Facing::Camera;
            layer.draw_flags = CAMERA_DEPTH_ALONG_VIEW;
            layer.camera_depth = vec![(0, [0., 0., 30.])];
            let step = 182. * core::f32::consts::TAU / 65536.;
            // The normal billboard inherits the world pose's shared Z
            // angle. The first native tick already evaluates age 1.
            let start = f32::from(layer.delay);
            layer.rotation[0].1[2] = start * step;
            layer
                .rotation
                .push((end, [0., 0., (start + end as f32) * step]));
            fx.add_layer(layer)?;
        }
        Ok(())
    })?;
    fx.route(first);
    Ok(())
}

pub(super) fn contact_dust(fx: &mut Compiler, count: u16, soft_particle: f32) -> Result<()> {
    let first = fx.layer_count();
    let mut dust = Layer::legacy(74, 16);
    dust.count = count;
    dust.blend = Blend::Alpha;
    dust.spread = if count > 1 { [30., 0., 30.] } else { [0.; 3] };
    dust.facing = Facing::Camera;
    dust.soft_particle = soft_particle;
    dust.scale = vec![(0, [0.55; 3]), (16, [1.5; 3])];
    dust.color = vec![(0, [255, 255, 255, 130]), (16, [255, 255, 255, 0])];
    dust.movement.push((16, [0., 32., 0.]));
    fx.add_layer(dust)?;
    fx.route(first);
    Ok(())
}

pub(super) fn gunlance_shell_feedback(fx: &mut Compiler) -> Result<()> {
    // Type 31/3 and 31/7 launch spent casings from the breech.
    let first = fx.layer_count();
    let mut casing = Layer::legacy(151, 22);
    casing.blend = Blend::Alpha;
    casing.scale = vec![(0, [0.7; 3])];
    casing.spread = [4., 4., 8.];
    casing.rotation_range = [1.; 3];
    casing.rotation.push((22, [5., 3., 1.]));
    casing.movement = (0..=22)
        .map(|age| {
            let t = age as f32;
            (age, [3.6 * t, 12. * t - 0.68 * t * t, -1.4 * t])
        })
        .collect();
    casing.color = vec![
        (0, [205, 172, 118, 255]),
        (16, [205, 172, 118, 255]),
        (22, [205, 172, 118, 0]),
    ];
    fx.add_layer(casing)?;
    fx.route(first);

    wyvern_charge(fx)?;

    // Local equivalents of the 4004 chambering layers.
    for (mesh, life, size, tint) in [
        (66, 12, 1.1, [255, 209, 135, 126]), // one shell inserted
        (74, 19, 0.9, [187, 178, 163, 96]),  // chamber vapour
    ] {
        let first = fx.layer_count();
        let mut layer = Layer::legacy(mesh, life);
        layer.facing = Facing::Camera;
        let end = u32::from(life);
        layer.scale = vec![(0, [size * 0.6; 3]), (4, [size; 3]), (end, [size * 1.3; 3])];
        let clear = [tint[0], tint[1], tint[2], 0];
        layer.color = vec![(0, clear), (3, tint), (end, clear)];
        layer.soft_particle = if mesh == 74 { 0.03 } else { 0.01 };
        if mesh == 74 {
            layer.blend = Blend::Alpha;
            layer.movement = vec![(0, [0.; 3]), (end, [0., 28., 8.])];
        }
        fx.add_layer(layer)?;
        fx.route(first);
    }

    // FZ 31/6 and 31/8 run four short afterburn layers in succession.
    let first = fx.layer_count();
    for delay in [0, 6, 12, 18] {
        let mut smoke = Layer::legacy(74, 19);
        smoke.delay = delay;
        smoke.facing = Facing::Camera;
        smoke.blend = Blend::Alpha;
        smoke.soft_particle = 0.03;
        smoke.spread = [12., 5., 12.];
        smoke.scale = vec![(0, [0.45; 3]), (19, [1.35; 3])];
        smoke.color = vec![
            (0, [212, 201, 181, 0]),
            (3, [212, 201, 181, 74]),
            (19, [212, 201, 181, 0]),
        ];
        smoke.movement = vec![(0, [0.; 3]), (19, [0., 44., 12.])];
        fx.add_layer(smoke)?;
    }
    fx.route(first);

    // Type 31/0 (81FC3396). The muzzle flash uses meshes 16, 17 and 81
    // with the scale and color curves at 82C8B038..82C8B130.
    for size in [0.8, 1.2, 2.] {
        let first = fx.layer_count();
        for (mesh, facing, peak, start, middle, end) in [
            (16, Facing::World, 2, [0.; 3], [6., 6., 1.], [3., 3., 1.]),
            (
                17,
                Facing::CameraAlongZ,
                2,
                [0.; 3],
                [3., 1., 2.],
                [1., 1., 5.],
            ),
            (81, Facing::Camera, 3, [1.; 3], [6., 6., 1.], [6., 6., 1.]),
        ] {
            // 81FC1280 keeps all three layers alive for six source ticks.
            let mut flash = Layer::legacy(mesh, 6);
            flash.facing = facing;
            flash.inherit_joint_rotation = true;
            flash.soft_particle = 0.01;
            let sized = |scale: V3| scale.map(|axis| axis * size);
            flash.scale = vec![(0, sized(start)), (peak, sized(middle))];
            flash.color = if mesh == 81 {
                vec![(0, [255; 4]), (3, [48, 16, 64, 16])]
            } else {
                flash.scale.insert(1, (1, sized(start)));
                flash.scale.push((6, sized(end)));
                vec![
                    (0, [255, 255, 255, 0]),
                    (2, [255; 4]),
                    (6, [48, 16, 64, 16]),
                ]
            };
            fx.add_layer(flash)?;
        }
        fx.route(first);
    }
    Ok(())
}

pub(super) fn wyvern_blast(fx: &mut Compiler, chamber_bank: &[u8]) -> Result<()> {
    fx.with_native_delay(|fx| {
        // Vita 81FC250A, type 31/1 variant 3. The three groups reuse the
        // same source positions at 82C8B2E8. 8100C160 rotates that offset
        // by 0x3f0bd989 radians (about 31.3°) before the node 14 transform.
        let (sin, cos) = f32::from_bits(0x3f0bd989).sin_cos();
        let first = fx.layer_count();
        for (mesh, delay, distance, size) in [
            (74, 14, 320., 1.4),
            (74, 17, 480., 1.6),
            (74, 20, 640., 1.6),
            (78, 8, 320., 1.4),
            (78, 11, 480., 1.6),
            (78, 14, 640., 1.6),
            (94, 6, 320., 1.4),
            (94, 9, 480., 1.6),
            (94, 12, 640., 1.6),
            (78, 5, 160., 1.2),
            (94, 3, 160., 1.2),
        ] {
            let spread = if mesh == 74 { [25.; 3] } else { [0.; 3] };
            let layer = gunlance_blast_layer(
                mesh,
                delay,
                [distance * sin, 0., distance * cos],
                size,
                spread,
                50,
            );
            fx.add_layer(layer)?;
        }
        fx.route(first);

        gunlance_smoke(fx, 60)?;
        // 81E482A0 -> 812025C2 submits 4004:5 at node 14 for chambered fire.
        // 81E482A0 selects 0–4 from the damaging weapon attribute.
        fx.bank(chamber_bank, 4004, &[5, 0, 1, 2, 3, 4])?;
        // Type 31/1 variant 2 samples this spread from -150 rather than
        // centering it at zero, then rotates the sample around the Y axis.
        let first = fx.layer_count();
        for (mesh, delays) in [(74, [10, 14, 19]), (78, [4, 8, 13])] {
            for (delay, size) in delays.into_iter().zip([1., 1.2, 1.5]) {
                // The caller samples the same three positions for smoke, flashes and audio.
                let spread = if mesh == 74 { [25.; 3] } else { [0.; 3] };
                let layer = gunlance_blast_layer(mesh, delay, [0.; 3], size, spread, 48);
                fx.add_layer(layer)?;
            }
        }
        fx.route(first);
        // 81FC250A type 31/1 variants 0 and 1. The three distances are
        // shared by each group; the delays and scales differ by layer.
        for (parent_life, groups) in [
            (38, &[(74, [4, 6, 8], [0.6, 0.5, 0.4])][..]),
            (
                46,
                &[
                    (74, [10, 13, 16], [0.3, 0.6, 1.]),
                    (78, [4, 7, 10], [0.3, 0.6, 1.]),
                    (94, [2, 5, 8], [0.3, 0.6, 1.]),
                ],
            ),
        ] {
            let first = fx.layer_count();
            for &(mesh, delays, sizes) in groups {
                for ((delay, size), distance) in
                    delays.into_iter().zip(sizes).zip([80., 160., 240.])
                {
                    let spread = if mesh == 74 { [25.; 3] } else { [0.; 3] };
                    let layer = gunlance_blast_layer(
                        mesh,
                        delay,
                        [distance * sin, 0., distance * cos],
                        size,
                        spread,
                        parent_life,
                    );
                    fx.add_layer(layer)?;
                }
            }
            fx.route(first);
        }
        // 81FA9078 uses delays 40, 40, 46 and 60 for arguments 0..3.
        gunlance_smoke(fx, 40)?;
        gunlance_smoke(fx, 46)?;
        fx.bank(chamber_bank, 4004, &[7])?;
        gunlance_impact(fx)?;
        Ok(())
    })
}

// 816EFCC4 case 28 starts 14/0 and 14/8 at unit scale. 81F9B6FE
// samples the curves from local age one. The main flash and dust
// use independent lifetimes, even though they share the contact point.
fn gunlance_impact(fx: &mut Compiler) -> Result<()> {
    let first = fx.layer_count();
    let mut emit = |mesh, delay, scales: &[(u32, f32)], fade, life, depth| -> Result<()> {
        let mut layer = Layer::legacy(mesh, life);
        layer.delay = delay;
        layer.facing = Facing::Camera;
        layer.rotation_range[2] = std::f32::consts::PI;
        layer.scale = scales.iter().map(|&(t, s)| (t, [s, s, 1.])).collect();
        layer.color = vec![
            (1, [255; 4]),
            (fade, [255; 4]),
            (life.into(), [255, 255, 255, 0]),
        ];
        layer.camera_depth = vec![(0, [0., 0., depth])];
        if mesh == 78 {
            // 827B8FF8 advances through the 4x4 atlas at these ages.
            layer.uv_sampling = UvSampling::Stepped;
            layer.uv_keys = [1, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 15, 17, 19, 21]
                .into_iter()
                .enumerate()
                .map(|(tile, age)| (age, [(tile % 4) as f32 / 4., (tile / 4) as f32 / 4., 0.]))
                .collect();
        }
        if matches!(mesh, 77 | 79) {
            layer.blend = Blend::Alpha;
            if mesh == 77 {
                layer.uv_origin[1] = 0.25;
            }
            layer
                .movement
                .push((life.into(), [0., f32::from(life) * 0.75575, 0.]));
        }
        fx.add_layer(layer)
    };
    emit(78, 0, &[(1, 7. / 15.), (3, 1.)], 22, 27, 10.)?;
    emit(80, 0, &[(1, 1.), (2, 2.5), (3, 3.), (6, 2.6)], 3, 8, 20.)?;
    emit(88, 0, &[(1, 0.5), (4, 2.25), (9, 4.)], 4, 9, 0.)?;
    for delay in 3..=6 {
        emit(78, delay, &[(1, 7. / 15.), (3, 1.)], 22, 27, 10.)?;
    }
    for kind in 0..4 {
        let (middle, fade, end) = if kind & 2 == 0 {
            (10, 40, 80)
        } else {
            (8, 28, 60)
        };
        let mesh = if kind & 1 == 0 { 77 } else { 79 };
        emit(
            mesh,
            6,
            &[(1, 0.9), (middle, 1.), (fade, 1.15), (end, 1.25)],
            fade,
            end as u16,
            0.,
        )?;
    }
    fx.route(first);
    Ok(())
}

fn gunlance_smoke(fx: &mut Compiler, delay: u16) -> Result<()> {
    // Vita 81FA920E samples curves 15 and 16 at ages 1..20.
    // 81FAA428 doubles the type 18/12 scale and draws mesh 20.
    let first = fx.layer_count();
    for i in 0..5 {
        let mut smoke = Layer::legacy(20, 20);
        smoke.delay = delay + 3 * i;
        // 81FAA428 uses the default SRC_ALPHA / INV_SRC_ALPHA draw for type 12.
        smoke.blend = Blend::Alpha;
        smoke.facing = Facing::Camera;
        smoke.rotation_range[2] = std::f32::consts::PI;
        smoke.scale = vec![(0, [0.5; 3]), (20, [2.; 3])];
        smoke.color = vec![(0, [255; 4]), (10, [255; 4]), (20, [255, 255, 255, 0])];
        smoke.movement.push((20, [0., 10., 0.]));
        fx.add_layer(smoke)?;
    }
    fx.route(first);
    Ok(())
}

fn gunlance_blast_layer(
    mesh: u16,
    delay: u16,
    position: V3,
    size: f32,
    spread: V3,
    parent_life: u16,
) -> Layer {
    let (last_frame, start, end, color) = match mesh {
        74 => (
            30,
            10.,
            12.,
            vec![
                (0, [192, 96, 0, 0]),
                (3, [192, 96, 0, 255]),
                (10, [0, 0, 0, 255]),
                (30, [0; 4]),
            ],
        ),
        78 => (
            25,
            1.,
            1.5,
            vec![(0, [255; 4]), (15, [255; 4]), (25, [0; 4])],
        ),
        _ => (
            3,
            10.,
            12.,
            vec![(0, [255, 223, 159, 255]), (3, [128, 64, 0, 16])],
        ),
    };
    // Vita first draws age zero on the delay tick. GU first draws at
    // particle age one, one tick after its native wait expires.
    let life = (last_frame + 1).min(parent_life - delay + 1);
    let mut layer = Layer::legacy(mesh, life);
    layer.delay = delay - 1;
    layer.facing = Facing::Camera;
    layer.position = position;
    layer.spread = spread;
    layer.color = color
        .into_iter()
        .map(|(age, color)| (age + 1, color))
        .collect();
    layer.scale = vec![
        (1, [start * size, start * size, 1.]),
        (u32::from(last_frame + 1), [end * size, end * size, 1.]),
    ];
    if mesh == 78 {
        // 81FC1280 advances the tile and moves this child along the launch axis.
        let (sin, cos) = f32::from_bits(0x3f0bd989).sin_cos();
        let travel = 10. * f32::from(life) / f32::from(parent_life);
        layer
            .movement
            .push((u32::from(life), [sin * travel, 0., cos * travel]));
        layer.facing = Facing::CameraWithLocalTravel;
        layer.inherit_joint_rotation = true;
        layer.uv_sampling = UvSampling::Stepped;
        layer.uv_keys = (0..16)
            .map(|tile| {
                (
                    tile + 1,
                    [(tile % 4) as f32 / 4., (tile / 4) as f32 / 4., 0.],
                )
            })
            .collect();
    }
    if mesh == 74 {
        layer.blend = Blend::Alpha;
        // Mode 2 keeps the billboard basis in world space, so this rise stays vertical.
        let rise = 80. * f32::from(life) / f32::from(parent_life);
        layer.movement.push((u32::from(life), [0., rise, 0.]));
    }
    layer
}

fn wyvern_charge(fx: &mut Compiler) -> Result<()> {
    // Type 31/4 variant 0 (827BF144): the main flame and its halo
    // use the warm 827BEF18 ramp and the 827BF3C8 / 827BF3FC scales.
    let first = fx.layer_count();
    let mut flame = Layer::legacy(17, 50);
    flame.facing = Facing::CameraAlongZ;
    flame.inherit_joint_rotation = true;
    flame.scale = vec![
        (0, [0.4, 1., 0.5]),
        (45, [0.5, 1., 2.]),
        (50, [0.8, 1., 2.]),
    ];
    let mut halo = Layer::legacy(81, 50);
    halo.facing = Facing::Camera;
    halo.scale = vec![(0, [0.3, 0.3, 1.]), (50, [0.6, 0.6, 1.])];
    for mut layer in [flame, halo] {
        let sizes = layer.scale;
        layer.scale = (0..=50)
            .map(|age| {
                let pulse = if age % 2 == 0 { 1. } else { 1.2 };
                (age, sample(&sizes, age).map(|size| size * pulse))
            })
            .collect();
        layer.color = [0x00c08040, 0xffc08040, 0x802020a0]
            .into_iter()
            .zip([0, 35, 50])
            .map(|(color, age)| (age, argb_as_rgba(color)))
            .collect();
        layer.soft_particle = 0.01;
        fx.add_layer(layer)?;
    }
    fx.route(first);
    Ok(())
}

pub(super) fn gunlance_blade(fx: &mut Compiler) -> Result<()> {
    // Type 31/4. Vita 827BF144 selects the two core layers by element.
    // 81FBE17C evaluates separate colour keys at 0, 15, 30, 40 and 50.
    let palettes = [
        [
            [0x00ff967c, 0x96ffb47c, 0x96ff965e, 0x96ff7c30, 0x00ff5e00],
            [0x00ff967c, 0x5effb47c, 0x5eff965e, 0x5eff7c30, 0x00ff5e00],
        ],
        [
            [0x0066aaff, 0x966699ff, 0x9699ccff, 0x9688aaff, 0x004488ff],
            [0x0066aaff, 0x5e6699ff, 0x5e99ccff, 0x5e88aaff, 0x004488ff],
        ],
        [
            [0x0096c8ff, 0x9696c8ff, 0x9696b4ff, 0x969696ff, 0x00965eff],
            [0x0096c8ff, 0x5e96c8ff, 0x5e96b4ff, 0x5e9696ff, 0x00965eff],
        ],
        [
            [0x00ff7c5e, 0x96ff305e, 0x96ff4030, 0x96ff0000, 0x00ff0000],
            [0x00c8ff00, 0x4896c8ff, 0x485ee6ff, 0x48005e96, 0x00005e5e],
        ],
        [
            [0x005ee6ff, 0x9696c8ff, 0x967cb4ff, 0x965e96ff, 0x00007cff],
            [0x005ee6ff, 0x5e96c8ff, 0x5e7cb4ff, 0x5e5e96ff, 0x00007cff],
        ],
        [
            [0x00ffb47c, 0x96ffc896, 0x96ffe6c8, 0x96ffc8b4, 0x00ffb47c],
            [0x00ffb47c, 0x5effc896, 0x5effe6c8, 0x5effc8b4, 0x00ffb47c],
        ],
    ];
    // The original table has separate delayed slots for every element.
    // Reuse the overlay's existing particle meshes for the secondary
    // effects, with spacing and size fitted to GU's gunlance.
    let accents: &[&[(u16, u16)]] = &[
        &[(94, 0), (94, 5), (54, 0), (54, 5), (54, 10)], // fire
        &[(94, 0), (94, 5), (93, 0), (93, 5), (93, 10)], // water
        &[(38, 0), (38, 5), (32, 0), (66, 0)],           // thunder
        &[(94, 0), (94, 5), (32, 0), (36, 0)],           // dragon
        &[(38, 0), (38, 5), (16, 0), (16, 3), (16, 6)],  // ice
        &[(94, 0), (94, 5), (38, 0), (38, 5), (65, 0), (65, 5)], // raw/status
    ];
    let flame_size = [
        (0, [0.4, 1., 0.5]),
        (45, [0.5, 1., 2.]),
        (50, [0.8, 1., 2.]),
    ];
    let glow_size = [(0, [0.3, 0.3, 1.]), (50, [0.6, 0.6, 1.])];
    for (index, ([core, halo], accessories)) in palettes.into_iter().zip(accents).enumerate() {
        let first = fx.layer_count();
        // Vita 81FBE3D4 / 81FBE5BC. Model 17 uses unit multipliers;
        // model 121 uses row factors (5, 1, 9) from 827BF144.
        let (mesh, width, length) = if index == 0 {
            (17, 1., 1.)
        } else {
            (121, 5., 9.)
        };
        let mut flame = Layer::legacy(mesh, 50);
        let mut glow = Layer::legacy(81, 50);
        for (layer, sizes, multipliers, colors) in [
            (&mut flame, flame_size.as_slice(), [width, 1., length], core),
            (&mut glow, glow_size.as_slice(), [1.; 3], halo),
        ] {
            // 81FBE17C alternates the scale multiplier between 1.0 and 1.2.
            layer.scale = (0..=50)
                .map(|age| {
                    let pulse = if age % 2 == 0 { 1. } else { 1.2 };
                    let size = sample(sizes, age);
                    (
                        age,
                        core::array::from_fn(|axis| size[axis] * multipliers[axis] * pulse),
                    )
                })
                .collect();
            layer.color = [0, 15, 30, 40, 50]
                .into_iter()
                .zip(colors.map(argb_as_rgba))
                .collect();
            layer.soft_particle = 0.01;
        }
        flame.inherit_joint_rotation = true;
        flame.facing = Facing::CameraAlongZ;
        glow.facing = Facing::Camera;
        fx.add_layer(flame)?;
        fx.add_layer(glow)?;
        fx.route(first);

        let first = fx.layer_count();
        for (slot, &(mesh, delay)) in accessories.iter().enumerate() {
            let (life, size) = match mesh {
                32 => (10, 0.45), // short branched sparks
                93 => (22, 0.9),  // water rings
                65 => (20, 1.1),  // small motes
                _ => (18, 0.55),
            };
            let mut layer = Layer::legacy(mesh, life);
            layer.delay = delay;
            layer.soft_particle = 0.03;
            layer.facing = Facing::Camera;
            layer.blend = if mesh == 93 {
                Blend::Alpha
            } else {
                Blend::Additive
            };
            let side = if slot % 2 == 0 { -1. } else { 1. };
            // These particles retain the live attachment while their
            // local movement and scale curves advance.
            layer.position = [side * 12., 0., 0.];
            layer.rotation_range[2] = core::f32::consts::PI;
            layer.movement = vec![(0, [0.; 3]), (u32::from(life), [side * 28., 30., 0.])];
            layer.scale = vec![(0, [size; 3]), (u32::from(life), [size * 1.6; 3])];
            let [r, g, b, _] = argb_as_rgba(halo[2]);
            layer.color = vec![
                (0, [r, g, b, 0]),
                (2, [r, g, b, 72]),
                (u32::from(life), [r, g, b, 0]),
            ];
            fx.add_layer(layer)?;
        }
        fx.route(first);
    }
    Ok(())
}

pub(super) fn spirit_full(fx: &mut Compiler) -> Result<()> {
    // 81F8F096 draws meshes 84, 37 and 88 for type 0. Type 1
    // overlays four instances of 38, spaced by three FZ ticks.
    let first = fx.layer_count();
    for (mesh, life, peak, alpha) in [(84, 30, 1.4, 176), (37, 36, 2., 144), (88, 30, 1.2, 96)] {
        let mut flash = Layer::legacy(mesh, life);
        flash.facing = Facing::Camera;
        if mesh == 88 {
            flash.blend = Blend::Alpha;
        }
        flash.scale = vec![(0, [0.4; 3]), (4, [peak; 3]), (u32::from(life), [0.9; 3])];
        flash.color = vec![
            (0, [255, 210, 210, alpha]),
            (6, [255, 96, 96, alpha]),
            (u32::from(life), [255, 64, 64, 0]),
        ];
        fx.add_layer(flash)?;
    }
    fx.route(first);
    let first = fx.layer_count();
    for delay in [0, 3, 6, 9] {
        let mut streak = Layer::legacy(38, 22);
        streak.delay = delay;
        streak.facing = Facing::Camera;
        streak.rotation_range = [0., 0., core::f32::consts::PI];
        streak.scale = vec![(0, [0.5; 3]), (22, [1.5; 3])];
        streak.color = vec![(0, [255, 88, 88, 128]), (22, [255, 88, 88, 0])];
        fx.add_layer(streak)?;
    }
    fx.route(first);
    Ok(())
}

pub(super) fn discharge_water(fx: &mut Compiler) -> Result<()> {
    // 811F6460 invokes common types 4 and 5 with scale 2.5.
    let first = fx.layer_count();
    let mut ring = Layer::legacy(93, 25);
    ring.rotation_range[1] = core::f32::consts::PI;
    ring.rotation
        .push((25, [0., 25. * 128. * core::f32::consts::TAU / 65536., 0.]));
    ring.scale = [(0, 1.14), (7, 2.), (25, 3.5)]
        .map(|(t, v)| (t, [2.5 * v, 2.5, 2.5 * v]))
        .to_vec();
    ring.color = vec![(0, [255; 4]), (13, [255; 4]), (25, [255, 255, 255, 25])];
    fx.add_layer(ring)?;
    surface_spray(fx, 2.5, 0.)?;
    fx.route(first);
    blade_strip(fx, 501)
}

// 8102AC68/8102AD08 draws object 151 (21140 / 140) on the left hand.
// The clip lifetime is controlled by the weapon, including hit stop.
pub(super) fn switch_axe_cartridge(fx: &mut Compiler) -> Result<()> {
    let first = fx.layer_count();
    let mut model = Layer::legacy(151, 32767);
    model.blend = Blend::Alpha;
    model.scale = vec![(0, [1.3; 3])];
    model.rotation = vec![(0, [0., -core::f32::consts::FRAC_PI_6, 0.])];
    fx.add_layer(model)?;
    fx.route(first);
    Ok(())
}

pub(super) fn round_force_ring(fx: &mut Compiler) -> Result<()> {
    let first = fx.layer_count();
    // Mesh 175 is the horizontal, radius-100 band in the SnS vacuum effect.
    // The world emitter scales it by the tier's reach / 100.
    let mut ring = Layer::legacy(175, 34);
    ring.frames_per_second = 60.;
    ring.scale = vec![(0, [0.10, 0.48, 0.10]), (30, [0.88, 0.48, 0.88])];
    ring.color = vec![(0, [255; 4]), (28, [255; 4]), (34, [255, 255, 255, 0])];
    fx.add_layer(ring)?;
    fx.route(first);
    Ok(())
}

pub(super) fn blade_strip(fx: &mut Compiler, mesh: u16) -> Result<()> {
    let first = fx.layer_count();
    let mut trail = Layer::legacy(mesh, 2);
    trail.blend = Blend::Alpha;
    fx.add_layer(trail)?;
    fx.route(first);
    Ok(())
}

pub(super) fn ground_impacts(fx: &mut Compiler) -> Result<()> {
    let white = [255; 4];
    let first = fx.layer_count();
    surface_spray(fx, 2., 0.)?;
    fx.route(first);
    // The dry branch of 81F82A3C throws nine pieces of mesh 43. Use
    // samples from its velocity ranges and its per-tick gravity.
    let first = fx.layer_count();
    for i in 0..9 {
        let mut piece = Layer::legacy(43, 30);
        piece.blend = Blend::Alpha;
        let vx =
            (6. + 0.6 * ((3 * i + 2) % 10) as f32) * if matches!(i % 4, 1 | 2) { -1. } else { 1. };
        let vz =
            (6. + 0.6 * ((7 * i + 1) % 10) as f32) * if matches!(i % 4, 1 | 3) { -1. } else { 1. };
        let vy = 10. + 0.8 * ((7 * i) % 10) as f32;
        piece.movement = (0..=30)
            .map(|t| {
                let n = t as f32;
                (t, [vx * n, vy * n * (1. - (n - 1.) / 15.), vz * n])
            })
            .collect();
        let turn = core::f32::consts::TAU * 30. / 65536.;
        piece.rotation = vec![(0, [0.; 3]), (30, [512. * turn, 576. * turn, 768. * turn])];
        piece.rotation_range = [core::f32::consts::PI; 3];
        fx.add_layer(piece)?;
    }
    fx.route(first);
    // Type 10 starts three flashes along the strike, with rising clouds
    // and a second debris pass once each flash finishes.
    let first = fx.layer_count();
    for (index, (distance, delay)) in [(0., 0), (50., 1), (100., 2)].into_iter().enumerate() {
        let mut flash = Layer::legacy(0, 4);
        flash.position[2] = distance;
        flash.delay = delay;
        flash.facing = Facing::Camera;
        flash.rotation[0].1[2] = core::f32::consts::FRAC_PI_2;
        flash.scale = vec![(0, [0.1, 1.5, 1.]), (2, [5., 3., 1.]), (4, [3., 5., 1.])];
        flash.color = vec![(0, [255, 255, 255, 128]), (4, [255, 255, 255, 16])];
        fx.add_layer(flash)?;
        let mut cloud = Layer::legacy([72, 74, 72][index], 30);
        cloud.blend = Blend::Alpha;
        cloud.delay = [2, 4, 6][index];
        cloud.position[2] = distance;
        cloud.facing = Facing::Camera;
        cloud.scale = vec![(0, [1.; 3]), (5, [6., 6., 1.]), (30, [10., 10., 1.])];
        cloud.color = vec![(0, white), (15, white), (30, [255, 255, 255, 0])];
        cloud.movement.push((30, [0., 15., 0.]));
        cloud.rotation_range[2] = core::f32::consts::PI;
        fx.add_layer(cloud)?;
        let mut debris = Layer::legacy(141, 30);
        debris.blend = Blend::Alpha;
        debris.position[2] = distance;
        debris.delay = 5 + delay + [0, 1, 2][index];
        debris.rotation_range[2] = core::f32::consts::PI;
        debris.scale = vec![(0, [0.1; 3]), (5, [0.4; 3]), (30, [0.7; 3])];
        debris.movement = (0..=30)
            .map(|t| {
                let n = t as f32;
                (t, [0., 15. * n - 1.5 * n * (n - 1.), 0.])
            })
            .collect();
        fx.add_layer(debris)?;
    }
    fx.route(first);
    Ok(())
}

pub(super) fn dual_blades(fx: &mut Compiler, params: &[u8]) -> Result<()> {
    // After 4021:1, keep the common routes in the order used by fx.rs.
    // 81F867C0 selects one of three sparks and draws 76 at the blade.
    for mesh in 32..=34 {
        let first = fx.layer_count();
        let mut spark = Layer::legacy(mesh, 4);
        spark.position = [0., 0., 50.];
        spark.facing = Facing::Camera;
        spark.scale = vec![
            (0, [0.5, 0.5, 1.]),
            (1, [0.5, 0.5, 1.]),
            (2, [1.; 3]),
            (4, [0.2, 0.2, 1.]),
        ];
        fx.add_layer(spark)?;
        let mut rays = Layer::legacy(76, 12);
        rays.color.push((12, [255, 255, 255, 0]));
        fx.add_layer(rays)?;
        fx.route(first);
    }

    // Type 18 uses the mesh 66 curves selected by 81F8CCCA.
    // Each layer is anchored by the runtime to its alternating blade.
    let first = fx.layer_count();
    for size in [0.5, 0.55, 0.6, 0.65] {
        let mut flash = Layer::legacy(CHARGE_AURA_MESH, 15);
        flash.facing = Facing::Camera;
        flash.rotation_range[2] = core::f32::consts::PI;
        flash.scale = vec![
            (0, [1.2 * size, 1.2 * size, size]),
            (14, [1.5 * size, 1.5 * size, size]),
        ];
        flash.color = [
            (0, 0x80ff3333),
            (4, 0xffff8080),
            (7, 0xffff3333),
            (14, 0x00ff8080),
        ]
        .map(|(tick, argb)| (tick, argb_as_rgba(argb)))
        .to_vec();
        fx.add_layer(flash)?;
    }
    fx.route(first);

    // 81F89FAC type 1: the timed white trail at the sharpening slash.
    let first = fx.layer_count();
    let slash = Layer::legacy(501, 8);
    fx.add_layer(slash)?;
    fx.route(first);

    dual_blade_glows(fx, params, false)?;
    let colors = [
        [255, 51, 51, 255],
        [255, 100, 20, 255],
        argb_as_rgba(word(params, 176)),
    ];
    for hand in [502, 503] {
        for color in colors {
            let first = fx.layer_count();
            // FZ 81F8B4F8 type 3 selects 81F81F7E(2): src-alpha, one.
            let mut trail = Layer::legacy(hand, 6);
            trail.color = vec![(0, color)];
            fx.add_layer(trail)?;
            fx.route(first);
        }
    }
    Ok(())
}

pub(super) fn dual_blade_glows(fx: &mut Compiler, params: &[u8], left: bool) -> Result<()> {
    use core::f32::consts::{FRAC_PI_2, PI};
    let colors = [
        [255, 51, 51, 51],
        [255, 100, 20, 51],
        argb_as_rgba(word(params, 172)),
    ];
    for color in colors {
        let first = fx.layer_count();
        let mut glow = Layer::legacy(59, 8);
        // 81F871F8 turns the mesh 90 degrees about each blade's local X.
        // For node 18 it first adds a half turn about the blade's local Z.
        glow.rotation = vec![(0, [FRAC_PI_2, 0., if left { PI } else { 0. }])];
        glow.rotation_order = EulerOrder::LocalXyz;
        glow.inherit_joint_rotation = true;
        // Both hands use the same additive blend as the strips (81F87696).
        glow.color = vec![(0, color), (6, color), (8, [0; 4])];
        fx.add_layer(glow)?;
        fx.route(first);
    }
    Ok(())
}

pub(super) fn dual_blade_swing(fx: &mut Compiler) -> Result<()> {
    // 817BCEE4 sends types 1/2 to 81F89FAC for up to 27 logic ticks.
    for hand in [504, 505] {
        let first = fx.layer_count();
        fx.add_layer(Layer::legacy(hand, 27))?;
        fx.route(first);
    }
    Ok(())
}
