//! Extend the normal quest event branch (69F4D8). Retail sEventCtrl has
//! exactly 107 event rows and four flag words. Never index these with a
//! custom quest, and never request or unload retail scene groups 51/68.
use crate::gu::{gu, read, set};
use alloc::{collections::BTreeMap, vec::Vec};
use core::{
    ffi::{CStr, c_char},
    sync::atomic::{AtomicBool, AtomicU32, Ordering},
};
use mhgu_sdk::{
    quest::{
        intro::{Intro, VoiceBank},
        is_valid_custom_quest_id,
    },
    service::on_game_thread,
    sync::Shared,
};

static INTROS: Shared<BTreeMap<u32, &'static Intro>> = Shared::new(BTreeMap::new());
static PLAYED: AtomicU32 = AtomicU32::new(0);
// The network departure variant uses the area selected by 6274/6280
// before playing the scheduler, then returns all hunters to the camp.
static DEPARTURE: AtomicU32 = AtomicU32::new(0);
static ENTERING: AtomicBool = AtomicBool::new(false);
static CURRENT: Shared<Option<Playback>> = Shared::new(None);

pub(super) extern "C" fn register(scene: &'static Intro) -> bool {
    if !on_game_thread()
        || !is_valid_custom_quest_id(scene.quest_id)
        || scene.player_slot >= 16
        || (scene.player_sounds.is_some() && scene.player_slot != 15)
        || scene.area > 12
        || scene.cue > 996
        || [scene.archive, scene.scheduler, scene.stream]
            .iter()
            .chain(&scene.player_motions)
            .chain(scene.player_sounds.into_iter().flatten())
            .chain(&scene.player_effects)
            .chain(scene.voices.iter().flat_map(|v| [&v.original, &v.scene]))
            .any(|p| !(1..64).contains(&p.to_bytes().len()))
    {
        return false;
    }
    if let Some(old) = INTROS.with(|s| s.get(&scene.quest_id).copied()) {
        return core::ptr::eq(scene, old);
    }
    if INTROS.with(|s| {
        s.insert(scene.quest_id, scene);
        s.len() == 1
    }) {
        let base = forge::mem::text_addr();
        forge::install_hook!(base, begin_quest);
        forge::install_hook!(base, area_event);
        forge::install_hook!(base, ready);
        forge::install_hook!(base, has_departure);
        forge::install_hook!(base, departure_area);
        forge::install_hook!(base, stage_departure);
        forge::install_hook!(base, enter_quest);
        forge::install_hook!(base, return_to_camp);
        forge::install_hook!(base, finished);
        forge::install_hook!(base, unload);
    }
    true
}

/// An owned reference. In particular a failed synchronous request can
/// return a non-null pointer which also needs releasing.
struct Resource(u32);

impl Drop for Resource {
    fn drop(&mut self) {
        unsafe {
            gu!(0x887660, self.0);
        }
    }
}

impl Resource {
    unsafe fn load(kind: u32, path: &CStr) -> Option<Self> {
        unsafe {
            let base = forge::mem::text_addr();
            let manager: u32 = read(base, 0x2126a64);
            if manager == 0 {
                return None;
            }
            let load: unsafe extern "C" fn(u32, u32, *const c_char, u32) -> u32 =
                core::mem::transmute(read::<u32>(read(manager, 0), 48));
            let ptr = load(manager, base + kind, path.as_ptr(), 1);
            if ptr == 0 {
                return None;
            }
            let owned = Self(ptr);
            let status = AtomicU32::from_ptr((ptr + 80) as *mut u32).load(Ordering::Acquire);
            (status & 0x51 == 1).then_some(owned)
        }
    }
    fn into_raw(self) -> u32 {
        core::mem::ManuallyDrop::new(self).0
    }
}

// 14E7B4 creates preview actors in slots 3..6. The live quest roster
// at +28 does not contain uPlayerActor targets and must never be written.
struct CastMember {
    manager: u32,
    index: u32,
    actor: u32,
    motions: Resource,
    sequence: Option<Resource>,
    bound: bool,
}

