use mhfz_sdk::sound::Clock;
use mhgu_sdk::{hunter::Hunter, sound::Bank, weapon::style::feedback::PadBank};

static BANKS: [Bank; 3] = [
    Bank::new(c"sound\\se\\pl\\frontier_sa\\blade"),
    Bank::new(c"sound\\se\\pl\\frontier_sa\\common"),
    Bank::new(c"sound\\se\\pl\\frontier_sa\\weapon"),
];
const TRACKS: &[u8] = include_bytes!("../target/assets/frontier_sa_sound.flse");

pub(super) static PAD: PadBank = PadBank::new(cr"sound\se\pl\frontier_sa\feedback");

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

pub unsafe fn sheathe(actor: u32) {
    if let Some(hunter) = unsafe { Hunter::from_raw(actor) } {
        BANKS[0].play_hunter(hunter, 2);
    }
}

pub(super) unsafe fn effect(actor: u32, bank: usize, cue: u8) {
    if let Some(hunter) = unsafe { Hunter::from_raw(actor) } {
        BANKS[bank].play_hunter(hunter, cue);
    }
}

pub(super) unsafe fn phial_burst(actor: u32, cue: u8, center: [f32; 3]) {
    if let Some(hunter) = unsafe { Hunter::from_raw(actor) } {
        BANKS[0].play_hunter_at(hunter, 1, center);
        BANKS[1].play_hunter_at(hunter, cue, center);
    }
}
