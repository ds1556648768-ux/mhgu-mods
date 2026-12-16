//! Read Frontier carve placement from mhfdat. The GU writer binds it to the drop list.
use super::vita::word;
use anyhow::{Context, Result, ensure};
use mhgu_resource::{arc::Asset, dtp::PartBreak};
use monster_port::{
    carve::{BodyCarve, CarveGeometry},
    gathering::Gathering,
};

#[cfg(test)]
mod tests;

pub(super) fn assets(
    monster: &super::Monster<'_>,
    gathering: &Gathering,
    breaks: &[PartBreak],
    dat: &[u8],
    assets: &mut Vec<Asset>,
) -> Result<Option<[i16; 3]>> {
    let em = monster.tag;
    let species = monster.species;
    // 816929F8 selects 40-byte gathering records. Only the geometry is shared.
    let root = word(dat, 312)? as usize;
    let rows = word(dat, root + 12 * usize::from(species))? as usize;
    ensure!(root != 0 && rows != 0, "missing species gathering rows");
    let mut tail = None;
    let mut body = None;
    let mut terminated = false;
    for row in dat
        .get(rows..)
        .context("invalid gathering directory")?
        .as_chunks::<40>()
        .0
    {
        let half = |at| u16::from_le_bytes([row[at], row[at + 1]]);
        let flags = half(30);
        if flags & 0x8000 != 0 {
            terminated = true;
            break;
        }
        if gathering.has_body() && flags == 1 {
            // GU DTP (5575C / ABA9C) has no local xyz offset on corpse carve rows,
            // so Frontier corpse offsets (e.g. species 158's (0, 0, 100) on joint 2)
            // center directly on the bound joint.
            ensure!(body.is_none(), "unsupported multiple corpse carve points");
            let id = u16::from(row[32]);
            let joint = if id == 0 {
                255
            } else {
                u8::try_from(
                    *monster
                        .rig
                        .by_id
                        .get(&id)
                        .context("unknown corpse gathering joint")?,
                )?
            };
            body = Some(BodyCarve {
                radius: half(26),
                joint,
            });
        }
        if gathering.has_tail() && flags & 2 != 0 {
            ensure!(
                flags == 3 && tail.is_none(),
                "unsupported conditional or multiple tail carve rows"
            );
            let offset = [34, 36, 38].map(|at| i16::from_le_bytes([row[at], row[at + 1]]));
            tail = Some((half(26), offset));
        }
    }
    ensure!(terminated, "unterminated species gathering table");
    CarveGeometry {
        body,
        tail_radius: tail.map(|(r, _)| r),
    }
    .assets(em, gathering, breaks, assets)?;
    Ok(tail.map(|(_, offset)| offset))
}
