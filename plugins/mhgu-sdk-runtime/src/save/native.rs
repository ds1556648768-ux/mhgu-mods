use super::{CHARACTER, CharacterData, Save, VERSION, fs};
use alloc::{ffi::CString, format};
use core::ffi::CStr;
use forge::{fs::savedata, log::prelude::error};
use mhgu_sdk::sync::Shared;

// Includes three usage counters per registered u16 weapon type.
const LIMIT: usize = 2 * 1024 * 1024;

struct Mount;
impl Mount {
    fn open() -> fs::Result<Self> {
        if savedata::mount() {
            Ok(Self)
        } else {
            Err("mount savedata failed".into())
        }
    }
}
impl Drop for Mount {
    fn drop(&mut self) {
        savedata::unmount()
    }
}

fn path(slot: u8, suffix: &str) -> CString {
    CString::new(format!(
        "{}:/mhgu-sdk-{slot}{suffix}",
        savedata::mount_point()
    ))
    .unwrap()
}

// Prefer a valid main file; if main is missing or corrupted, recover from a valid
// .bak or .tmp left by an interrupted replacement or older build.
fn recover(slot: u8, main: &CStr, temp: &CStr, backup: &CStr) -> fs::Result<bool> {
    let main_exists = match fs::read(main, LIMIT)? {
        Some(bytes) if Save::decode(&bytes, slot).is_some() => return Ok(true),
        Some(_) => true,
        None => false,
    };
    if let Some(bytes) = fs::read(backup, LIMIT)? {
        if Save::decode(&bytes, slot).is_some() {
            if main_exists {
                fs::remove(main)?;
            }
            fs::rename(backup, main)?;
            return Ok(true);
        }
        let _ = fs::remove(backup);
    }
    if let Some(bytes) = fs::read(temp, LIMIT)? {
        if Save::decode(&bytes, slot).is_some() {
            if main_exists {
                fs::remove(main)?;
            }
            fs::rename(temp, main)?;
            return Ok(true);
        }
        fs::remove(temp)?;
    }
    Ok(main_exists)
}

fn empty(slot: u8) -> Save {
    Save {
        version: VERSION,
        slot,
        data: CharacterData::default(),
    }
}

fn load(slot: u8) -> fs::Result<Save> {
    let _mount = Mount::open()?;
    let main = path(slot, ".json");
    let temp = path(slot, ".tmp");
    let backup = path(slot, ".bak");
    if recover(slot, &main, &temp, &backup)? {
        let bytes = fs::read(&main, LIMIT)?.ok_or_else(|| format!("missing {main:?}"))?;
        let save = Save::decode(&bytes, slot).ok_or_else(|| format!("invalid {main:?}"))?;
        let _ = fs::remove(&temp);
        let _ = fs::remove(&backup);
        let mount = CString::new(savedata::mount_point()).unwrap();
        let _ = fs::commit(&mount);
        return Ok(save);
    }

    Ok(empty(slot))
}

// The title screen reads all three slots before it selects a character.
pub(crate) fn preview_weapon(slot: u8) -> Option<(super::OwnedWeapon, [u16; 3])> {
    if slot >= 3 {
        return None;
    }
    let _mount = Mount::open().ok()?;
    let mut bytes = None;
    for suffix in [".json", ".bak", ".tmp"] {
        bytes = fs::read(&path(slot, suffix), LIMIT).ok()?;
        if bytes.is_some() {
            break;
        }
    }
    let bytes = bytes?;
    let inventory = Save::decode(&bytes, slot)?.data.inventory;
    let id = inventory.equipped?;
    Some((
        *inventory.instances.get(&id)?,
        inventory.decorations.get(&id).copied().unwrap_or_default(),
    ))
}

struct Session {
    saved: Save,
    retry: bool,
}

static SESSION: Shared<Option<Session>> = Shared::new(None);
static PENDING: Shared<Option<(u8, Option<Save>)>> = Shared::new(None);

pub(crate) fn character_loaded() -> bool {
    SESSION.with(|session| session.is_some())
}

fn use_character(slot: u8, result: fs::Result<Save>, retry: bool) {
    let save = result
        .inspect_err(|reason| {
            error!("mhgu-sdk: character data unavailable slot={slot}: {reason}");
        })
        .ok();
    PENDING.with(|pending| *pending = None);
    CHARACTER.with(|current| *current = save.as_ref().map(|s| s.data.clone()).unwrap_or_default());
    SESSION.with(|session| *session = save.map(|saved| Session { saved, retry }));
    crate::item::finish_character_load();
}

