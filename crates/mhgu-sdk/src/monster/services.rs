//! Provider ABI. Each group borrows the same immutable tables published to legacy NROs.
//! Never extend a legacy table in place or install hooks a second time.
use super::{MonsterKind, ailments, behavior, direction, hit, network, species};
use crate::service::Endpoint;

// New clients read the group first. A runtime predating the group may supply
// only some of the individual capabilities, so fall back per member.
macro_rules! group {
    ($name:ident, $key:literal, $tag:literal, { $($field:ident: $ty:ty => $old:path),+ $(,)? } $(, $next:ident)?) => {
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

            fn current() -> Option<&'static Self> {
                $(if let Some(group) = $next::current() {
                    return Some(&group.base);
                })?
                unsafe { Self::ENDPOINT.find_on_game_thread() }
            }

            $(pub(super) fn $field() -> Option<&'static $ty> {
                Self::current()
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
}, MonsterBehaviorV3);

group!(MonsterCombatV1, c"mhgu::MonsterCombatV1", b"MCB1", {
    hit: hit::Service => hit::SERVICE,
    damage: hit::DamageService => hit::DAMAGE_SERVICE,
    ailments: ailments::Service => ailments::SERVICE,
    directions: direction::Service => direction::SERVICE,
}, MonsterCombatV2);

// Publish the frozen prefix to existing clients, then the full table under
// its own version. A client never reads beyond the version it discovered.
macro_rules! extend {
    ($name:ident, $key:literal, $tag:literal, $base:ident, $callbacks:ty) => {
        #[repr(C)]
        pub struct $name {
            pub base: $base,
            pub register: extern "C" fn(MonsterKind, &'static $callbacks) -> bool,
        }

        impl $name {
            const ENDPOINT: Endpoint<Self> = Endpoint::new($key, *$tag);

            /// # Safety
            /// Publish once from the resident runtime on the serialized init thread.
            pub unsafe fn publish(&'static self) -> bool {
                unsafe { self.base.publish() && Self::ENDPOINT.publish(self) }
            }

            pub(super) fn current() -> Option<&'static Self> {
                unsafe { Self::ENDPOINT.find_on_game_thread() }
            }
        }
    };
}

extend!(
    MonsterBehaviorV3,
    c"mhgu::MonsterBehaviorV3",
    b"MHB3",
    MonsterBehaviorV2,
    behavior::BehaviorExt
);
extend!(
    MonsterCombatV2,
    c"mhgu::MonsterCombatV2",
    b"MCB2",
    MonsterCombatV1,
    hit::CombatHooks
);

group!(MonsterNetworkV1, c"mhgu::MonsterNetworkV1", b"MNW1", {
    replication: network::Service => network::SERVICE,
    checked: network::CheckedService => network::CHECKED,
});
