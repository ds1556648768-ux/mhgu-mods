use crate::with_state;
use mhgu_sdk::monster::context::MonsterContext;

const ATTACK: [f32; 8] = [12.000000, 12.125000, 12.375000, 12.500000, 12.625000, 12.875000, 13.250000, 14.000000];
// Keep quest rank 113 for its coupled stagger/status thresholds. Override only incoming damage.
const DEFENSE: [f32; 8] = [0.3; 8];
const GU_ATTACK: f32 = 14.0;
const GU_DEFENSE: f32 = 0.7;
const ACTOR_STATUS: usize = 5160;
const DEFENSE_SLOT: usize = 904;

pub extern "C" fn apply(ctx: &MonsterContext<'_>) -> f32 {
    let phase = with_state(ctx, |state| usize::from(state.phase - 1));
    let status = unsafe { *((ctx.actor_address() as usize + ACTOR_STATUS) as *const usize) };
    if status != 0 {
        // The SDK invokes this callback after native C0528 restores both
        // coefficients. Replace the template's base portion once. Retain any
        // native modifiers C0528 applied, including the state multiplier.
        let defense = (status + DEFENSE_SLOT) as *mut f32;
        unsafe { defense.write(defense.read() * (DEFENSE[phase] / GU_DEFENSE)) };
    }
    ctx.attack_rate() * (ATTACK[phase] / GU_ATTACK - 1.)
}

pub fn refresh(ctx: &MonsterContext<'_>) {
    let changed = with_state(ctx, |state| {
        let changed = state.applied_difficulty != state.phase;
        state.applied_difficulty = state.phase;
        changed
    });
    if changed {
        // Refresh after a form change on every console. The resident SDK
        // callback also scales subsequent native recalculations of C0528.
        let refresh: unsafe extern "C" fn(u32) -> u32 =
            unsafe { core::mem::transmute((forge::mem::text_addr() + 0xc0528) as usize) };
        unsafe { refresh(ctx.actor_address()) };
    }
}