fn persist(file: &Save) -> fs::Result<()> {
    let bytes = serde_json::to_vec(file).map_err(|e| format!("encode: {e}"))?;
    if bytes.len() > LIMIT {
        return Err(format!("encode bytes={} limit={LIMIT}", bytes.len()));
    }
    let _mount = Mount::open()?;
    let main = path(file.slot, ".json");
    let temp = path(file.slot, ".tmp");
    let backup = path(file.slot, ".bak");
    let mount = CString::new(savedata::mount_point()).unwrap();
    // Clean up any legacy .tmp/.bak files left by older builds before writing directly.
    let _ = fs::remove(&temp);
    let _ = fs::remove(&backup);
    fs::write_in_place(&main, &bytes)?;
    if fs::read(&main, LIMIT)?.as_deref() != Some(&bytes) {
        return Err(format!("verify {main:?} expected={} bytes", bytes.len()));
    }
    fs::commit(&mount)
}

fn create(slot: u8) {
    let file = empty(slot);
    let result = persist(&file);
    if let Err(reason) = &result {
        error!("mhgu-sdk: failed to save new character data slot={slot}: {reason}");
    }
    use_character(slot, Ok(file), result.is_err());
    // A new character has no retail box read to seed the expansion.
    crate::item::start_new_box();
}

fn begin(slot: u8) {
    let file = SESSION.with(|session| {
        let previous = session.as_ref().filter(|s| s.saved.slot == slot)?;
        CHARACTER.with(|current| {
            (previous.retry || current != &previous.saved.data).then(|| Save {
                version: VERSION,
                slot,
                data: current.clone(),
            })
        })
    });
    PENDING.with(|pending| *pending = Some((slot, file)));
}

fn finish(success: bool) {
    let Some((slot, file)) = PENDING.with(Option::take) else {
        return;
    };
    if !success {
        return;
    }
    if let Some(file) = file {
        match persist(&file) {
            Ok(()) => SESSION.with(|session| {
                *session = Some(Session {
                    saved: file,
                    retry: false,
                })
            }),
            Err(reason) => {
                SESSION.with(|session| {
                    if let Some(session) = session {
                        session.retry = true;
                    }
                });
                error!("mhgu-sdk: failed to save character data slot={slot}: {reason}");
            }
        }
    } else if !character_loaded() {
        use_character(slot, load(slot), false);
    }
}

unsafe fn read<T: Copy>(p: u32, offset: u32) -> T {
    unsafe { ((p + offset) as *const T).read_unaligned() }
}

// 3E6434 dispatches the save object's update. The compiled game can branch
// directly from here to the mode handlers, bypassing hooks on their entries.
#[forge::hook(offset = 0x3e6434)]
unsafe fn update(manager: u32) -> u32 {
    unsafe {
        let mode = read::<u32>(manager, 56);
        let before = read::<u32>(manager, 60);
        // New-slot states 4 and 5 already serialize the initial inventory.
        // Discard any previous character's page map before that happens.
        let out = if matches!((mode, before), (1 | 4 | 5, 14) | (0, 0..=6)) {
            crate::item::during_character_load(|| original!(manager))
        } else {
            original!(manager)
        };
        let after = read::<u32>(manager, 60);
        match (mode, before, after) {
            (0, 6, 9) if read::<u8>(manager, 108) == 1 => {
                let slot = read::<u32>(manager, 64);
                if slot < 3 {
                    create(slot as u8);
                }
            }
            (1 | 4 | 5, 14, 17) => {
                let slot = read::<u32>(manager, 64);
                if slot < 3 {
                    use_character(slot as u8, load(slot as u8), false);
                }
            }
            (2 | 6, 18 | 20, 21) | (3, 19, 21) | (8, 36, 37) | (10 | 11, 61, 62) => {
                let buffer = read::<u32>(manager, 40);
                if buffer != 0 {
                    let slot = read::<u8>(buffer, 7);
                    if slot < 3 {
                        begin(slot);
                    }
                }
            }
            (2 | 3 | 6, 21, 24) | (8, 37, 40) | (10 | 11, 62, 65) => {
                finish(read::<u8>(manager, 108) != 0 || read::<u8>(manager, 112) != 0);
            }
            (2 | 3 | 6, 21, 22) | (8, 37, 38) | (10 | 11, 62, 63) => finish(false),
            _ => {}
        }
        out
    }
}

pub(crate) fn install(base: u32) {
    forge::install_hook!(base, update);
}
