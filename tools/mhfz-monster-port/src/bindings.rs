//! SDK bindings for the resources actually present in the output ARC.
use anyhow::{Result, bail, ensure};
use mhgu_resource::arc::{self, Asset};
use std::{collections::BTreeSet, fmt::Write};

pub(super) const AREA_TABLES: &[(&str, u32, &str)] = &[
    ("area_link", 0x4bf84f6f, "AreaLink"),
    ("area_eat", 0x56d892d0, "AreaEat"),
    ("map_info", 0x197e4d7a, "MapInfo"),
    ("area_select", 0x15e98d21, "AreaSelect"),
    ("area_patrol", 0x0947f3c8, "AreaPatrol"),
];

pub(super) fn encode(
    target: u8,
    target_variant: u8,
    assets: &[Asset],
    bindings: &[super::behavior::Binding],
) -> Result<String> {
    let mut text = format!(
        "use mhgu_sdk::monster::species::{{Resource, ResourceSlot}};\npub const SPECIES: mhgu_sdk::monster::MonsterKind = mhgu_sdk::monster::MonsterKind::large({target}, {target_variant}).unwrap();\npub const RESOURCES: &[Resource] = &[\n"
    );
    let mut seen = BTreeSet::new();
    for asset in assets {
        if asset.name.starts_with(r"effect\") && asset.kind != 0x5a525c16 {
            continue;
        }
        let slot = match asset.kind {
            arc::MODEL if asset.name.ends_with("_tail") => "TailModel",
            arc::MODEL => "Model",
            arc::MOTION if asset.name.starts_with(r"enemy\em_option\mot\") => "OptionalMotion",
            arc::MOTION => "Motion0",
            0x70bb64ba => "Attack",
            0x5653c1b0 => "HitSize",
            0x5a525c16 => "EffectUnique",
            0x1ac7b52d => "Body",
            0x59d9c3da => "BaseParameters",
            0x48e8ac29 => "Tuning",
            0x1bbc291e => "Parts",
            0x33a84e14 => {
                let index = (0..5)
                    .find(|i| {
                        asset.name
                            == format!(r"enemy\hagi\hagi_s{i}_em{target:03}_{target_variant:02}")
                    })
                    .ok_or_else(|| anyhow::anyhow!("unknown carve path {}", asset.name))?;
                ["Carve0", "Carve1", "Carve2", "Carve3", "Carve4"][index]
            }
            arc::COMMAND => "Commands",
            arc::TEXTURE | arc::MATERIAL => continue,
            kind => match AREA_TABLES.iter().find(|entry| entry.1 == kind) {
                Some(entry) => entry.2,
                None => bail!("no SDK slot mapping for {kind:08x} {}", asset.name),
            },
        };
        ensure!(seen.insert(slot), "duplicate resource for {slot}");
        writeln!(
            text,
            "    Resource {{ slot: ResourceSlot::{slot}, path: c{:?} }},",
            asset.name
        )?;
    }
    text.push_str("];\n");
    if !bindings.is_empty() {
        let motions: Vec<_> = bindings.iter().map(|b| b.motion).collect();
        writeln!(
            text,
            "pub fn handoff(action: mhgu_sdk::monster::ActionId) -> Option<u32> {{ match (action.group, action.slot) {{"
        )?;
        for (index, b) in bindings.iter().enumerate().filter(|(_, b)| b.handoff != 0) {
            writeln!(
                text,
                "    ({}, {}) => Some({}),",
                super::behavior::ACTION_GROUP,
                usize::from(super::behavior::FIRST_SLOT) + index,
                b.handoff
            )?;
        }
        text.push_str("    _ => None,\n} }\n");
        let mut runtime = bindings
            .iter()
            .enumerate()
            .filter_map(|(index, binding)| {
                binding
                    .source
                    .map(|id| (usize::from(super::behavior::FIRST_SLOT) + index, id))
            })
            .peekable();
        if runtime.peek().is_some() {
            writeln!(
                text,
                "pub fn source_action(action: mhgu_sdk::monster::ActionId) -> Option<(u8,u8)> {{ match (action.group, action.slot) {{"
            )?;
            for (slot, id) in runtime {
                writeln!(
                    text,
                    "    ({}, {slot}) => Some({id:?}),",
                    super::behavior::ACTION_GROUP
                )?;
            }
            text.push_str(
                "    _ => None,
} }
",
            );
        }
        writeln!(text, "const MOTIONS: &[(u16,u32,u8,u8)] = &{motions:?};")?;
        writeln!(
            text,
            "pub fn motion(action: mhgu_sdk::monster::ActionId) -> Option<(u16,u32,u8,u8)> {{\n    if action.group != {} {{ return None; }}\n    MOTIONS.get(usize::from(action.slot.checked_sub({})?)).copied()\n}}",
            super::behavior::ACTION_GROUP,
            super::behavior::FIRST_SLOT
        )?;
    }
    Ok(text)
}
