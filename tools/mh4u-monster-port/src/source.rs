//! Resolve each resource independently. Subspecies may share only some motion
//! banks, use the parent's command table and retain their own combat data.
use anyhow::{Context, Result, ensure};
use mh4u_resource::arc::{self, Asset};
use std::collections::BTreeMap;

/// 4U gives each subspecies its own archive ID.
pub fn species(stem: &str) -> Result<u8> {
    let digits = stem.strip_prefix("em").context("expected MH4U emNNN")?;
    ensure!(
        digits.len() == 3 && digits.bytes().all(|c| c.is_ascii_digit()),
        "invalid MH4U archive stem {stem}"
    );
    Ok(digits.parse()?)
}

pub struct ResolvedAssets<'a> {
    pub species: u8,
    pub model: &'a Asset,
    pub material: &'a Asset,
    pub sound_request: &'a Asset,
    pub commands: &'a Asset,
    pub motions: BTreeMap<u8, &'a Asset>,
}

fn select<'a>(
    assets: &'a [Asset],
    kind: u32,
    preferred: &str,
    matches: impl Fn(&str) -> bool,
) -> Result<&'a Asset> {
    let mut candidates = assets.iter().filter(|a| a.kind == kind && matches(&a.name));
    let mut own = candidates.clone().filter(|a| a.name == preferred);
    if let Some(exact) = own.next() {
        ensure!(own.next().is_none(), "duplicate resource {preferred}");
        return Ok(exact);
    }
    let asset = candidates
        .next()
        .with_context(|| format!("missing {preferred} or shared resource"))?;
    ensure!(
        candidates.next().is_none(),
        "ambiguous shared resource for {preferred}"
    );
    Ok(asset)
}

/// The standalone extractor needs only the command table and animation banks.
pub fn actions(assets: &[Asset], id: u8) -> Result<(&Asset, BTreeMap<u8, &Asset>)> {
    let tag = format!("em{id:03}");
    let commands = select(
        assets,
        arc::ENEMY_CMD,
        &format!(r"enemy\{tag}\data\{tag}_cmd"),
        |name| name.starts_with("enemy\\") && name.ends_with("_cmd"),
    )?;
    let mut motions = BTreeMap::new();
    for asset in assets
        .iter()
        .filter(|a| a.kind == arc::MOTION_LIST && a.name.starts_with("enemy\\"))
    {
        let (stem, suffix) = asset
            .name
            .rsplit_once('_')
            .context("missing motion bank suffix")?;
        let bank = suffix
            .parse::<u8>()
            .with_context(|| format!("invalid LMT bank {}", asset.name))?;
        ensure!(bank <= 6, "no GU motion slot for {}", asset.name);
        ensure!(
            asset.data.starts_with(b"LMT\0C\0"),
            "expected LMT v67: {}",
            asset.name
        );
        let own = stem.ends_with(&format!("\\{tag}"));
        if let Some(prev) = motions.insert(bank, asset) {
            let prev_own = prev.name.ends_with(&format!("\\{tag}_{bank}"));
            ensure!(own != prev_own, "ambiguous motion bank {bank} for {tag}");
            if prev_own {
                motions.insert(bank, prev);
            }
        }
    }

    Ok((commands, motions))
}

impl<'a> ResolvedAssets<'a> {
    pub fn resolve(assets: &'a [Asset], id: u8) -> Result<Self> {
        let tag = format!("em{id:03}");
        let model = select(
            assets,
            arc::MODEL,
            &format!(r"enemy\{tag}\mod\{tag}"),
            |name| {
                name.starts_with("enemy\\")
                    && name.rsplit_once("\\mod\\").is_some_and(|(_, leaf)| {
                        leaf.strip_prefix("em")
                            .is_some_and(|s| s.len() == 3 && s.bytes().all(|c| c.is_ascii_digit()))
                    })
            },
        )?;
        let material = arc::find_asset(assets, &model.name, arc::MATERIAL)?;
        let (commands, motions) = actions(assets, id)?;
        let sound_request = select(
            assets,
            arc::SOUND_REQUEST,
            &format!(r"sound\se\em\{tag}\snd_{tag}"),
            |name| name.starts_with(r"sound\se\em\"),
        )?;
        Ok(Self {
            species: id,
            model,
            material,
            commands,
            motions,
            sound_request,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn archive_names_are_4u_specific() {
        assert_eq!(species("em024").unwrap(), 24);
        for bad in ["em024_b", "em024.arc", "../em024", "em0024", "em999", "24"] {
            assert!(species(bad).is_err());
        }
    }

    fn asset(kind: u32, name: &str) -> Asset {
        Asset {
            name: name.into(),
            kind,
            flags: 0,
            data: b"LMT\0C\0".to_vec(),
        }
    }

    #[test]
    fn each_kind_and_bank_chooses_its_own_owner() {
        let model = r"enemy\em002\mod\em002";
        let mut archive = vec![
            asset(arc::MODEL, model),
            asset(arc::MATERIAL, model),
            asset(arc::ENEMY_CMD, r"enemy\em001\data\em001_cmd"),
            asset(arc::SOUND_REQUEST, r"sound\se\em\em002_ep\snd_em002_ep"),
            asset(arc::SOUND_REQUEST, r"sound\se\em\em002\snd_em002"),
            asset(arc::MOTION_LIST, r"enemy\em001\mot\em001_0"),
            asset(arc::MOTION_LIST, r"enemy\em002\mot\em002_4"),
        ];
        let resolved = ResolvedAssets::resolve(&archive, 2).unwrap();
        assert!(resolved.commands.name.ends_with("em001_cmd"));
        assert!(resolved.sound_request.name.ends_with("snd_em002"));
        assert_eq!(resolved.motions.keys().copied().collect::<Vec<_>>(), [0, 4]);
        archive.push(asset(arc::ENEMY_CMD, r"enemy\em003\data\em003_cmd"));
        assert!(ResolvedAssets::resolve(&archive, 2).is_err());
    }
}
