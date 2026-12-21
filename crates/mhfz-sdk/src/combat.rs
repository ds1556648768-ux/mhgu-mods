//! Frontier attack, guard and evade timing on GU's motion clock.

/// Guard contacts may arrive during the controller callback. Publish outside
/// the borrowed battle state, retaining monster priority and the last frame.
#[cfg(all(target_arch = "arm", target_endian = "little"))]
pub mod blocks {
    use mhgu_sdk::{
        hunter::party::HunterStates,
        weapon::style::guard::{self, Contact},
    };
    static PENDING: HunterStates<Option<(Contact, f32)>> = HunterStates::new(|| None);

    /// # Safety
    /// Called only by GU while the incoming hit and motion frame are live.
    pub unsafe extern "C" fn record(actor: u32) {
        let monster = unsafe { guard::is_monster_contact(actor) };
        let frame = unsafe { ((actor + 1280) as *const f32).read() };
        PENDING.with(actor, |slot| {
            let contact = if monster || matches!(slot, Some((Contact::Monster, _))) {
                Contact::Monster
            } else {
                Contact::Other
            };
            *slot = Some((contact, frame));
        });
    }

    pub fn take(actor: u32) -> Option<(Contact, f32)> {
        PENDING.with(actor, Option::take)
    }

    pub fn clear(actor: u32) {
        PENDING.remove(actor);
    }
}

/// In 81744DA0, precise guard grants four 30 Hz ticks at contact.
pub const PRECISE_GUARD_IMPACT: f32 = 8.;

/// How a guard-success entry event writes its protection frames to GU's clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GuardProtectionMode {
    /// Take `max(current, frames)` (FZ 81817392).
    Grant,
    /// Overwrite the invulnerability timer directly (FZ `+1262` write).
    Set,
}

/// Protection from the success animation's entry event. Frontier handles
/// the stance's events before it branches, so this runs on the next FZ tick.
pub struct GuardSuccessProtection {
    wait: f32,
    frames: f32,
    mode: GuardProtectionMode,
}

impl GuardSuccessProtection {
    /// Delay protection across the source tick containing the guard transition.
    pub fn grant(entry_delta: f32, frames: f32) -> Self {
        Self::new(entry_delta, frames, GuardProtectionMode::Grant)
    }

    /// Delay a direct-overwrite protection write across the guard transition tick.
    pub fn set(entry_delta: f32, frames: f32) -> Self {
        Self::new(entry_delta, frames, GuardProtectionMode::Set)
    }

    /// For an in-place guard whose authored branch already runs on the source tick.
    pub const fn grant_next_tick(frames: f32) -> Self {
        Self {
            wait: 2.,
            frames,
            mode: GuardProtectionMode::Grant,
        }
    }

    fn new(entry_delta: f32, frames: f32, mode: GuardProtectionMode) -> Self {
        // Finish the source tick containing the transition, then advance one tick.
        Self {
            wait: 4. - entry_delta.clamp(0., 2.),
            frames,
            mode,
        }
    }

    pub fn advance(&mut self, delta: f32) -> Option<(GuardProtectionMode, f32)> {
        self.wait -= delta;
        (self.wait <= 0.).then(|| (self.mode, (self.frames + self.wait).max(0.)))
    }

    /// Advance a pending guard protection timer and apply it to GU's evade
    /// invulnerability clock once ready.
    ///
    /// # Safety
    /// The actor must be a live, equipped GU hunter on the game thread.
    #[cfg(all(target_arch = "arm", target_endian = "little"))]
    pub unsafe fn update(slot: &mut Option<Self>, actor: u32, delta: f32) {
        if let Some((mode, frames)) = slot.as_mut().and_then(|p| p.advance(delta)) {
            unsafe {
                match mode {
                    GuardProtectionMode::Grant => {
                        mhgu_sdk::weapon::style::movement::grant_evade_invulnerability(
                            actor, frames,
                        );
                    }
                    GuardProtectionMode::Set => {
                        mhgu_sdk::weapon::style::movement::set_evade_invulnerability(actor, frames);
                    }
                }
                mhgu_sdk::weapon::style::movement::grant_body_push_ignore(actor, frames);
            }
            *slot = None;
        }
    }
}

/// Extend full hitstop for a Frontier GP and pause the guard protection
/// countdown across that stop (FZ 816F7328 / 81820D7A / 81820BD4).
///
/// # Safety
/// The actor must be a live, equipped GU hunter on the game thread.
#[cfg(all(target_arch = "arm", target_endian = "little"))]
pub unsafe fn apply_guard_hitstop(actor: u32, stop_ticks: u8) {
    if stop_ticks != 0 && unsafe { mhgu_sdk::weapon::style::guard::is_monster_contact(actor) } {
        let remaining = unsafe {
            mhgu_sdk::combat::melee::extend_full_hitstop(
                actor,
                f32::from(stop_ticks) * 2.,
            )
        };
        unsafe {
            let protection = remaining + PRECISE_GUARD_IMPACT;
            mhgu_sdk::weapon::style::movement::grant_evade_invulnerability(actor, protection);
            mhgu_sdk::weapon::style::movement::grant_body_push_ignore(actor, protection);
        }
    }
}