impl CastMember {
    unsafe fn current(&self) -> bool {
        unsafe {
            read::<u32>(forge::mem::text_addr(), 0x1885b58) == self.manager
                && gu!(0x2768f4, self.manager, self.index) == self.actor
        }
    }

    // 298B7C preview objects use the same sound controller as the
    // hunter. 28BE98 loads their models without the hunter's sound setup.
    // Copy the value fields initialized by 27B410 and retain each sound
    // resource through its native setter. Never keep a live player pointer.
    unsafe fn copy_sound_banks(&self, hunter: u32, voices: &[VoiceBank]) {
        unsafe {
            let controls: [u8; 34] = read(hunter, 9348);
            set(self.actor, 9348, controls);
            for slot in 0..14 {
                let bank: u32 = read(hunter, 4380 + 368 + slot * 4);
                if bank == 0 {
                    continue;
                }
                if slot == 1 && !voices.is_empty() {
                    let path = read::<[u8; 64]>(bank, 8);
                    if let Ok(name) = CStr::from_bytes_until_nul(&path)
                        && let Some(bank) = voices.iter().find(|v| v.original == name)
                        && let Some(res) = Resource::load(0x2125bec, bank.scene)
                    {
                        gu!(0x4d5e30, self.actor + 4380, res.0, slot);
                        continue;
                    }
                }
                gu!(0x4d5e30, self.actor + 4380, bank, slot);
            }
        }
    }

    unsafe fn bind(&mut self, ctrl: u32, slot: u8, effects: Option<&Resource>) -> bool {
        if self.bound {
            return true;
        }
        unsafe {
            if !self.current() {
                return false;
            }
            if gu!(0x14e7f4, ctrl, self.index) == 0 || read::<u32>(self.actor, 1188) == 0 {
                return false;
            }
            if let Some(pel) = effects {
                // 279F84 -> 298EDC resolves group 2 on this preview only.
                // 539BD8 releases the new handle as part of destruction.
                let manager: u32 = read(forge::mem::text_addr(), 0x18509e8);
                if manager == 0 || read::<u32>(forge::mem::text_addr(), 0x188a0d4) == 0 {
                    return false;
                }
                let handle = gu!(0x3268d8, manager, pel.0, 0);
                if handle == 0 || read::<u32>(handle, 4) == u32::MAX {
                    return false;
                }
                let previous: u32 = read(self.actor, 4952);
                set(self.actor, 4952, handle);
                if previous != 0 {
                    gu!(0x326c78, manager, previous, 0);
                }
            }
            gu!(0x957400, self.actor, self.motions.0, slot.into());
            if let Some(sequence) = &self.sequence {
                let ctrl = self.actor + 4380;
                gu!(0x4d5dc0, ctrl, sequence.0, 4);
                // The first lookup in 4D5E90 needs a populated current
                // slot before it can select bank 15's event slot.
                set(ctrl, 48, 4u32);
            }
            self.bound = true;
        }
        true
    }

    // Unlike the normal hunter (1122F2C), 298CE4 doesn't update MSS.
    // The controller skips duplicate samples and handles frame crossings.
    unsafe fn update_sound(&self) {
        unsafe {
            if self.bound
                && self.sequence.is_some()
                && self.current()
                && read::<u16>(self.actor, 1204) >> 8 == 15
                && read::<u32>(self.actor, 4380 + 356) == self.actor
                && read::<u32>(self.actor, 1172) != 0
                && read::<u32>(self.actor, 1176) != 0
            {
                gu!(0x4d5e90, self.actor + 4380);
            }
        }
    }
}

