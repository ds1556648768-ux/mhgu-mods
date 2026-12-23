//! Runtime boundary for paths, archive selection, diagnostics and output.
#![forbid(unsafe_code)]

mod input;

use anyhow::{Context, Result, ensure};
use clap::{Parser, Subcommand};
use eldenring_motion_port::{Bank, Clip, Hunter, Profile, Retargeter};
use input::{Inputs, Resource};
use serde::Deserialize;
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;

#[derive(Parser)]
#[command(about = "Retarget humanoid HKX animations to a Switch hunter LMT v67")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// List skeletons, animation ITEMs, bindings and durations.
    List {
        #[command(flatten)]
        inputs: Inputs,
        #[arg(long)]
        bones: bool,
    },
    /// Bake the slots in a TOML plan and verify the LMT before writing it.
    Bake {
        #[command(flatten)]
        inputs: Inputs,
        /// Hunter body MOD or an ARC containing one MOD.
        #[arg(long)]
        body: PathBuf,
        #[arg(long)]
        config: PathBuf,
        #[arg(long)]
        output: PathBuf,
    },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Plan {
    #[serde(default)]
    profile: Profile,
    clips: Vec<Clip>,
}

fn list(inputs: Inputs, bones: bool) -> Result<()> {
    let files = inputs.load(&[])?;
    let resources = Resource::parse(&files)?;
    for r in resources {
        for skeleton in &r.container.skeletons {
            println!(
                "{}  skeleton={}  bones={}",
                r.name,
                skeleton.name,
                skeleton.bones.len()
            );
            if bones {
                for (i, name) in skeleton.bone_names.iter().enumerate() {
                    println!("  {i:3}  parent={:3}  {name}", skeleton.parents[i]);
                }
            }
        }
        for animation in &r.container.animations {
            let binding = r.binding(animation.item)?;
            println!(
                "{}  item={}  skeleton={}  frames={}  seconds={:.4}  root={}  blend={}",
                r.name,
                animation.item,
                binding.skeleton_name,
                animation.header.frame_count,
                animation.header.animation.duration,
                animation.extracted_motion.is_some(),
                binding.header.blend_hint
            );
        }
    }
    Ok(())
}

fn bake(plan: Plan, inputs: Inputs, hunter: &Hunter) -> Result<Vec<u8>> {
    ensure!(!plan.clips.is_empty(), "no clips in plan");
    let files = inputs.load(&plan.clips)?;
    let resources = Resource::parse(&files)?;
    let mut skeletons = resources.iter().flat_map(|r| &r.container.skeletons);
    let skeleton = skeletons.next().context("missing skeleton.hkx in inputs")?;
    ensure!(
        skeletons.next().is_none(),
        "provide one source skeleton per bank"
    );
    let rig = Retargeter::new(skeleton, hunter, &plan.profile)?;
    println!(
        "skeleton={}  units_per_source_unit={:.5}",
        skeleton.name,
        rig.scale()
    );
    let mut bank = Bank::new(&rig);
    for clip in &plan.clips {
        let (animation, binding) = input::select(&resources, clip)?;
        let sampler = animation.decode().with_context(|| clip.hkx.clone())?;
        for issue in sampler.invalid_components() {
            eprintln!("{}  neutral component {issue:?}", clip.hkx);
        }
        bank.add(clip, &sampler, binding).with_context(|| {
            format!("{} item {} -> slot {}", clip.hkx, animation.item, clip.slot)
        })?;
    }
    let (bytes, reports) = bank.finish()?;
    for r in reports {
        let name = r.hkx;
        println!(
            "slot={}  {name}  frames={}  constants={}/21  root={:.3?}  ankle_y={:.3}\n  max_error  root={:.5}  pelvis={:.5}  degrees={:.5}  wrist={:.5}  ankle={:.5}",
            r.slot,
            r.frames,
            r.constants,
            r.end_root.to_array(),
            r.lowest_ankle,
            r.max_root_error,
            r.max_pelvis_error,
            r.max_degrees,
            r.max_wrist_error,
            r.max_ankle_error,
        );
        if let Some(seam) = r.seam {
            println!(
                "  loop={}  loop_gap={:.5}  loop_degrees={:.5}",
                seam.restart, seam.max_position, seam.max_degrees
            );
        }
        for p in r.plants {
            println!(
                "  {:?} foot {}..={}  max_distance  before={:.4}  decoded={:.4}",
                p.plant.foot, p.plant.start, p.plant.end, p.before, p.decoded
            );
        }
    }
    Ok(bytes)
}

fn main() -> Result<()> {
    match Cli::parse().command {
        Command::List { inputs, bones } => list(inputs, bones),
        Command::Bake {
            inputs,
            body,
            config,
            output,
        } => {
            inputs.check_output(&body, &config, &output)?;
            let config_text =
                fs::read_to_string(&config).with_context(|| config.display().to_string())?;
            let plan =
                toml::from_str(&config_text).with_context(|| config.display().to_string())?;
            let hunter = input::body(&body).with_context(|| body.display().to_string())?;
            let bytes = bake(plan, inputs, &hunter)?;
            let parent = output
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or(Path::new("."));
            fs::create_dir_all(parent)?;
            let mut tmp = NamedTempFile::new_in(parent)?;
            tmp.write_all(&bytes)?;
            tmp.persist(&output)
                .with_context(|| output.display().to_string())?;
            println!("{}  {} bytes", output.display(), bytes.len());
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn documented_plan_and_cli_arguments() {
        let example = include_str!("../example.toml");
        let plan: Plan = toml::from_str(example).unwrap();
        assert_eq!(plan.clips.len(), 3);
        assert!(plan.clips[0].ground && plan.clips[0].yaw);
        assert_eq!(plan.clips[1].loop_frame, Some(0));
        assert_eq!(plan.clips[2].loop_frame, None);
        assert!(toml::from_str::<Plan>(&example.replace("loop_frame", "loop_frames")).is_err());
        assert!(Cli::try_parse_from(["port", "list"]).is_err());
        assert!(Cli::try_parse_from(["port", "list", "--bdt", "data.bdt"]).is_err());
        assert!(Cli::try_parse_from(["port", "list", "--offset", "42"]).is_err());
        Cli::try_parse_from([
            "port", "list", "--bdt", "data.bdt", "--offset", "0", "--offset", "1",
        ])
        .unwrap();
    }

    #[test]
    fn output_must_not_overwrite_any_input() {
        let dir = tempfile::tempdir().unwrap();
        let paths = ["first.hkx", "body.mod", "clips.toml", "data.bdt", "out.lmt"]
            .map(|name| dir.path().join(name));
        for file in &paths {
            fs::write(file, b"input").unwrap();
        }
        let [hkx, body, config, bdt, output] = &paths;
        let Cli {
            command: Command::List { inputs, .. },
        } = Cli::try_parse_from([
            "port",
            "list",
            hkx.to_str().unwrap(),
            "--bdt",
            bdt.to_str().unwrap(),
            "--offset",
            "123",
        ])
        .unwrap()
        else {
            unreachable!()
        };
        inputs.check_output(body, config, output).unwrap();
        for path in &paths[..4] {
            assert!(inputs.check_output(body, config, path).is_err());
        }
    }
}
