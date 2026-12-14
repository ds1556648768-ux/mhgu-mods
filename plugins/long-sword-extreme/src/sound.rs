use mhfz_sdk::sound::Clock;
use mhgu_sdk::{hunter::Hunter, sound::Bank, weapon::style::feedback::PadBank};

static BANKS: [Bank; 3] = [
    Bank::new(c"sound\\se\\pl\\frontier_ls\\blade"),
    Bank::new(c"sound\\se\\pl\\frontier_ls\\common"),
    Bank::new(c"sound\\se\\pl\\frontier_ls\\weapon"),
];
pub(crate) static PAD: PadBank = PadBank::new(c"sound\\se\\pl\\frontier_ls\\feedback");

const TRACKS: &[u8] = include_bytes!("../target/assets/frontier_ls_sound.flse");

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
    unsafe { clock.update(actor, &BANKS, TRACKS, clip, frame, first) };
}

pub(super) unsafe fn blade(actor: u32, cue: u8) {
    if let Some(hunter) = unsafe { Hunter::from_raw(actor) } {
        BANKS[0].play_hunter(hunter, cue);
    }
}
pub(super) unsafe fn blade_at(actor: u32, cue: u8, position: [f32; 3]) {
    if let Some(hunter) = unsafe { Hunter::from_raw(actor) } {
        BANKS[0].play_hunter_at(hunter, cue, position);
    }
}

pub(super) unsafe fn common(actor: u32, cue: u8) {
    if let Some(hunter) = unsafe { Hunter::from_raw(actor) } {
        BANKS[1].play_hunter(hunter, cue);
    }
}

pub(super) unsafe fn weapon(actor: u32, cue: u8) {
    if let Some(hunter) = unsafe { Hunter::from_raw(actor) } {
        BANKS[2].play_hunter(hunter, cue);
    }
}

pub(super) unsafe fn release(actor: u32, tier: u8, position: [f32; 3]) {
    if let Some(hunter) = unsafe { Hunter::from_raw(actor) } {
        BANKS[0].play_hunter_at(hunter, 10 + tier, position);
    }
}