impl Drop for CastMember {
    fn drop(&mut self) {
        unsafe {
            if self.current() {
                // Same release as 276798, limited to our own event slots.
                let destroy: unsafe extern "C" fn(u32) =
                    core::mem::transmute(read::<u32>(read(self.actor, 0), 64));
                destroy(self.actor);
                if read::<u32>(self.manager, 48 + 4 * self.index) == self.actor {
                    set(self.manager, 48 + 4 * self.index, 0u32);
                }
            }
        }
    }
}

unsafe fn lineup(party: bool) -> Option<(u32, Vec<u32>)> {
    unsafe {
        let manager: u32 = read(forge::mem::text_addr(), 0x1885b58);
        if manager == 0 || gu!(0x276278, manager) == 0 {
            return None;
        }
        if (3..7).any(|i| gu!(0x2768f4, manager, i) != 0) {
            return None;
        }
        let mut players = Vec::new();
        for i in 0..if party { 4 } else { 1 } {
            let hunter = if party {
                gu!(0x276748, manager, i)
            } else {
                gu!(0x276278, manager)
            };
            if hunter == 0 {
                continue;
            }
            let data: u32 = read(hunter, 5060);
            if data != 0 && read::<u8>(data, 1236) != 15 {
                players.push(hunter);
            }
        }
        (party || !players.is_empty()).then_some((manager, players))
    }
}

struct Playback {
    ctrl: u32,
    party: bool,
    cast: Vec<CastMember>,
    effects: Option<Resource>,
    slot: u8,
    waiting: u16,
    sound: u32,
    previous_stream: u32,
    previous_channel: [u8; 24],
    cue: u32,
    gate: [u8; 2],
    scheduled: u32,
    stream: Resource,
    // Drop the root last, after the individual references.
    _archive: Resource,
}

impl Playback {
    unsafe fn begin(ctrl: u32, scene: &Intro, party: bool) -> Option<Self> {
        unsafe {
            let (manager, players) = lineup(party)?;
            let sound: u32 = read(forge::mem::text_addr(), 0x1896f5c);
            if sound == 0 || read::<u8>(sound, 6856) != 0 {
                return None;
            }
            let archive = Resource::load(0x2124df0, scene.archive)?;
            let scheduler = Resource::load(0x21254b8, scene.scheduler)?;
            let stream = Resource::load(0x2125d40, scene.stream)?;
            let id = u32::from(scene.cue) + players.len().saturating_sub(1) as u32;
            let cue = gu!(0xb6d72c, stream.0, id);
            let start = gu!(0xb6d72c, stream.0, 1000);
            if cue == 0 || read::<u32>(cue, 8) != 10 || start == 0 || read::<u32>(start, 8) != 11 {
                return None;
            }

            let effects = match scene.player_effects {
                Some(path) => Some(Resource::load(0x1889fdc, path)?),
                None => None,
            };
            let mut cast = Vec::new();
            for (i, hunter) in players.into_iter().enumerate() {
                let data: u32 = read(hunter, 5060);
                let sequence = match scene.player_sounds {
                    Some(paths) => Some(Resource::load(0x1896ed4, paths[i])?),
                    None => None,
                };
                let motions = Resource::load(0x2125210, scene.player_motions[i])?;
                let index = i as u32 + 3;
                if gu!(0x14e7b4, ctrl, i as u32, data) == 0 {
                    return None;
                }
                let actor = gu!(0x2768f4, manager, index);
                if actor == 0 {
                    return None;
                }
                let member = CastMember {
                    manager,
                    index,
                    actor,
                    motions,
                    sequence,
                    bound: false,
                };
                if member.sequence.is_some() {
                    member.copy_sound_banks(hunter, scene.voices);
                }
                cast.push(member);
            }
            // 14D704 consumes +84 when it binds the new scheduler unit.
            let state = Self {
                ctrl,
                party,
                cast,
                effects,
                slot: scene.player_slot,
                waiting: 0,
                sound,
                previous_stream: read(sound, 6792),
                previous_channel: read(sound, 6856),
                cue: id,
                gate: read(ctrl, 51),
                scheduled: scheduler.into_raw(),
                stream,
                _archive: archive,
            };
            set(ctrl, 28, 1u32);
            set(ctrl, 36, 1u8);
            set(ctrl, 40, u32::MAX); // 14E4B8 leaves the retail bitset alone
            set(ctrl, 49, 1u8);
            set(ctrl, 51, [1, scene.area]);
            set(ctrl, 84, state.scheduled);
            // The event channel is 2/class 13. 14E080 stops it via 4DF6F8.
            set(sound, 6792, state.stream.0);
            gu!(0x4e3478, sound, 2, 13, 2, id, 1);
            Some(state)
        }
    }

