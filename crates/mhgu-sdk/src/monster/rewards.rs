//! Opt-in GU capture and part-break reward rows (`rBui` / `0x3A3874`), indexed by
//! packed species (`MonsterKind`) and raw quest reward rank (`questDesc + 44`, `0..=4`).
use super::MonsterKind;

/// Highest raw quest reward rank byte (`*(questDesc + 44)`):
/// `0` early village, `1` low rank, `2` high rank, `3` arena/training/challenge, `4` G rank.
pub const MAX_RANK: u8 = 4;
/// Maximum number of reward condition groups in one 468-byte GU `rBui` row.
pub const MAX_GROUPS: usize = 18;
/// Maximum total 4-byte entry words (including one `0xFF` terminator per group)
/// fitting in the 426-byte payload of a 468-byte GU `rBui` row (`42 + 4 * 106 = 466`).
pub const MAX_ROW_WORDS: usize = 106;

/// Base GU `rBui` condition code for monster capture (`+0/+1/+2` for deviant tier `level % 3`).
pub const CONDITION_CAPTURE: u8 = 10;
/// Base GU `rBui` condition codes for part-break reward slots `1..=5` (`byte_162A736[1..=5]`).
pub const CONDITION_PART_BREAK_1: u8 = 20;
pub const CONDITION_PART_BREAK_2: u8 = 30;
pub const CONDITION_PART_BREAK_3: u8 = 40;
pub const CONDITION_PART_BREAK_4: u8 = 50;
pub const CONDITION_PART_BREAK_5: u8 = 60;

/// Return whether `rank` is a valid raw GU quest reward rank (`0..=4`).
pub const fn is_valid_rank(rank: u8) -> bool {
    rank <= MAX_RANK
}

/// Return whether `condition` is one of the 18 reachable GU `rBui` condition codes
/// (`10..=12`, `20..=22`, `30..=32`, `40..=42`, `50..=52`, `60..=62`).
pub const fn is_valid_condition(condition: u8) -> bool {
    matches!(
        condition,
        10..=12 | 20..=22 | 30..=32 | 40..=42 | 50..=52 | 60..=62
    )
}

/// Map a part-break reward slot (`1..=5`) to its base GU `rBui` condition code (`20..=60`).
pub const fn condition_for_part_break(slot: u8) -> Option<u8> {
    match slot {
        1 => Some(CONDITION_PART_BREAK_1),
        2 => Some(CONDITION_PART_BREAK_2),
        3 => Some(CONDITION_PART_BREAK_3),
        4 => Some(CONDITION_PART_BREAK_4),
        5 => Some(CONDITION_PART_BREAK_5),
        _ => None,
    }
}

/// Single weighted reward entry within one condition group.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entry {
    pub chance: u8,
    pub count: u8,
    pub item: u16,
}

/// One condition group in a species capture or part-break reward row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Group<'a> {
    pub condition: u8,
    pub entries: &'a [Entry],
}

impl<'a> Group<'a> {
    pub const fn new(condition: u8, entries: &'a [Entry]) -> Self {
        Self { condition, entries }
    }
}

/// Error returned by [`register`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// `mhgu::MonsterRewards` (`MRW1`) service is unavailable or called off GU's game thread.
    ServiceUnavailable,
    /// A reward row is already registered for `(species, rank)`.
    Occupied,
    /// Invalid species, rank, condition, weights, row capacity, or unregistered item.
    InvalidDefinition,
}

/// FFI wire element for one reward group across the `mhgu::MonsterRewards` (`MRW1`) ABI.
#[doc(hidden)]
#[repr(C)]
#[derive(Clone, Copy)]
pub struct RawGroup {
    pub condition: u8,
    pub count: u8,
    pub entries: *const Entry,
}

/// FFI wire payload passed across the `mhgu::MonsterRewards` (`MRW1`) ABI boundary.
#[doc(hidden)]
#[repr(C)]
pub struct Registration {
    pub species: MonsterKind,
    pub rank: u8,
    pub count: u8,
    pub groups: *const RawGroup,
}

