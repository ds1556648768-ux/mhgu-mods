use crate::program::{self, param};
use mhgu_sdk::{
    combat::melee::PartContact,
    hunter::party::HunterStates,
    weapon::style::{
        hud::{GaugePlate, METER_SPRITES, Meter, MeterSprite, MeterTrack, Signal},
        movement,
    },
};

const UNIT: u16 = param(1420);
const SEGMENTS: u16 = param(1422);
const CAP: u16 = UNIT * SEGMENTS;
const DANCE_FLASH_PERIOD: u16 = 109;
pub static ART: GaugePlate =
    GaugePlate::new(0x465a5446, cr"GUI\frontier_tf\gauge", [0.; 4]).with_cells(32, [144, 72]);
#[derive(Clone, Copy)]
struct EvadedStrike {
    serial: u16,
    power: Option<u16>,
    bonus: bool,
}

#[derive(Default)]
struct Gauges {
    actor: u32,
    form: u8,
    combo: u16,
    ex: u16,
    shown_combo: u16,
    shown_ex: u16,
    frame_remainder: f32,
    ex_flash: u16,
    dance_hits: Option<u8>,
    dance_flash: u16,
    decay: f32,
    decay_max: f32,
    evade_bonus: f32,
    evade_bonus_pulse: crate::fx::EvadeBonusLights,
    landed_hit: bool,
    resonance: f32,
    resonance_peak: f32,
    ex_enabled: bool,
    evaded: [Option<EvadedStrike>; 32],
}
const EMPTY: Gauges = Gauges {
    actor: 0,
    form: program::INITIAL_FORM,
    combo: 0,
    ex: 0,
    shown_combo: 0,
    shown_ex: 0,
    frame_remainder: 0.,
    ex_flash: 0,
    dance_hits: None,
    dance_flash: 0,
    decay: 0.,
    decay_max: 0.,
    evade_bonus: 0.,
    evade_bonus_pulse: crate::fx::EvadeBonusLights::new(),
    landed_hit: false,
    resonance: 0.,
    resonance_peak: 0.,
    ex_enabled: true,
    evaded: [None; 32],
};
static GAUGES: HunterStates<Gauges> = HunterStates::new(|| EMPTY);

pub fn remove(actor: u32) {
    GAUGES.remove(actor);
}

impl Gauges {
    fn tier(&self) -> u16 {
        self.combo / UNIT
    }
    fn build(&mut self, base: u32, evade: bool) {
        let level = u32::from(self.tier());
        let levels = u32::from(SEGMENTS);
        let timer =
            (level * u32::from(param(1514)) + (levels - level) * u32::from(param(1512))) / levels;
        self.decay = (timer * 2) as f32;
        self.decay_max = self.decay;
        self.combo = self
            .combo
            .saturating_add(
                (base * u32::from(param(if evade { 1506 } else { 1504 })) / 1000) as u16,
            )
            .min(CAP);
        if !self.ex_enabled && self.resonance == 0. {
            return;
        }
        self.ex = self
            .ex
            .saturating_add((base * u32::from(program::gain(self.tier(), evade)) / 1000) as u16)
            .min(CAP);
    }

    // 81ECA62C eases the displayed halfwords by a rounded-up eighth of
    // the remaining distance each tick and switches to exact values in resonance.
    fn update_display(&mut self, resonating: bool) {
        let approach = |from: u16, to: u16| {
            if resonating {
                to
            } else if from <= to {
                from + (to - from).div_ceil(8)
            } else {
                from - (from - to).div_ceil(8)
            }
        };
        self.shown_combo = approach(self.shown_combo, self.combo);
        self.shown_ex = approach(self.shown_ex, self.ex);
    }
}

