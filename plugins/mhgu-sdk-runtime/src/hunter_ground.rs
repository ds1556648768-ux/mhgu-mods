//! Extra support limited to uPlayerQuest's own movement pass. Keep
//! 18192C's native masks, stage height, zone and ordinary landing logic.
use crate::gu::{gu, read, set};
use alloc::vec::Vec;
use mhgu_sdk::{
    hunter::{
        Hunter,
        ground::{self, Provider, Sample},
    },
    service::on_game_thread,
    sync::Shared,
};

static PROVIDERS: Shared<Vec<&'static Provider>> = Shared::new(Vec::new());
static PASS: Shared<Option<Pass>> = Shared::new(None);

struct Pass {
    actor: u32,
    sample: Sample,
    accepted: bool,
}

pub(super) fn install() {
    unsafe {
        ground::publish(&ground::Service(register));
    }
}

extern "C" fn register(callback: &'static Provider) -> bool {
    if !on_game_thread() {
        return false;
    }
    let first = PROVIDERS.with(|list| {
        if list.iter().any(|p| core::ptr::eq(*p, callback)) {
            return false;
        }
        list.push(callback);
        list.len() == 1
    });
    if first {
        let base = forge::mem::text_addr();
        forge::install_hook!(base, update_ground);
        forge::install_hook!(base, ground_ray);
    }
    true
}

fn extra(hunter: &Hunter<'_>, air: bool) -> Option<(&'static Provider, Sample)> {
    for i in 0..PROVIDERS.with(|list| list.len()) {
        let p = PROVIDERS.with(|list| list[i]);
        let mut sample = Sample::EMPTY;
        if (p.sample)(hunter, air, &mut sample)
            && sample.displacement.iter().all(|d| d.is_finite())
            && (!sample.contact
                || (sample.height.is_finite()
                    && sample.normal[1] > 0.
                    && sample.normal.iter().all(|v| v.is_finite())))
        {
            return Some((p, sample));
        }
    }
    None
}

#[forge::hook(offset = 0x2e846c)]
unsafe fn update_ground(actor: u32) -> u32 {
    if !on_game_thread() || PASS.with(|p| p.is_some()) {
        return original!(actor);
    }
    let Some(hunter) = (unsafe { Hunter::from_raw(actor) }) else {
        return original!(actor);
    };
    let Some((provider, sample)) = extra(&hunter, unsafe { read::<u8>(actor, 9477) } == 2) else {
        return original!(actor);
    };
    let pos = hunter.character().position();
    let next: [f32; 3] = core::array::from_fn(|i| pos[i] + sample.displacement[i]);
    if !next.iter().all(|x| x.is_finite()) {
        (provider.resolved)(&hunter, false);
        return original!(actor);
    }
    unsafe {
        set(actor, 64, next);
        // Even stationary hunters must re-test support which moved or ended.
        set(actor, 11984, 0u8);
    }
    PASS.with(|p| {
        *p = Some(Pass {
            actor,
            sample,
            accepted: false,
        })
    });
    let result = original!(actor);
    let accepted = PASS.with(|p| p.take().is_some_and(|p| p.accepted));
    (provider.resolved)(&hunter, accepted);
    result
}

#[forge::hook(offset = 0x18192c)]
unsafe fn ground_ray(
    manager: u32,
    actor: u32,
    start: u32,
    end: u32,
    area: u32,
    height: u32,
    primary: u32,
    other: u32,
    mask: u32,
    flags: u32,
) -> u32 {
    let hit = original!(
        manager, actor, start, end, area, height, primary, other, mask, flags
    );
    if actor == 0
        || height == 0
        || primary != actor.wrapping_add(4192)
        || other != actor.wrapping_add(4256)
        || !on_game_thread()
    {
        return hit;
    }
    let Some(sample) = PASS.with(|p| {
        p.as_ref()
            .filter(|p| p.actor == actor && p.sample.contact)
            .map(|p| p.sample)
    }) else {
        return hit;
    };
    unsafe {
        if hit == 1 && read::<f32>(height, 0) >= sample.height {
            return hit;
        }
        // Underlying stage attributes (lava, poison etc.) do not transfer.
        // Retain the region used for AI targeting and the true floor below.
        let zone = if hit == 1 { read::<u8>(primary, 5) } else { 0 };
        let below = read::<f32>(height, 0);
        gu!(0x181ef0, manager, primary);
        set(primary, 5, zone);
        set(primary, 24, below);
        set(primary, 32, sample.normal);
        set(other, 4, 0u8);
        set(height, 0, sample.height);
        if sample.follow {
            set(actor, 68, sample.height);
        }
    }
    PASS.with(|p| {
        if let Some(p) = p {
            p.accepted = true;
        }
    });
    1
}