    unsafe fn owns_channel(&self) -> bool {
        unsafe {
            read::<u32>(forge::mem::text_addr(), 0x1896f5c) == self.sound
                && read::<u32>(self.sound, 6792) == self.stream.0
                && read::<u8>(self.sound, 6859) == 13
                && read::<u8>(self.sound, 6862) == 2
                && read::<u32>(self.sound, 6864) == self.cue
        }
    }

    unsafe fn release(self) {
        unsafe {
            let ctrl = read::<u32>(forge::mem::text_addr(), 0x18570d0) == self.ctrl;
            let owned = ctrl && read::<u32>(self.ctrl, 84) == self.scheduled;
            if self.owns_channel() {
                // GU normally stops the stream in 14E080. Early teardown
                // before the scheduler consumed +84 skips that step.
                if owned && read::<u32>(self.ctrl, 28) == 1 {
                    gu!(0x4e3ecc, self.sound, self.sound + 6856, 13, u32::MAX);
                }
                set(self.sound, 6856, self.previous_channel);
            }
            if read::<u32>(forge::mem::text_addr(), 0x1896f5c) == self.sound
                && read::<u32>(self.sound, 6792) == self.stream.0
            {
                set(self.sound, 6792, self.previous_stream);
            }
            if ctrl {
                set(self.ctrl, 51, self.gate);
            }
            if owned {
                set(self.ctrl, 84, 0u32);
                set(self.ctrl, 28, 0u32);
                set(self.ctrl, 36, 0u8);
                set(self.ctrl, 49, 0u8);
                drop(Resource(self.scheduled));
            }
        }
    }
}

unsafe fn scene() -> Option<&'static Intro> {
    if !on_game_thread() {
        return None;
    }
    unsafe {
        let quest: u32 = read(forge::mem::text_addr(), 0x188ad90);
        if quest == 0 {
            return None;
        }
        let id: u32 = read(quest, 224);
        INTROS.with(|s| s.get(&id).copied())
    }
}

unsafe fn online() -> bool {
    unsafe {
        let network: u32 = read(forge::mem::text_addr(), 0x18843f0);
        network != 0 && gu!(0x227ba8, network) != 0
    }
}

unsafe fn start(ctrl: u32, scene: &'static Intro, party: bool) -> bool {
    unsafe {
        let base = forge::mem::text_addr();
        let system: u32 = read(base, 0x188ca48);
        if ctrl == 0
            || ctrl != read::<u32>(base, 0x18570d0)
            || system == 0
            || read::<u32>(system, 28) != 5
            || read::<[u8; 2]>(system, 72) != [scene.map, scene.area]
            || [28, 72, 84, 88, 92]
                .iter()
                .any(|&off| read::<u32>(ctrl, off) != 0)
            || CURRENT.with(|s| s.is_some())
            || PLAYED.load(Ordering::Acquire) == scene.quest_id
        {
            return false;
        }
        let Some(state) = Playback::begin(ctrl, scene, party) else {
            return false;
        };
        CURRENT.with(|s| *s = Some(state));
        PLAYED.store(scene.quest_id, Ordering::Release);
        true
    }
}

