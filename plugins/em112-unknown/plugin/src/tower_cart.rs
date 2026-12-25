//! Route summit faints from the two installed m72 hunts to its antechamber.
use mhgu_sdk::hunter::Hunter;

const QUESTS: [u32; 1] = [11023605];
const TOWER: u8 = 72;
const SUMMIT: u8 = 1;
const ANTECHAMBER: u8 = 10;

const QUEST_SYSTEM: u32 = 0x188ad90;
const SCENE_SYSTEM: u32 = 0x188ca48;
const STAGE_SYSTEM: u32 = 0x18977a0;
const ACTIVE_QUEST: u32 = 164;
const QUEST_NUMBER: u32 = 8;
const QUEST_MAP: u32 = 16;
const CURRENT_AREA: u32 = 73;
const NEXT_AREA: u32 = 74;
const PREVIOUS_AREA: u32 = 75;
const AREA_MOVE_FLAGS: u32 = 420;
const CART_FLAGS: u32 = 0x0e;

fn singleton(offset: u32) -> u32 {
    unsafe { ((forge::mem::text_addr() + offset) as *const u32).read() }
}

fn target_quest() -> bool {
    let quest_system = singleton(QUEST_SYSTEM);
    if quest_system == 0 {
        return false;
    }
    let desc = unsafe { ((quest_system + ACTIVE_QUEST) as *const u32).read() };
    desc != 0
        && QUESTS.contains(&unsafe { ((desc + QUEST_NUMBER) as *const u32).read() })
        && unsafe { ((desc + QUEST_MAP) as *const u8).read() } == TOWER
}

fn moving_after_cart(stage: u32) -> bool {
    // GU 3AE550 uses 0x0E when the local faint leaves the hunt running.
    // Ordinary area movement uses 0x02 and a Farcaster uses 0x06.
    stage != 0 && unsafe { ((stage + AREA_MOVE_FLAGS) as *const u32).read() } & CART_FLAGS == CART_FLAGS
}

#[forge::hook(offset = 0x69fb68)]
unsafe fn move_area(transition: u32) -> u32 {
    if unsafe { ((transition + 5) as *const u8).read() } == 0 && target_quest() {
        let scene = singleton(SCENE_SYSTEM);
        if scene != 0 && unsafe { ((scene + CURRENT_AREA) as *const u8).read() } == SUMMIT
            && unsafe { ((scene + NEXT_AREA) as *const u8).read() } != SUMMIT {
            crate::particle::stop_all();
            // Monster ticks can be suspended during a local area load.
            crate::STATES.with(|states| {
                for state in states.values_mut() { state.left_summit = true; }
            });
        }
    }
    // 69F9FC has chosen the camp. The first 69FB68 step has yet to queue the
    // area load, propagate the destination or update the player's area.
    if unsafe { ((transition + 5) as *const u8).read() } == 0
        && moving_after_cart(singleton(STAGE_SYSTEM))
        && target_quest()
    {
        let scene = singleton(SCENE_SYSTEM);
        if scene != 0
            && unsafe { ((scene + CURRENT_AREA) as *const u8).read() } == SUMMIT
            && unsafe { ((scene + NEXT_AREA) as *const u8).read() } == 0
            && unsafe { Hunter::local() }.is_some_and(|hunter| hunter.area() == SUMMIT)
        {
            unsafe { ((scene + NEXT_AREA) as *mut u8).write(ANTECHAMBER) };
        }
    }

    original!(transition)
}

#[forge::hook(offset = 0x50049c)]
unsafe fn cart_spawn(stage: u32, area: u32, variant: u32, position: u32, yaw: u32) -> u32 {
    if area == 0 && moving_after_cart(stage) && target_quest() {
        let scene = singleton(SCENE_SYSTEM);
        if scene != 0 && unsafe { ((scene + NEXT_AREA) as *const u8).read() } == ANTECHAMBER {
            let current = unsafe { ((scene + CURRENT_AREA) as *const u8).read() };
            let previous = unsafe { ((scene + PREVIOUS_AREA) as *const u8).read() };
            // The native lookup uses camp at both transition start and final
            // placement (6A0BCC). Read the same SIS arrival from the new area.
            if current == SUMMIT || (current == ANTECHAMBER && previous == SUMMIT) {
                return original!(stage, u32::from(ANTECHAMBER), variant, position, yaw);
            }
        }
    }

    original!(stage, area, variant, position, yaw)
}

pub(crate) fn install() {
    let base = forge::mem::text_addr();
    forge::install_hook!(base, cart_spawn);
    forge::install_hook!(base, move_area);
}
