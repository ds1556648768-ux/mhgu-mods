//! Provider ABI. Each group borrows the same immutable tables published to legacy NROs.
//! Never extend a legacy table in place or install hooks a second time.
use super::{ailments, behavior, direction, hit, network, species};
use crate::service::Endpoint;

// New clients read the group first. A runtime predating the group may supply
// only some of the individual capabilities, so fall back per member.
macro_rules! group {
    ($name:ident, $key:literal, $tag:literal, { $($field:ident: $ty:ty => $old:path),+ $(,)? }) => {
        #[repr(C)]
        pub struct $name {
            $(pub $field: &'static $ty,)+
        }

        impl $name {
            const ENDPOINT: Endpoint<Self> = Endpoint::new($key, *$tag);

            /// # Safety
            /// Publish once from the resident runtime on the serialized init thread.
            pub unsafe fn publish(&'static self) -> bool {
                // Publish the group last. Its presence means all tables are ready.
                unsafe {
                    $(let _ = $old.publish(self.$field);)+
                    Self::ENDPOINT.publish(self)
                }
            }

            $(pub(super) fn $field() -> Option<&'static $ty> {
                unsafe { Self::ENDPOINT.find_on_game_thread() }
                    .map(|api| api.$field)
                    .or_else(|| unsafe { $old.find_on_game_thread() })
            })+
        }
    };
}

group!(MonsterRegistryV1, c"mhgu::MonsterRegistryV1", b"MGR1", {
    species: species::Service => species::SERVICE,
    notes: species::notes::Service => species::notes::SERVICE,
});

group!(MonsterBehaviorV2, c"mhgu::MonsterBehaviorV2", b"MHB2", {
    behavior: behavior::ServiceV1 => behavior::SERVICE,
    query: behavior::QueryServiceV1 => behavior::QUERY_SERVICE,
    destroy: behavior::DestroyServiceV1 => behavior::DESTROY_SERVICE,
});

group!(MonsterCombatV1, c"mhgu::MonsterCombatV1", b"MCB1", {
    hit: hit::Service => hit::SERVICE,
    damage: hit::DamageService => hit::DAMAGE_SERVICE,
    ailments: ailments::Service => ailments::SERVICE,
    directions: direction::Service => direction::SERVICE,
});

group!(MonsterNetworkV1, c"mhgu::MonsterNetworkV1", b"MNW1", {
    replication: network::Service => network::SERVICE,
    checked: network::CheckedService => network::CHECKED,
});