#[forge::hook(offset = 0x14cd64)]
unsafe fn begin_quest(ctrl: u32) -> u32 {
    if let Some(previous) = CURRENT.with(Option::take) {
        unsafe {
            previous.release();
        }
    }
    // A lobby can be disbanded between choosing the departure area and
    // starting the quest. Do not turn the next solo retry into a party film.
    let pending = DEPARTURE.load(Ordering::Acquire);
    if pending != 0 && unsafe { !online() || scene().is_none_or(|s| s.quest_id != pending) } {
        DEPARTURE.store(0, Ordering::Release);
    }
    PLAYED.store(0, Ordering::Release);
    original!(ctrl)
}

#[forge::hook(offset = 0x14cad8)]
unsafe fn area_event(ctrl: u32, next: u32) -> u32 {
    let result = original!(ctrl, next);
    if result != 0 || next != 0 {
        return result;
    }
    unsafe {
        let Some(scene) = scene() else {
            return result;
        };
        u32::from(!online() && start(ctrl, scene, false))
    }
}

// GU uses 14FB50 both to prepare a local scene and to write a start
// packet. Opt in only AFTER 3AD71C case 4 (phase 5). In particular the
// original 3AD394 phase-2 packet must not advertise an unknown retail
// event to a peer that did not register it.
unsafe fn departure() -> Option<&'static Intro> {
    unsafe {
        let scene = scene()?;
        let quest: u32 = read(forge::mem::text_addr(), 0x188ad90);
        (scene.multiplayer && read::<u8>(quest, 5965) == 5 && online()).then_some(scene)
    }
}

// 14FB50 / 14FBFC / 14FC5C all begin with PC-relative loads. Forge
// copies the first two words verbatim. Use the same immutable table,
// leader predicate and seen bits rather than executing relocated loads.
unsafe fn native_departure(unseen: bool) -> Option<u8> {
    unsafe {
        let base = forge::mem::text_addr();
        let quest: u32 = read(base, 0x188ad90);
        if quest == 0 || (unseen && gu!(0x3ae3b4, quest) != 1) {
            return None;
        }
        let id: u32 = read(quest, 224);
        let ctrl: u32 = read(base, 0x18570d0);
        for i in 0..107 {
            let row = base + 0x15a06fc + 12 * i;
            if read::<u8>(row, 5) != 1 || read::<u32>(row, 8) != id {
                continue;
            }
            if !unseen || ctrl != 0 && read::<u32>(ctrl, 100 + 4 * (i / 32)) & (1 << (i % 32)) == 0
            {
                return Some(read(row, 3));
            }
        }
        None
    }
}

#[forge::hook(offset = 0x14fb50)]
unsafe fn has_departure(_ctrl: u32) -> u32 {
    if unsafe { native_departure(true) }.is_some() {
        return 1;
    }
    if ENTERING.load(Ordering::Acquire) {
        return u32::from(DEPARTURE.load(Ordering::Acquire) != 0);
    }
    u32::from(unsafe { departure() }.is_some())
}

#[forge::hook(offset = 0x14fc5c)]
unsafe fn departure_area(_ctrl: u32) -> u32 {
    if let Some(scene) = unsafe { departure() } {
        return scene.area.into();
    }
    unsafe { native_departure(false) }.unwrap_or(255).into()
}

#[forge::hook(offset = 0x14fcbc)]
unsafe fn stage_departure(ctrl: u32) -> u32 {
    if let Some(scene) = unsafe { departure() } {
        unsafe {
            let system: u32 = read(forge::mem::text_addr(), 0x188ca48);
            if system != 0 {
                set(system, 74, scene.area);
                DEPARTURE.store(scene.quest_id, Ordering::Release);
                return 1;
            }
        }
    }
    original!(ctrl)
}

