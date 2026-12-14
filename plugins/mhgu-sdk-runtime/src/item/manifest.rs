//! Convention-directory JSON manifest parser for append-only custom items
//! (`app:/nativeNX/table/item/**/*.json`).

use alloc::{ffi::CString, format, string::String, vec::Vec};
use mhgu_sdk::item::{ItemRowData, LANGUAGE_SLOTS, is_valid_custom_item_id};
use serde::Deserialize;

/// Nine-language text table matching GU's language byte (`0..=8`:
/// `jpn, eng, fre, spa, ger, ita, kor, chT, chS`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalizedItemText {
    pub slots: [Option<CString>; LANGUAGE_SLOTS],
}

impl LocalizedItemText {
    pub fn pick(&self, lang: usize) -> Option<&core::ffi::CStr> {
        self.slots
            .get(lang)
            .and_then(|s| s.as_deref())
            .or_else(|| self.slots[1].as_deref())
            .or_else(|| self.slots.iter().find_map(|s| s.as_deref()))
    }
}

#[derive(Deserialize)]
#[serde(untagged)]
enum JsonText {
    Single(String),
    Map(JsonLangMap),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct JsonLangMap {
    #[serde(default)]
    jpn: Option<String>,
    #[serde(default)]
    eng: Option<String>,
    #[serde(default)]
    fre: Option<String>,
    #[serde(default)]
    spa: Option<String>,
    #[serde(default)]
    ger: Option<String>,
    #[serde(default)]
    ita: Option<String>,
    #[serde(default)]
    kor: Option<String>,
    #[serde(default, rename = "chT")]
    cht: Option<String>,
    #[serde(default, rename = "chS")]
    chs: Option<String>,
}

fn parse_cstr(s: &str, field: &str) -> Result<CString, String> {
    if s.is_empty() {
        return Err(format!("{field} must not be empty"));
    }
    CString::new(s).map_err(|_| format!("{field} contains interior NUL byte"))
}

fn parse_text(raw: JsonText, field: &str) -> Result<LocalizedItemText, String> {
    let mut slots: [Option<CString>; LANGUAGE_SLOTS] = Default::default();
    match raw {
        JsonText::Single(s) => {
            let c = parse_cstr(&s, field)?;
            for slot in &mut slots {
                *slot = Some(c.clone());
            }
        }
        JsonText::Map(m) => {
            let pairs = [
                (0, m.jpn),
                (1, m.eng),
                (2, m.fre),
                (3, m.spa),
                (4, m.ger),
                (5, m.ita),
                (6, m.kor),
                (7, m.cht),
                (8, m.chs),
            ];
            let mut any = false;
            for (idx, val) in pairs {
                if let Some(s) = val {
                    slots[idx] = Some(parse_cstr(&s, field)?);
                    any = true;
                }
            }
            if !any {
                return Err(format!("{field} map must provide at least one language"));
            }
        }
    }
    Ok(LocalizedItemText { slots })
}

fn default_rarity() -> u8 {
    1
}
fn default_max_carry() -> u8 {
    99
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct JsonItemEntry {
    id: u16,
    name: JsonText,
    description: JsonText,
    #[serde(default = "default_rarity")]
    rarity: u8,
    #[serde(default = "default_max_carry")]
    max_carry: u8,
    #[serde(default)]
    sort_id: Option<u16>,
    #[serde(default)]
    sell_price: u32,
    #[serde(default)]
    buy_price: Option<u32>,
    #[serde(default)]
    icon_type: u8,
    #[serde(default)]
    icon_color: u8,
    #[serde(default)]
    item_type: u8,
    #[serde(default)]
    se_type: u8,
    #[serde(default)]
    category_value: u8,
    #[serde(default)]
    category_types: [u16; 8],
    #[serde(default)]
    account: bool,
    #[serde(default)]
    supply: bool,
    #[serde(default)]
    eatable: bool,
    #[serde(default)]
    show_window: bool,
    #[serde(default)]
    appraise: bool,
    #[serde(default)]
    chougou: bool,
    #[serde(default)]
    infinity: bool,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum JsonItemFile {
    Array(Vec<JsonItemEntry>),
    Object(JsonItemObject),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct JsonItemObject {
    items: Vec<JsonItemEntry>,
}

/// Validated custom item parsed from a JSON manifest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedItem {
    pub data: ItemRowData,
    pub name: LocalizedItemText,
    pub description: LocalizedItemText,
}

/// Parse one JSON item manifest (`[...]` or `{ "items": [...] }`).
pub fn parse_manifest_bytes(bytes: &[u8]) -> Result<Vec<ParsedItem>, String> {
    let text = core::str::from_utf8(bytes).map_err(|_| String::from("invalid UTF-8"))?;
    let file: JsonItemFile =
        serde_json::from_str(text).map_err(|e| format!("JSON parse error: {e}"))?;
    let entries = match file {
        JsonItemFile::Array(list) => list,
        JsonItemFile::Object(obj) => obj.items,
    };
    let mut out = Vec::with_capacity(entries.len());
    for raw in entries {
        if !is_valid_custom_item_id(raw.id) {
            return Err(format!(
                "invalid or protected item id {} (must be 2991..=65534)",
                raw.id
            ));
        }
        if raw.max_carry == 0 || raw.max_carry > 99 {
            return Err(format!(
                "item {} has invalid max_carry {} (must be 1..=99)",
                raw.id, raw.max_carry
            ));
        }
        let name = parse_text(raw.name, "name")?;
        let description = parse_text(raw.description, "description")?;
        let data = ItemRowData {
            id: raw.id,
            sort_id: raw.sort_id.unwrap_or(raw.id),
            sell_price: raw.sell_price,
            buy_price: raw.buy_price.unwrap_or_else(|| raw.sell_price.saturating_mul(10)),
            category_types: raw.category_types,
            item_type: raw.item_type,
            rarity: raw.rarity,
            max_carry: raw.max_carry,
            icon_type: raw.icon_type,
            icon_color: raw.icon_color,
            se_type: raw.se_type,
            category_value: raw.category_value,
            account: raw.account,
            supply: raw.supply,
            eatable: raw.eatable,
            show_window: raw.show_window,
            appraise: raw.appraise,
            chougou: raw.chougou,
            infinity: raw.infinity,
            _pad: [0; 2],
        };
        out.push(ParsedItem {
            data,
            name,
            description,
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_array_and_object_manifests() {
        let json = r#"{
            "items": [
                {
                    "id": 3001,
                    "name": { "eng": "Howling Cortex", "chS": "极吼重壳" },
                    "description": "Hard thunder-charged shell.",
                    "rarity": 9,
                    "sell_price": 4200,
                    "icon_type": 12,
                    "icon_color": 4
                }
            ]
        }"#
        .as_bytes();
        let items = parse_manifest_bytes(json).expect("valid manifest");
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].data.id, 3001);
        assert_eq!(items[0].data.sort_id, 3001);
        assert_eq!(items[0].data.max_carry, 99);
        assert_eq!(items[0].data.buy_price, 42000);
        assert_eq!(items[0].name.pick(8).unwrap().to_str().unwrap(), "极吼重壳");
        assert_eq!(items[0].name.pick(0).unwrap().to_str().unwrap(), "Howling Cortex");
    }

    #[test]
    fn rejects_protected_retail_id_and_unknown_fields() {
        let retail = br#"[{"id": 2990, "name": "Bad", "description": "Bad"}]"#;
        assert!(parse_manifest_bytes(retail).is_err());

        let unknown = br#"[{"id": 3001, "name": "Ok", "description": "Ok", "bogus": 1}]"#;
        assert!(parse_manifest_bytes(unknown).is_err());

        let bad_carry = br#"[{"id": 3001, "name": "Ok", "description": "Ok", "max_carry": 100}]"#;
        assert!(parse_manifest_bytes(bad_carry).is_err());
    }

    #[test]
    fn parses_all_example_item_manifests() {
        extern crate std;
        use std::collections::BTreeSet;
        use std::path::Path;

        fn collect_json(dir: &Path, root: &Path, out: &mut Vec<(String, Vec<u8>)>) {
            let mut entries: Vec<_> = std::fs::read_dir(dir)
                .expect("read examples/item")
                .map(|e| e.expect("dir entry").path())
                .collect();
            entries.sort();
            for path in entries {
                if path.is_dir() {
                    collect_json(&path, root, out);
                } else if path.extension().is_some_and(|e| e == "json") {
                    let rel = path
                        .strip_prefix(root)
                        .expect("strip prefix")
                        .to_string_lossy()
                        .replace('\\', "/");
                    let bytes = std::fs::read(&path).expect("read example item json");
                    out.push((rel, bytes));
                }
            }
        }

        let examples_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/item");
        let mut files = Vec::new();
        collect_json(&examples_root, &examples_root, &mut files);
        assert!(
            files.len() >= 2,
            "expected >= 2 example item JSONs, got {}",
            files.len()
        );

        let mut seen_ids = BTreeSet::new();
        for (rel, bytes) in &files {
            let items = parse_manifest_bytes(bytes)
                .unwrap_or_else(|e| panic!("failed parsing example item manifest {rel}: {e}"));
            assert!(
                !items.is_empty(),
                "example item manifest {rel} must not be empty"
            );
            for item in items {
                assert!(
                    seen_ids.insert(item.data.id),
                    "duplicate example item id {} in {rel}",
                    item.data.id
                );
                assert!(item.name.pick(1).is_some());
                assert!(item.description.pick(1).is_some());
            }
        }
        assert!(seen_ids.contains(&3001));
        assert!(seen_ids.contains(&3100));
        assert!(seen_ids.contains(&5001));
    }
}
