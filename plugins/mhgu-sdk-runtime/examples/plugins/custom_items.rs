//! Reference plugin demonstrating how an external ARM32 Forge NRO registers
//! append-only custom items / materials (`ITM1` / `IMS1`) using `mhgu-sdk`.
//!
//! Keep this file in an external plugin crate targeting `armv7a-none-eabi`;
//! do not compile it directly into host tools.

use mhgu_sdk::item::{self, ItemDefinition, ItemRegistry, ItemRowData, ItemText};

const EXAMPLE_SCALE_ID: u16 = 3201;
const EXAMPLE_GEM_ID: u16 = 5201;

const EXAMPLE_SCALE: ItemDefinition = ItemDefinition {
    data: ItemRowData::material(EXAMPLE_SCALE_ID, 9, 3600, 12, 4),
    name: ItemText::Localized([
        Some(c"試作の厚鱗"),        // jpn (0)
        Some(c"Prototype Shard"),   // eng (1)
        None,                       // fre (2) -> falls back to eng
        None,                       // spa (3)
        None,                       // ger (4)
        None,                       // ita (5)
        None,                       // kor (6)
        Some(c"試作厚鱗"),          // chT (7)
        Some(c"试作厚鳞"),          // chS (8)
    ]),
    description: ItemText::Localized([
        Some(c"プラグインから登録されたカスタム素材の例。"),
        Some(c"Example custom material registered via mhgu::ItemRegistry (ITM1)."),
        None,
        None,
        None,
        None,
        None,
        Some(c"透過 mhgu::ItemRegistry 註冊的自訂素材範例。"),
        Some(c"通过 mhgu::ItemRegistry 注册的自定义素材示例。"),
    ]),
};

const EXAMPLE_HIGH_ID_GEM: ItemDefinition = ItemDefinition {
    data: ItemRowData {
        id: EXAMPLE_GEM_ID,
        sort_id: EXAMPLE_GEM_ID,
        sell_price: 8500,
        buy_price: 85000,
        category_types: [0; 8],
        item_type: 0,
        rarity: 10,
        max_carry: 50,
        icon_type: 16,
        icon_color: 6,
        se_type: 0,
        category_value: 15,
        account: false,
        supply: false,
        eatable: false,
        show_window: false,
        appraise: false,
        chougou: false,
        infinity: false,
        _pad: [0; 2],
    },
    name: ItemText::Single(c"Abyssal Prototype Gem"),
    description: ItemText::Single(
        c"High-ID (> 4095) custom material stored in the character sidecar.",
    ),
};

extern "C" fn register_custom_items() {
    let Some(reg) = ItemRegistry::current() else {
        return;
    };
    if reg.is_available(EXAMPLE_SCALE.data.id) {
        let _ = reg.register(&EXAMPLE_SCALE);
    }
    if reg.is_available(EXAMPLE_HIGH_ID_GEM.data.id) {
        let _ = reg.register(&EXAMPLE_HIGH_ID_GEM);
    }
}

pub fn init_custom_items() {
    item::when_ready(register_custom_items);
}