// Once players, map and game data are ready, start through the same
// pre-camp path as GU. If a scene could not load, take the immediate
// end path and return to camp without indexing the built-in event list.
#[forge::hook(offset = 0x69f0b4)]
unsafe fn enter_quest(main: u32) -> u32 {
    let id = DEPARTURE.load(Ordering::Acquire);
    if id != 0 && unsafe { read::<u8>(main, 6) } == 0 {
        unsafe {
            if let Some(scene) = scene().filter(|s| s.quest_id == id && online()) {
                let ctrl: u32 = read(forge::mem::text_addr(), 0x18570d0);
                if !start(ctrl, scene, true) && ctrl != 0 && read::<u32>(ctrl, 28) == 0 {
                    set(ctrl, 28, 1u32);
                    set(ctrl, 40, u32::MAX);
                    PLAYED.store(id, Ordering::Release);
                }
            } else {
                DEPARTURE.store(0, Ordering::Release);
            }
        }
    }
    ENTERING.store(true, Ordering::Release);
    let result = original!(main);
    ENTERING.store(false, Ordering::Release);
    result
}

#[forge::hook(offset = 0x14fbfc)]
unsafe fn return_to_camp(_ctrl: u32) -> u32 {
    let id = DEPARTURE.swap(0, Ordering::AcqRel);
    if id != 0 && unsafe { scene() }.is_some_and(|s| s.quest_id == id) {
        return 1;
    }
    u32::from(unsafe { native_departure(false) }.is_some())
}

#[forge::hook(offset = 0x69f4d8)]
unsafe fn ready(main: u32) -> u32 {
    // Wait at state zero. GU still runs 14EA3C itself for stream readiness.
    if unsafe { read::<u8>(main, 6) } == 0
        && let Some(mut active) = CURRENT.with(Option::take)
    {
        let mut ready = true;
        for member in &mut active.cast {
            ready &= unsafe { member.bind(active.ctrl, active.slot, active.effects.as_ref()) };
        }
        active.waiting = active.waiting.saturating_add(1);
        // Missing models or stream callbacks must not prevent a quest
        // from starting. Only abandon this event's own pending work.
        let audio_pending = unsafe { active.owns_channel() && read::<u8>(active.sound, 6858) == 0 };
        let abandon = active.waiting >= 600 && (!ready || audio_pending);
        if abandon {
            // No scheduler was bound. Let GU's case 3 restore scene mode,
            // channel, pause groups and (for party intros) camp transfer.
            unsafe {
                gu!(0x14e5a8, active.ctrl);
                set(main, 6, 3u8);
            }
        }
        CURRENT.with(|s| *s = Some(active));
        if abandon || !ready {
            return 0;
        }
    }
    original!(main)
}

#[forge::hook(offset = 0x14dfdc)]
unsafe fn finished(ctrl: u32) -> u32 {
    let done = original!(ctrl);
    if done != 0 {
        return done;
    }
    if let Some(active) = CURRENT.with(Option::take) {
        let mut skip = false;
        unsafe {
            if active.ctrl == ctrl {
                let pad: u32 = read(forge::mem::text_addr(), 0x188c670);
                skip = !active.party && pad != 0 && read::<u32>(pad, 27644) & 0x4000 != 0;
                let unit: u32 = read(ctrl, 72);
                if !skip && unit != 0 && read::<u32>(unit, 84) == active.scheduled {
                    for member in &active.cast {
                        member.update_sound();
                    }
                }
            }
        }
        CURRENT.with(|s| *s = Some(active));
        return u32::from(skip);
    }
    done
}

#[forge::hook(offset = 0x14e9b0)]
unsafe fn unload(ctrl: u32) -> u32 {
    let owned = CURRENT.with(|s| {
        if s.as_ref().is_some_and(|e| e.ctrl == ctrl) {
            s.take()
        } else {
            None
        }
    });
    if let Some(state) = owned {
        unsafe {
            state.release();
        }
        return 0;
    }
    let id = DEPARTURE.load(Ordering::Acquire);
    if id != 0
        && PLAYED.load(Ordering::Acquire) == id
        && unsafe { scene() }.is_some_and(|s| s.quest_id == id)
    {
        return 0;
    }
    original!(ctrl)
}
