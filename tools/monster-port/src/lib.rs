//! Host-side GU monster identities, named entities and ARC bindings.
//! Source locations and native behavior are supplied by the series converter.
pub mod carve;
pub mod gathering;
use anyhow::{Context, Result, bail, ensure};
use mhgu_resource::arc::{self, Asset};
use serde::{Deserialize, de::DeserializeOwned};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write,
    fs,
    path::Path,
};

/// The GU resource name always uses a numeric variant.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Ord, PartialOrd)]
pub struct Target {
    #[serde(rename = "target")]
    pub base: u8,
    #[serde(default, rename = "target_variant")]
    pub variant: u8,
}

/// GU base HP before quest multipliers. An omitted combat section preserves source HP.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HealthOverride {
    pub base_hp: std::num::NonZeroU32,
}

/// A series can supply its own combat selector, e.g. when tables are rank-indexed.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entity<C = HealthOverride> {
    /// Opaque source identifier. Only the series adapter knows its syntax.
    #[serde(deserialize_with = "nonempty")]
    pub source: String,
    #[serde(flatten)]
    pub target: Target,
    pub combat: Option<C>,
}

fn nonempty<'de, D: serde::Deserializer<'de>>(de: D) -> Result<String, D::Error> {
    let value = String::deserialize(de)?;
    if value.trim().is_empty() {
        return Err(serde::de::Error::custom("source cannot be empty"));
    }
    Ok(value)
}

impl Target {
    pub fn tag(self) -> String {
        format!("em{:03}_{:02}", self.base, self.variant)
    }
}

/// The top-level entity comes first. Stable role order must match the quest packager.
pub fn load<C: DeserializeOwned>(file: &Path) -> Result<Vec<(String, Entity<C>)>> {
    parse(&fs::read_to_string(file)?).with_context(|| {
        format!(
            "parse {} (see docs/porting/resource-migration.md)",
            file.display()
        )
    })
}

fn parse<C: DeserializeOwned>(source: &str) -> Result<Vec<(String, Entity<C>)>> {
    let mut root: toml::Table = toml::from_str(source)?;
    let others = root
        .remove("entities")
        .map(toml::Value::try_into)
        .transpose()?
        .unwrap_or_else(BTreeMap::<String, toml::Value>::new);
    let mut seen = BTreeSet::new();
    let mut entities = Vec::new();
    for (name, row) in std::iter::once(("body".to_owned(), toml::Value::Table(root))).chain(others)
    {
        ensure!(
            name.starts_with(|c: char| c.is_ascii_lowercase())
                && name
                    .bytes()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_')
                && (entities.is_empty() || name != "body"),
            "invalid or reserved entity name {name}"
        );
        let config: Entity<C> = row.try_into().with_context(|| format!("entity {name}"))?;
        let id = config.target;
        ensure!(
            id.base > 0 && id.variant <= 15 && seen.insert(id),
            "invalid or duplicate target {}",
            id.tag()
        );
        entities.push((name, config));
    }
    Ok(entities)
}

const AREA_TABLES: &[(&str, u32, &str)] = &[
    ("area_link", 0x4bf84f6f, "AreaLink"),
    ("area_eat", 0x56d892d0, "AreaEat"),
    ("map_info", 0x197e4d7a, "MapInfo"),
    ("area_select", 0x15e98d21, "AreaSelect"),
    ("area_patrol", 0x0947f3c8, "AreaPatrol"),
];

/// 4BEFC binds slots 40..44 as a set. An empty species route allows the stage patrol fallback.
pub fn empty_area_tables(romfs: &Path, target: Target) -> Result<Vec<Asset>> {
    let source = fs::read(romfs.join("nativeNX/arc/enemy/em013_00.arc"))?;
    let entries = arc::entries(&source)?;
    AREA_TABLES
        .iter()
        .map(|&(dir, kind, _)| {
            let path = format!(r"enemy\{dir}\em013_00");
            let template = entries
                .iter()
                .find(|e| e.name == path && e.kind == kind)
                .with_context(|| format!("missing GU area template {path}"))?;
            Ok(Asset {
                name: format!(r"enemy\{dir}\{}", target.tag()),
                kind,
                data: template.unpack()?,
            })
        })
        .collect()
}

