use alloc::vec::Vec;
use mhfz_sdk::sound::Clock;
use mhgu_sdk::{
    hunter::{
        self, ContactSound, Hunter,
        party::{self, Member},
    },
    sound::Bank,
    sync::Shared,
    weapon::style::{feedback::PadBank, remote::Roster},
};

static BANKS: [Bank; 5] = [
    Bank::new(c"sound\\se\\pl\\frontier_gl\\blade"),
    Bank::new(c"sound\\se\\pl\\frontier_gl\\common"),
    Bank::new(c"sound\\se\\pl\\frontier_gl\\weapon"),
    Bank::new(cr"sound\se\pl\frontier_gl\voice_m"),
    Bank::new(cr"sound\se\pl\frontier_gl\voice_f"),
];
pub(crate) static PAD: PadBank = PadBank::new(c"sound\\se\\pl\\frontier_gl\\feedback");

const TRACKS: &[u8] = include_bytes!("../target/assets/frontier_gl_sound.flse");

struct Blast {
    owner: Member,
    area: u8,
    remaining: f32,
    cue: u8,
    position: [f32; 3],
}
static BLASTS: Shared<Vec<Blast>> = Shared::new(Vec::new());

pub(super) fn clear_blasts() {
    BLASTS.with(Vec::clear);
}

pub(super) unsafe fn blast(owner: u32, ticks: u8, cue: u8, position: [f32; 3]) {
    let area = unsafe { hunter::area(owner) };
    let Some(owner) = party::member(owner) else {
        return;
    };
    BLASTS.with(|pending| {
        pending.push(Blast {
            owner,
            area,
            remaining: f32::from(ticks) * 2.,
            cue,
            position,
        })
    });
}

pub(super) unsafe fn advance(frames: f32, roster: Option<&Roster>, area: Option<u8>) {
    BLASTS.with(|pending| {
        pending.retain_mut(|blast| {
            if area != Some(blast.area)
                || !roster.is_some_and(|r| r.get(blast.owner.index()) == Some(blast.owner))
                || unsafe { hunter::area(blast.owner.actor) } != blast.area
            {
                return false;
            }
            blast.remaining -= frames;
            if blast.remaining > 0. {
                return true;
            }
            if let Some(hunter) = unsafe { Hunter::from_raw(blast.owner.actor) } {
                BANKS[1].play_hunter_at(hunter, blast.cue, blast.position);
            }
            false
        })
    });
}

pub(super) unsafe fn ignition(actor: u32) {
    // FZ 81FC9E0A: effect 41/0 uses common cue 101 for player weapon 9.
    if let Some(hunter) = unsafe { Hunter::from_raw(actor) } {
        BANKS[1].play_hunter(hunter, 101);
    }
}

pub(super) unsafe fn first_chamber(actor: u32) {
    // 8174A95C only routes FZ models 3718, 3719 and 4037 to their special bank.
    // GU gunlances use the ordinary w09 (818DD2DC) request.
    if let Some(hunter) = unsafe { Hunter::from_raw(actor) } {
        BANKS[0].play_hunter(hunter, 3);
    }
}

/// 824F02EC and 824F0504, indexed by the same type as the blade particle.
pub(super) unsafe fn blade(actor: u32, row: u8, alternate: &mut bool) -> u8 {
    let opening = [1, 1, 11, 13, 15, 17, 1, 1][usize::from(row)];
    let model_sound = opening == 1 && *alternate;
    if opening == 1 {
        *alternate = !*alternate;
    }
    if let Some(hunter) = unsafe { Hunter::from_raw(actor) } {
        if model_sound {
            BANKS[2].play_hunter(hunter, 28);
        } else {
            BANKS[0].play_hunter(hunter, opening);
        }
    }
    opening - 1
}

pub(super) unsafe fn blade_release(actor: u32, cue: u8) {
    if let Some(hunter) = unsafe { Hunter::from_raw(actor) } {
        BANKS[0].play_hunter(hunter, cue);
    }
}

pub(super) unsafe fn full_burst(actor: u32) {
    // FZ 81203B46 plays once per simultaneous group or sequential shot.
    if let Some(hunter) = unsafe { Hunter::from_raw(actor) } {
        BANKS[2].play_hunter(hunter, 13);
    }
}

pub(super) unsafe fn preload() {
    unsafe { PAD.preload() };
    for bank in &BANKS {
        unsafe { bank.preload() };
    }
}

pub(super) unsafe fn update(
    clock: &mut Clock,
    actor: u32,
    clip: Option<u16>,
    frame: f32,
    first: Option<f32>,
) {
    let Some(hunter) = (unsafe { Hunter::from_raw(actor) }) else {
        return;
    };
    unsafe {
        clock.update_with(TRACKS, clip, frame, first, |bank, cue| match bank {
            3 => hunter.play_contact_sound(ContactSound::Footstep(cue)),
            4 => match cue {
                0 => hunter.play_contact_sound(ContactSound::Armour),
                3 => hunter.play_contact_sound(ContactSound::ArmArmour),
                4 => hunter.play_contact_sound(ContactSound::WaistArmour),
                _ => {}
            },
            2 if cue >= 32 => {
                let female = hunter.is_female();
                BANKS[3 + usize::from(female)].play_hunter(hunter, cue);
            }
            0..=2 => BANKS[usize::from(bank)].play_hunter(hunter, cue),
            _ => {}
        });
    }
}