pub fn reset(actor: u32) {
    GAUGES.with(actor, |g| *g = Gauges { actor, ..EMPTY });
}
pub fn form(actor: u32, form: u8) {
    GAUGES.with(actor, |g| g.form = form);
}
pub fn start_dance(actor: u32) {
    GAUGES.with(actor, |g| {
        g.dance_hits = Some(0);
        g.dance_flash = 0;
    });
}
// 81ECA402 gives form changes and dodges a quarter-speed clock. While
// airborne, the launch clips have a further quarter rate and attacks a half rate.
pub fn tick(
    actor: u32,
    elapsed: f32,
    id: Option<u8>,
    clip: u16,
    airborne: bool,
    public_slow: bool,
    dance_hits: Option<u8>,
) {
    let pulse_actor = GAUGES.with(actor, |g| {
        g.dance_hits = dance_hits;
        // 81ED20A8, 81ED2022 and 81ED1F1C disable EX gain throughout the fist dance.
        g.ex_enabled = !matches!(id, Some(57 | 58 | 118..=126 | 137 | 138));
        if g.evade_bonus > 0. {
            g.evade_bonus = if unsafe { mhgu_sdk::weapon::style::action::weapon_drawn(g.actor) } {
                (g.evade_bonus - elapsed).max(0.)
            } else {
                0.
            };
        }
        let pulse = g.evade_bonus_pulse.advance(g.evade_bonus > 0., elapsed);
        let slow = public_slow
            || matches!(
                id,
                Some(6 | 7 | 35 | 39 | 46 | 59 | 63 | 67 | 75..=81 | 84 | 85 | 100..=113 | 136 | program::SPRINT)
            );
        let air_rate = if !airborne {
            1.
        } else if matches!(
            (id, clip),
            (Some(11 | 23), 1022)
                | (Some(12), 1023)
                | (Some(40 | 114), 1024)
                | (Some(41 | 115), 1025)
                | (Some(42 | 116), 1026)
                | (Some(43 | 117), 1027)
        ) {
            0.25
        } else {
            0.5
        };
        g.frame_remainder += elapsed;
        while g.frame_remainder >= 2. {
            g.frame_remainder -= 2.;
            let resonating = g.resonance > 0.;
            if resonating {
                g.build(u32::from(CAP), false);
            }
            g.update_display(resonating);
            g.ex_flash = (g.ex_flash + 1) % 60;
            // 81ECA62C advances bank 4, selector 33 by two source frames.
            g.dance_flash = if dance_hits.is_some_and(|hits| u16::from(hits) >= param(1474)) {
                (g.dance_flash + 2) % DANCE_FLASH_PERIOD
            } else {
                0
            };
            // 81ECA62C samples the display target before clearing expired C.
            if g.decay > 0. {
                if !resonating {
                    g.decay = (g.decay - 2. * air_rate * if slow { 0.25 } else { 1. }).max(0.);
                }
            } else {
                g.combo = 0;
            }
            g.resonance = (g.resonance - 2.).max(0.);
        }
        pulse.then_some(g.actor)
    });
    if let Some(actor) = pulse_actor {
        crate::fx::evade_bonus_pulse(actor);
    }
}

