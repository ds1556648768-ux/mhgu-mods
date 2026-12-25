//! Tarnished weapon categories and bindable Ashes of War.
use crate::{equipment, starscourge};
use core::ffi::{CStr, c_char};
use mhgu_sdk::{
    sync::Shared,
    weapon::{
        customization::{
            self, CustomParams, CustomizationOption, CustomizationProvider, PanelInfo,
        },
        trade::Material,
    },
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum WeaponCategory {
    StraightSword = 0,
    Greatsword = 1,
    ColossalSword = 2,
    CurvedSword = 3,
    CurvedGreatsword = 4,
    Katana = 5,
    Axe = 6,
    Greataxe = 7,
    Hammer = 8,
    GreatHammer = 9,
    ColossalWeapon = 10,
    Spear = 11,
    Halberd = 12,
    Twinblade = 13,
}

impl WeaponCategory {
    pub const fn from_raw(raw: u8) -> Option<Self> {
        match raw {
            0 => Some(Self::StraightSword),
            1 => Some(Self::Greatsword),
            2 => Some(Self::ColossalSword),
            3 => Some(Self::CurvedSword),
            4 => Some(Self::CurvedGreatsword),
            5 => Some(Self::Katana),
            6 => Some(Self::Axe),
            7 => Some(Self::Greataxe),
            8 => Some(Self::Hammer),
            9 => Some(Self::GreatHammer),
            10 => Some(Self::ColossalWeapon),
            11 => Some(Self::Spear),
            12 => Some(Self::Halberd),
            13 => Some(Self::Twinblade),
            _ => None,
        }
    }

    pub fn from_cstr(name: &CStr) -> Option<Self> {
        match name.to_bytes() {
            b"straight_sword" => Some(Self::StraightSword),
            b"greatsword" => Some(Self::Greatsword),
            b"colossal_sword" => Some(Self::ColossalSword),
            b"curved_sword" => Some(Self::CurvedSword),
            b"curved_greatsword" => Some(Self::CurvedGreatsword),
            b"katana" => Some(Self::Katana),
            b"axe" => Some(Self::Axe),
            b"greataxe" => Some(Self::Greataxe),
            b"hammer" => Some(Self::Hammer),
            b"great_hammer" => Some(Self::GreatHammer),
            b"colossal_weapon" => Some(Self::ColossalWeapon),
            b"spear" => Some(Self::Spear),
            b"halberd" => Some(Self::Halberd),
            b"twinblade" => Some(Self::Twinblade),
            _ => None,
        }
    }

    pub const fn label(self) -> &'static CStr {
        match self {
            Self::StraightSword => c"直剑",
            Self::Greatsword => c"大剑",
            Self::ColossalSword => c"特大剑",
            Self::CurvedSword => c"曲剑",
            Self::CurvedGreatsword => c"大曲剑",
            Self::Katana => c"刀",
            Self::Axe => c"斧",
            Self::Greataxe => c"大斧",
            Self::Hammer => c"槌",
            Self::GreatHammer => c"大槌",
            Self::ColossalWeapon => c"特大武器",
            Self::Spear => c"枪",
            Self::Halberd => c"戟",
            Self::Twinblade => c"双头剑",
        }
    }

    pub const fn panel_label(self) -> &'static CStr {
        match self {
            Self::StraightSword => c"武器类型：直剑",
            Self::Greatsword => c"武器类型：大剑",
            Self::ColossalSword => c"武器类型：特大剑",
            Self::CurvedSword => c"武器类型：曲剑",
            Self::CurvedGreatsword => c"武器类型：大曲剑",
            Self::Katana => c"武器类型：刀",
            Self::Axe => c"武器类型：斧",
            Self::Greataxe => c"武器类型：大斧",
            Self::Hammer => c"武器类型：槌",
            Self::GreatHammer => c"武器类型：大槌",
            Self::ColossalWeapon => c"武器类型：特大武器",
            Self::Spear => c"武器类型：枪",
            Self::Halberd => c"武器类型：戟",
            Self::Twinblade => c"武器类型：双头剑",
        }
    }

    pub const fn bit(self) -> u32 {
        1u32 << (self as u8)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CategoryMask(u32);

impl CategoryMask {
    pub const EMPTY: Self = Self(0);

    pub const fn with(self, category: WeaponCategory) -> Self {
        Self(self.0 | category.bit())
    }

    pub const fn contains(self, category: WeaponCategory) -> bool {
        self.0 & category.bit() != 0
    }
}

pub struct AshOfWar {
    pub id: u16,
    pub name: &'static CStr,
    pub bind_label: &'static CStr,
    pub panel_label: &'static CStr,
    pub compatible: CategoryMask,
    pub slot: u8,
}

pub const LIONS_CLAW_ID: u16 = 1;

// EquipParamGem 10000: swords (excluding small/thrusting), axes, and hammers.
const LIONS_CLAW_COMPATIBLE: CategoryMask = CategoryMask::EMPTY
    .with(WeaponCategory::StraightSword)
    .with(WeaponCategory::Greatsword)
    .with(WeaponCategory::ColossalSword)
    .with(WeaponCategory::CurvedSword)
    .with(WeaponCategory::CurvedGreatsword)
    .with(WeaponCategory::Katana)
    .with(WeaponCategory::Axe)
    .with(WeaponCategory::Greataxe)
    .with(WeaponCategory::Hammer)
    .with(WeaponCategory::GreatHammer)
    .with(WeaponCategory::ColossalWeapon);

pub static ASHES: &[AshOfWar] = &[AshOfWar {
    id: LIONS_CLAW_ID,
    name: c"狮子斩",
    bind_label: c"战灰：狮子斩",
    panel_label: c"战灰：狮子斩",
    compatible: LIONS_CLAW_COMPATIBLE,
    slot: starscourge::LIONS_CLAW,
}];

pub const fn decode_id(params: CustomParams) -> u16 {
    u16::from_le_bytes([params[0], params[1]])
}

pub const fn encode_id(id: u16) -> CustomParams {
    let [lo, hi] = id.to_le_bytes();
    [lo, hi, 0, 0, 0, 0, 0, 0]
}

pub fn resolve_for_category(
    category: WeaponCategory,
    params: CustomParams,
) -> Option<&'static AshOfWar> {
    let id = decode_id(params);
    if id == 0 {
        return None;
    }
    ASHES
        .iter()
        .find(|ash| ash.id == id && ash.compatible.contains(category))
}

