//! Frontier action bindings following the GU resource declarations.
use anyhow::Result;
use mhgu_resource::arc::Asset;
use std::fmt::Write;

pub(super) fn encode(
    target: monster_port::Target,
    assets: &[Asset],
    bindings: &[super::behavior::Binding],
) -> Result<String> {
    let mut text = String::from("use mhgu_sdk::monster::species::{Resource, ResourceSlot};\n");
    text.push_str(&monster_port::resources(target, assets, "")?);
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