pub extern "C" fn evade_contact(scene: &mhgu_sdk::combat::collision::attack::AttackScene<'_>) {
    let actor = scene.owner();
    let invulnerable = unsafe { movement::evade_invulnerability_remaining(actor) } > 0.;
    let show_bonus = GAUGES.with(actor, |g| {
        if g.actor != actor {
            return false;
        }
        let mut show_bonus = false;
        // FZ 81F04B82 consumes the two pending results independently.
        for i in 0..g.evaded.len() {
            let Some(mut strike) = g.evaded[i] else {
                continue;
            };
            let live = scene.strike_is_live(strike.serial);
            if !live && let Some(power) = strike.power.take() {
                g.build(u32::from(power) * 15 / 2, true);
            }
            if !invulnerable && strike.bonus {
                g.evade_bonus = 2. * f32::from(param(1446));
                g.evade_bonus_pulse.reset();
                show_bonus = true;
                strike.bonus = false;
            }
            g.evaded[i] = (live || strike.bonus).then_some(strike);
        }
        if !invulnerable {
            return show_bonus;
        }
        let (group, slot) = unsafe { mhgu_sdk::weapon::style::action::current(actor) };
        // mhfdat +2240, weapon 11, row flag +14 bit 0 (81ED083E).
        let buff = matches!(
            mhgu_sdk::weapon::style::action::custom_id(group, slot),
            Some(6 | 7 | 77 | 80 | 84 | 85 | 100..=111 | 136 | 149..=152)
        );
        scene.visit_body_hits(|serial, power| {
            if power == 0
                || g.evaded
                    .iter()
                    .flatten()
                    .any(|strike| strike.serial == serial)
            {
                return;
            }
            if let Some(slot) = g.evaded.iter_mut().find(|slot| slot.is_none()) {
                *slot = Some(EvadedStrike {
                    serial,
                    power: Some(power),
                    bonus: buff,
                });
            }
        });
        false
    });
    if show_bonus && unsafe { mhgu_sdk::weapon::style::action::weapon_drawn(actor) } {
        crate::fx::evade_bonus(actor);
    }
}
pub fn sample(actor: u32) -> mhgu_sdk::weapon::style::remote::PositionSample {
    GAUGES
        .try_with(actor, |g| mhgu_sdk::weapon::style::remote::PositionSample {
            action: g.tier() as u8,
            weapon: g.form | u8::from(g.evade_bonus > 0.),
        })
        .unwrap_or(mhgu_sdk::weapon::style::remote::PositionSample {
            action: u8::MAX,
            weapon: u8::MAX,
        })
}
pub fn has_ex(actor: u32) -> bool {
    GAUGES.with(actor, |g| g.ex != 0)
}
pub fn ready(actor: u32) -> bool {
    GAUGES.with(actor, |g| g.ex >= UNIT)
}
pub fn spend(actor: u32, amount: u16) {
    GAUGES.with(actor, |g| {
        if g.resonance <= 0. {
            g.ex = g.ex.saturating_sub(amount)
        }
    });
}
pub fn resonate(actor: u32, parts: u8) {
    let ticks = param(1546 + 2 * usize::from((parts - 1).min(2)));
    GAUGES.with(actor, |g| {
        if g.actor != actor {
            return;
        }
        if g.resonance <= 0. {
            g.resonance_peak = 0.;
        }
        g.resonance = (g.resonance + 2. * f32::from(ticks)).min(2. * f32::from(u16::MAX));
        g.resonance_peak = g.resonance_peak.max(g.resonance);
    });
}
pub fn take_hit(actor: u32) -> bool {
    GAUGES.with(actor, |g| core::mem::take(&mut g.landed_hit))
}
pub extern "C" fn impact(actor: u32, hit: &PartContact) {
    if hit.owned || hit.local && crate::dragon::detonator(hit.tag) {
        crate::dragon::contact(actor, hit);
    }
    if !hit.local || crate::dragon::detonator(hit.tag) {
        return;
    }
    GAUGES.with(actor, |g| {
        if g.actor != actor {
            return;
        }
        // 81DE1636 records the issuing move. A surviving hit from the
        // previous move must not bounce a kick that has just started.
        let (group, slot) = unsafe { mhgu_sdk::weapon::style::action::current(actor) };
        let action = mhgu_sdk::weapon::style::action::custom_id(group, slot);
        if matches!(
            (action, hit.tag as u8),
            (Some(52), 61)
                | (Some(53), 62 | 63)
                | (Some(54), 64 | 65)
                | (Some(56), 68)
                | (Some(149..=152), 115 | 116)
        ) {
            g.landed_hit = true;
        }
        // FZ 816B2C26 normalizes the struck part against the monster's impact
        // hitzones. GU keeps its active rows in eight native slots (BAB60).
        let (sum, count) = hit
            .zones
            .iter()
            .map(|z| u32::from(z[1]))
            .filter(|&z| z != 0)
            .fold((0, 0), |(sum, count), z| (sum + z, count + 1));
        if sum == 0 {
            return;
        }
        let relative = hit
            .zones
            .get(usize::from(hit.zone))
            .map_or(100, |zone| u32::from(zone[1]) * count * 100 / sum);
        if relative == 0 {
            return;
        }
        let base = (relative * 2).div_ceil(5);
        let gain = if g.form == 0 {
            base * u32::from(param(1540)) / 1000
        } else {
            base
        };
        g.build(gain, false);
    });
}

