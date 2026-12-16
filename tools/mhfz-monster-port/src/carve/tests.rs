use super::*;
use crate::{Monster, Rig};
use serde_json::json;
use std::fs;

#[test]
fn geometry_uses_source_but_counts_and_each_bank_use_plugin_data() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let profile_path = dir.path().join("port.toml");
    let load = || Gathering::load(&profile_path, "body", 20000..=39999);
    assert!(load()?.is_none());
    fs::write(
        dir.path().join("materials.json"),
        r#"{"items":[{"id":21001}]}"#,
    )?;
    fs::write(
        dir.path().join("gathering.json"),
        r#"{
        "body": {"count": 5, "items": [{"item": 1, "quantity": 2, "weight": 100}],
                 "low": [{"item": 2, "quantity": 1, "weight": 100}],
                 "high": [{"item": 3, "quantity": 1, "weight": 100}],
                 "g": [{"item": 21001, "quantity": 3, "weight": 100}]},
        "tail": {"count": 2, "items": [{"item": 2990, "quantity": 4, "weight": 100}]}
    }"#,
    )?;
    let gathering = load()?.unwrap();
    assert!(gathering.has_tail());
    let rig = Rig {
        roots: vec![],
        joints: vec![],
        by_id: [(9, 6)].into(),
    };
    let monster = Monster {
        tag: "em001_00",
        source: "em000",
        species: 0,
        rig: &rig,
    };
    // No source loot directory, valid rank indices, carve counts or [combat].
    let mut data = [0; 452];
    data[312..316].copy_from_slice(&320u32.to_le_bytes());
    data[320..324].copy_from_slice(&332u32.to_le_bytes());
    for (at, radius, flags) in [(332, 115u16, 1), (372, 83, 3)] {
        data[at..at + 24].fill(255);
        data[at + 26..at + 28].copy_from_slice(&radius.to_le_bytes());
        data[at + 30] = flags;
    }
    data[332 + 32] = 9;
    data[372 + 38..372 + 40].copy_from_slice(&(-71i16).to_le_bytes());
    data[412 + 31] = 128;
    let mut out = Vec::new();
    assert_eq!(
        assets(&monster, &gathering, &[], &data, &mut out)?,
        Some([0, 0, -71])
    );
    // Frontier corpse rows may carry a local xyz offset (e.g. species 158's (0, 0, 100));
    // GU DTP centers corpse carves directly on the bound joint.
    data[332 + 38..332 + 40].copy_from_slice(&100i16.to_le_bytes());
    let mut offset_out = Vec::new();
    assert_eq!(
        assets(&monster, &gathering, &[], &data, &mut offset_out)?,
        Some([0, 0, -71])
    );
    assert_eq!(offset_out[0].data, out[0].data);
    let dtp = &out[0].data;
    assert_eq!((dtp.len(), dtp[10], dtp[13]), (125, 2, 1));
    assert_eq!(&dtp[77..79], &[1, 2]);
    assert_eq!(dtp[81..85], 83f32.to_le_bytes());
    assert_eq!(&dtp[89..91], &[0, 5]);
    assert_eq!(dtp[93..97], 115f32.to_le_bytes());
    assert_eq!(dtp[98], 6);
    assert_eq!(out.len(), 6);
    for (asset, (id, qty)) in out[1..]
        .iter()
        .zip([(1u16, 2), (2, 1), (3, 1), (1, 2), (21001, 3)])
    {
        let bytes = &asset.data;
        assert_eq!((bytes.len(), bytes[4], bytes[5], bytes[8]), (346, 4, 2, 0));
        assert_eq!(&bytes[26..30], &[100, 4, 0xae, 0x0b]);
        assert_eq!(&bytes[30..34], &[255, 255, 0, 0]);
        assert_eq!(&bytes[34..36], &[100, qty]);
        assert_eq!(bytes[36..38], id.to_le_bytes());
        assert_eq!(&bytes[38..42], &[255, 255, 0, 0]);
    }
    Ok(())
}

#[test]
fn check_references_weights_counts_and_psb_capacity() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let profile = dir.path().join("port.toml");
    let row = |item, quantity, weight| json!({"item":item, "quantity":quantity, "weight":weight});
    let encode = |count, items| -> Result<Vec<u8>> {
        let doc = json!({"body":{"count":count, "items":items}});
        fs::write(dir.path().join("gathering.json"), doc.to_string())?;
        let gathering = Gathering::load(&profile, "body", 20000..=39999)?.unwrap();
        assert!(!gathering.has_tail());
        gathering.psb(0)
    };
    assert!(encode(0, vec![row(1, 1, 100)]).is_err());
    assert!(encode(1, vec![row(1, 1, 99)]).is_err());
    assert!(encode(1, vec![row(1, 1, 100), row(2, 1, 0)]).is_err());
    for (id, qty) in [(0, 1), (2991, 1), (65535, 1), (1, 0), (1, 100)] {
        assert!(encode(1, vec![row(id, qty, 100)]).is_err());
    }
    let mut items = vec![row(1, 1, 1); 78];
    items.push(row(2, 1, 22));
    let full = encode(1, items.clone())?;
    assert_eq!((full.len(), full[4], full[8]), (346, 80, 255));
    items[78] = row(2, 1, 21);
    items.push(row(3, 1, 1));
    assert!(encode(1, items).is_err());
    for ids in [[1, 20000], [19999, 20000], [20000, 20000], [39999, 40000]] {
        let doc = json!({"items":ids.map(|id| json!({"id":id}))});
        fs::write(dir.path().join("materials.json"), doc.to_string())?;
        assert!(Gathering::load(&profile, "body", 20000..=39999).is_err());
    }
    Ok(())
}