pub unsafe fn bound_for_actor(actor: u32, category: WeaponCategory) -> Option<&'static AshOfWar> {
    let params = unsafe { customization::params_for_actor(actor) }?;
    resolve_for_category(category, params)
}

static DETAILS_BUF: Shared<[u8; 256]> = Shared::new([0; 256]);

fn format_details_suffix(category: WeaponCategory, ash: Option<&'static AshOfWar>) -> *const c_char {
    DETAILS_BUF.with(|buf| {
        let mut len = 0usize;
        let mut push = |bytes: &[u8]| {
            let room = buf.len().saturating_sub(1 + len);
            let n = bytes.len().min(room);
            buf[len..len + n].copy_from_slice(&bytes[..n]);
            len += n;
        };
        push("武器类型：".as_bytes());
        push(category.label().to_bytes());
        push("\n战灰：".as_bytes());
        if let Some(ash) = ash {
            push(ash.name.to_bytes());
            push("（按特殊攻击键发动）".as_bytes());
        } else {
            push("无（可在工房强化页面绑定）".as_bytes());
        }
        buf[len] = 0;
        buf.as_ptr().cast::<c_char>()
    })
}

unsafe extern "C" fn panel(
    equipment_id: u16,
    _upgrade: u16,
    params: *const CustomParams,
    out: *mut PanelInfo,
) -> bool {
    if params.is_null() || out.is_null() {
        return false;
    }
    let Some(binding) = equipment::resolve_id(equipment_id) else {
        return false;
    };
    let params = unsafe { *params };
    let ash = resolve_for_category(binding.category, params);
    let secondary = ash.map_or(c"战灰：无", |a| a.panel_label);
    unsafe {
        out.write(PanelInfo {
            primary: binding.category.panel_label().as_ptr(),
            secondary_label: secondary.as_ptr(),
            secondary_value: -1,
            details_suffix: format_details_suffix(binding.category, ash),
        });
    }
    true
}

unsafe extern "C" fn list_options(
    equipment_id: u16,
    _upgrade: u16,
    params: *const CustomParams,
    out: *mut CustomizationOption,
    capacity: usize,
) -> usize {
    if params.is_null() || out.is_null() || capacity == 0 {
        return 0;
    }
    let Some(binding) = equipment::resolve_id(equipment_id) else {
        return 0;
    };
    let current = resolve_for_category(binding.category, unsafe { *params }).map_or(0, |a| a.id);
    let mut count = 0usize;
    for ash in ASHES {
        if !ash.compatible.contains(binding.category) || binding.set.graph.find(ash.slot).is_none()
        {
            continue;
        }
        if count >= capacity {
            break;
        }
        unsafe {
            out.add(count).write(CustomizationOption {
                label: ash.bind_label.as_ptr(),
                zenny: 0,
                materials: [Material::EMPTY; 4],
                next_params: encode_id(ash.id),
                active: current == ash.id,
            });
        }
        count += 1;
    }
    if current != 0 && count < capacity {
        unsafe {
            out.add(count).write(CustomizationOption {
                label: c"卸下战灰".as_ptr(),
                zenny: 0,
                materials: [Material::EMPTY; 4],
                next_params: [0; 8],
                active: false,
            });
        }
        count += 1;
    }
    count
}

pub static PROVIDER: CustomizationProvider = CustomizationProvider {
    panel: Some(panel),
    list_options: Some(list_options),
};
