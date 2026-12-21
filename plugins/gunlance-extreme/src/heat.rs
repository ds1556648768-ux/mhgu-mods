//! Replace stock heat buildup with ignition, retaining Dragon Breath's red tier.
use crate::{battle, native, program, read, write};
use mhgu_sdk::{
    hunter::{self, party::HunterStates},
    sync::Shared,
};

const HEAT: u32 = 13152;
const HEAT_MAX: u32 = 13156;
const HEAT_LEVEL: u32 = 13164;
const HEAT_OVERRIDE: u32 = 13168;
const CONDITIONS: u32 = 10336;
const DRAGON_BREATH: u32 = 0x1000;
const BREATH_DURATION_SCALE: f32 = 0.5;
const COLOR_BLUE: u32 = 0x00f3_a84c;
const COLOR_ORANGE: u32 = 0x000a_6ef5;
static HUD: Shared<Option<Overlay>> = Shared::new(None);
static IGNITION_EDGE: HunterStates<Option<(u32, i32)>> = HunterStates::new(|| None);

pub(super) fn retire(actor: u32) {
    IGNITION_EDGE.remove(actor);
}

pub(super) unsafe fn lock(actor: u32) {
    unsafe {
        let current = read::<i32>(actor, 10100);
        let max = read::<i32>(actor, 10104);
        let equipment = read(actor, 5060);
        IGNITION_EDGE.with(actor, |saved| {
            if !saved.is_some_and(|(gear, _)| gear == equipment) {
                *saved = Some((equipment, current));
            }
        });
        if max > current {
            hunter::set_sharpness_points(actor, max);
        }
    }
}

pub(super) unsafe fn unlock(actor: u32, expired: bool) {
    let saved = IGNITION_EDGE.with(actor, Option::take);
    if let Some((equipment, sharpness)) = saved
        && actor != 0
        && unsafe { hunter::equipped_weapon(actor) == Some(crate::WEAPON) && equipment == read(actor, 5060) }
    {
        let target = if expired { (sharpness - program::IGNITION_SHARPNESS_COST).max(0) } else { sharpness };
        unsafe {
            if read::<f32>(actor, HEAT_OVERRIDE) > 0. {
                set_breath(actor, 0.);
            }
            let current = read::<i32>(actor, 10100);
            if target != current {
                hunter::set_sharpness_points(actor, target);
            }
        }
    }
}

unsafe extern "C" fn sharpness_locked(actor: u32) -> bool {
    IGNITION_EDGE.with(actor, |saved| {
        saved.is_some_and(|(equipment, _)| equipment == unsafe { read(actor, 5060) })
    })
}

// GU 11A9C98 publishes this bit locally. 1FED90 / 1FF308 carry it to peers.
pub(super) unsafe fn breath_active(actor: u32) -> bool {
    unsafe { read::<u32>(actor, CONDITIONS) & DRAGON_BREATH != 0 }
}

pub(super) unsafe fn set_breath(actor: u32, remaining: f32) {
    unsafe {
        let flags = read::<u32>(actor, CONDITIONS) & !DRAGON_BREATH;
        let active = remaining > 0.;
        write(actor, HEAT_OVERRIDE, remaining);
        write(actor, HEAT, if active { read::<u32>(actor, HEAT_MAX) } else { 0 });
        write(actor, HEAT_LEVEL, if active { 2u32 } else { 0 });
        write(actor, CONDITIONS, if active { flags | DRAGON_BREATH } else { flags });
    }
}

