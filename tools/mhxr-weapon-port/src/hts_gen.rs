//! Generate Switch MHGU HTS (0x20131015) hit shapes directly from MHXR `libMHS.so` `we15_hit_data00..08`.
//! Author / Credit: knivesphere (Bilibili / B站ID: knivesphere)
use anyhow::{Context, Result, ensure};
use mhgu_resource::{
    arc::Asset,
    hts::{Shape, ShapeGroups},
};
use std::{fs, path::Path};

pub const HTS_KIND: u32 = 0x5653c1b0;

fn capsule(joint: u16, radius: f32, p0: [f32; 3], p1: [f32; 3]) -> Shape {
    let mut row = [0u8; 48];
    row[0..2].copy_from_slice(&joint.to_le_bytes());
    row[4] = 1; // GU capsule (two distinct live endpoints p0 -> p1)
    row[12..16].copy_from_slice(&radius.to_le_bytes());
    for (i, f) in p0.into_iter().enumerate() {
        row[16 + 4 * i..20 + 4 * i].copy_from_slice(&f.to_le_bytes());
    }
    for (i, f) in p1.into_iter().enumerate() {
        row[32 + 4 * i..36 + 4 * i].copy_from_slice(&f.to_le_bytes());
    }
    row
}

fn sphere(joint: u16, radius: f32, center: [f32; 3]) -> Shape {
    let mut row = [0u8; 48];
    row[0..2].copy_from_slice(&joint.to_le_bytes());
    row[4] = 0; // GU true sphere (matches Switch Axe / Magnet Spike blast spheres)
    row[12..16].copy_from_slice(&radius.to_le_bytes());
    for (i, f) in center.into_iter().enumerate() {
        row[16 + 4 * i..20 + 4 * i].copy_from_slice(&f.to_le_bytes());
    }
    row
}

// MHXR mobile HTD rows are 56 bytes. The selector at +29 indexes the
// 40-byte HTS rows, which have a different layout from Switch HTS.
fn blast_radius(root: &Path, shell: &str, attack: usize, fallback: f32) -> Result<f32> {
    let dir = root.join("shell").join(shell);
    let data = dir.join("shl_hitdata.htd");
    let sizes = dir.join("shl_hitsize.hts");
    if !data.exists() && !sizes.exists() {
        return Ok(fallback); // Older extracted weapon-only sets omit shell.arc.
    }
    let data = fs::read(data)?;
    let sizes = fs::read(sizes)?;
    ensure!(
        data.starts_with(b"HTD\0") && sizes.starts_with(b"HTS\0"),
        "invalid shell {shell} tables"
    );
    let group = *data
        .get(16 + 56 * attack + 29)
        .context("missing shell attack")?;
    let field = |at: usize| -> Result<u32> {
        Ok(u32::from_le_bytes(
            sizes
                .get(at..at + 4)
                .context("short shell HTS")?
                .try_into()?,
        ))
    };
    ensure!(u32::from(group) < field(8)?, "unknown shell shape");
    let row = field(20 + 8 * usize::from(group))? as usize;
    let radius = f32::from_bits(field(row + 12)?);
    ensure!(
        field(row)? == 1000 && field(row + 4)? == 0 && radius.is_finite() && radius > 0.,
        "expected shell sphere"
    );
    Ok(radius)
}

fn standard(right: bool, length: f32) -> Vec<Vec<Shape>> {
    // Group 0 is the initial grip. Group 1 is the same reach on the opposite hand.
    [right, !right]
        .into_iter()
        .map(|right| {
            let side = if right { -1. } else { 1. };
            vec![capsule(
                if right { 12 } else { 8 },
                125.,
                [0., -35. * side, 0.],
                [50., 25. * side, length],
            )]
        })
        .collect()
}