// 81ED4194 uses 28-pixel EX cells and 24-pixel combo cells.
// The static frame is split across two cells in the GU atlas.
fn artwork(g: &Gauges) -> [MeterSprite; METER_SPRITES] {
    let sprite = |frame, x: f32, y: f32| MeterSprite {
        atlas: Some(&ART),
        frame,
        centered: false,
        offset: [114. + x * (2. / 3.), 2. + y * (2. / 3.)],
        scale: [2. / 3.; 2],
    };
    let mut sprites = [MeterSprite::default(); METER_SPRITES];
    let timer = (64. * g.decay / g.decay_max.max(1.) + 0.5).min(64.) as u16;
    let long = u16::from(g.form == 2);
    sprites[0] = sprite(65 * long + timer, 0., 0.);
    sprites[1] = sprite(130, 144., 0.);
    let resonance = g.resonance / g.resonance_peak.max(1.);
    let pixels = |value, stride| (u32::from(value) * stride / u32::from(UNIT)) as u16;
    let ex_pixels = pixels(g.shown_ex, 28);
    let ex_resonance = if ex_pixels > 0 {
        (140. * resonance) as u16
    } else {
        0
    };
    for (slot, width, stride, full, partial, x, y) in [
        (2, pixels(g.shown_combo, 24), 24, 130, 135, 112., 33.),
        (4, ex_pixels, 28, 159, 164, 116., 5.),
        (6, (120. * resonance) as u16, 24, 192, 197, 110., 32.),
        (8, ex_resonance, 28, 221, 226, 115., 5.),
    ] {
        let cells = width / stride;
        if cells > 0 {
            sprites[slot] = sprite(full + cells, x, y);
        }
        let width = width % stride;
        if width > 0 {
            sprites[slot + 1] = sprite(partial + width, x + f32::from(cells * stride), y);
        }
    }
    let ex_cells = g.shown_ex / UNIT;
    if g.ex_flash <= 15 && ex_cells > 0 {
        sprites[10] = sprite(254 + g.ex_flash * SEGMENTS + ex_cells - 1, 116., 5.);
    }
    if let Some(hits) = g.dance_hits {
        // 81ECA3CA shows the best hit count on an individual monster.
        let tier = [1466, 1472, 1474]
            .into_iter()
            .filter(|&offset| u16::from(hits) >= param(offset))
            .count() as u16;
        sprites[11] = if tier == 3 {
            sprite(338 + g.dance_flash, 69., -12.)
        } else {
            sprite(334 + tier, 97., 15.)
        };
    }
    sprites
}

pub extern "C" fn meter(actor: u32) -> Meter {
    if unsafe { mhgu_sdk::hunter::local() } != Some(actor) {
        return Meter::default();
    }
    GAUGES.with(actor, |g| Meter {
        charge: g.ex,
        units_per_segment: UNIT,
        segments: SEGMENTS as u8,
        signal: Signal::None,
        tracks: [
            MeterTrack {
                percent: (u32::from(g.combo) * 100 / u32::from(CAP)) as u8,
                color: 0xffeeb84d,
            },
            MeterTrack {
                percent: (g.resonance / g.resonance_peak.max(1.) * 100.).clamp(0., 100.) as u8,
                color: if g.resonance > 0. { 0xff35dacc } else { 0 },
            },
        ],
        overlay: Default::default(),
        panel: Default::default(),
        sprites: artwork(g),
    })
}
