//! Inspect the resource names and identifiers used in conversion plans.
use anyhow::Result;
use eldenring_resource::{
    flver::Flver,
    fxr::Fxr,
    matbin::Matbin,
    param::Param,
    sound::{Bank, EventInfo, Wem},
    tpf::{Dds, Tpf},
};

fn dds(name: &str, bytes: &[u8], sample: bool) -> Result<()> {
    let d = Dds::parse(bytes)?;
    let h = &d.header;
    println!(
        "{name}  {}x{}  mips={}  fourcc={}  dxgi={:?}",
        h.width,
        h.height,
        h.mip_count,
        String::from_utf8_lossy(&h.fourcc),
        d.dx10.as_ref().map(|d| d.format)
    );
    if sample {
        d.rgba8()?;
    }
    Ok(())
}

pub fn inspect(name: &str, data: &[u8], sample: bool) -> Result<bool> {
    match data.get(..4) {
        Some(b"FLVE") => {
            let f = Flver::parse(data)?;
            println!(
                "{name}  FLVER  meshes={}  materials={}  nodes={}  dummies={}",
                f.meshes.len(),
                f.materials.len(),
                f.nodes.len(),
                f.dummies.len()
            );
            for (i, m) in f.materials.iter().enumerate() {
                let meshes = f
                    .meshes
                    .iter()
                    .enumerate()
                    .filter(|(_, m)| m.material as usize == i)
                    .map(|(j, _)| j)
                    .collect::<Vec<_>>();
                println!(
                    "  {i} {}  {}  meshes={meshes:?}",
                    f.name(m.name_offset)?,
                    f.name(m.definition_offset)?
                );
                for t in f.material_textures(m)? {
                    let path = f.name(t.path_offset)?;
                    if !path.is_empty() {
                        println!("    {}  {path}", f.name(t.sampler_offset)?)
                    }
                }
            }
            if sample {
                f.world_matrices()?;
                for (i, n) in f.nodes.iter().enumerate() {
                    println!(
                        "  node {i}  {}  parent={}",
                        f.name(n.name_offset)?,
                        n.parent
                    );
                }
                for m in &f.materials {
                    f.gx(m)?;
                }
                for (i, m) in f.meshes.iter().enumerate() {
                    let n = f.vertices(m)?.len();
                    let mut triangles = 0;
                    for face in f.face_sets(m)?.into_iter().filter(|f| f.is_primary()) {
                        triangles += f.triangles(face, n)?.len();
                    }
                    println!("  mesh {i}  vertices={n}  triangles={triangles}");
                }
                for d in f.dummies {
                    println!(
                        "  dummy {}  parent={}  attach={}  use_attach={}",
                        d.id, d.parent, d.attach, d.use_attach
                    )
                }
            }
        }
        Some(b"MAB\0") => {
            let m = Matbin::parse(data)?;
            println!("{name}  MATBIN  shader={}  source={}", m.shader, m.source);
            for s in m.samplers {
                println!("  {}  {}", s.name, s.path)
            }
            for p in m.params {
                println!(
                    "  {}  type={}  {:?}  bytes={}",
                    p.name,
                    p.record.kind,
                    p.value,
                    p.raw.len()
                )
            }
        }
        Some(b"TPF\0") => {
            let t = Tpf::parse(data)?;
            println!("{name}  TPF  textures={}", t.textures.len());
            for t in t.textures {
                dds(&t.name, t.data, sample)?
            }
        }
        Some(b"DDS ") => dds(name, data, sample)?,
        Some(b"FXR\0") => {
            let f = Fxr::parse(data)?;
            println!(
                "{name}  FXR  id={}  configs={}  nodes={}",
                f.header.id,
                f.configs.len(),
                f.nodes.len()
            );
            for (i, c) in f.configs.iter().enumerate() {
                let actions = f.config_actions(c)?;
                println!(
                    "  config {i}  actions={:?}",
                    actions.iter().map(|a| a.kind).collect::<Vec<_>>()
                );
                for action in actions.iter().filter(|a| matches!(a.kind, 600 | 603)) {
                    let (props, _) = f.action_properties(action)?;
                    if let Some(p) = props.first() {
                        println!(
                            "    renderer={}  texture={}",
                            action.kind,
                            f.curve(&p.value)?.sample(0.)[0]
                        );
                    }
                }
            }
        }
        Some(b"AEI\0") => {
            let info = EventInfo::parse(data)?;
            println!("{name}  AEI  events={}", info.events.len());
            for e in info.events {
                let settings = e
                    .settings
                    .iter()
                    .map(|p| format!("{}={}", p.name, p.value))
                    .collect::<Vec<_>>();
                println!("  event {:#010x}  {}", e.record.id, settings.join(" "));
            }
        }
        Some(b"BKHD") => {
            let b = Bank::parse(data)?;
            println!(
                "{name}  BNK  id={}  media={}  objects={}",
                b.header.id,
                b.media.len(),
                b.objects.len()
            );
            for m in &b.media {
                println!("  media={}  bytes={}", m.id, m.size)
            }
        }
        Some(b"RIFF") => {
            let w = Wem::parse(data)?;
            println!(
                "{name}  WEM  codec={:#x}  channels={}  rate={}",
                w.format.codec, w.format.channels, w.format.rate
            );
            if sample {
                println!("  samples={}", w.mono()?.len())
            }
        }
        _ if name.to_ascii_lowercase().ends_with(".param") => {
            let p = Param::parse(data)?;
            println!(
                "{name}  {} v{}  rows={}",
                p.kind,
                p.header.data_version,
                p.rows.len()
            );
            if sample {
                for row in &p.rows {
                    println!("  id={}  bytes={}", row.record.id, row.data.len())
                }
            }
        }
        _ => return Ok(false),
    }
    Ok(true)
}