/// Generate exactly the slots present in this actor's ARC.
pub fn resources(id: Target, assets: &[Asset], suffix: &str) -> Result<String> {
    let tag = id.tag();
    let mut text = format!(
        "pub const SPECIES{suffix}: mhgu_sdk::monster::MonsterKind = mhgu_sdk::monster::MonsterKind::large({}, {}).unwrap();\npub const RESOURCES{suffix}: &[Resource] = &[\n",
        id.base, id.variant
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
            arc::MOTION => {
                let leaf = asset.name.rsplit('\\').next().unwrap();
                if let Some(bank) = leaf.strip_prefix(&format!("{tag}_")) {
                    let index: usize = bank.parse().context("invalid motion bank")?;
                    *[
                        "Motion0", "Motion1", "Motion2", "Motion3", "Motion4", "Motion5", "Motion6",
                    ]
                    .get(index)
                    .context("missing GU motion slot")?
                } else {
                    "Motion0"
                }
            }
            0x10eb_e843 => "SoundCall",
            0x1bcc_4966 => "SoundBank",
            0x15d7_82fb | 0x79c4_7b59 | 0x51fc_779f => continue,
            0x1ac7_b52d if asset.name.ends_with("_cambodydata") => "CameraBody",
            0x70bb64ba => "Attack",
            0x5653c1b0 => "HitSize",
            0x5a525c16 => "EffectUnique",
            0x1ac7b52d => "Body",
            0x59d9c3da => "BaseParameters",
            0x48e8ac29 => "Tuning",
            arc::PARTS => "Parts",
            0x33a84e14 => {
                let index = (0..5)
                    .find(|i| asset.name == format!(r"enemy\hagi\hagi_s{i}_{tag}"))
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
    let area_count = AREA_TABLES.iter().filter(|e| seen.contains(e.2)).count();
    ensure!(
        area_count == 0 || area_count == AREA_TABLES.len(),
        "incomplete GU area tables"
    );
    Ok(text)
}

pub fn encode_arc(assets: &[Asset]) -> Result<Vec<u8>> {
    let bytes = arc::encode(assets)?;
    let entries = arc::entries(&bytes)?;
    ensure!(entries.len() == assets.len(), "ARC member count mismatch");
    let mut keys = BTreeSet::new();
    for (entry, asset) in entries.iter().zip(assets) {
        ensure!(
            keys.insert((entry.name, entry.kind)),
            "duplicate ARC member {}",
            entry.name
        );
        ensure!(
            entry.name == asset.name && entry.kind == asset.kind && entry.unpack()? == asset.data,
            "ARC round trip failed for {}",
            asset.name
        );
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> Result<Vec<(String, Entity)>> {
        parse(text)
    }

    #[test]
    fn single_and_named_entities_use_the_same_schema() {
        let mut cfg = String::from("source='em001'\ntarget=90\n");
        let primary = &read(&cfg).unwrap()[0].1;
        assert_eq!(primary.source, "em001");
        assert!(read("source='  '\ntarget=90").is_err());
        assert!(read("source=1\ntarget=90").is_err());
        assert_eq!(
            primary.target,
            Target {
                base: 90,
                variant: 0
            }
        );
        assert_eq!(primary.target.tag(), "em090_00");
        cfg.push_str("[entities.wing]\nsource='em002'\ntarget=90\ntarget_variant=1\n[entities.core]\nsource='another/game/id:3'\ntarget=91");
        let entries = read(&cfg).unwrap();
        assert_eq!(
            entries.iter().map(|e| e.0.as_str()).collect::<Vec<_>>(),
            ["body", "core", "wing"]
        );
        assert_eq!(entries[1].1.source, "another/game/id:3");
        assert_eq!(entries[2].1.target.tag(), "em090_01");
        for extra in [
            "[entities.body]\nsource='em001'\ntarget=92",
            "[entities.B]\nsource='em002'\ntarget=92",
            "[entities.leg]\nsource='em004'\ntarget=90",
            "[entities.a]\nsource='em001'\ntarget=2\ntarget_variant=16",
            "typo=1",
        ] {
            assert!(read(&format!("{cfg}\n{extra}")).is_err(), "{extra}");
        }
    }

    #[test]
    fn rejects_obsolete_fields_even_without_named_entities() {
        let base = "source='em024'\ntarget=90";
        for obsolete in [
            "arc='data/em024.arc'",
            "icon_tile=[2,10]",
            "source_variant='b'",
            "[companion]\nsource='em083'\ntarget=91",
            "[entities.tail]\nsource='em083'\ntarget=91\nrelative_root=200",
        ] {
            assert!(read(&format!("{base}\n{obsolete}")).is_err(), "{obsolete}");
        }
    }

    #[test]
    fn health_override_is_optional_and_actor_local() {
        let cfg = "source='a'\ntarget=90\n[entities.rear]\nsource='b'\ntarget=91";
        let actors = read(&format!("{cfg}\n[entities.rear.combat]\nbase_hp=10000")).unwrap();
        assert!(actors[0].1.combat.is_none());
        assert_eq!(actors[1].1.combat.as_ref().unwrap().base_hp.get(), 10000);
        for invalid in [
            "base_hp=0",
            "base_hp=-1",
            "base_hp=100\nrank=7",
            "hp_rank=49",
        ] {
            assert!(read(&format!("{cfg}\n[combat]\n{invalid}")).is_err());
        }
    }

    #[test]
    fn each_slot_is_unique_and_ignores_non_actor_models() {
        let id = Target {
            base: 90,
            variant: 0,
        };
        let make = |name: &str, kind| Asset {
            name: name.to_owned(),
            kind,
            data: vec![1, 2, 3],
        };
        let model = r"enemy\em090_00\mod\em090_00";
        let mut assets = vec![
            make(model, arc::MODEL),
            make(model, arc::MATERIAL),
            make(r"effect\model", arc::MODEL),
            make(r"enemy\em090_00\mot\em090_00_3", arc::MOTION),
        ];
        let text = resources(id, &assets, "").unwrap();
        assert!(text.contains("ResourceSlot::Motion3") && !text.contains("Motion0"));
        assert!(encode_arc(&assets).is_ok());
        assets.push(make("other", arc::MODEL));
        assert!(resources(id, &assets, "").is_err());
        assets.push(make(model, arc::MODEL));
        assert!(encode_arc(&assets).is_err());
        assert!(resources(id, &[make("one", AREA_TABLES[0].1)], "").is_err());
    }
}
