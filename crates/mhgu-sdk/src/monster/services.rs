//! Provider ABI. Grouped monster services published once by the resident runtime.
use super::{MonsterKind, ailments, behavior, direction, hit, network, species};
use crate::service::Endpoint;

macro_rules! group {
    ($name:ident, $key:literal, $tag:literal, { $($field:ident: $ty:ty),+ $(,)? }) => {
        #[repr(C)]
        pub struct $name {
            $(pub $field: $ty,)+
        }

        impl $name {
            const ENDPOINT: Endpoint<Self> = Endpoint::new($key, *$tag);

            /// # Safety
            /// Publish once from the resident runtime on the serialized init thread.
            pub unsafe fn publish(&'static self) -> bool {
                unsafe { Self::ENDPOINT.publish(self) }
            }

            fn current() -> Option<&'static Self> {
                unsafe { Self::ENDPOINT.find_on_game_thread() }
            }

            $(pub(super) fn $field() -> Option<$ty> {
                Self::current().map(|api| api.$field)
            })+
        }
    };
}

group!(MonsterRegistryV1, c"mhgu::MonsterRegistryV1", b"MGR1", {
    species: &'static species::Service,
    notes: &'static species::notes::Service,
});

group!(MonsterBehaviorV3, c"mhgu::MonsterBehaviorV3", b"MHB3", {
    behavior: &'static behavior::Service,
    query: &'static behavior::QueryService,
    destroy: &'static behavior::DestroyService,
    register: extern "C" fn(MonsterKind, &'static behavior::BehaviorExt) -> bool,
});

group!(MonsterCombatV2, c"mhgu::MonsterCombatV2", b"MCB2", {
    hit: &'static hit::Service,
    damage: &'static hit::DamageService,
    ailments: &'static ailments::Service,
    directions: &'static direction::Service,
    register: extern "C" fn(MonsterKind, &'static hit::CombatHooks) -> bool,
});

group!(MonsterNetworkV1, c"mhgu::MonsterNetworkV1", b"MNW1", {
    replication: &'static network::Service,
    checked: &'static network::CheckedService,
});
