//! Plan D HUD. The plugin's gauge::artwork selects 160×64 cells from this sheet.
use anyhow::{Result, ensure};
use mhgu_resource::{
    arc::{self, Asset},
    tex,
};
use std::{fs, path::Path};

const WIDTH: u32 = 1280;
const HEIGHT: u32 = 1024;
const DEFAULT_ATLAS: &[u8; (WIDTH * HEIGHT * 4) as usize] =
    include_bytes!("../hud_plan_d_atlas.rgba");

pub fn build(root: &Path) -> Result<Asset> {
    let path = root.join("hud_plan_d_atlas.rgba");
    let custom = path.is_file().then(|| fs::read(&path)).transpose()?;
    let rgba = custom.as_deref().unwrap_or(DEFAULT_ATLAS);
    ensure!(
        rgba.len() == DEFAULT_ATLAS.len(),
        "expected a {WIDTH}x{HEIGHT} RGBA8 HUD atlas at {}",
        path.display()
    );
    Ok(Asset {
        name: r"GUI\xr_ax\gauge".to_owned(),
        kind: arc::TEXTURE,
        data: tex::rgba8_unmipped(WIDTH, HEIGHT, rgba)?,
    })
}
