use crate::native;
use mhfz_sdk::motion::{MotionBanks, sprint_sheathe};
use mhgu_sdk::equipment::effects::part_fx;
use mhgu_sdk::{
    hunter,
    motion::MotionFrame,
    weapon::style::{
        PASS, action,
        input::{Pad, PadButton, attack_chord_held, attack_chord_with_shoulder},
        movement,
    },
};

const PRIVATE: u32 = 0x1_0000;
// FZ common action 202, weapon row in 825901F4.
const SPRINT_SHEATHE: u16 = 1032;
pub(super) static SHEATHE_MOTIONS: mhgu_sdk::weapon::style::remote::Sheathe =
    mhfz_sdk::motion::sheathe_motions(&[crate::program::SPRINT], SPRINT_SHEATHE);

static BANKS: MotionBanks = MotionBanks::new([
    c"player\\mot\\frontier_gl\\0",
    c"player\\mot\\frontier_gl\\2",
    c"player\\mot\\frontier_gl\\4",
]);

const GROUND: &[(u32, u16)] = &[(5001, 1001), (5002, 1002), (5003, 1003), (5004, 1004)];
const RAISE_SHIELD: u16 = 1005;
const GUARD_POSE: u16 = 1006;

pub unsafe extern "C" fn preload(_actor: u32) {
    unsafe {
        BANKS.preload_for_hunt(1405);
        RELOAD.preload(0, 0);
        crate::ballistics::preload();
        crate::battle::IGNITION_SHAPE.preload();
        crate::sound::preload();
        crate::fx::preload();
    }
}

pub unsafe extern "C" fn encode(actor: u32, request: u32) -> u32 {
    let clip = if (PRIVATE..PRIVATE * 2).contains(&request) {
        request as u16
    } else if request == 5212
        && unsafe { action::current(actor) } == (32, 5)
        && unsafe { action::previous(actor) } == (action::GROUP, action::slot(crate::program::STRONG_GUARD))
    {
        1415 // FZ 818098A0, w09 recoil 2:10.
    } else if unsafe { sprint_sheathe(actor, request, &SHEATHE_MOTIONS) } {
        SPRINT_SHEATHE
    } else if let Some(&(_, clip)) = GROUND.iter().find(|&&(key, _)| key == request) {
        clip
    } else {
        return PASS;
    };
    unsafe { BANKS.encode(actor, clip) }.map_or(PASS, u32::from)
}

pub unsafe fn source(actor: u32, packed: u16) -> Option<u16> {
    unsafe { BANKS.decode(actor, packed) }
}

pub unsafe extern "C" fn decode(actor: u32, packed: u32) -> u32 {
    let Some(clip) = u16::try_from(packed)
        .ok()
        .and_then(|v| unsafe { source(actor, v) })
    else {
        return PASS;
    };
    if clip == SPRINT_SHEATHE {
        return 5003;
    }
    if matches!(clip, RAISE_SHIELD | GUARD_POSE) {
        return u32::from(clip) + 4000;
    }
    GROUND
        .iter()
        .find(|&&(_, value)| value == clip)
        .map_or(u32::from(clip) + 36000, |&(key, _)| key)
}

pub unsafe fn play(actor: u32, clip: u16, start: u16, blend: u16) -> Option<u16> {
    unsafe { mhfz_sdk::motion::play_step(actor, PRIVATE | u32::from(clip), start, blend) }
}

pub(super) unsafe fn ground_draw(actor: u32) -> u8 {
    let running_chord = unsafe { movement::sheathed_movement(action::current(actor)) } && {
        let pad = unsafe { Pad::sample(actor) };
        pad.held(PadButton::X) && pad.held(PadButton::A)
    };
    if (running_chord || unsafe { attack_chord_held(actor) })
        && !unsafe { attack_chord_with_shoulder(actor) }
    {
        crate::program::DRAW_SWEEP
    } else {
        crate::program::DRAW
    }
}

static RELOAD: action::MotionBanks<1> = action::MotionBanks::new([cr"player\mot\frontier_gl\reload"]);
const HINGES: &[u8; 216] = include_bytes!("../target/assets/reload_hinges.bin");

unsafe fn reload_fold(actor: u32) -> Option<f32> {
    unsafe {
        let (group, slot) = action::current(actor);
        let clip = match action::custom_id(group, slot) {
            Some(5 | 27) => 1404,
            Some(67) => 1482,
            _ => return None,
        };
        if action::waiting_to_start(actor) || hunter::equipped_weapon(actor) != Some(crate::WEAPON)
            || source(actor, crate::read(actor, 1204)) != Some(clip)
        {
            return None;
        }
        let sample = MotionFrame::sample(actor);
        if sample.blend > 0. { return None; }
        let keys = if clip == 1404 { &HINGES[..120] } else { &HINGES[120..] };
        let (mut start, mut from) = (0., 0.);
        for key in keys.chunks_exact(8).skip(1) {
            let end = f32::from_le_bytes(key[..4].try_into().unwrap());
            let to = -f32::from_le_bytes(key[4..].try_into().unwrap());
            if sample.frame <= end {
                let angle = from + (to - from) * (sample.frame - start) / (end - start);
                return (angle > 0.).then_some(angle);
            }
            (start, from) = (end, to);
        }
        None
    }
}