/// Convert the 30 Hz attacker stop from SDT byte 29 to GU scene frames.
pub const fn attacker_hitstop_frames(source_ticks: u8) -> u8 {
    source_ticks.saturating_mul(2)
}

/// Request the SDT duration on contacts where GU applies a stop.
pub const fn attacker_hitstop(source_ticks: u8) -> u8 {
    mhgu_sdk::combat::hitstop::exact_frames(attacker_hitstop_frames(source_ticks))
}

/// Convert SDT delay and duration to GU contact clock units. 8183F4DE
/// truncates them to FZ ticks. 817006A6 activates one tick after delay
/// reaches zero and spends the first duration tick there; GU 16919C
/// activates on reaching zero and first spends duration on the next tick.
pub fn contact_window(delay: u16, duration: u16) -> (f32, f32) {
    let delay = f32::from(delay & !1);
    let duration = f32::from(duration & !1);
    let activation_tick = if delay > 0. { 2. } else { 0. };
    (
        delay + activation_tick,
        (duration - activation_tick).max(0.),
    )
}

/// FZ 816FD8A2 consumes the first matching contact of either blade, even
/// when the effective hitzone is soft enough to keep swinging.
#[cfg(all(target_arch = "arm", target_endian = "little"))]
pub extern "C" fn deflection(factor: f32) -> mhgu_sdk::weapon::style::rules::Deflection {
    use mhgu_sdk::weapon::style::rules::Deflection;
    if factor < 0.23 {
        Deflection::Recoil
    } else {
        Deflection::CloseWindow
    }
}

/// Extra motion frames for Frontier guard windows. GU 2F4A2C applies the
/// stronger Guard skill first, including the two compound skills.
///
/// # Safety
/// The actor must be a live, equipped GU hunter on the game thread.
#[cfg(all(target_arch = "arm", target_endian = "little"))]
pub unsafe fn guard_bonus_frames(actor: u32) -> u16 {
    use mhgu_sdk::hunter::has_skill;
    if [168, 279, 297]
        .into_iter()
        .any(|id| unsafe { has_skill(actor, id) })
    {
        4
    } else if unsafe { has_skill(actor, 169) } {
        2
    } else {
        0
    }
}

/// Base GU clock frames for Frontier evades that opt into GU balance tuning.
pub const GU_EVADE_BASE_FRAMES: f32 = 18.;

/// Extra GU clock frames for a Frontier action that benefits from Evasion.
///
/// # Safety
/// The actor must be a live, equipped GU hunter on the game thread.
#[cfg(all(target_arch = "arm", target_endian = "little"))]
pub unsafe fn evade_bonus_frames(actor: u32) -> f32 {
    match unsafe { mhgu_sdk::hunter::evasion_level(actor) } {
        2.. => 10.,
        1 => 6.,
        _ => 0.,
    }
}

/// Frontier integrates ordinary steps once per logic tick. Weapon-specific
/// windows start after the motion blend and may scale by the playhead advance.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum EvadeClock {
    Common,
    WeaponTick,
    WeaponMotion,
}

/// Signed local-axis travel from FZ 817CC02A, 81811B0C or 81811C5E.
#[cfg_attr(not(all(target_arch = "arm", target_endian = "little")), allow(dead_code))]
pub struct EvadeDistance {
    side: bool,
    distance: f32,
    start: f32,
    end: f32,
}

impl EvadeDistance {
    pub fn side(distance: f32, start: f32, end: f32) -> Self {
        Self {
            side: true,
            distance,
            start,
            end,
        }
    }

    pub fn forward(distance: f32, start: f32, end: f32) -> Self {
        Self {
            side: false,
            distance,
            start,
            end,
        }
    }

    #[cfg(all(target_arch = "arm", target_endian = "little"))]
    fn portion(&self, frame: f32, next: f32, elapsed: f32) -> f32 {
        let overlap = next.min(self.end) - frame.max(self.start);
        if next <= frame || overlap <= 0. || elapsed <= 0. {
            return 0.;
        }
        self.distance / (self.end - self.start) * elapsed * (overlap / (next - frame))
    }

    /// Apply once per local private-action update. 81811C5E scales by the
    /// playhead advance; the other two helpers run once per 30 Hz logic tick.
    /// # Safety
    /// The actor must be the live local quest hunter.
    #[cfg(all(target_arch = "arm", target_endian = "little"))]
    pub unsafe fn apply(
        &self,
        actor: u32,
        sample: mhgu_sdk::motion::MotionFrame,
        clock: EvadeClock,
    ) {
        use mhgu_sdk::{hunter, weapon::style::movement};
        if clock != EvadeClock::Common && sample.blend > 0. {
            return;
        }
        if sample.frame >= self.end || sample.next <= self.start || sample.next <= sample.frame {
            return;
        }
        if ![166, 267, 285, 318]
            .into_iter()
            .any(|id| unsafe { hunter::has_skill(actor, id) })
        {
            return;
        }
        let elapsed = if clock == EvadeClock::WeaponMotion {
            sample.next - sample.frame
        } else {
            (unsafe { movement::motion_frames(actor) }) * 0.5
        };
        let delta = self.portion(sample.frame, sample.next, elapsed);
        let (side, forward) = if self.side { (delta, 0.) } else { (0., delta) };
        unsafe { movement::displace_horizontal(actor, side, forward) };
    }
}