#[forge::hook(offset = 0x11af240)]
unsafe fn dragon_breath(actor: u32, tier: u32) -> u32 {
    unsafe {
        if tier > 2 || !crate::active(actor) || read::<u8>(actor, 5) != 1 {
            return original!(actor, tier);
        }
        // 11AF420 commits pl_w09 float 5..7 at frame 205 and copies it
        // into the Wyvern Fire timer. Only the heat lock belongs to the art.
        let cooldown = crate::shell::cooldown(actor);
        let before = read::<f32>(actor, HEAT_OVERRIDE);
        let result = original!(actor, tier);
        let duration = read::<f32>(actor, HEAT_OVERRIDE);
        if duration > 0. && duration != before {
            write(actor, crate::shell::COOLDOWN, cooldown);
            if before > 0. {
                // Re-sampling the effect frame cannot refresh an existing lock.
                set_breath(actor, before);
            } else {
                battle::dragon_breath(actor, duration * BREATH_DURATION_SCALE);
            }
        }
        result
    }
}

#[forge::hook(offset = 0x11b14b4)]
unsafe fn art_duration(actor: u32, art: u32, remaining: *mut f32, maximum: *mut f32) -> u32 {
    let result = original!(actor, art, remaining, maximum);
    // GU 64CFC0 reads the scaled actor timer but gets the maximum from
    // unscaled pl_w09 floats 5..7. Match the duration committed at frame 205.
    unsafe {
        if (125..=127).contains(&art) && crate::active(actor) {
            *maximum *= BREATH_DURATION_SCALE;
        }
    }
    result
}

#[forge::hook(offset = 0x11aa480)]
unsafe fn add_heat(actor: u32, amount: i32, shell: u32) -> u32 {
    if unsafe { crate::active(actor) } {
        return 0;
    }
    original!(actor, amount, shell)
}

#[forge::hook(offset = 0x11aa34c)]
unsafe fn update_heat(actor: u32) -> u32 {
    unsafe {
        if !crate::active(actor) {
            return original!(actor);
        }
        // The controller owns the lock clock. Let GU tick Wyvern Fire
        // without ticking the lock twice or restoring orange heat on expiry.
        let remaining = read::<f32>(actor, HEAT_OVERRIDE);
        let locked = remaining > 0. && sharpness_locked(actor);
        write(actor, HEAT_OVERRIDE, 0f32);
        let result = original!(actor);
        set_breath(actor, if locked { remaining } else { 0. });
        result
    }
}

#[derive(Clone, Copy)]
struct Visibility {
    node: u32,
    bits: u32,
}

impl Visibility {
    unsafe fn capture(node: u32) -> Self {
        Self {
            node,
            bits: unsafe { read::<u32>(node, 84) } & 3,
        }
    }

    unsafe fn set(self, bits: u32) {
        unsafe { write(self.node, 84, (read::<u32>(self.node, 84) & !3) | bits) };
    }
}

unsafe fn hud_group(layout: u32, index: u32) -> Option<u32> {
    unsafe {
        let stock = read::<u32>(layout, 664);
        let table = if index < stock {
            read::<u32>(layout, 248)
        } else if index - stock < read::<u32>(layout, 648) {
            read::<u32>(layout, 660)
        } else {
            return None;
        };
        if table == 0 {
            return None;
        }
        let node = native!(0x545a78, layout, index);
        (node != 0).then_some(node)
    }
}

unsafe fn heat_nodes(widget: u32) -> Option<[u32; 4]> {
    unsafe {
        let layout: u32 = read(widget, 36);
        if layout == 0 {
            return None;
        }
        let gauge = hud_group(layout, 1)?;
        let marker = hud_group(layout, 2)?;
        let members: u32 = read(gauge, 216);
        if members == 0 || native!(0xa38ffc, gauge) != 4 {
            return None;
        }
        // hud9_g_lance group 1: root, Pol_red, Pol_org, Pol_yel.
        let polygons: [u32; 3] = read(members, 4);
        if !polygons.iter().all(|&node| {
            node != 0
                && matches!(
                    read::<u32>(node, 0).wrapping_sub(forge::mem::text_addr()),
                    0x176c744 | 0x178fc48
                )
        }) {
            return None;
        }
        let [red, orange, yellow] = polygons;
        Some([yellow, red, orange, marker])
    }
}

