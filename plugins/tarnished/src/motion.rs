use crate::{battle, equipment, ruins, starscourge};
use mhgu_sdk::weapon::style::{
    PASS,
    action::NO_MOTION,
    part_motion::{Clip, Motions, OffhandTemplate, Pose, Socket},
};

pub const PRIVATE: u32 = 1 << 16;

pub unsafe extern "C" fn preload(actor: u32) {
    battle::clear(actor);
    if let Some(binding) = unsafe { equipment::resolve(actor) } {
        let set = binding.set;
        unsafe {
            set.motions.preload(0, set.graph.idle);
            set.media.shapes.preload();
            set.media.sounds.preload();
            set.media.effects.preload();
        }
    }
}

pub unsafe extern "C" fn encode(actor: u32, request: u32) -> u32 {
    let private = request >> 16 == 1;
    let fallback = if private { NO_MOTION } else { PASS };
    if !private && !(5001..=5004).contains(&request) {
        return PASS;
    }
    let Some(binding) = (unsafe { equipment::resolve(actor) }) else {
        return fallback;
    };
    let set = binding.set;
    let slot = match request {
        5001 => set.graph.idle,
        5002 => set.graph.transfer.draw,
        5003 => set.graph.transfer.sheathe,
        5004 => set.graph.walk,
        _ if request & 0xffff < 128
            && set
                .graph
                .find(set.graph.transfer.base(request as u8))
                .is_some() =>
        {
            request as u8
        }
        _ => return NO_MOTION,
    };
    unsafe { set.motions.encode(actor, 0, slot) }.map_or(fallback, u32::from)
}

pub unsafe extern "C" fn decode(actor: u32, packed: u32) -> u32 {
    if !(8..16).contains(&(packed >> 8)) {
        return PASS;
    }
    let Some(binding) = (unsafe { equipment::resolve(actor) }) else {
        return PASS;
    };
    let set = binding.set;
    if unsafe { set.motions.group(actor, packed as u16) }.is_none() {
        return PASS;
    }
    let slot = packed as u8 & 0x7f;
    if slot == set.graph.idle {
        5001
    } else if slot == set.graph.transfer.draw {
        5002
    } else if slot == set.graph.transfer.sheathe {
        5003
    } else if slot == set.graph.walk {
        5004
    } else if set.graph.find(set.graph.transfer.base(slot)).is_some() {
        PRIVATE | u32::from(slot)
    } else {
        PASS
    }
}

pub extern "C" fn ground_motion(slot: u16, phase: u8, motion: u32) -> bool {
    matches!(
        (slot, phase, motion),
        (1, 1, 5002) | (2, 1, 5003) | (3, 1, 5009) | (6, 2, 28)
    )
}

// Rigid swords inherit their full orientation from the hunter's wrist.
extern "C" fn rigid(_: Pose) -> Clip {
    Clip::NONE
}

fn socket(pose: Pose, hand: usize, frame: f32) -> Socket {
    let Some(binding) = (unsafe { equipment::displayed(pose.actor) }) else {
        return Socket {
            joint: 2,
            offset: [0., 0., -24.],
            rotation: [0., 0., 0., 1.],
            scale: 1.,
            blend_motion: false,
        };
    };
    let set = binding.set;
    let transfer = &set.graph.transfer;
    let back = set.back[hand];
    let mut held = set.hands[hand];
    let time = match pose.motion {
        5002 => frame,
        5003 => (transfer.sheathe_end - frame) * transfer.draw_end / transfer.sheathe_end,
        n if n >> 16 == 1 && transfer.base(n as u8) != n as u8 => {
            transfer.attack_start + transfer.attack_rate * frame
        }
        _ => return if pose.drawn { held } else { back },
    };
    if time < transfer.grab {
        return back;
    }
    // At contact the wrist and back transforms coincide. Change the parent
    // once, then expand around the grip while the blade clears the shoulder.
    let start = transfer.grab + 1.;
    let t = ((time - start) / (transfer.full_size - start)).clamp(0., 1.);
    held.scale = back.scale + (held.scale - back.scale) * t * t * (3. - 2. * t);
    held
}

extern "C" fn main_hand(pose: Pose, frame: f32, _: f32) -> Socket {
    socket(pose, 0, frame)
}
extern "C" fn off_hand(pose: Pose, frame: f32, _: f32) -> Socket {
    socket(pose, 1, frame)
}

pub static PRIMARY: Motions = Motions {
    banks: &[starscourge::BANK, ruins::BANK],
    select: rigid,
    socket: Some(main_hand),
};

pub static OFFHAND: OffhandTemplate = OffhandTemplate {
    motions: &Motions {
        banks: &[starscourge::BANK],
        select: rigid,
        socket: Some(off_hand),
    },
    overlay: None,
};