unsafe fn fold_model(model: u32, bank: u32, layer: u32, degrees: f32) -> Option<()> {
    unsafe {
        let drawn = native!(0x953b10, model, (bank << 8) | 1);
        if drawn == 0 || layer >= crate::read::<u32>(model, 1188) { return None; }
        let tracks: u32 = crate::read(drawn, 0);
        // GU 308B3C samples both drawn poses. The common bank rotates the
        // hinge, while wg09_14 and wg09_18 animate a separate joint in bank 1.
        let slot = (0..crate::read::<u32>(drawn, 4)).find_map(|i| {
            let t = tracks + 36 * i;
            match (crate::read::<u8>(t, 1), crate::read::<u8>(t, 3)) {
                (0, 1) => Some(0), (1, 3) => Some(1), (2, 4) => Some(2), _ => None,
            }
        })?;
        let packed = RELOAD.encode_model(model, 0, slot)?;
        part_fx::play_motion_layer(model, layer, u32::from(packed >> 8), packed & 255, 0., degrees, false);
        let offset = 320 * layer;
        crate::write(model, 1276 + offset, degrees);
        crate::write(model, 1212 + offset, crate::read::<u32>(model, 1212 + offset) | 0x10);
        Some(())
    }
}

#[forge::hook(offset = 0x2c62b4)]
unsafe fn guard_entry(actor: u32, variant: u32) -> u32 {
    unsafe {
        let (group, slot) = action::previous(actor);
        // 8180A596 dispatches 2:12 to 81808C2A(mode 1), 2:38 to mode 2.
        // The latter raises the shield from frame 4 before entering the held pose.
        let entry = match action::custom_id(group, slot) {
            Some(2 | 15 | 16 | 21 | 22) =>
                Some((GUARD_POSE, 0, 2)),
            Some(0 | 4 | 6 | 9..=11 | 17..=20 | 29 | 46 | 51 | 52 | 62 | 66 | 68..=70 | 75 | 80) =>
                Some((RAISE_SHIELD, 4, 4)),
            // 81207FB0 requests 2:3 from ordinary drawn movement or idle.
            _ if matches!((group, slot), (1, 0 | 46)) => Some((RAISE_SHIELD, 0, 2)),
            _ => None,
        };
        if variant == 0 && action::current(actor) == (32, 0)
            && let Some((clip, start, blend)) = entry
            && (crate::active(actor) || mhgu_sdk::weapon::style::remote::is_position_event_peer(crate::STYLE_ID, actor))
            && play(actor, clip, start, blend).is_some()
        {
            let vtable = crate::read(actor, 0);
            let set_guard: unsafe extern "C" fn(u32, u32) -> u32 = crate::read(vtable, 1592);
            return set_guard(actor, variant);
        }
    }
    original!(actor, variant)
}

pub(super) unsafe fn finish_guard_raise(actor: u32) {
    unsafe {
        if MotionFrame::sample(actor).complete()
            && source(actor, crate::read(actor, 1204)) == Some(RAISE_SHIELD)
        {
            play(actor, GUARD_POSE, 0, 2);
        }
    }
}

#[forge::hook(offset = 0x312ab4)]
unsafe fn weapon_parts(
    model: u32, kind: u32, actor: u32, grip: *mut u8, resting: *mut u8,
    heated: *mut u8, normal: *mut u8, open: *mut u8, closed: *mut u8,
    heated_rest: *mut u8, heated_grip: *mut u8,
) -> u32 {
    let result = original!(model, kind, actor, grip, resting, heated, normal,
        open, closed, heated_rest, heated_grip);
    unsafe {
        if model == crate::read::<u32>(actor, 9120) && let Some(angle) = reload_fold(actor) {
            open.write(1);
            closed.write(0);
            if crate::read::<u32>(model, 3848) != crate::read::<u32>(model, 3844) {
                fold_model(model, 1, 1, angle);
            }
            if crate::read::<u32>(model, 5104) == 11 || native!(0x953b10, model, 256 + 240) != 0 {
                fold_model(model, 0, 0, angle);
            }
        }
    }
    result
}

#[forge::hook(offset = 0x3082a8)]
unsafe fn clear_part_layer(model: u32, actor: u32, layer: u32) -> u32 {
    unsafe {
        if layer == 3 && actor != 0 && actor == crate::read::<u32>(model, 48)
            && model == crate::read::<u32>(actor, 9120)
            && crate::read::<u32>(model, 5104) != 11 && let Some(angle) = reload_fold(actor)
        {
            // GU 312728 pairs the open mesh with weapon-layer clip 240.
            // It normally clears the layer when the hunter plays a private clip.
            if native!(0x953b10, model, 256 + 240) != 0 {
                // 308210 takes its start frame in s0. Clip 240 advances on
                // its own clock, starting at zero regardless of hinge angle.
                part_fx::play_motion_layer(model, layer, 1, 240, 0., 0., false);
                return model;
            }
            if fold_model(model, 0, layer, angle).is_some() { return model; }
        }
    }
    original!(model, actor, layer)
}

#[forge::hook(offset = 0x11a9d08)]
unsafe fn draw_route(actor: u32, kind: u32) -> u32 {
    static DRAW: [u16; 3] = [action::GROUP, action::slot(crate::program::DRAW), 0];
    static SWEEP: [u16; 3] = [action::GROUP, action::slot(crate::program::DRAW_SWEEP), 0];
    // 81207C52 routes the ground draw chord to w09 state 29.
    if matches!(kind, 0 | 1 | 3) && unsafe { crate::active(actor) } {
        return if unsafe { ground_draw(actor) } == crate::program::DRAW_SWEEP {
            SWEEP.as_ptr() as u32
        } else {
            DRAW.as_ptr() as u32
        };
    }
    original!(actor, kind)
}

pub(super) fn install() {
    forge::install_hook!(forge::mem::text_addr(), draw_route);
    forge::install_hook!(forge::mem::text_addr(), guard_entry);
    forge::install_hook!(forge::mem::text_addr(), weapon_parts);
    forge::install_hook!(forge::mem::text_addr(), clear_part_layer);
}
