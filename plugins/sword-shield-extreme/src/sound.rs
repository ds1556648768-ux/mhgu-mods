use mhfz_sdk::sound::Clock;
use mhgu_sdk::{hunter::Hunter, sound::Bank, weapon::style::feedback::PadBank};

static BANKS: [Bank; 3] = [
    Bank::new(c"sound\\se\\pl\\frontier_sns\\blade"),
    Bank::new(c"sound\\se\\pl\\frontier_sns\\common"),
    Bank::new(c"sound\\se\\pl\\frontier_sns\\weapon"),
];
const TRACKS: &[u8] = include_bytes!("../target/assets/frontier_sns_sound.flse");

pub(super) static PAD: PadBank = PadBank::new(cr"sound\se\pl\frontier_sns\feedback");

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