/// GU launch directions eligible for the FZ drawn recovery (817E9CB4 / 817EAA30).
///
/// # Safety
/// The actor must be a live GU quest hunter on the game thread.
#[cfg(all(target_arch = "arm", target_endian = "little"))]
pub unsafe fn knockback_recovery(
    actor: u32,
    current: (u16, u16),
    drawn: bool,
    input: &mhgu_sdk::weapon::style::Input,
    states: [u8; 2],
) -> Option<u8> {
    unsafe { knockback_recovery_with_air(actor, current, drawn, input, states, None) }
}

/// A weapon can also recover during the launch above FZ's floor + 150 boundary.
/// # Safety
/// The actor and input must be the local quest hunter's current dispatcher sample.
#[cfg(all(target_arch = "arm", target_endian = "little"))]
pub unsafe fn knockback_recovery_with_air(
    actor: u32,
    current: (u16, u16),
    drawn: bool,
    input: &mhgu_sdk::weapon::style::Input,
    states: [u8; 2],
    air: Option<u8>,
) -> Option<u8> {
    use core::sync::atomic::{AtomicU32, Ordering::Relaxed};
    use mhgu_sdk::weapon::style::movement;

    // Only the local quest controller reads inputs. Phase 0 starts a new launch.
    static PENDING: AtomicU32 = AtomicU32::new(0);
    if !drawn
        || !matches!(current, (64, 6 | 7))
        || unsafe { ((actor + 5078) as *const i16).read() } <= 0
    {
        PENDING.store(0, Relaxed);
        return None;
    }
    unsafe {
        let phase = ((actor + 5) as *const u8).read();
        let pressed = input.command(3);
        let held = ((actor + 5108) as *const u16).read() & 0x80 != 0;
        let address = forge_sys::mem::forge_mem_getMainTextAddr() + 0x53a058;
        let motion: unsafe extern "C" fn(u32) -> u32 = core::mem::transmute(address as usize);
        match phase {
            1 => {
                let height = ((actor + 68) as *const f32).read() - ((actor + 4336) as *const f32).read();
                if pressed && height >= 150. && let Some(id) = air
                    && matches!(motion(actor), 1013 | 1014 | 1019 | 1020)
                    && movement::has_evade_stamina(actor, 150.)
                {
                    PENDING.store(0, Relaxed);
                    return Some(id);
                }
                // FZ 81213142 accepts recovery below floor + 150. GU 2BB164
                // updates the floor while descending, then attaches at landing.
                // Keep a near-ground press until that attachment has completed.
                if pressed
                    && ((actor + 4116) as *const f32).read() <= 0.
                    && ((actor + 9512) as *const f32).read() <= 0.
                    && height < 150.
                    && matches!(motion(actor), 1013 | 1014 | 1019 | 1020)
                {
                    PENDING.store(actor, Relaxed);
                }
                None
            }
            2 if ((actor + 11988) as *const u8).read() != 0 && motion(actor) == 1015 => {
                let queued = PENDING.swap(0, Relaxed) == actor;
                ((pressed || held || queued) && movement::has_evade_stamina(actor, 150.))
                    .then_some(states[usize::from(current.1 - 6)])
            }
            _ => {
                PENDING.store(0, Relaxed);
                None
            }
        }
    }
}

pub struct HitWindow {
    pub delay: f32,
    pub duration: f32,
}

impl HitWindow {
    /// A zero start is relative to the action event. Other rows use the clip frame.
    pub fn new(start: u16, length: u16, frame: f32, late: f32) -> Option<Self> {
        let until_start = if start == 0 {
            -late
        } else {
            f32::from(start) - frame
        };
        let duration = f32::from(length) + until_start.min(0.);
        (duration > 0.).then_some(Self {
            delay: until_start.max(0.),
            duration,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{GuardProtectionMode, GuardSuccessProtection};

    #[test]
    fn guard_success_protection_preserves_delay_and_write_mode() {
        let mut grant = GuardSuccessProtection::grant(1., 14.);
        assert_eq!(grant.advance(2.), None);
        assert_eq!(grant.advance(1.), Some((GuardProtectionMode::Grant, 14.)));

        let mut set = GuardSuccessProtection::set(2., 10.);
        assert_eq!(set.advance(1.), None);
        assert_eq!(set.advance(1.5), Some((GuardProtectionMode::Set, 9.5)));

        let mut in_place = GuardSuccessProtection::grant_next_tick(12.);
        assert_eq!(in_place.advance(1.), None);
        assert_eq!(in_place.advance(1.), Some((GuardProtectionMode::Grant, 12.)));
    }
}