#[cfg(any(test, all(target_arch = "arm", target_endian = "little")))]
fn pack_groups(groups: &[Group<'_>]) -> Result<([RawGroup; MAX_GROUPS], u8), Error> {
    if groups.is_empty() || groups.len() > MAX_GROUPS {
        return Err(Error::InvalidDefinition);
    }
    let mut raw = [RawGroup {
        condition: 0,
        count: 0,
        entries: core::ptr::null(),
    }; MAX_GROUPS];
    for (dst, src) in raw.iter_mut().zip(groups.iter()) {
        if src.entries.is_empty() || src.entries.len() > MAX_ROW_WORDS {
            return Err(Error::InvalidDefinition);
        }
        *dst = RawGroup {
            condition: src.condition,
            count: src.entries.len() as u8,
            entries: src.entries.as_ptr(),
        };
    }
    Ok((raw, groups.len() as u8))
}

#[cfg(all(target_arch = "arm", target_endian = "little"))]
#[doc(hidden)]
#[repr(C)]
pub struct Service {
    pub register: unsafe extern "C" fn(*const Registration) -> i32,
}

#[cfg(all(target_arch = "arm", target_endian = "little"))]
const SERVICE: crate::service::Endpoint<Service> =
    crate::service::Endpoint::new(c"mhgu::MonsterRewards", *b"MRW1");

/// Register capture and part-break reward groups for a custom `(species, rank)` pair.
///
/// The runtime validates and copies all groups into a GU-layout `rBui` row before returning;
/// GU's own reward consumer (`0x3828E8`) selects entries at quest completion.
#[cfg(all(target_arch = "arm", target_endian = "little"))]
pub fn register(species: MonsterKind, rank: u8, groups: &[Group<'_>]) -> Result<(), Error> {
    let service = unsafe { SERVICE.find_on_game_thread() }.ok_or(Error::ServiceUnavailable)?;
    if !species.is_valid_large() || !is_valid_rank(rank) {
        return Err(Error::InvalidDefinition);
    }
    let (raw_groups, count) = pack_groups(groups)?;
    let reg = Registration {
        species,
        rank,
        count,
        groups: raw_groups.as_ptr(),
    };
    match unsafe { (service.register)(&reg) } {
        0 => Ok(()),
        1 => Err(Error::Occupied),
        _ => Err(Error::InvalidDefinition),
    }
}

#[cfg(all(target_arch = "arm", target_endian = "little"))]
#[doc(hidden)]
pub unsafe fn publish(api: &'static Service) -> bool {
    unsafe { SERVICE.publish(api) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_raw_ranks_and_all_18_conditions() {
        for r in 0..=4 {
            assert!(is_valid_rank(r));
        }
        assert!(!is_valid_rank(5));

        let valid = [
            10, 11, 12, 20, 21, 22, 30, 31, 32, 40, 41, 42, 50, 51, 52, 60, 61, 62,
        ];
        for c in 0u8..=255 {
            assert_eq!(is_valid_condition(c), valid.contains(&c), "cond={c}");
        }
        assert_eq!(condition_for_part_break(0), None);
        assert_eq!(condition_for_part_break(1), Some(20));
        assert_eq!(condition_for_part_break(5), Some(60));
        assert_eq!(condition_for_part_break(6), None);
    }

    #[test]
    fn packs_slice_groups_without_exposing_raw_pointers() {
        let e1 = [Entry {
            chance: 100,
            count: 2,
            item: 21001,
        }];
        let e2 = [
            Entry {
                chance: 40,
                count: 1,
                item: 1,
            },
            Entry {
                chance: 60,
                count: 3,
                item: 2,
            },
        ];
        let groups = [
            Group::new(CONDITION_CAPTURE, &e1),
            Group::new(CONDITION_PART_BREAK_1, &e2),
        ];
        let (raw, count) = pack_groups(&groups).expect("valid groups");
        assert_eq!(count, 2);
        assert_eq!(raw[0].condition, CONDITION_CAPTURE);
        assert_eq!(raw[0].count, 1);
        assert_eq!(raw[0].entries, e1.as_ptr());
        assert_eq!(raw[1].condition, CONDITION_PART_BREAK_1);
        assert_eq!(raw[1].count, 2);
        assert_eq!(raw[1].entries, e2.as_ptr());

        assert_eq!(pack_groups(&[]).err(), Some(Error::InvalidDefinition));
        assert_eq!(
            pack_groups(&[Group::new(CONDITION_CAPTURE, &[])]).err(),
            Some(Error::InvalidDefinition)
        );
        let too_many_groups = [Group::new(CONDITION_CAPTURE, &e1); MAX_GROUPS + 1];
        assert_eq!(
            pack_groups(&too_many_groups).err(),
            Some(Error::InvalidDefinition)
        );
        let too_many_entries = [Entry {
            chance: 1,
            count: 1,
            item: 1,
        }; MAX_ROW_WORDS + 1];
        assert_eq!(
            pack_groups(&[Group::new(CONDITION_CAPTURE, &too_many_entries)]).err(),
            Some(Error::InvalidDefinition)
        );
    }
}