pub fn build_all(root: &Path) -> Result<Vec<Asset>> {
    let light = blast_radius(root, "118", 0, 125.)?;
    let rising = blast_radius(root, "118", 2, 125.)?;
    let heavy = blast_radius(root, "118", 6, 150.)?;
    let fall = blast_radius(root, "008", 19, 150.)?;
    let specs = [
        (r"player\hit\xr_ax\melee_1", standard(false, 200.)),
        (r"player\hit\xr_ax\melee_2", standard(true, 200.)),
        // melee_3 = we15_hit_data02: Heavy L-hand finisher swing (rad=150, len=250)
        (
            r"player\hit\xr_ax\melee_3",
            vec![vec![capsule(
                8,
                150.0,
                [0.0, -35.0, 0.0],
                [100.0, 25.0, 250.0],
            )]],
        ),
        (r"player\hit\xr_ax\melee_4", standard(false, 350.)),
        (r"player\hit\xr_ax\melee_5", standard(true, 350.)),
        // melee_6 = we15_hit_data05: Full Accel heavy L-hand swing (rad=150, len=437.5)
        (
            r"player\hit\xr_ax\melee_6",
            vec![vec![capsule(
                8,
                150.0,
                [0.0, -35.0, 0.0],
                [100.0, 25.0, 437.5],
            )]],
        ),
        // melee_7 = we15_hit_data06: Spinning double-sided slash (rad=125, ±200)
        (
            r"player\hit\xr_ax\melee_7",
            vec![vec![
                capsule(8, 125.0, [0.0, -35.0, 0.0], [50.0, 25.0, 200.0]),
                capsule(8, 125.0, [0.0, -35.0, 0.0], [-50.0, 25.0, -200.0]),
            ]],
        ),
        // melee_8 = we15_hit_data07: Full Accel spinning double-sided slash (rad=125, ±450)
        (
            r"player\hit\xr_ax\melee_8",
            vec![vec![
                capsule(8, 125.0, [0.0, -35.0, 0.0], [50.0, 25.0, 450.0]),
                capsule(8, 125.0, [0.0, -35.0, 0.0], [-50.0, 25.0, -450.0]),
            ]],
        ),
        // melee_9 = we15_hit_data08: Full Accel Burst / Spinning Finisher reach (rad=150, len=600)
        (
            r"player\hit\xr_ax\melee_9",
            vec![vec![capsule(
                8,
                150.0,
                [0.0, -35.0, 0.0],
                [100.0, 25.0, 600.0],
            )]],
        ),
        // The plugin fixes each blast in world space. A missing weapon part
        // falls back to the corresponding hand, never to a 250-unit shockwave.
        (
            r"player\hit\xr_ax\shot",
            vec![vec![sphere(8, light, [0., 0., 125.])]],
        ),
        (
            r"player\hit\xr_ax\rising",
            vec![vec![sphere(8, rising, [0., 0., 100.])]],
        ),
        (
            r"player\hit\xr_ax\heavy",
            vec![vec![sphere(8, heavy, [0., 0., 100.])]],
        ),
        (
            r"player\hit\xr_ax\dive",
            vec![vec![sphere(2, fall, [0.; 3])]],
        ),
        (
            r"player\hit\xr_ax\slam",
            vec![vec![sphere(255, fall, [0., 0., 100.])]],
        ),
        // Full Accel activation has its own V5 radial shockwave.
        (
            r"player\hit\xr_ax\burst",
            vec![vec![sphere(255, 250.0, [0.0, 100.0, 130.0])]],
        ),
        // crescent: Dedicated Full Burst / Spinning Burst giant crescent wave (matches `acaxe_1120_0` J9..J14 @ Z=+240cm + forward sweep)
        (
            r"player\hit\xr_ax\crescent",
            vec![vec![
                sphere(255, 270.0, [0.0, 95.0, 240.0]),
                capsule(255, 195.0, [0.0, 85.0, 110.0], [0.0, 85.0, 440.0]),
            ]],
        ),
    ];

    let mut out = Vec::with_capacity(specs.len());
    for (name, groups) in specs {
        out.push(Asset {
            name: name.to_owned(),
            kind: HTS_KIND,
            data: ShapeGroups::new(groups).encode()?,
        });
    }
    Ok(out)
}
