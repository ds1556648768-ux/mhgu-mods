//! One hunter interaction service. Ground and carry hooks are independently opt-in.
use crate::gu::{gu, read, set};
use alloc::vec::Vec;
use mhgu_sdk::{
    hunter::{
        Hunter,
        carry::{self, PeerProvider},
        ground::{Provider, Sample},
        interaction,
    },
    service::on_game_thread,
    sync::Shared,
};

static GROUND: Providers<&'static Provider> = Providers::new();
static PEER_CARRY: Providers<PeerProvider> = Providers::new();

pub(super) fn install() {
    static API: interaction::Service = interaction::Service {
        register_ground,
        register_peer_carry,
    };
    unsafe {
        interaction::publish(&API);
    }
}

struct Providers<T>(Shared<Vec<T>>);

impl<T: Copy> Providers<T> {
    const fn new() -> Self {
        Self(Shared::new(Vec::new()))
    }

    fn register(&self, entry: T, same: impl Fn(T, T) -> bool, install: impl FnOnce()) -> bool {
        if !on_game_thread() {
            return false;
        }
        let first = self.0.with(|list| {
            if list.iter().any(|&p| same(p, entry)) {
                return false;
            }
            list.push(entry);
            list.len() == 1
        });
        if first {
            install();
        }
        true
    }

    // Append-only. Take the length once and release the lock before each
    // callback, so a reentrant registration is visible on the next pass.
    fn iter(&self) -> impl Iterator<Item = T> + '_ {
        let len = self.0.with(|list| list.len());
        (0..len).map(|i| self.0.with(|list| list[i]))
    }
}

extern "C" fn register_peer_carry(provider: PeerProvider) -> bool {
    PEER_CARRY.register(provider, core::ptr::fn_addr_eq, || {
        forge::install_hook!(forge::mem::text_addr(), prepare_prop);
    })
}

#[forge::hook(offset = 0x2ffd60)]
unsafe fn prepare_prop(actor: u32) -> u32 {
    unsafe {
        carry::prepare_peer(actor, |member, hunter| {
            PEER_CARRY.iter().any(|matches| matches(member, hunter))
        });
    }
    original!(actor)
}

// Only merge surfaces during uPlayerQuest's own ground pass.
static PASS: Shared<Option<Pass>> = Shared::new(None);

struct Pass {
    actor: u32,
    sample: Sample,
    accepted: bool,
}

extern "C" fn register_ground(provider: &'static Provider) -> bool {
    GROUND.register(
        provider,
        |a, b| core::ptr::eq(a, b),
        || {
            let base = forge::mem::text_addr();
            forge::install_hook!(base, update_ground);
            forge::install_hook!(base, ground_ray);
        },
    )
}

fn extra(hunter: &Hunter<'_>, air: bool) -> Option<(&'static Provider, Sample)> {
    for p in GROUND.iter() {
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