unsafe fn set_fill(node: u32, size: [f32; 2], colors: [u32; 4]) {
    unsafe {
        native!(0xa4e214, node, size.as_ptr() as u32);
        for (index, color) in colors.iter().enumerate() {
            native!(0xa4e0b8, node, color as *const u32 as u32, index as u32);
        }
    }
}

struct Overlay {
    nodes: [u32; 4],
    visibility: [Visibility; 4],
    size: [f32; 2],
    colors: [u32; 4],
}

impl Overlay {
    unsafe fn apply(nodes: [u32; 4], full_width: f32, (active, progress): (bool, f32)) -> Self {
        unsafe {
            let fill = nodes[0];
            let saved = Self {
                nodes,
                visibility: nodes.map(|node| Visibility::capture(node)),
                size: read(fill, 180),
                colors: read(fill, 164),
            };
            let rgb = if active { COLOR_ORANGE } else { COLOR_BLUE };
            set_fill(
                fill,
                [full_width * progress, saved.size[1]],
                saved.colors.map(|color| (color & 0xff00_0000) | rgb),
            );
            let [fill, red, orange, marker] = saved.visibility;
            fill.set(if progress > 0. { fill.bits } else { 0 });
            red.set(0);
            orange.set(0);
            marker.set(0);
            saved
        }
    }

    unsafe fn restore(self, live: Option<[u32; 4]>) {
        if live == Some(self.nodes) {
            unsafe {
                set_fill(self.nodes[0], self.size, self.colors);
                for node in self.visibility {
                    node.set(node.bits);
                }
            }
        }
    }
}

fn quick_reload_color(remaining: f32) -> u32 {
    // Pulse the HUD shell indicator between vivid crimson-red and bright red-white while MHF-Z's
    // quick-reload buff (`actor + 3582 > 0`) is active, matching `8177E48E` / `81790DA0`.
    let phase = (remaining * 3.0) % 1.0;
    let pulse = 1.0 - (2.0 * phase - 1.0).abs();
    let r = 255u32;
    let g = (40.0 + 155.0 * pulse) as u32;
    let b = (40.0 + 135.0 * pulse) as u32;
    0xff00_0000 | (b << 16) | (g << 8) | r
}

#[forge::hook(offset = 0x6487cc)]
unsafe fn heat_hud(widget: u32) -> u32 {
    if let Some(previous) = HUD.with(Option::take) {
        unsafe { previous.restore(heat_nodes(widget)) };
    }
    let result = original!(widget);
    unsafe {
        // GU 6485F0 caches the full width before 54F828 sizes the three color bands.
        let full_width = read::<i32>(widget, 100);
        if full_width > 0
            && let Some(actor) = hunter::local().filter(|&actor| crate::active(actor))
            && let Some(nodes) = heat_nodes(widget)
        {
            let equipment = read(actor, 5060);
            let meter = battle::ignition_hud(actor, equipment);
            let overlay = Overlay::apply(nodes, full_width as f32, meter);
            HUD.with(|saved| *saved = Some(overlay));
            let quick_reload = battle::quick_reload_hud(actor, equipment);
            if quick_reload > 0. {
                // GU 6487CC resets group 0 member 3 (shell count) color every frame before this point.
                native!(0x56e6fc, widget, 0, 3, quick_reload_color(quick_reload));
            }
        }
    }
    result
}

pub(super) fn install() {
    let base = forge::mem::text_addr();
    forge::install_hook!(base, add_heat);
    forge::install_hook!(base, dragon_breath);
    forge::install_hook!(base, art_duration);
    forge::install_hook!(base, update_heat);
    forge::install_hook!(base, heat_hud);
    if !mhgu_sdk::weapon::style::guard::bind_sharpness(crate::STYLE_ID, sharpness_locked) {
        forge::log::prelude::warn!("Style {}: sharpness lock unavailable", crate::STYLE_ID);
    }
}
