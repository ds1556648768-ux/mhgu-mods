//! Multi-manifest JSON schema, category array disambiguation, and validation.

use super::schema::{Binding, BindingRef};
use alloc::{collections::BTreeMap, ffi::CString, format, string::String, vec::Vec};
use mhgu_sdk::{
    amulet::{
        AMULET_SKILL_POOLS, AMULET_SLOT_POOLS, AmuletSkillEntry, AmuletSlotEntry,
        NATIVE_AMULET_TIER_COUNT,
    },
    armor::{ArmorPart, NATIVE_ARMOR_MODEL_LIMIT, NATIVE_ARMOR_SERIES_COUNT},
    stage::LANGUAGE_SLOTS,
    weapon::{
        Element, EquipmentId, EquipmentLevel, WeaponEquipment, WeaponId, WeaponKind,
        native::{
            MAX_NATIVE_WEAPON_INDEX, NativePlayerWeaponListEntry, NativeShopEntry,
            NativeWeaponBase, NativeWeaponCreate, NativeWeaponLevel, NativeWeaponProcess,
            is_supported_native_kind, is_valid_extended_index, native_model_limit,
            native_weapon_count,
        },
        trade::{Material, Recipe},
    },
};
use serde::Deserialize;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DirHint {
    Unified,
    Weapon,
    Armor,
    Amulet,
}

/// Infer top-level equipment category from the first directory segment relative to
/// `nativeNX/table/equipment/` (`weapon/...` -> `Weapon`, `armor/...` -> `Armor`,
/// `amulet/...` -> `Amulet`, otherwise `Unified`). Subdirectory names never infer
/// weapon type IDs (`weapon` JSON field) or armor part numbers (`part` JSON field).
pub(crate) fn infer_dir_hint(relative_path: &str) -> DirHint {
    let normalized = relative_path.replace('\\', "/");
    match normalized.split('/').find(|s| !s.is_empty()) {
        Some("weapon") => DirHint::Weapon,
        Some("armor") => DirHint::Armor,
        Some("amulet") | Some("amulets") => DirHint::Amulet,
        _ => DirHint::Unified,
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub(crate) struct LocalizedText {
    pub default: Option<CString>,
    pub langs: [Option<CString>; LANGUAGE_SLOTS],
}

impl LocalizedText {
    pub fn pick(&self, lang: usize) -> Option<&CString> {
        self.langs
            .get(lang)
            .and_then(|s| s.as_ref())
            .or(self.default.as_ref())
            .or_else(|| self.langs[8].as_ref())
            .or_else(|| self.langs[1].as_ref())
            .or_else(|| self.langs.iter().find_map(|s| s.as_ref()))
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(untagged)]
pub(crate) enum JsonText {
    Plain(String),
    Map {
        #[serde(default)]
        default: Option<String>,
        #[serde(default)]
        jpn: Option<String>,
        #[serde(default)]
        eng: Option<String>,
        #[serde(default)]
        fre: Option<String>,
        #[serde(default)]
        spa: Option<String>,
        #[serde(default)]
        ger: Option<String>,
        #[serde(default)]
        ita: Option<String>,
        #[serde(default)]
        kor: Option<String>,
        #[serde(default, alias = "cht")]
        #[serde(rename = "chT")]
        cht: Option<String>,
        #[serde(default, alias = "chs")]
        #[serde(rename = "chS")]
        chs: Option<String>,
    },
}

impl JsonText {
    fn compile(&self) -> Result<LocalizedText, String> {
        let to_c = |s: &str| CString::new(s).map_err(|_| format!("NUL byte in text {s:?}"));
        match self {
            JsonText::Plain(s) => Ok(LocalizedText {
                default: Some(to_c(s)?),
                langs: core::array::from_fn(|_| None),
            }),
            JsonText::Map {
                default,
                jpn,
                eng,
                fre,
                spa,
                ger,
                ita,
                kor,
                cht,
                chs,
            } => {
                let opt = |v: &Option<String>| -> Result<Option<CString>, String> {
                    v.as_deref().map(to_c).transpose()
                };
                Ok(LocalizedText {
                    default: opt(default)?,
                    langs: [
                        opt(jpn)?,
                        opt(eng)?,
                        opt(fre)?,
                        opt(spa)?,
                        opt(ger)?,
                        opt(ita)?,
                        opt(kor)?,
                        opt(cht)?,
                        opt(chs)?,
                    ],
                })
            }
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct GenderSplitPathJson {
    #[serde(default)]
    pub male: Option<String>,
    #[serde(default)]
    pub female: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(untagged)]
pub(crate) enum GenderedPathJson {
    Both(String),
    Split(GenderSplitPathJson),
}

impl GenderedPathJson {
    fn resolve_cstrs(&self) -> Result<(Option<CString>, Option<CString>), String> {
        match self {
            Self::Both(s) => {
                let c = cstr_path_str(s)?;
                Ok((Some(c.clone()), Some(c)))
            }
            Self::Split(sp) => {
                if sp.male.is_none() && sp.female.is_none() {
                    return Err(String::from(
                        "Split resource path object must specify at least male or female",
                    ));
                }
                let m = sp.male.as_deref().map(cstr_path_str).transpose()?;
                let f = sp.female.as_deref().map(cstr_path_str).transpose()?;
                Ok((m, f))
            }
        }
    }

    fn as_weapon_str(&self) -> Result<&str, String> {
        match self {
            Self::Both(s) => Ok(s.as_str()),
            Self::Split(_) => Err(String::from(
                "Weapon archive must be a single resource path string, not { male, female }",
            )),
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RecipeJson {
    #[serde(default)]
    pub items: [u16; 4],
    #[serde(default)]
    pub nums: [u8; 4],
    #[serde(default)]
    pub materials: Vec<[u16; 2]>,
}

impl RecipeJson {
    fn to_recipe(&self) -> Result<Recipe, String> {
        if !self.materials.is_empty() && (self.items != [0; 4] || self.nums != [0; 4]) {
            return Err(String::from("Recipe cannot specify both materials and items"));
        }
        let mut materials = [Material::EMPTY; 4];
        if !self.materials.is_empty() {
            if self.materials.len() > 4 {
                return Err(format!("Recipe has {} > 4 materials", self.materials.len()));
            }
            for (i, &[item, quantity]) in self.materials.iter().enumerate() {
                materials[i] = Material { item, quantity };
            }
        } else if self.items != [0; 4] {
            for (i, (&item, &num)) in self.items.iter().zip(&self.nums).enumerate() {
                if item != 0 {
                    materials[i] = Material {
                        item,
                        quantity: u16::from(num),
                    };
                }
            }
        }
        Ok(Recipe { materials })
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(untagged)]
pub(crate) enum ShopJson {
    Enabled(bool),
    Flags {
        #[serde(default)]
        open_flag: i32,
        #[serde(default)]
        open_flag2: i32,
    },
}

impl ShopJson {
    fn to_native(&self) -> Option<NativeShopEntry> {
        match *self {
            Self::Enabled(false) => None,
            Self::Enabled(true) => Some(NativeShopEntry {
                open_flag: 0,
                open_flag2: 0,
            }),
            Self::Flags {
                open_flag,
                open_flag2,
            } => Some(NativeShopEntry {
                open_flag,
                open_flag2,
            }),
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct NativeWeaponCreateJson {
    #[serde(default = "default_one_u16")]
    pub level: u16,
    #[serde(default)]
    pub display_flag: u16,
    #[serde(default)]
    pub items: [u16; 4],
    #[serde(default)]
    pub nums: [u8; 4],
    #[serde(default)]
    pub keys: [u8; 4],
    #[serde(default)]
    pub category: u16,
    #[serde(default)]
    pub rank: u16,
    #[serde(default)]
    pub pieces: [u16; 3],
    #[serde(default)]
    pub piece_nums: [u16; 3],
    #[serde(default)]
    pub materials: Vec<[u16; 2]>,
}

impl NativeWeaponCreateJson {
    fn to_native(&self) -> Result<NativeWeaponCreate, String> {
        let (items, nums) = merge_materials(self.items, self.nums, &self.materials)?;
        Ok(NativeWeaponCreate {
            lv: self.level,
            disp_flag: self.display_flag,
            items,
            nums,
            keys: self.keys,
            category: self.category,
            rank: self.rank,
            pieces: self.pieces,
            piece_nums: self.piece_nums,
        })
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct NativeWeaponProcessJson {
    pub level: u16,
    #[serde(default)]
    pub items: [u16; 4],
    #[serde(default)]
    pub nums: [u8; 4],
    #[serde(default)]
    pub category: u16,
    #[serde(default)]
    pub rank: u16,
    #[serde(default)]
    pub pieces: [u16; 3],
    #[serde(default)]
    pub piece_nums: [u16; 3],
    #[serde(default)]
    pub materials: Vec<[u16; 2]>,
}

fn build_native_process(
    lv: u16,
    items: [u16; 4],
    nums: [u8; 4],
    category: u16,
    rank: u16,
    pieces: [u16; 3],
    piece_nums: [u16; 3],
    materials: &[[u16; 2]],
) -> Result<NativeWeaponProcess, String> {
    let (items, nums) = merge_materials(items, nums, materials)?;
    Ok(NativeWeaponProcess {
        lv,
        items,
        nums,
        category,
        rank,
        pieces,
        piece_nums,
    })
}

impl NativeWeaponProcessJson {
    fn to_native(&self) -> Result<NativeWeaponProcess, String> {
        build_native_process(
            self.level,
            self.items,
            self.nums,
            self.category,
            self.rank,
            self.pieces,
            self.piece_nums,
            &self.materials,
        )
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct NativeUpgradeRecipeJson {
    #[serde(default)]
    pub level: Option<u16>,
    #[serde(default)]
    pub items: [u16; 4],
    #[serde(default)]
    pub nums: [u8; 4],
    #[serde(default)]
    pub category: u16,
    #[serde(default)]
    pub rank: u16,
    #[serde(default)]
    pub pieces: [u16; 3],
    #[serde(default)]
    pub piece_nums: [u16; 3],
    #[serde(default)]
    pub materials: Vec<[u16; 2]>,
}

impl NativeUpgradeRecipeJson {
    fn to_native_upgrade(&self, expected_lv: u16) -> Result<NativeWeaponProcess, String> {
        if let Some(level) = self.level
            && level != expected_lv
        {
            return Err(format!(
                "Native inline upgrade_recipe level must match next level {expected_lv} (got {level})"
            ));
        }
        build_native_process(
            expected_lv,
            self.items,
            self.nums,
            self.category,
            self.rank,
            self.pieces,
            self.piece_nums,
            &self.materials,
        )
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct NativeDerivationRecipeJson {
    #[serde(default = "default_one_u16")]
    pub level: u16,
    #[serde(default)]
    pub items: [u16; 4],
    #[serde(default)]
    pub nums: [u8; 4],
    #[serde(default)]
    pub category: u16,
    #[serde(default)]
    pub rank: u16,
    #[serde(default)]
    pub pieces: [u16; 3],
    #[serde(default)]
    pub piece_nums: [u16; 3],
    #[serde(default)]
    pub materials: Vec<[u16; 2]>,
}

impl NativeDerivationRecipeJson {
    fn to_native_derivation(&self) -> Result<NativeWeaponProcess, String> {
        if self.level != 1 {
            return Err(format!(
                "Native derivation recipe level must be 1 (got {})",
                self.level
            ));
        }
        build_native_process(
            1,
            self.items,
            self.nums,
            self.category,
            self.rank,
            self.pieces,
            self.piece_nums,
            &self.materials,
        )
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(untagged)]
pub(crate) enum OneOrMany<T> {
    Many(Vec<T>),
    One(T),
}

impl<T> Default for OneOrMany<T> {
    fn default() -> Self {
        Self::Many(Vec::new())
    }
}

impl<T> OneOrMany<T> {
    pub fn as_slice(&self) -> &[T] {
        match self {
            Self::Many(v) => v.as_slice(),
            Self::One(item) => core::slice::from_ref(item),
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct NativeDerivationJson {
    pub level: u8,
    pub target: u16,
    #[serde(default)]
    pub recipe: Option<NativeDerivationRecipeJson>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ExtendedDerivationJson {
    pub level: u16,
    pub target: u16,
    pub recipe: RecipeJson,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct DerivationStepJson {
    pub level: u16,
    pub target_level: u16,
    pub recipe: RecipeJson,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ExtendedReverseDerivationJson {
    #[serde(default)]
    pub steps: Vec<DerivationStepJson>,
    #[serde(default = "default_one_u16")]
    pub target_level: u16,
    pub from: u16,
    pub level: u16,
    pub recipe: RecipeJson,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct NativeReverseDerivationJson {
    pub from: u16,
    pub level: u8,
    #[serde(default)]
    pub recipe: Option<NativeDerivationRecipeJson>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct TopLevelDerivationJson {
    pub from: u16,
    pub level: u16,
    pub target: u16,
    #[serde(default)]
    pub recipe: Option<serde_json::Value>,
}

fn merge_materials(
    mut items: [u16; 4],
    mut nums: [u8; 4],
    shorthand: &[[u16; 2]],
) -> Result<([u16; 4], [u8; 4]), String> {
    if !shorthand.is_empty() {
        if items != [0; 4] || nums != [0; 4] {
            return Err(String::from(
                "Recipe cannot specify both materials and items",
            ));
        }
        if shorthand.len() > 4 {
            return Err(format!("Recipe has {} > 4 materials", shorthand.len()));
        }
        for (i, &[item, qty]) in shorthand.iter().enumerate() {
            items[i] = item;
            nums[i] = u8::try_from(qty)
                .map_err(|_| format!("Material quantity {qty} exceeds u8"))?;
        }
    }
    Ok((items, nums))
}

#[derive(Clone, Debug, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub(crate) struct NativePwlJson {
    #[serde(default)]
    pub gmk_mot_no: u32,
    #[serde(default)]
    pub disp_type: u32,
    #[serde(default)]
    pub carry_type: u32,
    #[serde(default)]
    pub sub_param: [u8; 4],
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct NativeWeaponLevelJson {
    #[serde(default)]
    pub level: Option<u8>,
    pub attack: i16,
    #[serde(default)]
    pub defense: u8,
    #[serde(default)]
    pub affinity: i8,
    #[serde(default)]
    pub slots: u8,
    #[serde(default)]
    pub sharpness_type: u8,
    /// Seven cumulative GU colour boundaries, ending at 450.
    #[serde(default)]
    pub sharpness: Option<[u16; 7]>,
    #[serde(default)]
    pub sharpness_level: u8,
    #[serde(default)]
    pub element_value: i16,
    #[serde(
        default,
        alias = "bin_element_value",
        alias = "shoot_level",
        alias = "music_type",
        alias = "extra"
    )]
    pub element_value2: i16,
    #[serde(default)]
    pub upgrade_recipe: Option<NativeUpgradeRecipeJson>,
    #[serde(default)]
    pub arc_shot: u8,
    #[serde(default)]
    pub charge_levels: u8,
    #[serde(default)]
    pub charge_shots: [u8; 4],
    #[serde(default)]
    pub coatings: [u8; 12],
    #[serde(default)]
    pub deviation: u8,
    #[serde(default)]
    pub reload_speed: u8,
    #[serde(default)]
    pub recoil: u8,
    #[serde(default)]
    pub special_shots: [u8; 5],
    #[serde(default)]
    pub unique_shell: [u8; 5],
    #[serde(default)]
    pub unique_have_shell_count: [u8; 5],
    #[serde(default)]
    pub unique_shell_count: [u8; 5],
    #[serde(default)]
    pub load_shell_count: Option<Vec<u8>>,
    #[serde(default)]
    pub load_enable_shell: Option<Vec<u8>>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct NativeWeaponJson {
    pub id: u16,
    #[serde(default)]
    pub model_id: Option<u16>,
    #[serde(default)]
    pub sound_request: u16,
    #[serde(default)]
    pub sound_material: u8,
    #[serde(default)]
    pub limit_level: Option<u8>,
    #[serde(default = "default_one_u8")]
    pub rarity: u8,
    #[serde(default)]
    pub price: u32,
    #[serde(default)]
    pub price_change_level: u8,
    #[serde(default)]
    pub element: u8,
    #[serde(
        default,
        alias = "bin_type",
        alias = "shoot_type",
        alias = "insect_type",
        alias = "extra"
    )]
    pub element2: u8,
    #[serde(default)]
    pub color_index: u8,
    #[serde(default)]
    pub sort_id: u16,
    #[serde(default)]
    pub named: u8,
    #[serde(default)]
    pub special_skill: u8,
    #[serde(default)]
    pub derive_level: [u8; 5],
    #[serde(default)]
    pub derive_id: [u8; 5],
    pub name: JsonText,
    pub details: JsonText,
    #[serde(default)]
    pub final_name: Option<JsonText>,
    #[serde(default)]
    pub final_details: Option<JsonText>,
    #[serde(default)]
    pub limit_name: Option<JsonText>,
    #[serde(default)]
    pub limit_details: Option<JsonText>,
    pub levels: Vec<NativeWeaponLevelJson>,
    #[serde(default)]
    pub forge_recipe: Option<NativeWeaponCreateJson>,
    #[serde(default)]
    pub creates: Vec<NativeWeaponCreateJson>,
    #[serde(default)]
    pub processes: Vec<NativeWeaponProcessJson>,
    #[serde(default)]
    pub derivations: Vec<NativeDerivationJson>,
    #[serde(default)]
    pub derived_from: OneOrMany<NativeReverseDerivationJson>,
    #[serde(default)]
    pub shop: Option<ShopJson>,
    #[serde(default)]
    pub pwl: Option<NativePwlJson>,
    #[serde(default)]
    pub archive: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub offhand_model: Option<String>,
    #[serde(default)]
    pub effects: Vec<EffectBindingJson>,
    #[serde(default)]
    pub traits: Vec<EffectBindingJson>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ExtendedLevelJson {
    #[serde(default)]
    pub sharpness: Option<[u16; 7]>,
    pub attack: i16,
    #[serde(default)]
    pub sharpness_type: u8,
    #[serde(default)]
    pub sharpness_level: u8,
    #[serde(default)]
    pub slots: u8,
    #[serde(default)]
    pub defense: u8,
    #[serde(default)]
    pub affinity: i8,
    #[serde(default)]
    pub element_value: i16,
    #[serde(default)]
    pub element_value2: i16,
    #[serde(default)]
    pub upgrade_recipe: Option<RecipeJson>,
    /// GU material category and required points, in addition to fixed materials.
    #[serde(default)]
    pub upgrade_points: Option<[u16; 2]>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ExtendedWeaponJson {
    pub id: u16,
    #[serde(default)]
    pub limit_level: u8,
    #[serde(default = "default_one_u8")]
    pub rarity: u8,
    #[serde(default)]
    pub price: u32,
    #[serde(default)]
    pub price_change_level: u8,
    #[serde(default)]
    pub element: u8,
    #[serde(default)]
    pub element2: u8,
    #[serde(default)]
    pub special_skill: u8,
    #[serde(default)]
    pub sound_material: u8,
    #[serde(default)]
    pub sound_request: u16,
    pub name: JsonText,
    pub details: JsonText,
    #[serde(default)]
    pub archive: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub offhand_model: Option<String>,
    #[serde(default)]
    pub shop: Option<ShopJson>,
    #[serde(default)]
    pub forge_recipe: Option<RecipeJson>,
    #[serde(default)]
    pub derivations: Vec<ExtendedDerivationJson>,
    #[serde(default)]
    pub derived_from: OneOrMany<ExtendedReverseDerivationJson>,
    pub levels: Vec<ExtendedLevelJson>,
    #[serde(default)]
    pub effects: Vec<EffectBindingJson>,
    #[serde(default)]
    pub traits: Vec<EffectBindingJson>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ArmorForgeRecipeJson {
    #[serde(default)]
    pub no: [u16; 4],
    #[serde(default)]
    pub display_flag: u16,
    #[serde(default)]
    pub items: [u16; 4],
    #[serde(default)]
    pub nums: [u8; 4],
    #[serde(default)]
    pub keys: [u8; 4],
    #[serde(default)]
    pub category: u16,
    #[serde(default)]
    pub rank: u16,
    #[serde(default)]
    pub pieces: [u16; 3],
    #[serde(default)]
    pub piece_nums: [u16; 3],
    #[serde(default)]
    pub materials: Vec<[u16; 2]>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ArmorUpgradeRecipeJson {
    #[serde(default)]
    pub level: Option<u16>,
    #[serde(default)]
    pub no: [u16; 4],
    #[serde(default)]
    pub items: [u16; 4],
    #[serde(default)]
    pub nums: [u8; 4],
    #[serde(default)]
    pub category: u16,
    #[serde(default)]
    pub rank: u16,
    #[serde(default)]
    pub pieces: [u16; 3],
    #[serde(default)]
    pub piece_nums: [u16; 3],
    #[serde(default)]
    pub materials: Vec<[u16; 2]>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ArmorLevelJson {
    pub defense: u8,
    #[serde(default)]
    pub limit: bool,
    #[serde(default)]
    pub upgrade_recipe: Option<ArmorUpgradeRecipeJson>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ArmorEquipmentJson {
    pub id: u32,
    #[serde(default)]
    pub part: Option<u16>,
    #[serde(default)]
    pub model_id: Option<u16>,
    #[serde(default)]
    pub archive: Option<GenderedPathJson>,
    #[serde(default)]
    pub model: Option<GenderedPathJson>,
    #[serde(default)]
    pub chain: Option<GenderedPathJson>,
    #[serde(default)]
    pub sort_id: Option<u16>,
    #[serde(default)]
    pub male_wearable: Option<bool>,
    #[serde(default)]
    pub female_wearable: Option<bool>,
    #[serde(default)]
    pub blade_wearable: Option<bool>,
    #[serde(default)]
    pub gunner_wearable: Option<bool>,
    #[serde(default)]
    pub price: Option<u32>,
    #[serde(default)]
    pub rarity: Option<u8>,
    #[serde(default)]
    pub resistances: Option<[i8; 5]>,
    #[serde(default)]
    pub unique_resist: Option<u8>,
    #[serde(default)]
    pub unique_resist_id: Option<u8>,
    #[serde(default)]
    pub symbol_color: Option<u8>,
    #[serde(default)]
    pub male_color: Option<[u8; 3]>,
    #[serde(default)]
    pub female_color: Option<[u8; 3]>,
    #[serde(default)]
    pub male_sound: Option<[u8; 3]>,
    #[serde(default)]
    pub female_sound: Option<[u8; 3]>,
    #[serde(default)]
    pub gimmick_display_type: Option<u8>,
    #[serde(default)]
    pub shop: Option<ShopJson>,
    #[serde(default)]
    pub slots: u8,
    #[serde(default)]
    pub skills: Vec<[i32; 2]>,
    pub name: JsonText,
    #[serde(default)]
    pub details: Option<JsonText>,
    #[serde(default)]
    pub forge_recipe: Option<ArmorForgeRecipeJson>,
    #[serde(default)]
    pub effects: Vec<EffectBindingJson>,
    #[serde(default)]
    pub traits: Vec<EffectBindingJson>,
    #[serde(default)]
    pub levels: Option<Vec<ArmorLevelJson>>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct AmuletTierJson {
    pub id: u32,
    #[serde(default)]
    pub price: u32,
    #[serde(default = "default_one_u8")]
    pub rarity: u8,
    pub name: JsonText,
    pub details: JsonText,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct AmuletSkillJson {
    pub pool: u8,
    pub skill_type: u16,
    pub min_value: i8,
    pub max_value: i8,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct AmuletSlotJson {
    pub pool: u8,
    pub probs: [u8; 4],
}

#[derive(Clone, Debug, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub(crate) struct AmuletsSectionJson {
    #[serde(default)]
    pub tiers: Vec<AmuletTierJson>,
    #[serde(default)]
    pub skill_pools: Vec<AmuletSkillJson>,
    #[serde(default)]
    pub slot_pools: Vec<AmuletSlotJson>,
}

impl AmuletsSectionJson {
    fn is_empty(&self) -> bool {
        self.tiers.is_empty() && self.skill_pools.is_empty() && self.slot_pools.is_empty()
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct EffectPresetJson {
    #[serde(default)]
    pub template: Option<String>,
    #[serde(default)]
    pub preset: Option<String>,
    #[serde(default)]
    pub params: Option<serde_json::Value>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(untagged)]
pub(crate) enum EffectBindingJson {
    PresetName(String),
    Detailed {
        #[serde(default)]
        template: Option<String>,
        #[serde(default)]
        preset: Option<String>,
        #[serde(default)]
        params: Option<serde_json::Value>,
    },
}

#[derive(Clone, Debug, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub(crate) struct UnifiedManifestJson {
    #[serde(default)]
    pub weapon: Option<u16>,
    #[serde(default)]
    pub part: Option<u16>,
    #[serde(default)]
    pub archive: Option<GenderedPathJson>,
    #[serde(default, alias = "presets")]
    pub effect_presets: BTreeMap<String, EffectPresetJson>,
    #[serde(default)]
    pub trait_presets: BTreeMap<String, EffectPresetJson>,
    #[serde(default)]
    pub equipments: Vec<serde_json::Value>,
    #[serde(default)]
    pub derivations: Vec<TopLevelDerivationJson>,
    #[serde(default)]
    pub armor: Vec<ArmorEquipmentJson>,
    #[serde(default)]
    pub amulets: AmuletsSectionJson,
}

#[derive(Clone, Debug)]
pub(crate) struct ParsedNativeWeapon {
    pub base: NativeWeaponBase,
    pub auto_model_id: bool,
    pub levels: Vec<NativeWeaponLevel>,
    pub sharpness: Vec<Option<[u16; 7]>>,
    pub base_name: LocalizedText,
    pub base_desc: LocalizedText,
    pub final_name: LocalizedText,
    pub final_desc: LocalizedText,
    pub limit_name: LocalizedText,
    pub limit_desc: LocalizedText,
    pub creates: Vec<NativeWeaponCreate>,
    pub processes: Vec<NativeWeaponProcess>,
    pub extra_processes: Vec<(u16, NativeWeaponProcess)>,
    pub reverse_derivations: Vec<(u16, u8, Option<NativeWeaponProcess>)>,
    pub shop: Option<NativeShopEntry>,
    pub pwl: Option<NativePlayerWeaponListEntry>,
    pub archive: Option<CString>,
    pub primary_model: Option<CString>,
    pub secondary_model: Option<CString>,
    pub effects: Vec<Binding>,
    pub traits: Vec<Binding>,
}

#[derive(Clone, Debug)]
pub(crate) struct ParsedNativeDerivation {
    pub kind: WeaponKind,
    pub from: u16,
    pub level: u8,
    pub target: u16,
    pub process: Option<NativeWeaponProcess>,
}

#[derive(Clone, Debug)]
pub(crate) struct ParsedExtendedDerivation {
    pub steps: Vec<(u16, u16, Recipe)>,
    pub target_upgrade: u16,
    pub weapon: u16,
    pub from: EquipmentId,
    pub min_upgrade: u16,
    pub target: EquipmentId,
    pub recipe: Recipe,
}

#[derive(Clone, Debug)]
pub(crate) struct ParsedExtendedWeapon {
    pub sharpness: Vec<Option<[u16; 7]>>,
    pub equipment: WeaponEquipment,
    pub levels: Vec<EquipmentLevel>,
    pub name: LocalizedText,
    pub details: LocalizedText,
    pub archive: Option<CString>,
    pub model: Option<CString>,
    pub offhand_model: Option<CString>,
    pub shop: Option<NativeShopEntry>,
    pub forge_recipe: Option<Recipe>,
    pub upgrades: Vec<(u16, Recipe, Option<[u16; 2]>)>,
    pub effects: Vec<Binding>,
    pub traits: Vec<Binding>,
}

#[derive(Clone, Debug)]
pub(crate) struct ParsedArmorPartOverride {
    pub part: ArmorPart,
    pub gender: u8,
    pub archive: Option<CString>,
    pub model: Option<CString>,
    pub chain: Option<CString>,
}

pub(crate) mod armor_spec_bit {
    pub const SORT_ID: u32 = 1 << 0;
    pub const MODEL_ID: u32 = 1 << 1;
    pub const MALE_WEARABLE: u32 = 1 << 2;
    pub const FEMALE_WEARABLE: u32 = 1 << 3;
    pub const BLADE_WEARABLE: u32 = 1 << 4;
    pub const GUNNER_WEARABLE: u32 = 1 << 5;
    pub const PRICE: u32 = 1 << 6;
    pub const UNIQUE_RESIST: u32 = 1 << 7;
    pub const UNIQUE_RESIST_ID: u32 = 1 << 8;
    pub const RESISTANCES: u32 = 1 << 9;
    pub const RARITY: u32 = 1 << 10;
    pub const LEVELS: u32 = 1 << 11;
    pub const SYMBOL_COLOR: u32 = 1 << 12;
    pub const MALE_COLOR: u32 = 1 << 13;
    pub const FEMALE_COLOR: u32 = 1 << 14;
    pub const MALE_SOUND: u32 = 1 << 15;
    pub const FEMALE_SOUND: u32 = 1 << 16;
    pub const GIMMICK_DISPLAY_TYPE: u32 = 1 << 17;
    pub const SHOP: u32 = 1 << 18;
}

#[derive(Clone, Debug)]
pub(crate) struct ParsedArmorSeries {
    pub index: u32,
    pub specified_mask: u32,
    pub auto_model_id: bool,
    pub has_levels: bool,
    pub sort_id: u16,
    pub model_id: u16,
    pub male_wearable: bool,
    pub female_wearable: bool,
    pub blade_wearable: bool,
    pub gunner_wearable: bool,
    pub price: u32,
    pub unique_resist: u8,
    pub unique_resist_id: u8,
    pub resist: [i8; 5],
    pub enabled: [bool; 5],
    pub slots: [u8; 5],
    pub skill_types: [[u16; 5]; 5],
    pub skill_points: [[i8; 5]; 5],
    pub rarity: u8,
    pub max_lv: u8,
    pub max_lv_for_limit: u8,
    pub defense: u8,
    pub def_lv_up_tbl_index: u8,
    pub defense_curve: Option<[u8; 20]>,
    pub symbol_col: u8,
    pub male_color: [u8; 3],
    pub female_color: [u8; 3],
    pub male_se: [u8; 3],
    pub female_se: [u8; 3],
    pub gimmick_disp_type: u8,
    pub names: [LocalizedText; 5],
    pub descriptions: [LocalizedText; 5],
    pub creates: Vec<(ArmorPart, mhgu_sdk::armor::ArmorCreateRecipe)>,
    pub processes: Vec<mhgu_sdk::armor::ArmorProcessRecipe>,
    pub shop: Option<NativeShopEntry>,
    pub model_overrides: Vec<ParsedArmorPartOverride>,
    pub effects: Vec<(Option<ArmorPart>, Binding)>,
    pub traits: Vec<(Option<ArmorPart>, Binding)>,
}

impl ParsedArmorSeries {
    pub fn check_model_rules(&self) -> Result<(), String> {
        if !self.model_overrides.is_empty()
            && !self.auto_model_id
            && self.model_id < NATIVE_ARMOR_MODEL_LIMIT
        {
            return Err(format!(
                "Armor series model_id {} < {NATIVE_ARMOR_MODEL_LIMIT} cannot override built-in GU armor model/chain/archive",
                self.model_id
            ));
        }
        Ok(())
    }

    pub fn merge_into(&mut self, mut incoming: ParsedArmorSeries) -> Result<(), String> {
        use armor_spec_bit as b;
        if self.index == 0 || self.index != incoming.index {
            return Err(String::from("Cannot merge armor series with different or zero ids"));
        }
        for i in 0..5 {
            if self.enabled[i] && incoming.enabled[i] {
                return Err(format!(
                    "Duplicate armor part {i} on armor id {}",
                    self.index
                ));
            }
        }
        let series_id = self.index;
        macro_rules! merge_eq {
            ($bit:expr, $field:ident, $label:literal) => {
                if (incoming.specified_mask & $bit) != 0 {
                    if (self.specified_mask & $bit) != 0 {
                        if self.$field != incoming.$field {
                            return Err(format!(
                                "Conflicting {} on merged armor id {series_id}",
                                $label
                            ));
                        }
                    } else {
                        self.$field = incoming.$field;
                        self.specified_mask |= $bit;
                    }
                }
            };
        }

        merge_eq!(b::SORT_ID, sort_id, "sort_id");
        if (incoming.specified_mask & b::MODEL_ID) != 0 {
            if (self.specified_mask & b::MODEL_ID) != 0 {
                if self.model_id != incoming.model_id {
                    return Err(format!(
                        "Conflicting model_id on merged armor id {series_id}"
                    ));
                }
            } else {
                self.model_id = incoming.model_id;
                self.auto_model_id = false;
                self.specified_mask |= b::MODEL_ID;
            }
        } else if (self.specified_mask & b::MODEL_ID) == 0 {
            self.auto_model_id |= incoming.auto_model_id;
        }
        merge_eq!(b::MALE_WEARABLE, male_wearable, "male_wearable");
        merge_eq!(b::FEMALE_WEARABLE, female_wearable, "female_wearable");
        merge_eq!(b::BLADE_WEARABLE, blade_wearable, "blade_wearable");
        merge_eq!(b::GUNNER_WEARABLE, gunner_wearable, "gunner_wearable");
        merge_eq!(b::PRICE, price, "price");
        merge_eq!(b::UNIQUE_RESIST, unique_resist, "unique_resist");
        merge_eq!(b::UNIQUE_RESIST_ID, unique_resist_id, "unique_resist_id");
        merge_eq!(b::RESISTANCES, resist, "resistances");
        merge_eq!(b::RARITY, rarity, "rarity");
        merge_eq!(b::SYMBOL_COLOR, symbol_col, "symbol_color");
        merge_eq!(b::MALE_COLOR, male_color, "male_color");
        merge_eq!(b::FEMALE_COLOR, female_color, "female_color");
        merge_eq!(b::MALE_SOUND, male_se, "male_sound");
        merge_eq!(b::FEMALE_SOUND, female_se, "female_sound");
        merge_eq!(b::GIMMICK_DISPLAY_TYPE, gimmick_disp_type, "gimmick_display_type");
        merge_eq!(b::SHOP, shop, "shop");

        if (incoming.specified_mask & b::LEVELS) != 0 {
            if (self.specified_mask & b::LEVELS) != 0 {
                if self.max_lv != incoming.max_lv
                    || self.max_lv_for_limit != incoming.max_lv_for_limit
                    || self.defense != incoming.defense
                    || self.defense_curve != incoming.defense_curve
                    || self.processes != incoming.processes
                {
                    return Err(format!(
                        "Conflicting levels on merged armor id {series_id}"
                    ));
                }
            } else {
                self.max_lv = incoming.max_lv;
                self.max_lv_for_limit = incoming.max_lv_for_limit;
                self.defense = incoming.defense;
                self.def_lv_up_tbl_index = incoming.def_lv_up_tbl_index;
                self.defense_curve = incoming.defense_curve;
                self.processes = incoming.processes;
                self.has_levels = true;
                self.specified_mask |= b::LEVELS;
            }
        }

        for i in 0..5 {
            if incoming.enabled[i] {
                self.enabled[i] = true;
                self.slots[i] = incoming.slots[i];
                self.skill_types[i] = incoming.skill_types[i];
                self.skill_points[i] = incoming.skill_points[i];
                self.names[i] = core::mem::take(&mut incoming.names[i]);
                self.descriptions[i] = core::mem::take(&mut incoming.descriptions[i]);
            }
        }
        self.creates.extend(incoming.creates);
        self.model_overrides.extend(incoming.model_overrides);
        self.effects.extend(incoming.effects);
        self.traits.extend(incoming.traits);
        self.check_model_rules()?;
        Ok(())
    }
}

#[derive(Clone, Debug)]
pub(crate) struct ParsedAmuletTier {
    pub index: u32,
    pub price: u32,
    pub rarity: u8,
    pub name: LocalizedText,
    pub description: LocalizedText,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct ParsedManifest {
    pub effect_presets: Vec<(String, Binding)>,
    pub trait_presets: Vec<(String, Binding)>,
    pub native_weapons: Vec<ParsedNativeWeapon>,
    pub extended_weapons: Vec<ParsedExtendedWeapon>,
    pub native_derivations: Vec<ParsedNativeDerivation>,
    pub extended_derivations: Vec<ParsedExtendedDerivation>,
    pub armor: Vec<ParsedArmorSeries>,
    pub amulet_tiers: Vec<ParsedAmuletTier>,
    pub amulet_skills: Vec<AmuletSkillEntry>,
    pub amulet_slots: Vec<AmuletSlotEntry>,
}

const fn default_one_u8() -> u8 {
    1
}

const fn default_one_u16() -> u16 {
    1
}

fn cstr_path_str(raw: &str) -> Result<CString, String> {
    if raw.is_empty() || raw.len() >= 128 || !raw.is_ascii() {
        return Err(format!("Invalid ASCII resource path {raw:?}"));
    }
    CString::new(raw).map_err(|_| format!("NUL byte in resource path {raw:?}"))
}

fn cstr_path(s: &Option<String>) -> Result<Option<CString>, String> {
    s.as_deref().map(cstr_path_str).transpose()
}

fn validate_effect_identifier(raw: &str, kind: &str) -> Result<String, String> {
    if raw.is_empty() || raw.len() >= 128 || raw.as_bytes().contains(&0) {
        return Err(format!("Invalid {kind} name {raw:?}"));
    }
    Ok(String::from(raw))
}

fn compile_effect_ref_and_params(
    template: Option<&str>,
    preset: Option<&str>,
    params: Option<&serde_json::Value>,
) -> Result<(BindingRef, serde_json::Map<String, serde_json::Value>), String> {
    let target_ref = match (template, preset) {
        (Some(t), None) => BindingRef::Template(validate_effect_identifier(t, "template")?),
        (None, Some(p)) => BindingRef::Preset(validate_effect_identifier(p, "preset")?),
        (Some(_), Some(_)) => {
            return Err(String::from(
                "Effect entry cannot specify both template and preset",
            ));
        }
        (None, None) => {
            return Err(String::from(
                "Effect entry must specify either template or preset",
            ));
        }
    };
    let map = match params {
        None => serde_json::Map::new(),
        Some(serde_json::Value::Object(obj)) => obj.clone(),
        Some(_) => return Err(String::from("Effect params must be a JSON object")),
    };
    Ok((target_ref, map))
}

fn compile_binding_list(
    items: &[EffectBindingJson],
    string_is_auto: bool,
) -> Result<Vec<Binding>, String> {
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        match item {
            EffectBindingJson::PresetName(name) => {
                let name = validate_effect_identifier(
                    name,
                    if string_is_auto { "trait" } else { "preset" },
                )?;
                let target_ref = if string_is_auto {
                    BindingRef::Auto(name)
                } else {
                    BindingRef::Preset(name)
                };
                out.push(Binding {
                    target_ref,
                    params: serde_json::Map::new(),
                });
            }
            EffectBindingJson::Detailed {
                template,
                preset,
                params,
            } => {
                let (target_ref, params) = compile_effect_ref_and_params(
                    template.as_deref(),
                    preset.as_deref(),
                    params.as_ref(),
                )?;
                out.push(Binding { target_ref, params });
            }
        }
    }
    Ok(out)
}

fn compile_effect_bindings(items: &[EffectBindingJson]) -> Result<Vec<Binding>, String> {
    compile_binding_list(items, false)
}

fn compile_trait_bindings(items: &[EffectBindingJson]) -> Result<Vec<Binding>, String> {
    compile_binding_list(items, true)
}

fn resolve_top_level_weapon(default_weapon_raw: Option<u16>) -> Result<u16, String> {
    let weapon_raw = default_weapon_raw
        .ok_or_else(|| String::from("Manifest missing top-level \"weapon\" field"))?;
    if weapon_raw == 5 || weapon_raw == 15 {
        return Err(format!("Reserved or protected weapon type {weapon_raw}"));
    }
    Ok(weapon_raw)
}

// A GU level or derivation row has only one byte for its weapon number.
// Keep the full definition key through registration, pricing and debit.
pub(crate) fn fixed_recipe(items: [u16; 4], nums: [u8; 4]) -> Result<Recipe, String> {
    let mut recipe = Recipe::EMPTY;
    for (i, (&item, &n)) in items.iter().zip(&nums).enumerate() {
        if (item == 0) != (n == 0) || item != 0 && items[..i].contains(&item) {
            return Err(String::from("Invalid or duplicate fixed material"));
        }
        recipe.materials[i] = Material { item, quantity: u16::from(n) };
    }
    Ok(recipe)
}

pub(crate) fn process_recipe(p: &NativeWeaponProcess) -> Result<Recipe, String> {
    if p.category != 0 || p.rank != 0 || p.pieces != [0; 3] || p.piece_nums != [0; 3] {
        return Err(String::from("SDK weapon transaction requires fixed materials"));
    }
    fixed_recipe(p.items, p.nums)
}

fn wide_derivation(
    kind: WeaponKind, from: u16, level: u8, target: u16, recipe: Option<&NativeDerivationRecipeJson>,
) -> Result<ParsedExtendedDerivation, String> {
    let (Some(from), Some(target)) = (EquipmentId::new(from), EquipmentId::new(target)) else {
        return Err(String::from("Cannot derive across GU and SDK inventory records"));
    };
    if from == target || level == 0 {
        return Err(String::from("Invalid native SDK derivation"));
    }
    let cost = recipe.ok_or_else(|| String::from("Missing SDK derivation recipe"))?.to_native_derivation()?;
    Ok(ParsedExtendedDerivation {
        steps: Vec::new(), target_upgrade: 0,
        weapon: u16::from(kind.gu_id()), from, target, min_upgrade: u16::from(level - 1),
        recipe: process_recipe(&cost)?,
    })
}

impl ParsedNativeWeapon {
    /// Shared by manifests and NWP1, before any row is registered.
    pub(super) fn prepare(&mut self) -> Result<(), String> {
        let id = self.base.index;
        let kind = self.base.kind.gu_id();
        let wide = id > MAX_NATIVE_WEAPON_INDEX;
        match kind {
            4 | 6 => {
                // 13F2A0 (squatshotData) and 13F298 (rapidshotData) return
                // null past the GU table, but level getters dereference it.
                let rows = if kind == 4 { 74 } else { 55 };
                for level in &mut self.levels {
                    if level.special_shots.iter().any(|&i| i >= rows) {
                        return Err(format!(
                            "Invalid special_shots for weapon {id} Lv.{}",
                            level.level
                        ));
                    }
                    // Page 16 compares the shell number to 74. Zero is a
                    // real shell. Accept old zero padding only on empty slots.
                    for (i, shell) in level.unique_shell.iter_mut().enumerate() {
                        if *shell > 74 {
                            return Err(format!(
                                "Invalid unique_shell for weapon {id} Lv.{}",
                                level.level
                            ));
                        }
                        if *shell == 0
                            && level.unique_have_shell_count[i] == 0
                            && level.unique_shell_count[i] == 0
                        {
                            *shell = 74;
                        }
                    }
                }
            }
            10 => {
                // Page 11 indexes the 21 messages at 1630288 directly.
                for level in &self.levels {
                    if level.charge_levels > 4 || level.charge_shots.iter().any(|&i| i > 20) {
                        return Err(format!(
                            "Invalid charge shots for weapon {id} Lv.{}",
                            level.level
                        ));
                    }
                }
            }
            13 if wide => {
                // GU weapon13BaseData row 1 uses insect 1. Insect zero
                // has no attack class and cannot be fed or exchanged.
                if self.base.element2_or_extra >= super::inventory::KINSECT_COUNT {
                    return Err(format!("Invalid GU insect type for SDK weapon {id}"));
                }
                if self.base.element2_or_extra == 0 {
                    self.base.element2_or_extra = super::inventory::STARTER_KINSECT;
                }
            }
            _ => {}
        }
        if wide {
            self.validate_wide()?;
        }
        Ok(())
    }

    fn validate_wide(&self) -> Result<(), String> {
        let id = self.base.index;
        if self.creates.len() > 1
            || self.base.derive_id != [0; 5]
            || self.base.derive_lv != [0; 5]
            || usize::from(self.base.max_lv_for_limit) >= self.levels.len()
            || self.base.price > mhgu_sdk::weapon::trade::MAX_ZENNY
            || self.base.price_change_lv == 1
            || self
                .levels
                .iter()
                .enumerate()
                .any(|(i, l)| usize::from(l.level) != i + 1)
        {
            return Err(format!(
                "Invalid SDK native weapon levels or recipes for {id}"
            ));
        }
        if let Some(c) = self.creates.first() {
            if c.lv != 1
                || c.disp_flag != 0
                || c.category != 0
                || c.rank != 0
                || c.pieces != [0; 3]
                || c.piece_nums != [0; 3]
            {
                return Err(format!("Expected fixed Lv.1 recipe for SDK weapon {id}"));
            }
            fixed_recipe(c.items, c.nums)?;
            for (key, item) in c.keys.into_iter().zip(c.items) {
                if key != 0 && (key != 2 || item == 0) {
                    return Err(format!("Invalid forge material key for SDK weapon {id}"));
                }
            }
        }
        for (i, p) in self.processes.iter().enumerate() {
            if p.lv < 2
                || usize::from(p.lv) > self.levels.len()
                || self.processes[..i].iter().any(|old| old.lv == p.lv)
            {
                return Err(format!("Invalid upgrade for SDK weapon {id}"));
            }
            process_recipe(p)?;
        }
        Ok(())
    }
}

fn parse_native_weapon_entry(
    w: NativeWeaponJson,
    weapon_raw: u16,
    default_archive: Option<&str>,
    out: &mut ParsedManifest,
) -> Result<(), String> {
    let kind_raw = u8::try_from(weapon_raw)
        .ok()
        .ok_or_else(|| format!("Unsupported native weapon kind {weapon_raw}"))?;
    let kind = WeaponKind::from_gu(kind_raw)
        .filter(|&k| is_supported_native_kind(k))
        .ok_or_else(|| format!("Unsupported native weapon kind {kind_raw}"))?;
    let min_id = native_weapon_count(kind);
    if w.id < min_id {
        return Err(format!(
            "Entry targets protected native weapon type {weapon_raw}: id {} must be >= {min_id} (0..{min_id} reserved for built-in GU weapons)",
            w.id
        ));
    }
    let resolved_id = w.id;
    let wide = EquipmentId::is_custom(resolved_id);
    if wide && (w.derive_id != [0; 5] || w.derive_level != [0; 5]) {
        return Err(String::from("High equipment IDs require derivations or derived_from"));
    }
    if !(1..=10).contains(&w.rarity) && w.rarity != 11 {
        return Err(format!("Invalid rarity {}", w.rarity));
    }
    if !(1..=255).contains(&w.levels.len()) {
        return Err(format!("Invalid level count {}", w.levels.len()));
    }
    let model_limit = native_model_limit(kind);
    let has_weapon_model_override =
        w.model.is_some() || w.offhand_model.is_some() || w.archive.is_some();
    let has_custom_assets = has_weapon_model_override || w.pwl.is_some();
    let (model_id, auto_model_id) = match w.model_id {
        Some(m) if m < model_limit && has_custom_assets => {
            return Err(format!(
                "Native weapon w{:02} model_id {m} < {model_limit} cannot override built-in GU model/archive/rPlayerWeaponList",
                kind.gu_id(),
            ));
        }
        None if has_custom_assets => (0, true),
        Some(m) => (m, false),
        None => (0, false),
    };
    let elements = [w.element, w.element2];
    let mut levels = Vec::with_capacity(w.levels.len());
    let mut processes = Vec::with_capacity(w.processes.len());
    for p in &w.processes {
        processes.push(p.to_native()?);
    }
    for (i, lvl) in w.levels.iter().enumerate() {
        let level_no = lvl.level.unwrap_or((i + 1) as u8);
        if lvl.attack < 0
            || (lvl.sharpness_type >= 164 && lvl.sharpness.is_none())
            || lvl.sharpness_level > 12
            || lvl.slots > 3
            || !(-100..=100).contains(&lvl.affinity)
        {
            return Err(format!("Invalid level {i} stats in native weapon"));
        }
        if let Some(bounds) = lvl.sharpness {
            if matches!(kind_raw, 4 | 6 | 10)
                || bounds[6] != 450 || bounds.windows(2).any(|pair| pair[0] > pair[1]) {
                return Err(format!("Invalid exact sharpness at level {i}"));
            }
        }
        let element_values = [lvl.element_value, lvl.element_value2];
        if let Some(ref rec) = lvl.upgrade_recipe {
            if i + 1 == w.levels.len() {
                return Err(format!(
                    "Native weapon {resolved_id} cannot define upgrade_recipe on the final level {level_no}"
                ));
            }
            let expected_lv = u16::from(level_no) + 1;
            let proc_entry = rec.to_native_upgrade(expected_lv)?;
            if processes.iter().any(|p| p.lv == proc_entry.lv) {
                return Err(format!(
                    "Duplicate native weapon upgrade process for level {}",
                    proc_entry.lv
                ));
            }
            processes.push(proc_entry);
        }
        let mut load_shell_count = [0u8; 33];
        if let Some(src) = &lvl.load_shell_count {
            if src.len() > 33 {
                return Err(String::from("load_shell_count exceeds 33"));
            }
            load_shell_count[..src.len()].copy_from_slice(src);
        }
        let mut load_enable_shell = [0u8; 33];
        if let Some(src) = &lvl.load_enable_shell {
            if src.len() > 33 {
                return Err(String::from("load_enable_shell exceeds 33"));
            }
            load_enable_shell[..src.len()].copy_from_slice(src);
        }
        levels.push(NativeWeaponLevel {
            level: level_no,
            attack: lvl.attack,
            defense: lvl.defense,
            affinity: lvl.affinity,
            slots: lvl.slots,
            kire_type: lvl.sharpness_type,
            kire_level: lvl.sharpness_level,
            element_value: element_values[0],
            element_value2_or_extra: element_values[1],
            arc_shot: lvl.arc_shot,
            charge_levels: lvl.charge_levels,
            charge_shots: lvl.charge_shots,
            coatings: lvl.coatings,
            deviation: lvl.deviation,
            reload_speed: lvl.reload_speed,
            recoil: lvl.recoil,
            special_shots: lvl.special_shots,
            unique_shell: lvl.unique_shell,
            unique_have_shell_count: lvl.unique_have_shell_count,
            unique_shell_count: lvl.unique_shell_count,
            load_shell_count,
            load_enable_shell,
        });
    }
    let mut creates = Vec::new();
    if let Some(c) = &w.forge_recipe {
        creates.push(c.to_native()?);
    }
    for c in &w.creates {
        creates.push(c.to_native()?);
    }
    let mut derive_lv = w.derive_level;
    let mut derive_id = w.derive_id;
    let mut extra_processes = Vec::new();
    for d in &w.derivations {
        if d.level == 0 {
            return Err(String::from("Native weapon derivation level must be >= 1"));
        }
        if wide {
            out.extended_derivations.push(wide_derivation(
                kind, resolved_id, d.level, d.target, d.recipe.as_ref(),
            )?);
            continue;
        }
        if d.target == 0 || d.target > MAX_NATIVE_WEAPON_INDEX {
            return Err(format!(
                "Native weapon derivation target {} out of 1..={MAX_NATIVE_WEAPON_INDEX}",
                d.target
            ));
        }
        if d.target == resolved_id {
            return Err(format!("Native weapon {resolved_id} cannot derive into itself"));
        }
        if d.recipe.is_some() && d.target < min_id {
            return Err(format!(
                "Native weapon derivation target {} < {min_id} cannot attach recipe to protected built-in GU weapon",
                d.target
            ));
        }
        let target_u8 = d.target as u8;
        if let Some(slot) = derive_id.iter().position(|&id| id == target_u8) {
            derive_lv[slot] = d.level;
        } else if let Some(slot) = derive_id.iter().position(|&id| id == 0) {
            derive_lv[slot] = d.level;
            derive_id[slot] = target_u8;
        } else {
            return Err(format!(
                "Native weapon derivation slots full (max {})",
                derive_id.len()
            ));
        }
        if let Some(ref r) = d.recipe {
            extra_processes.push((d.target, r.to_native_derivation()?));
        }
    }
    let rev_slice = w.derived_from.as_slice();
    let mut reverse_derivations = Vec::with_capacity(rev_slice.len());
    let mut seen_from = Vec::with_capacity(rev_slice.len());
    for r in rev_slice {
        if r.level == 0 {
            return Err(String::from(
                "Native weapon reverse derivation level must be >= 1",
            ));
        }
        if wide {
            out.extended_derivations.push(wide_derivation(
                kind, r.from, r.level, resolved_id, r.recipe.as_ref(),
            )?);
            continue;
        }
        if !is_valid_extended_index(kind, r.from) {
            return Err(format!(
                "Native weapon reverse derivation source {} out of {min_id}..={MAX_NATIVE_WEAPON_INDEX} (built-in GU rows 0..{min_id} are protected)",
                r.from
            ));
        }
        if r.from == resolved_id {
            return Err(format!("Native weapon {resolved_id} cannot derive from itself"));
        }
        if seen_from.contains(&r.from) {
            return Err(format!(
                "Duplicate reverse derivation source {} on native weapon {resolved_id}",
                r.from
            ));
        }
        seen_from.push(r.from);
        let proc_entry = r
            .recipe
            .as_ref()
            .map(NativeDerivationRecipeJson::to_native_derivation)
            .transpose()?;
        reverse_derivations.push((r.from, r.level, proc_entry));
    }
    let archive = match w.archive.as_deref().or(default_archive) {
        Some(a) if has_weapon_model_override => Some(cstr_path_str(a)?),
        _ => None,
    };
    let primary_model = cstr_path(&w.model)?;
    let secondary_model = cstr_path(&w.offhand_model)?;
    let effects = compile_effect_bindings(&w.effects)?;
    let traits = compile_trait_bindings(&w.traits)?;

    let mut parsed = ParsedNativeWeapon {
        base: NativeWeaponBase {
            kind,
            index: resolved_id,
            model_id,
            srqr_no: w.sound_request,
            snd_material: w.sound_material,
            max_lv_for_limit: w.limit_level.unwrap_or(if wide { 0 } else { 1 }),
            rarity: w.rarity,
            price: w.price,
            price_change_lv: w.price_change_level,
            element: elements[0],
            element2_or_extra: elements[1],
            color_index: w.color_index,
            sort_id: w.sort_id,
            named: w.named,
            special_skill: w.special_skill,
            derive_lv,
            derive_id,
        },
        auto_model_id,
        levels,
        sharpness: w.levels.iter().map(|level| level.sharpness).collect(),
        base_name: w.name.compile()?,
        base_desc: w.details.compile()?,
        final_name: w
            .final_name
            .as_ref()
            .map(JsonText::compile)
            .transpose()?
            .unwrap_or_default(),
        final_desc: w
            .final_details
            .as_ref()
            .map(JsonText::compile)
            .transpose()?
            .unwrap_or_default(),
        limit_name: w
            .limit_name
            .as_ref()
            .map(JsonText::compile)
            .transpose()?
            .unwrap_or_default(),
        limit_desc: w
            .limit_details
            .as_ref()
            .map(JsonText::compile)
            .transpose()?
            .unwrap_or_default(),
        creates,
        processes,
        extra_processes,
        reverse_derivations,
        shop: w.shop.as_ref().and_then(ShopJson::to_native),
        pwl: w.pwl.as_ref().map(|p| NativePlayerWeaponListEntry {
            gmk_mot_no: p.gmk_mot_no,
            disp_type: p.disp_type,
            carry_type: p.carry_type,
            sub_param: p.sub_param,
        }),
        archive,
        primary_model,
        secondary_model,
        effects,
        traits,
    };
    parsed.prepare()?;
    out.native_weapons.push(parsed);
    Ok(())
}

fn parse_extended_weapon_entry(
    w: ExtendedWeaponJson,
    weapon_raw: u16,
    default_archive: Option<&str>,
    out: &mut ParsedManifest,
) -> Result<(), String> {
    let eq_id = EquipmentId::new(w.id).ok_or_else(|| {
        format!(
            "Invalid extended equipment id {} (0..{} reserved for built-in GU weapons; must be >= {})",
            w.id,
            EquipmentId::FIRST_CUSTOM,
            EquipmentId::FIRST_CUSTOM,
        )
    })?;
    let weapon = WeaponId::new(weapon_raw).ok_or_else(|| {
        format!(
            "Extended equipment {} targets protected native weapon type {weapon_raw}",
            w.id
        )
    })?;
    if !(1..=11).contains(&w.rarity) {
        return Err(format!("Invalid rarity {} on equipment {}", w.rarity, w.id));
    }
    if w.price > mhgu_sdk::weapon::trade::MAX_ZENNY {
        return Err(format!(
            "Invalid price {} on equipment {} (must be <= {})",
            w.price,
            w.id,
            mhgu_sdk::weapon::trade::MAX_ZENNY
        ));
    }
    if w.price_change_level == 1 {
        return Err(format!(
            "Invalid price_change_level 1 on equipment {} (use 0 for none or >= 2)",
            w.id
        ));
    }
    let elements = [w.element, w.element2];
    if elements.iter().any(|&e| e > 9) {
        return Err(format!("Invalid element on equipment {}", w.id));
    }
    if !(1..=255).contains(&w.levels.len()) {
        return Err(format!("Invalid level count on equipment {}", w.id));
    }
    if usize::from(w.limit_level) >= w.levels.len() {
        return Err(format!(
            "Invalid limit_level {} on equipment {} (must be < level count {})",
            w.limit_level,
            w.id,
            w.levels.len()
        ));
    }
    if w.derivations.len() > mhgu_sdk::weapon::trade::MAX_DERIVATIONS {
        return Err(format!(
            "Equipment {} has {} > {} derivations",
            w.id,
            w.derivations.len(),
            mhgu_sdk::weapon::trade::MAX_DERIVATIONS
        ));
    }
    let archive_str = w.archive.as_deref().or(default_archive);
    let model = cstr_path(&w.model)?;
    let offhand_model = cstr_path(&w.offhand_model)?;
    let archive = if model.is_some() || offhand_model.is_some() {
        let a = archive_str.ok_or_else(|| {
            format!("Equipment {} specifies a model without an archive path", w.id)
        })?;
        Some(cstr_path_str(a)?)
    } else {
        None
    };
    let mut levels = Vec::with_capacity(w.levels.len());
    let mut upgrades = Vec::new();
    for (i, lvl) in w.levels.iter().enumerate() {
        let element_values = [lvl.element_value, lvl.element_value2];
        if let Some(bounds) = lvl.sharpness
            && (bounds[6] != 450 || bounds.windows(2).any(|pair| pair[0] > pair[1]))
        {
            return Err(format!(
                "Invalid extended sharpness on {} at level {}",
                w.id,
                i + 1
            ));
        }
        if lvl.attack < 0
            || lvl.sharpness_type >= 164
            || lvl.sharpness_level > 12
            || lvl.slots > 3
            || !(-100..=100).contains(&lvl.affinity)
            || element_values
                .iter()
                .zip(elements)
                .any(|(&v, kind)| v < 0 || (kind == 0 && v != 0))
        {
            return Err(format!("Invalid level {i} on equipment {}", w.id));
        }
        levels.push(EquipmentLevel {
            attack: lvl.attack,
            element_values,
            defense: lvl.defense,
            affinity: lvl.affinity,
            slots: lvl.slots,
            sharpness_type: lvl.sharpness_type,
            sharpness_level: lvl.sharpness_level,
        });
        if let Some(ref rec) = lvl.upgrade_recipe {
            if i + 1 == w.levels.len() {
                return Err(format!(
                    "Equipment {} cannot define upgrade_recipe on the final level {}",
                    w.id,
                    i + 1
                ));
            }
            let recipe = rec.to_recipe()?;
            if let Some([category, points]) = lvl.upgrade_points
                && (!(1..=337).contains(&category)
                    || !(1..=255).contains(&points)
                    || recipe.materials[3].item != 0)
            {
                return Err(format!(
                    "Invalid upgrade points on equipment {} Lv.{}",
                    w.id,
                    i + 1
                ));
            }
            upgrades.push((i as u16, recipe, lvl.upgrade_points));
        } else if lvl.upgrade_points.is_some() {
            return Err(format!(
                "Missing upgrade_recipe on equipment {} Lv.{}",
                w.id,
                i + 1
            ));
        }
    }
    let mut seen_targets = Vec::with_capacity(w.derivations.len());
    for d in &w.derivations {
        if d.level == 0 || usize::from(d.level) > levels.len() {
            return Err(format!(
                "Invalid derivation level {} on equipment {}",
                d.level, w.id
            ));
        }
        let target = EquipmentId::new(d.target).ok_or_else(|| {
            format!(
                "Invalid derivation target {} on equipment {} (0..{} reserved for built-in GU weapons)",
                d.target,
                w.id,
                EquipmentId::FIRST_CUSTOM,
            )
        })?;
        if target == eq_id {
            return Err(format!("Equipment {} cannot derive into itself", w.id));
        }
        if seen_targets.contains(&target) {
            return Err(format!(
                "Duplicate derivation target {} on equipment {}",
                d.target, w.id
            ));
        }
        seen_targets.push(target);
        out.extended_derivations.push(ParsedExtendedDerivation {
            steps: Vec::new(),
            target_upgrade: 0,
            weapon: weapon.get(),
            from: eq_id,
            min_upgrade: d.level - 1,
            target,
            recipe: d.recipe.to_recipe()?,
        });
    }
    let rev_slice = w.derived_from.as_slice();
    let mut seen_from = Vec::with_capacity(rev_slice.len());
    for r in rev_slice {
        if r.level == 0 {
            return Err(format!(
                "Invalid reverse derivation level {} on equipment {}",
                r.level, w.id
            ));
        }
        let from = EquipmentId::new(r.from).ok_or_else(|| {
            format!(
                "Invalid reverse derivation source {} on equipment {} (0..{} reserved for built-in GU weapons)",
                r.from,
                w.id,
                EquipmentId::FIRST_CUSTOM,
            )
        })?;
        if from == eq_id {
            return Err(format!("Equipment {} cannot derive from itself", w.id));
        }
        if seen_from.contains(&from) {
            return Err(format!(
                "Duplicate reverse derivation source {} on equipment {}",
                r.from, w.id
            ));
        }
        if r.target_level == 0 || usize::from(r.target_level) > levels.len() {
            return Err(format!(
                "Invalid derivation target level {} on {}",
                r.target_level, w.id
            ));
        }
        let mut steps = Vec::with_capacity(r.steps.len());
        let mut previous = (r.level, r.target_level);
        for step in &r.steps {
            if step.level <= previous.0
                || step.target_level <= previous.1
                || usize::from(step.target_level) > levels.len()
            {
                return Err(format!(
                    "Invalid derivation step from {} on {}",
                    r.from, w.id
                ));
            }
            previous = (step.level, step.target_level);
            steps.push((
                step.level - 1,
                step.target_level - 1,
                step.recipe.to_recipe()?,
            ));
        }
        seen_from.push(from);
        out.extended_derivations.push(ParsedExtendedDerivation {
            steps,
            target_upgrade: r.target_level - 1,
            weapon: weapon.get(),
            from,
            min_upgrade: r.level - 1,
            target: eq_id,
            recipe: r.recipe.to_recipe()?,
        });
    }
    let effects = compile_effect_bindings(&w.effects)?;
    let traits = compile_trait_bindings(&w.traits)?;
    out.extended_weapons.push(ParsedExtendedWeapon {
        sharpness: if w.levels.iter().any(|l| l.sharpness.is_some()) {
            w.levels.iter().map(|l| l.sharpness).collect()
        } else {
            Vec::new()
        },
        equipment: WeaponEquipment {
            id: eq_id,
            weapon,
            rarity: w.rarity,
            elements: [Element::from_raw(elements[0]), Element::from_raw(elements[1])],
            special_skill: w.special_skill,
            sound_material: w.sound_material,
            sound_request: w.sound_request,
            price: w.price,
            price_change_level: w.price_change_level,
            limit_level: w.limit_level,
        },
        levels,
        name: w.name.compile()?,
        details: w.details.compile()?,
        archive,
        model,
        offhand_model,
        shop: w.shop.as_ref().and_then(ShopJson::to_native),
        forge_recipe: w.forge_recipe.as_ref().map(RecipeJson::to_recipe).transpose()?,
        upgrades,
        effects,
        traits,
    });
    Ok(())
}

fn parse_armor_equipment_entry(
    a: ArmorEquipmentJson,
    default_part: Option<u16>,
    default_archive: Option<&GenderedPathJson>,
    out: &mut ParsedManifest,
) -> Result<(), String> {
    use armor_spec_bit as b;

    if a.id < NATIVE_ARMOR_SERIES_COUNT || a.id > u32::from(u16::MAX) {
        return Err(format!(
            "Invalid armor id {} (0..{NATIVE_ARMOR_SERIES_COUNT} reserved for built-in GU armor; must be in {NATIVE_ARMOR_SERIES_COUNT}..=65535)",
            a.id
        ));
    }
    let resolved_id = a.id;
    let part_raw = a
        .part
        .or(default_part)
        .ok_or_else(|| String::from("Armor entry missing part number"))?;
    let part_enum = ArmorPart::from_table_index(usize::from(part_raw)).ok_or_else(|| {
        format!("Unsupported armor part {part_raw} (built-in armor parts are 0..=4)")
    })?;
    let part_idx = part_enum.table_index();

    if a.slots > 3 {
        return Err(format!("Armor slot count {} > 3", a.slots));
    }
    if a.skills.len() > 5 {
        return Err(format!("Armor part skills {} > 5", a.skills.len()));
    }
    if let Some(rarity) = a.rarity
        && !(1..=11).contains(&rarity)
    {
        return Err(format!("Invalid armor rarity {rarity}"));
    }

    let (default_arch_m, default_arch_f) = default_archive
        .map(GenderedPathJson::resolve_cstrs)
        .transpose()?
        .unwrap_or((None, None));
    let (entry_arch_m, entry_arch_f) = a
        .archive
        .as_ref()
        .map(GenderedPathJson::resolve_cstrs)
        .transpose()?
        .unwrap_or((None, None));
    let (mod_m, mod_f) = a
        .model
        .as_ref()
        .map(GenderedPathJson::resolve_cstrs)
        .transpose()?
        .unwrap_or((None, None));
    let (chn_m, chn_f) = a
        .chain
        .as_ref()
        .map(GenderedPathJson::resolve_cstrs)
        .transpose()?
        .unwrap_or((None, None));

    let raw_model_id = a.model_id.unwrap_or(0);
    let has_entry_custom = entry_arch_m.is_some()
        || entry_arch_f.is_some()
        || mod_m.is_some()
        || mod_f.is_some()
        || chn_m.is_some()
        || chn_f.is_some();
    let inherits_top_archive = default_archive.is_some()
        && (a.model.is_some() || a.chain.is_some() || raw_model_id >= NATIVE_ARMOR_MODEL_LIMIT);
    let has_custom_paths = has_entry_custom || inherits_top_archive;

    let (model_id, auto_model_id, model_id_specified) = match a.model_id {
        Some(m) if m < NATIVE_ARMOR_MODEL_LIMIT && has_custom_paths => {
            return Err(format!(
                "Armor model_id {m} < {NATIVE_ARMOR_MODEL_LIMIT} cannot override built-in GU armor model/chain/archive"
            ));
        }
        None if has_custom_paths => (0, true, false),
        Some(m) => (m, false, true),
        None => (0, false, false),
    };

    let male_entry_paths = entry_arch_m.is_some() || mod_m.is_some() || chn_m.is_some();
    let female_entry_paths = entry_arch_f.is_some() || mod_f.is_some() || chn_f.is_some();
    let any_entry_paths = male_entry_paths || female_entry_paths;

    let mut model_overrides = Vec::new();
    for (gender, has_entry, e_arch, t_arch, m_path, c_path) in [
        (0u8, male_entry_paths, entry_arch_m, default_arch_m, mod_m, chn_m),
        (1u8, female_entry_paths, entry_arch_f, default_arch_f, mod_f, chn_f),
    ] {
        let include = has_entry || (inherits_top_archive && !any_entry_paths);
        if !include {
            continue;
        }
        let archive = e_arch.or_else(|| if inherits_top_archive { t_arch } else { None });
        if archive.is_some() || m_path.is_some() || c_path.is_some() {
            model_overrides.push(ParsedArmorPartOverride {
                part: part_enum,
                gender,
                archive,
                model: m_path,
                chain: c_path,
            });
        }
    }

    let mut specified_mask = 0u32;
    if model_id_specified {
        specified_mask |= b::MODEL_ID;
    }

    let (has_levels, max_lv, max_lv_for_limit, defense, defense_curve, processes) =
        if let Some(ref lvls) = a.levels {
            if lvls.is_empty() || lvls.len() > 21 {
                return Err(format!(
                    "Armor level count {} out of valid range 1..=21",
                    lvls.len()
                ));
            }
            if lvls[0].limit {
                return Err(String::from("Armor level 1 cannot have limit: true"));
            }
            let mut first_limit: Option<usize> = None;
            let mut procs = Vec::new();
            for (i, lvl) in lvls.iter().enumerate() {
                if i > 0 && lvl.defense < lvls[i - 1].defense {
                    return Err(format!(
                        "Armor level {} defense {} < previous level {}",
                        i + 1,
                        lvl.defense,
                        lvls[i - 1].defense
                    ));
                }
                if lvl.limit {
                    first_limit.get_or_insert(i);
                } else if first_limit.is_some() {
                    return Err(String::from(
                        "Armor limit: true levels must form a contiguous suffix",
                    ));
                }
                if let Some(ref rec) = lvl.upgrade_recipe {
                    if i + 1 == lvls.len() {
                        return Err(format!(
                            "Armor id {resolved_id} cannot define upgrade_recipe on the final level {}",
                            i + 1
                        ));
                    }
                    let expected_lv = (i + 2) as u16;
                    if let Some(explicit_lv) = rec.level
                        && explicit_lv != expected_lv
                    {
                        return Err(format!(
                            "Armor inline upgrade_recipe level must match next level {expected_lv} (got {explicit_lv})"
                        ));
                    }
                    let (items, nums) = merge_materials(rec.items, rec.nums, &rec.materials)?;
                    procs.push(mhgu_sdk::armor::ArmorProcessRecipe {
                        no: rec.no,
                        lv: expected_lv,
                        items,
                        nums,
                        category: rec.category,
                        rank: rec.rank,
                        pieces: rec.pieces,
                        piece_nums: rec.piece_nums,
                    });
                }
            }
            let base_lv = first_limit.unwrap_or(lvls.len()) as u8;
            let limit_lv = (lvls.len() - usize::from(base_lv)) as u8;
            let curve = if lvls.len() >= 2 {
                let mut deltas = [0u8; 20];
                for i in 0..(lvls.len() - 1) {
                    deltas[i] = lvls[i + 1].defense - lvls[i].defense;
                }
                Some(deltas)
            } else {
                None
            };
            specified_mask |= b::LEVELS;
            (true, base_lv, limit_lv, lvls[0].defense, curve, procs)
        } else {
            (false, 1, 0, 1, None, Vec::new())
        };

    macro_rules! opt_field {
        ($opt:expr, $bit:expr, $default:expr) => {
            if let Some(val) = $opt {
                specified_mask |= $bit;
                val
            } else {
                $default
            }
        };
    }

    let sort_id = opt_field!(a.sort_id, b::SORT_ID, 0);
    let male_wearable = opt_field!(a.male_wearable, b::MALE_WEARABLE, true);
    let female_wearable = opt_field!(a.female_wearable, b::FEMALE_WEARABLE, true);
    let blade_wearable = opt_field!(a.blade_wearable, b::BLADE_WEARABLE, true);
    let gunner_wearable = opt_field!(a.gunner_wearable, b::GUNNER_WEARABLE, true);
    let price = opt_field!(a.price, b::PRICE, 0);
    let unique_resist = opt_field!(a.unique_resist, b::UNIQUE_RESIST, 0);
    let unique_resist_id = opt_field!(a.unique_resist_id, b::UNIQUE_RESIST_ID, 0);
    let resist = opt_field!(a.resistances, b::RESISTANCES, [0; 5]);
    let rarity = opt_field!(a.rarity, b::RARITY, 1);
    let symbol_col = opt_field!(a.symbol_color, b::SYMBOL_COLOR, 0);
    let male_color = opt_field!(a.male_color, b::MALE_COLOR, [0; 3]);
    let female_color = opt_field!(a.female_color, b::FEMALE_COLOR, [0; 3]);
    let male_se = opt_field!(a.male_sound, b::MALE_SOUND, [0; 3]);
    let female_se = opt_field!(a.female_sound, b::FEMALE_SOUND, [0; 3]);
    let gimmick_disp_type = opt_field!(a.gimmick_display_type, b::GIMMICK_DISPLAY_TYPE, 0);
    let shop = match a.shop {
        Some(ref s) => {
            specified_mask |= b::SHOP;
            s.to_native()
        }
        None => None,
    };

    let mut enabled = [false; 5];
    enabled[part_idx] = true;
    let mut slots = [0u8; 5];
    slots[part_idx] = a.slots;
    let mut skill_types = [[0u16; 5]; 5];
    let mut skill_points = [[0i8; 5]; 5];
    for (sidx, &[stype, spoints]) in a.skills.iter().enumerate() {
        skill_types[part_idx][sidx] =
            u16::try_from(stype).map_err(|_| format!("Invalid skill_type {stype}"))?;
        skill_points[part_idx][sidx] =
            i8::try_from(spoints).map_err(|_| format!("Invalid skill_points {spoints}"))?;
    }
    let mut names: [LocalizedText; 5] = core::array::from_fn(|_| LocalizedText::default());
    names[part_idx] = a.name.compile()?;
    let mut descriptions: [LocalizedText; 5] = core::array::from_fn(|_| LocalizedText::default());
    if let Some(ref d) = a.details {
        descriptions[part_idx] = d.compile()?;
    }
    let mut creates = Vec::new();
    if let Some(ref c) = a.forge_recipe {
        let (items, nums) = merge_materials(c.items, c.nums, &c.materials)?;
        creates.push((
            part_enum,
            mhgu_sdk::armor::ArmorCreateRecipe {
                part: part_enum,
                no: c.no,
                disp_flag: c.display_flag,
                items,
                nums,
                keys: c.keys,
                category: c.category,
                rank: c.rank,
                pieces: c.pieces,
                piece_nums: c.piece_nums,
            },
        ));
    }
    let effects: Vec<(Option<ArmorPart>, Binding)> = compile_effect_bindings(&a.effects)?
        .into_iter()
        .map(|binding| (Some(part_enum), binding))
        .collect();
    let traits: Vec<(Option<ArmorPart>, Binding)> = compile_trait_bindings(&a.traits)?
        .into_iter()
        .map(|binding| (Some(part_enum), binding))
        .collect();

    let series = ParsedArmorSeries {
        index: resolved_id,
        specified_mask,
        auto_model_id,
        has_levels,
        sort_id,
        model_id,
        male_wearable,
        female_wearable,
        blade_wearable,
        gunner_wearable,
        price,
        unique_resist,
        unique_resist_id,
        resist,
        enabled,
        slots,
        skill_types,
        skill_points,
        rarity,
        max_lv,
        max_lv_for_limit,
        defense,
        def_lv_up_tbl_index: 0,
        defense_curve,
        symbol_col,
        male_color,
        female_color,
        male_se,
        female_se,
        gimmick_disp_type,
        names,
        descriptions,
        creates,
        processes,
        shop,
        model_overrides,
        effects,
        traits,
    };
    series.check_model_rules()?;

    if let Some(existing) = out.armor.iter_mut().find(|e| e.index == series.index) {
        existing.merge_into(series)?;
    } else {
        out.armor.push(series);
    }
    Ok(())
}

pub(crate) fn parse_manifest_bytes(bytes: &[u8], hint: DirHint) -> Result<ParsedManifest, String> {
    let trimmed = bytes.iter().position(|b| !b.is_ascii_whitespace());
    let first = trimmed.map(|i| bytes[i]);

    let unified = if first == Some(b'[') {
        match hint {
            DirHint::Weapon => {
                return Err(String::from(
                    "Top-level JSON array is not supported for weapon manifests; use a top-level object with \"weapon\" and \"equipments\"",
                ));
            }
            DirHint::Armor => UnifiedManifestJson {
                equipments: serde_json::from_slice(bytes)
                    .map_err(|e| format!("Invalid armor array JSON: {e}"))?,
                ..Default::default()
            },
            DirHint::Amulet => UnifiedManifestJson {
                amulets: AmuletsSectionJson {
                    tiers: serde_json::from_slice(bytes)
                        .map_err(|e| format!("Invalid amulet tiers array JSON: {e}"))?,
                    ..Default::default()
                },
                ..Default::default()
            },
            DirHint::Unified => {
                return Err(String::from(
                    "Top-level JSON array is only supported under armor/ or amulet/; use a top-level object with weapon/equipments/armor/amulets",
                ));
            }
        }
    } else {
        serde_json::from_slice::<UnifiedManifestJson>(bytes)
            .map_err(|e| format!("Invalid manifest object JSON: {e}"))?
    };

    match hint {
        DirHint::Weapon => {
            if unified.part.is_some() || !unified.armor.is_empty() || !unified.amulets.is_empty() {
                return Err(String::from(
                    "Manifest under weapon/ cannot define part, armor, or amulets",
                ));
            }
        }
        DirHint::Armor => {
            if unified.weapon.is_some()
                || !unified.derivations.is_empty()
                || !unified.armor.is_empty()
                || !unified.amulets.is_empty()
            {
                return Err(String::from(
                    "Manifest under armor/ cannot define weapon, derivations, armor, or amulets; place entries in equipments",
                ));
            }
        }
        DirHint::Amulet => {
            if unified.weapon.is_some()
                || unified.part.is_some()
                || unified.archive.is_some()
                || !unified.equipments.is_empty()
                || !unified.derivations.is_empty()
                || !unified.armor.is_empty()
            {
                return Err(String::from(
                    "Manifest under amulet/ can only define amulets or effect_presets",
                ));
            }
        }
        DirHint::Unified => {
            let has_weapon = unified.weapon.is_some()
                || !unified.equipments.is_empty()
                || !unified.derivations.is_empty();
            let has_armor = unified.part.is_some() || !unified.armor.is_empty();
            let has_amulet = !unified.amulets.is_empty();
            let categories = u8::from(has_weapon) + u8::from(has_armor) + u8::from(has_amulet);
            if categories > 1 {
                return Err(String::from(
                    "Manifest cannot mix weapon, armor, and amulet definitions in the same file; split them into separate manifests",
                ));
            }
            if has_amulet && unified.archive.is_some() {
                return Err(String::from("Amulet manifest cannot define archive"));
            }
        }
    }

    let mut out = ParsedManifest::default();

    if let Some(w) = unified.weapon
        && (w == 5 || w == 15)
    {
        return Err(format!("Reserved or protected weapon type {w}"));
    }
    let default_weapon_raw = unified.weapon;
    let default_part = unified.part;
    let default_archive_armor = unified.archive.as_ref();
    let default_archive_weapon = match hint {
        DirHint::Weapon => unified
            .archive
            .as_ref()
            .map(GenderedPathJson::as_weapon_str)
            .transpose()?,
        _ => unified
            .archive
            .as_ref()
            .and_then(|a| a.as_weapon_str().ok()),
    };

    for (src, dst, kind_label) in [
        (&unified.effect_presets, &mut out.effect_presets, "effect preset"),
        (&unified.trait_presets, &mut out.trait_presets, "trait preset"),
    ] {
        for (name, preset) in src {
            let name = validate_effect_identifier(name, kind_label)?;
            let (target_ref, params) = compile_effect_ref_and_params(
                preset.template.as_deref(),
                preset.preset.as_deref(),
                preset.params.as_ref(),
            )?;
            dst.push((name, Binding { target_ref, params }));
        }
    }

    if hint == DirHint::Armor {
        for val in unified.equipments {
            let entry: ArmorEquipmentJson = serde_json::from_value(val)
                .map_err(|e| format!("Invalid armor entry: {e}"))?;
            parse_armor_equipment_entry(entry, default_part, default_archive_armor, &mut out)?;
        }
    } else {
        for val in unified.equipments {
            if unified.archive.as_ref().is_some_and(|a| matches!(a, GenderedPathJson::Split(_))) {
                return Err(String::from(
                    "Weapon archive must be a single resource path string, not { male, female }",
                ));
            }
            let obj = val
                .as_object()
                .ok_or_else(|| String::from("equipments entry must be a JSON object"))?;
            if obj.contains_key("weapon") {
                return Err(String::from(
                    "Per-entry \"weapon\" is not allowed in equipments; declare \"weapon\" at the manifest top level",
                ));
            }
            let weapon_raw = resolve_top_level_weapon(default_weapon_raw)?;
            if weapon_raw < 16 {
                let w: NativeWeaponJson = serde_json::from_value(val)
                    .map_err(|e| format!("Invalid native weapon entry: {e}"))?;
                parse_native_weapon_entry(w, weapon_raw, default_archive_weapon, &mut out)?;
            } else {
                let w: ExtendedWeaponJson = serde_json::from_value(val)
                    .map_err(|e| format!("Invalid extended weapon entry: {e}"))?;
                parse_extended_weapon_entry(w, weapon_raw, default_archive_weapon, &mut out)?;
            }
        }
    }

    for d in &unified.derivations {
        let weapon_raw = resolve_top_level_weapon(default_weapon_raw)?;
        if weapon_raw < 16 {
            let kind_raw = u8::try_from(weapon_raw)
                .ok()
                .ok_or_else(|| format!("Unsupported native weapon kind {weapon_raw}"))?;
            let kind = WeaponKind::from_gu(kind_raw)
                .filter(|&k| is_supported_native_kind(k))
                .ok_or_else(|| format!("Unsupported native weapon kind {kind_raw}"))?;
            let min_id = native_weapon_count(kind);
            if EquipmentId::is_custom(d.from) || EquipmentId::is_custom(d.target) {
                let cost = d.recipe.clone().map(serde_json::from_value::<NativeDerivationRecipeJson>)
                    .transpose().map_err(|e| format!("Invalid derivation recipe: {e}"))?;
                out.extended_derivations.push(wide_derivation(
                    kind, d.from, u8::try_from(d.level).map_err(|_| String::from("Invalid parent level"))?,
                    d.target, cost.as_ref(),
                )?);
                continue;
            }
            if !is_valid_extended_index(kind, d.from) {
                return Err(format!(
                    "Native derivation parent {} out of {min_id}..={MAX_NATIVE_WEAPON_INDEX} (built-in GU rows 0..{min_id} are protected)",
                    d.from
                ));
            }
            if d.target == 0 || d.target > MAX_NATIVE_WEAPON_INDEX {
                return Err(format!(
                    "Native derivation target {} out of 1..={MAX_NATIVE_WEAPON_INDEX}",
                    d.target
                ));
            }
            if d.recipe.is_some() && !is_valid_extended_index(kind, d.target) {
                return Err(format!(
                    "Native derivation target {} out of {min_id}..={MAX_NATIVE_WEAPON_INDEX} when specifying recipe (built-in GU rows 0..{min_id} are protected)",
                    d.target
                ));
            }
            if d.from == d.target {
                return Err(format!("Native weapon {} cannot derive into itself", d.from));
            }
            let level = u8::try_from(d.level)
                .ok()
                .filter(|&l| l >= 1)
                .ok_or_else(|| format!("Invalid native derivation level {}", d.level))?;
            let process = d
                .recipe
                .as_ref()
                .map(|v| {
                    serde_json::from_value::<NativeDerivationRecipeJson>(v.clone())
                        .map_err(|e| format!("Invalid native derivation recipe: {e}"))?
                        .to_native_derivation()
                })
                .transpose()?;
            out.native_derivations.push(ParsedNativeDerivation {
                kind,
                from: d.from,
                level,
                target: d.target,
                process,
            });
        } else {
            let weapon = WeaponId::new(weapon_raw).ok_or_else(|| {
                format!("Derivation targets protected native weapon type {weapon_raw}")
            })?;
            let from = EquipmentId::new(d.from).ok_or_else(|| {
                format!(
                    "Invalid derivation source {} (0..{} reserved for built-in GU weapons)",
                    d.from,
                    EquipmentId::FIRST_CUSTOM,
                )
            })?;
            let target = EquipmentId::new(d.target).ok_or_else(|| {
                format!(
                    "Invalid derivation target {} (0..{} reserved for built-in GU weapons)",
                    d.target,
                    EquipmentId::FIRST_CUSTOM,
                )
            })?;
            if from == target {
                return Err(format!("Equipment {} cannot derive into itself", d.from));
            }
            if d.level == 0 {
                return Err(format!("Invalid derivation level {} on {}", d.level, d.from));
            }
            let rec_val = d.recipe.as_ref().ok_or_else(|| {
                format!("Extended derivation {} -> {} missing recipe", d.from, d.target)
            })?;
            let recipe = serde_json::from_value::<RecipeJson>(rec_val.clone())
                .map_err(|e| format!("Invalid extended derivation recipe: {e}"))?
                .to_recipe()?;
            out.extended_derivations.push(ParsedExtendedDerivation {
                steps: Vec::new(),
                target_upgrade: 0,
                weapon: weapon.get(),
                from,
                min_upgrade: d.level - 1,
                target,
                recipe,
            });
        }
    }

    for entry in unified.armor {
        parse_armor_equipment_entry(entry, default_part, default_archive_armor, &mut out)?;
    }

    for t in &unified.amulets.tiers {
        if t.id < NATIVE_AMULET_TIER_COUNT || t.id > 255 {
            return Err(format!(
                "Invalid amulet tier id {} (0..{NATIVE_AMULET_TIER_COUNT} reserved for built-in GU tiers; must be in {NATIVE_AMULET_TIER_COUNT}..=255)",
                t.id
            ));
        }
        let index = t.id;
        out.amulet_tiers.push(ParsedAmuletTier {
            index,
            price: t.price,
            rarity: t.rarity,
            name: t.name.compile()?,
            description: t.details.compile()?,
        });
    }
    for s in &unified.amulets.skill_pools {
        if s.pool >= AMULET_SKILL_POOLS {
            return Err(format!("Invalid amulet skill pool {}", s.pool));
        }
        out.amulet_skills.push(AmuletSkillEntry {
            pool: s.pool,
            skill_type: s.skill_type,
            min_value: s.min_value,
            max_value: s.max_value,
        });
    }
    for s in &unified.amulets.slot_pools {
        if s.pool >= AMULET_SLOT_POOLS {
            return Err(format!("Invalid amulet slot pool {}", s.pool));
        }
        let sum: u16 = s.probs.iter().map(|&p| u16::from(p)).sum();
        if sum > 100 {
            return Err(format!("Amulet slot pool {} probs sum {sum} > 100", s.pool));
        }
        out.amulet_slots.push(AmuletSlotEntry {
            pool: s.pool,
            probs: s.probs,
        });
    }

    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_ids_choose_storage_without_truncating_derivations() {
        let doc = r#"{"weapon":11,"equipments":[
            {"id":255,"name":"Low","details":"L","levels":[{"attack":1}]},
            {"id":256,"name":"High","details":"H","element":1,"element2":2,
             "levels":[{"attack":195,"element_value2":7}]},
            {"id":65535,"name":"Max","details":"M","levels":[{"attack":209}],
             "derived_from":{"from":256,"level":1,"recipe":{"materials":[[9,1]]}}}
        ]}"#;
        let parse = |s: &str| parse_manifest_bytes(s.as_bytes(), DirHint::Weapon);
        let result = parse(doc).unwrap();
        let rows = result.native_weapons;
        assert_eq!(rows[0].base.max_lv_for_limit, 1);
        assert_eq!(rows[1].base.max_lv_for_limit, 0);
        assert_eq!(rows[1].levels[0].element_value2_or_extra, 7);
        assert_eq!(rows[1].base.derive_id, [0; 5]);
        assert!(result.native_derivations.is_empty());
        let edge = &result.extended_derivations[0];
        assert_eq!((edge.weapon, edge.from.get(), edge.target.get()), (11, 256, 65535));
        for invalid in [
            doc.replace("65535", "65536"),
            doc.replace("65535", "200"),
            doc.replace("256", "255"),
            doc.replace("255,", "1,"),
            doc.replace("11,", "5,"),
            doc.replace("11,", "15,"),
            doc.replace("11,", "16,"),
            doc.replace("[9,1]", "[9,0]"),
        ] {
            assert!(parse(&invalid).is_err(), "{invalid}");
        }
    }

    #[test]
    fn wide_forge_keys_require_a_populated_slot_and_a_discovery_flag() {
        let doc = r#"{"weapon":0,"equipments":[{
            "id":30001,"name":"Test","details":"Test","levels":[{"attack":100}],
            "forge_recipe":{"materials":[[9,2],[10,1]],"keys":[2,2,0,0]}
        }]}"#;
        let parse = |s: &str| parse_manifest_bytes(s.as_bytes(), DirHint::Weapon);
        let parsed = parse(doc).unwrap();
        assert_eq!(parsed.native_weapons[0].creates[0].keys, [2, 2, 0, 0]);
        for invalid in ["[0,0,2,0]", "[1,0,0,0]", "[3,0,0,0]"] {
            assert!(parse(&doc.replace("[2,2,0,0]", invalid)).is_err());
        }
    }

    #[test]
    fn extended_upgrade_points_and_branch_steps_are_checked_before_registration() {
        let doc = r#"{"weapon":16,"equipments":[{
            "id":10102,"name":"Child","details":"Test",
            "derived_from":{"from":10101,"level":2,"target_level":1,
                "recipe":{"materials":[[9,1]]},
                "steps":[{"level":4,"target_level":2,"recipe":{"materials":[[10,1]]}}]},
            "levels":[
                {"attack":90,"sharpness_type":12,"sharpness_level":3,
                 "sharpness":[10,20,30,40,50,390,450],
                 "upgrade_recipe":{"materials":[[9,2]]},"upgrade_points":[337,255]},
                {"attack":100,"sharpness_type":12,"sharpness_level":4}
            ]
        }]}"#;
        let parse = |text: &str| parse_manifest_bytes(text.as_bytes(), DirHint::Weapon);
        let parsed = parse(doc).unwrap();
        let entry = &parsed.extended_weapons[0];
        assert_eq!(entry.upgrades[0].2, Some([337, 255]));
        assert_eq!(entry.sharpness[1], None);
        let branch = &parsed.extended_derivations[0];
        assert_eq!((branch.min_upgrade, branch.target_upgrade), (1, 0));
        assert_eq!((branch.steps[0].0, branch.steps[0].1), (3, 1));
        for invalid in [
            doc.replace("[337,255]", "[338,1]"),
            doc.replace("[337,255]", "[1,256]"),
            doc.replace("[337,255]", "[1,0]"),
            doc.replace("[9,2]", "[9,2],[10,1],[11,1],[12,1]"),
            doc.replace("390,450", "390,449"),
            doc.replace("390,450", "40,450"),
            doc.replace(r#""level":4"#, r#""level":2"#),
            doc.replace(r#""target_level":2"#, r#""target_level":1"#),
            doc.replace(r#""target_level":2"#, r#""target_level":3"#),
        ] {
            assert!(parse(&invalid).is_err(), "{invalid}");
        }
    }

    #[test]
    fn weapon_type_comes_strictly_from_json_not_directory_names() {
        assert_eq!(infer_dir_hint("custom.json"), DirHint::Unified);
        assert_eq!(infer_dir_hint("custom_pack/items.json"), DirHint::Unified);
        assert_eq!(infer_dir_hint("weapon/w00/extra.json"), DirHint::Weapon);
        assert_eq!(infer_dir_hint("weapon/w05/bad.json"), DirHint::Weapon);
        assert_eq!(infer_dir_hint("weapon/w15/bad.json"), DirHint::Weapon);
        assert_eq!(infer_dir_hint("weapon/w16/ms.json"), DirHint::Weapon);
        assert_eq!(infer_dir_hint("weapon/custom_dir/mixed.json"), DirHint::Weapon);
        assert_eq!(infer_dir_hint("armor/pack.json"), DirHint::Armor);
        assert_eq!(infer_dir_hint("amulet/pools.json"), DirHint::Amulet);

        // Top-level array under `weapon/` must fail cleanly.
        let weapon_arr = br#"[{
          "id": 140,
          "model_id": 210,
          "name": "Array Weapon",
          "details": "Should fail because weapon/ requires a top-level object with weapon",
          "levels": [{ "attack": 100, "sharpness_type": 12, "sharpness_level": 0 }]
        }]"#;
        let err_arr = parse_manifest_bytes(weapon_arr, DirHint::Weapon).unwrap_err();
        assert!(
            err_arr.contains("Top-level JSON array is not supported for weapon manifests"),
            "{err_arr}"
        );

        // Omitting top-level `weapon` under `weapon/` (even if placed in `weapon/w00/`) or Unified must fail.
        let missing_top_weapon = br#"{
          "equipments": [{
            "id": 140,
            "model_id": 210,
            "name": "Missing Top Weapon Field",
            "details": "Should fail because directory does not infer weapon type",
            "levels": [{ "attack": 100, "sharpness_type": 12, "sharpness_level": 0 }]
          }]
        }"#;
        let err_missing = parse_manifest_bytes(missing_top_weapon, DirHint::Weapon).unwrap_err();
        assert!(err_missing.contains("missing top-level \"weapon\""), "{err_missing}");
        let err_missing_unified = parse_manifest_bytes(missing_top_weapon, DirHint::Unified).unwrap_err();
        assert!(err_missing_unified.contains("missing top-level \"weapon\""), "{err_missing_unified}");

        // Per-entry `"weapon"` inside `equipments[]` must fail both with and without top-level `"weapon"`.
        let per_entry_no_top = br#"{
          "equipments": [{
            "id": 140,
            "weapon": 0,
            "model_id": 210,
            "name": "Per-entry Weapon",
            "details": "Should fail",
            "levels": [{ "attack": 150, "sharpness_type": 12, "sharpness_level": 4 }]
          }]
        }"#;
        assert!(
            parse_manifest_bytes(per_entry_no_top, DirHint::Unified)
                .unwrap_err()
                .contains("Per-entry \"weapon\" is not allowed in equipments")
        );
        let per_entry_with_top = br#"{
          "weapon": 0,
          "equipments": [{
            "id": 140,
            "weapon": 0,
            "model_id": 210,
            "name": "Per-entry Weapon With Top",
            "details": "Should fail",
            "levels": [{ "attack": 150, "sharpness_type": 12, "sharpness_level": 4 }]
          }]
        }"#;
        assert!(
            parse_manifest_bytes(per_entry_with_top, DirHint::Weapon)
                .unwrap_err()
                .contains("Per-entry \"weapon\" is not allowed in equipments")
        );

        // Per-entry `"weapon"` inside `derivations[]` must fail (`unknown field \`weapon\``).
        let per_entry_deriv = br#"{
          "weapon": 0,
          "derivations": [
            { "weapon": 0, "from": 140, "level": 2, "target": 141 }
          ]
        }"#;
        let err_deriv_wpn = parse_manifest_bytes(per_entry_deriv, DirHint::Unified).unwrap_err();
        assert!(err_deriv_wpn.contains("unknown field `weapon`"), "{err_deriv_wpn}");

        // Top-level `weapon` determines native vs extended regardless of `Weapon` vs `Unified` hint.
        let native_top_obj = br#"{
          "weapon": 0,
          "equipments": [{
            "id": 140,
            "model_id": 210,
            "name": "GS From Top Level",
            "details": "Native weapon routed by top-level JSON weapon field",
            "levels": [{ "attack": 150, "sharpness_type": 12, "sharpness_level": 4 }]
          }]
        }"#;
        let parsed_nat = parse_manifest_bytes(native_top_obj, DirHint::Weapon).unwrap();
        assert_eq!(parsed_nat.native_weapons.len(), 1);
        assert_eq!(parsed_nat.native_weapons[0].base.kind.gu_id(), 0);
        assert!(parsed_nat.extended_weapons.is_empty());

        let ext_top_obj = br#"{
          "weapon": 16,
          "equipments": [{
            "id": 4097,
            "name": "MS From Top Level",
            "details": "Extended weapon routed by top-level JSON weapon field",
            "levels": [{ "attack": 150, "sharpness_type": 12, "sharpness_level": 4 }]
          }]
        }"#;
        let parsed_ext = parse_manifest_bytes(ext_top_obj, DirHint::Weapon).unwrap();
        assert_eq!(parsed_ext.extended_weapons.len(), 1);
        assert_eq!(parsed_ext.extended_weapons[0].equipment.weapon.get(), 16);
        assert!(parsed_ext.native_weapons.is_empty());

        // Top-level reserved `"weapon": 5` or `15` must fail even with empty `equipments`.
        let reserved_top_5 = br#"{ "weapon": 5, "equipments": [] }"#;
        assert!(
            parse_manifest_bytes(reserved_top_5, DirHint::Unified)
                .unwrap_err()
                .contains("Reserved or protected weapon type 5")
        );
        let reserved_top_15 = br#"{ "weapon": 15, "equipments": [] }"#;
        assert!(
            parse_manifest_bytes(reserved_top_15, DirHint::Weapon)
                .unwrap_err()
                .contains("Reserved or protected weapon type 15")
        );
    }

    #[test]
    fn native_ranged_levels_use_gu_table_bounds_and_empty_shells() {
        let parse = |kind, id, fields: &str| {
            let manifest = format!(
                r#"{{"weapon":{kind},"equipments":[{{
                    "id":{id},"name":"Test","details":"Test",
                    "levels":[{{"attack":100,{fields}}}]
                }}]}}"#
            );
            parse_manifest_bytes(manifest.as_bytes(), DirHint::Weapon)
        };
        for id in [200, 31004] {
            for (kind, limit) in [(4, 74), (6, 55)] {
                let shots = |i| format!(r#""special_shots":[0,0,0,0,{i}]"#);
                let ok = parse(kind, id, &shots(limit - 1)).unwrap();
                assert_eq!(ok.native_weapons[0].levels[0].unique_shell, [74; 5]);
                assert!(parse(kind, id, &shots(limit)).is_err());
                assert!(parse(kind, id, r#""unique_shell":[0,0,0,0,75]"#).is_err());
                let fields = r#""unique_shell":[34,0,74,0,0],
                        "unique_have_shell_count":[20,10,0,0,0],
                        "unique_shell_count":[3,2,0,0,0]"#;
                let ok = parse(kind, id, fields).unwrap();
                assert_eq!(
                    ok.native_weapons[0].levels[0].unique_shell,
                    [34, 0, 74, 74, 74]
                );
            }
            assert!(parse(10, id, r#""charge_shots":[0,1,2,20]"#).is_ok());
            assert!(parse(10, id, r#""charge_shots":[0,1,2,21]"#).is_err());
            assert!(parse(10, id, r#""charge_levels":5"#).is_err());
        }
    }

    #[test]
    fn high_glaive_checks_the_native_insect_table() {
        let manifest = |id| {
            format!(
                r#"{{"weapon":13,"equipments":[{{
                "id":31013,"insect_type":{id},"name":"Glaive","details":"Test",
                "levels":[{{"attack":100,"sharpness_type":12,"sharpness_level":0}}]
            }}]}}"#
            )
        };
        for id in [0, 1, 12, 23, 31] {
            let parsed = parse_manifest_bytes(manifest(id).as_bytes(), DirHint::Weapon).unwrap();
            assert_eq!(parsed.native_weapons[0].base.element2_or_extra, id.max(1));
        }
        for id in [32, 255] {
            assert!(parse_manifest_bytes(manifest(id).as_bytes(), DirHint::Weapon).is_err());
        }
    }

    #[test]
    fn native_weapon_uses_full_equipment_key_but_rejects_reserved_types() {
        let json = br#"{
          "weapon": 0,
          "equipments": [{
            "id": 4097,
            "rarity": 1,
            "name": "SDK GS",
            "details": "Global ID",
            "levels": [{ "attack": 100, "sharpness_type": 12, "sharpness_level": 0 }]
          }]
        }"#;
        let parsed = parse_manifest_bytes(json, DirHint::Unified).unwrap();
        assert_eq!(parsed.native_weapons[0].base.index, 4097);
        assert_eq!(parsed.native_weapons[0].base.kind.gu_id(), 0);
        assert!(parsed.extended_weapons.is_empty());

        let json_15 = br#"{
          "weapon": 15,
          "equipments": [{
            "id": 4097,
            "rarity": 1,
            "name": "Reserved",
            "details": "Should fail",
            "levels": [{ "attack": 100, "sharpness_type": 12, "sharpness_level": 0 }]
          }]
        }"#;
        assert!(parse_manifest_bytes(json_15, DirHint::Weapon).is_err());

        let json_with_bad_id_native = br#"{
          "weapon": 0,
          "equipments": [{
            "id": 136,
            "model_id": 200,
            "rarity": 1,
            "name": "Protected native index",
            "details": "Should fail",
            "levels": [{ "attack": 100, "sharpness_type": 12, "sharpness_level": 0 }]
          }]
        }"#;
        let err_id = parse_manifest_bytes(json_with_bad_id_native, DirHint::Weapon).unwrap_err();
        assert!(err_id.contains("protected native weapon"), "{err_id}");
    }

    #[test]
    fn unified_manifest_parses_native_weapon_armor_amulet_and_extended() {
        let json_nat = r#"{
          "weapon": 11,
          "equipments": [{
            "id": 130,
            "model_id": 205,
            "rarity": 8,
            "element": 1,
            "element2": 3,
            "name": { "eng": "Twin Ember", "chS": "双焰" },
            "details": "Dual element DB",
            "levels": [
              { "attack": 220, "sharpness_type": 18, "sharpness_level": 9, "element_value": 24, "element_value2": 18, "slots": 2 }
            ],
            "forge_recipe": { "level": 1, "category": 0, "rank": 2, "materials": [[9, 2]] },
            "shop": { "open_flag": 1, "open_flag2": 0 }
          }]
        }"#.as_bytes();
        let parsed = parse_manifest_bytes(json_nat, DirHint::Unified).unwrap();
        assert_eq!(parsed.native_weapons.len(), 1);
        assert_eq!(parsed.native_weapons[0].base.kind.gu_id(), 11);
        assert_eq!(parsed.native_weapons[0].base.index, 130);
        assert_eq!(parsed.native_weapons[0].creates.len(), 1);

        let json_armor = r#"{
          "armor": [{
            "id": 1291,
            "part": 0,
            "model_id": 805,
            "rarity": 7,
            "resistances": [3, -2, 0, 0, 1],
            "name": "Ex Helm",
            "details": "Head piece",
            "slots": 2,
            "skills": [[10, 4], [12, 3]],
            "levels": [
              { "defense": 80 },
              { "defense": 90 }
            ],
            "forge_recipe": { "materials": [[9, 1]] },
            "shop": { "open_flag": 1 }
          }]
        }"#.as_bytes();
        let parsed_arm = parse_manifest_bytes(json_armor, DirHint::Unified).unwrap();
        assert_eq!(parsed_arm.armor.len(), 1);
        assert_eq!(parsed_arm.armor[0].index, 1291);
        assert!(parsed_arm.armor[0].enabled[ArmorPart::Head.table_index()]);
        assert!(!parsed_arm.armor[0].enabled[ArmorPart::Body.table_index()]);
        assert_eq!(parsed_arm.armor[0].defense, 80);
        assert_eq!(parsed_arm.armor[0].max_lv, 2);
        assert_eq!(parsed_arm.armor[0].max_lv_for_limit, 0);
        assert_eq!(parsed_arm.armor[0].defense_curve.unwrap()[0], 10);

        let json_amulet = r#"{
          "amulets": {
            "tiers": [{ "id": 11, "price": 5000, "rarity": 10, "name": "Mythic Talisman", "details": "Rare tier" }],
            "skill_pools": [{ "pool": 7, "skill_type": 42, "min_value": 3, "max_value": 10 }],
            "slot_pools": [{ "pool": 3, "probs": [10, 30, 40, 20] }]
          }
        }"#.as_bytes();
        let parsed_aml = parse_manifest_bytes(json_amulet, DirHint::Unified).unwrap();
        assert_eq!(parsed_aml.amulet_tiers.len(), 1);
        assert_eq!(parsed_aml.amulet_tiers[0].index, 11);
        assert_eq!(parsed_aml.amulet_skills.len(), 1);
        assert_eq!(parsed_aml.amulet_slots.len(), 1);

        let json_ext = r#"{
          "weapon": 17,
          "equipments": [{
            "id": 4353,
            "rarity": 1,
            "name": "Test Tonfa",
            "details": "Extended weapon",
            "archive": "arc\\frontier\\tonfa",
            "model": "weapon\\frontier\\tonfa\\wi010",
            "offhand_model": "weapon\\frontier\\tonfa\\wi010_off",
            "levels": [
              { "attack": 100, "sharpness_type": 12, "sharpness_level": 0, "slots": 0 }
            ]
          }]
        }"#.as_bytes();
        let parsed_ext = parse_manifest_bytes(json_ext, DirHint::Unified).unwrap();
        assert_eq!(parsed_ext.extended_weapons.len(), 1);
        assert_eq!(parsed_ext.extended_weapons[0].equipment.weapon.get(), 17);
        assert!(parsed_ext.extended_weapons[0].offhand_model.is_some());

        // Mixing weapon, armor, and amulet definitions in a single manifest must be rejected.
        for bad_mix in [
            r#"{
              "weapon": 7,
              "equipments": [{ "id": 205, "name": "LS", "details": "LS", "levels": [{ "attack": 200 }] }],
              "armor": [{ "id": 1301, "part": 0, "name": "Helm", "levels": [{ "defense": 80 }] }]
            }"#,
            r#"{
              "weapon": 0,
              "equipments": [{ "id": 140, "name": "GS", "details": "GS", "levels": [{ "attack": 200 }] }],
              "amulets": { "tiers": [{ "id": 11, "rarity": 8, "name": "Amulet", "details": "Amulet" }] }
            }"#,
            r#"{
              "armor": [{ "id": 1301, "part": 0, "name": "Helm", "levels": [{ "defense": 80 }] }],
              "amulets": { "tiers": [{ "id": 11, "rarity": 8, "name": "Amulet", "details": "Amulet" }] }
            }"#,
            r#"{ "weapon": 0, "part": 0, "equipments": [] }"#,
            r#"{ "archive": "arc\\bad", "amulets": { "tiers": [{ "id": 11, "rarity": 8, "name": "Amulet", "details": "Amulet" }] } }"#,
        ] {
            let err = parse_manifest_bytes(bad_mix.as_bytes(), DirHint::Unified).unwrap_err();
            assert!(
                err.contains("cannot mix weapon, armor, and amulet")
                    || err.contains("Amulet manifest cannot define archive"),
                "unexpected error for {bad_mix}: {err}"
            );
        }
    }

    #[test]
    fn parses_inline_and_top_level_derivations_for_native_and_extended() {
        let json_native = r#"{
          "weapon": 0,
          "equipments": [
            {
              "id": 140,
              "model_id": 210,
              "rarity": 6,
              "name": "Inline Native",
              "details": "Derives inline",
              "derivations": [
                { "level": 3, "target": 141, "recipe": { "materials": [[9, 2]] } }
              ],
              "levels": [
                { "attack": 180, "sharpness_type": 12, "sharpness_level": 4 },
                { "attack": 200, "sharpness_type": 12, "sharpness_level": 5 },
                { "attack": 220, "sharpness_type": 12, "sharpness_level": 6 }
              ]
            }
          ],
          "derivations": [
            { "from": 140, "level": 4, "target": 142, "recipe": { "materials": [[9, 1]] } }
          ]
        }"#.as_bytes();
        let parsed_nat = parse_manifest_bytes(json_native, DirHint::Unified).unwrap();
        assert_eq!(parsed_nat.native_weapons[0].base.derive_id[0], 141);
        assert_eq!(parsed_nat.native_weapons[0].base.derive_lv[0], 3);
        assert_eq!(parsed_nat.native_weapons[0].extra_processes.len(), 1);
        assert_eq!(parsed_nat.native_weapons[0].extra_processes[0].0, 141);
        assert_eq!(parsed_nat.native_weapons[0].extra_processes[0].1.lv, 1);
        assert_eq!(parsed_nat.native_derivations.len(), 1);
        assert_eq!(parsed_nat.native_derivations[0].from, 140);
        assert_eq!(parsed_nat.native_derivations[0].level, 4);
        assert_eq!(parsed_nat.native_derivations[0].target, 142);

        let json_ext = r#"{
          "weapon": 16,
          "equipments": [
            {
              "id": 4097,
              "rarity": 2,
              "name": "MS Alpha",
              "details": "Derives forward",
              "derivations": [
                { "level": 2, "target": 4098, "recipe": { "materials": [[9, 2]] } }
              ],
              "levels": [
                { "attack": 100, "sharpness_type": 12, "sharpness_level": 0 },
                { "attack": 130, "sharpness_type": 17, "sharpness_level": 5 }
              ]
            }
          ],
          "derivations": [
            { "from": 4098, "level": 1, "target": 4099, "recipe": { "materials": [[9, 3]] } }
          ]
        }"#.as_bytes();
        let parsed_ext = parse_manifest_bytes(json_ext, DirHint::Unified).unwrap();
        assert_eq!(parsed_ext.extended_derivations.len(), 2);
        assert_eq!(parsed_ext.extended_derivations[0].min_upgrade, 1);
        assert_eq!(parsed_ext.extended_derivations[0].target.get(), 4098);
        assert_eq!(parsed_ext.extended_derivations[1].from.get(), 4098);
        assert_eq!(parsed_ext.extended_derivations[1].min_upgrade, 0);
        assert_eq!(parsed_ext.extended_derivations[1].target.get(), 4099);

        // Built-in GU weapon parent (`from: 1`) and built-in target with recipe (`target: 1`) must fail.
        let builtin_parent_deriv = br#"{
          "weapon": 0,
          "derivations": [
            { "from": 1, "level": 3, "target": 140, "recipe": { "materials": [[9, 1]] } }
          ]
        }"#;
        assert!(parse_manifest_bytes(builtin_parent_deriv, DirHint::Unified).is_err());

        let builtin_target_recipe = br#"{
          "weapon": 0,
          "derivations": [
            { "from": 140, "level": 2, "target": 1, "recipe": { "materials": [[9, 1]] } }
          ]
        }"#;
        assert!(parse_manifest_bytes(builtin_target_recipe, DirHint::Unified).is_err());

        let too_many = r#"{
          "weapon": 16,
          "equipments": [{
            "id": 4097,
            "rarity": 1,
            "name": "Eight branches",
            "details": "Invalid",
            "levels": [{ "attack": 100, "sharpness_type": 12, "sharpness_level": 0 }],
            "derivations": [
              { "level": 1, "target": 4098, "recipe": {} },
              { "level": 1, "target": 4099, "recipe": {} },
              { "level": 1, "target": 4100, "recipe": {} },
              { "level": 1, "target": 4101, "recipe": {} },
              { "level": 1, "target": 4102, "recipe": {} },
              { "level": 1, "target": 4103, "recipe": {} },
              { "level": 1, "target": 4104, "recipe": {} },
              { "level": 1, "target": 4105, "recipe": {} }
            ]
          }]
        }"#.as_bytes();
        assert!(parse_manifest_bytes(too_many, DirHint::Unified).is_err());
    }

    #[test]
    fn rejects_legacy_economy_fields_on_native_and_extended_weapons() {
        for payload in [
            r#"{
              "weapon": 0,
              "equipments": [{
                "id": 140,
                "name": "Illegal Purchase",
                "details": "Should fail",
                "purchase_price": 1000,
                "levels": [{ "attack": 100, "sharpness_type": 12, "sharpness_level": 0 }]
              }]
            }"#,
            r#"{
              "weapon": 0,
              "equipments": [{
                "id": 140,
                "name": "Illegal Sale",
                "details": "Should fail",
                "levels": [{ "attack": 100, "sharpness_type": 12, "sharpness_level": 0, "sale_price": 500 }]
              }]
            }"#,
            r#"{
              "weapon": 16,
              "equipments": [{
                "id": 4097,
                "name": "Legacy Extended Purchase",
                "details": "Should fail",
                "purchase_price": 1000,
                "levels": [{ "attack": 100, "sharpness_type": 12, "sharpness_level": 0 }]
              }]
            }"#,
            r#"{
              "weapon": 16,
              "equipments": [{
                "id": 4097,
                "name": "Legacy Extended Sale",
                "details": "Should fail",
                "levels": [{ "attack": 100, "sharpness_type": 12, "sharpness_level": 0, "sale_price": 500 }]
              }]
            }"#,
            r#"{
              "weapon": 16,
              "equipments": [{
                "id": 4097,
                "name": "Legacy Extended Zenny",
                "details": "Should fail",
                "forge_recipe": { "zenny": 500, "materials": [[9, 1]] },
                "levels": [{ "attack": 100, "sharpness_type": 12, "sharpness_level": 0 }]
              }]
            }"#,
        ] {
            assert!(
                parse_manifest_bytes(payload.as_bytes(), DirHint::Unified).is_err(),
                "legacy economy payload unexpectedly parsed: {payload}"
            );
        }

        let bad_pcl = r#"{
          "weapon": 16,
          "equipments": [{
            "id": 4097,
            "price": 100,
            "price_change_level": 1,
            "name": "Bad PCL",
            "details": "Should fail",
            "levels": [{ "attack": 100, "sharpness_type": 12, "sharpness_level": 0 }]
          }]
        }"#.as_bytes();
        assert!(parse_manifest_bytes(bad_pcl, DirHint::Unified).is_err());

        let bad_limit = r#"{
          "weapon": 16,
          "equipments": [{
            "id": 4097,
            "price": 100,
            "limit_level": 1,
            "name": "Bad Limit",
            "details": "Should fail",
            "levels": [{ "attack": 100, "sharpness_type": 12, "sharpness_level": 0 }]
          }]
        }"#.as_bytes();
        assert!(parse_manifest_bytes(bad_limit, DirHint::Unified).is_err());
    }

    #[test]
    fn native_and_extended_weapons_share_unified_json_style() {
        let native_json = r#"{
          "weapon": 11,
          "equipments": [
            {
              "id": 130,
              "model_id": 205,
              "rarity": 8,
              "element": 1,
              "element2": 3,
              "sound_material": 2,
              "sound_request": 44,
              "special_skill": 1,
              "name": "Unified Duals",
              "details": "Native weapon in unified JSON style",
              "archive": "arc\\custom\\w11",
              "model": "weapon\\custom\\w11\\r",
              "offhand_model": "weapon\\custom\\w11\\l",
              "shop": true,
              "forge_recipe": { "materials": [[9, 2]] },
              "levels": [
                {
                  "attack": 180,
                  "sharpness_type": 12,
                  "sharpness_level": 4,
                  "element_value": 20,
                  "element_value2": 14,
                  "slots": 1,
                  "upgrade_recipe": { "category": 0, "rank": 2, "materials": [[10, 3]] }
                },
                {
                  "attack": 240,
                  "sharpness_type": 68,
                  "sharpness_level": 9,
                  "element_value": 28,
                  "element_value2": 22,
                  "slots": 2
                }
              ]
            }
          ]
        }"#.as_bytes();

        let extended_json = r#"{
          "weapon": 17,
          "equipments": [
            {
              "id": 4355,
              "price": 1000,
              "price_change_level": 3,
              "limit_level": 1,
              "shop": { "open_flag": 2, "open_flag2": 12 },
              "element": 2,
              "sound_material": 4,
              "sound_request": 88,
              "name": "Unified Tonfa",
              "details": "Extended weapon using clean full-word field names",
              "archive": "arc\\frontier\\tonfa",
              "model": "weapon\\frontier\\tonfa\\wi010",
              "offhand_model": "weapon\\frontier\\tonfa\\wi010_off",
              "forge_recipe": { "materials": [[9, 2]] },
              "levels": [
                {
                  "attack": 150,
                  "sharpness_type": 12,
                  "sharpness_level": 3,
                  "element_value": 18,
                  "upgrade_recipe": { "materials": [[10, 3]] }
                },
                {
                  "attack": 220,
                  "sharpness_type": 17,
                  "sharpness_level": 6,
                  "element_value": 26
                }
              ],
              "derivations": [
                { "level": 2, "target": 4356, "recipe": { "materials": [[11, 2]] } }
              ]
            }
          ]
        }"#.as_bytes();

        let parsed_nat = parse_manifest_bytes(native_json, DirHint::Unified).unwrap();
        assert_eq!(parsed_nat.native_weapons.len(), 1);
        let nw = &parsed_nat.native_weapons[0];
        assert_eq!(nw.base.index, 130);
        assert_eq!(nw.base.element, 1);
        assert_eq!(nw.base.element2_or_extra, 3);
        assert_eq!(nw.base.snd_material, 2);
        assert_eq!(nw.base.srqr_no, 44);
        assert!(!nw.auto_model_id);
        assert_eq!(nw.shop, Some(NativeShopEntry { open_flag: 0, open_flag2: 0 }));
        assert_eq!(nw.creates.len(), 1);
        assert_eq!(nw.creates[0].lv, 1);
        assert_eq!(nw.processes.len(), 1);
        assert_eq!(nw.processes[0].lv, 2);
        assert_eq!(nw.processes[0].items[0], 10);
        assert_eq!(nw.levels[0].element_value, 20);
        assert_eq!(nw.levels[0].element_value2_or_extra, 14);
        assert_eq!(nw.levels[1].kire_type, 68);
        assert!(nw.primary_model.is_some() && nw.secondary_model.is_some());

        let parsed_ext = parse_manifest_bytes(extended_json, DirHint::Unified).unwrap();
        assert_eq!(parsed_ext.extended_weapons.len(), 1);
        let ew = &parsed_ext.extended_weapons[0];
        assert_eq!(ew.equipment.id.get(), 4355);
        assert_eq!(ew.equipment.rarity, 1);
        assert_eq!(ew.equipment.price, 1000);
        assert_eq!(ew.equipment.price_change_level, 3);
        assert_eq!(ew.equipment.limit_level, 1);
        assert_eq!(ew.shop, Some(NativeShopEntry { open_flag: 2, open_flag2: 12 }));
        assert_eq!(ew.equipment.elements[0].id(), 2);
        assert_eq!(ew.equipment.sound_material, 4);
        assert_eq!(ew.equipment.sound_request, 88);
        assert!(ew.model.is_some() && ew.offhand_model.is_some());
        assert_eq!(ew.forge_recipe.unwrap().materials[0], Material { item: 9, quantity: 2 });
        assert_eq!(ew.upgrades.len(), 1);
        assert_eq!(ew.upgrades[0].0, 0);
        assert_eq!(ew.upgrades[0].1.materials[0], Material { item: 10, quantity: 3 });
        assert_eq!(parsed_ext.extended_derivations.len(), 1);
        assert_eq!(parsed_ext.extended_derivations[0].min_upgrade, 1);
        assert_eq!(parsed_ext.extended_derivations[0].target.get(), 4356);

        // Native weapon with explicit `id` omitting `model_id` with custom paths requests auto `model_id`.
        let native_auto_mid = r#"{
          "weapon": 0,
          "equipments": [{
            "id": 140,
            "name": "Auto Model GS",
            "details": "Auto model_id",
            "archive": "arc\\custom\\w00",
            "model": "weapon\\custom\\w00\\mesh",
            "levels": [{ "attack": 200, "sharpness_type": 12, "sharpness_level": 4 }]
          }]
        }"#.as_bytes();
        let auto_parsed = parse_manifest_bytes(native_auto_mid, DirHint::Unified).unwrap();
        assert!(auto_parsed.native_weapons[0].auto_model_id);
        assert_eq!(auto_parsed.native_weapons[0].base.model_id, 0);

        // Native SA/CB/GL/IG/HH second-channel aliases (`bin_type` / `bin_element_value`).
        let native_aliases = r#"{
          "weapon": 8,
          "equipments": [{
            "id": 121,
            "element": 4,
            "bin_type": 2,
            "name": "Fill SA",
            "details": "SA phial alias",
            "levels": [
              { "attack": 200, "element_value": 30, "bin_element_value": 1, "sharpness_type": 12, "sharpness_level": 4 }
            ]
          }]
        }"#.as_bytes();
        let filled = parse_manifest_bytes(native_aliases, DirHint::Unified).unwrap();
        assert_eq!(filled.native_weapons[0].base.element, 4);
        assert_eq!(filled.native_weapons[0].base.element2_or_extra, 2);
        assert_eq!(filled.native_weapons[0].levels[0].element_value, 30);
        assert_eq!(filled.native_weapons[0].levels[0].element_value2_or_extra, 1);

        // Removed legacy field aliases and removed `elements`/`element_values` array fields must be rejected.
        for legacy_payload in [
            r#"{ "weapon": 0, "equipments": [{ "index": 140, "name": "x", "levels": [{ "attack": 100 }] }] }"#,
            r#"{ "weapon": 0, "equipments": [{ "id": 140, "name": "x", "create": { "materials": [[9, 1]] }, "levels": [{ "attack": 100 }] }] }"#,
            r#"{ "weapon": 0, "equipments": [{ "id": 140, "name": "x", "levels": [{ "attack": 100, "kire_type": 12 }] }] }"#,
            r#"{ "weapon": 0, "equipments": [{ "id": 140, "elements": [1, 0], "name": "x", "details": "x", "levels": [{ "attack": 100 }] }] }"#,
            r#"{ "weapon": 0, "equipments": [{ "id": 140, "name": "x", "details": "x", "levels": [{ "attack": 100, "element_values": [10, 0] }] }] }"#,
            r#"{ "weapon": 17, "equipments": [{ "id": 4355, "snd_material": 1, "name": "x", "levels": [{ "attack": 100 }] }] }"#,
            r#"{ "weapon": 17, "equipments": [{ "id": 4355, "srqr_no": 1, "name": "x", "levels": [{ "attack": 100 }] }] }"#,
            r#"{ "weapon": 17, "equipments": [{ "id": 4355, "primary_model": "a", "name": "x", "levels": [{ "attack": 100 }] }] }"#,
            r#"{ "weapon": 17, "equipments": [{ "id": 4355, "name": "x", "levels": [{ "attack": 100, "process": { "materials": [[9, 1]] } }, { "attack": 120 }] }] }"#,
            r#"{ "weapon": 16, "equipments": [{ "id": 4357, "elements": [1, 2], "name": "x", "details": "x", "levels": [{ "attack": 100 }] }] }"#,
            r#"{ "weapon": 16, "equipments": [{ "id": 4357, "name": "x", "details": "x", "levels": [{ "attack": 100, "element_values": [10, 0] }] }] }"#,
        ] {
            assert!(
                parse_manifest_bytes(legacy_payload.as_bytes(), DirHint::Unified).is_err(),
                "legacy payload unexpectedly parsed: {legacy_payload}"
            );
        }

        // Invalid final-level `upgrade_recipe` must error.

        let final_upgrade_native = r#"{
          "weapon": 0,
          "equipments": [{
            "id": 142,
            "name": "Bad Native Upgrade",
            "details": "Upgrade on final level",
            "levels": [{ "attack": 100, "upgrade_recipe": { "materials": [[9, 1]] } }]
          }]
        }"#.as_bytes();
        assert!(parse_manifest_bytes(final_upgrade_native, DirHint::Unified).is_err());

        let final_upgrade_ext = r#"{
          "weapon": 16,
          "equipments": [{
            "id": 4358,
            "name": "Bad Ext Upgrade",
            "details": "Upgrade on final level",
            "levels": [{ "attack": 100, "upgrade_recipe": { "materials": [[9, 1]] } }]
          }]
        }"#.as_bytes();
        assert!(parse_manifest_bytes(final_upgrade_ext, DirHint::Unified).is_err());
    }

    #[test]
    fn rejects_overriding_built_in_native_weapon_and_armor_models() {
        let weapon_model_ov = r#"{
          "weapon": 0,
          "equipments": [{
            "id": 140,
            "model_id": 10,
            "name": "Override GS",
            "details": "Illegal override",
            "archive": "arc\\custom\\w00",
            "model": "weapon\\custom\\w00\\mesh",
            "levels": [{ "attack": 150, "sharpness_type": 12, "sharpness_level": 4 }]
          }]
        }"#.as_bytes();
        assert!(parse_manifest_bytes(weapon_model_ov, DirHint::Unified).is_err());

        let weapon_pwl_ov = r#"{
          "weapon": 0,
          "equipments": [{
            "id": 140,
            "model_id": 10,
            "name": "Override PWL",
            "details": "Illegal PWL override",
            "pwl": { "gmk_mot_no": 1, "disp_type": 2, "carry_type": 3 },
            "levels": [{ "attack": 150, "sharpness_type": 12, "sharpness_level": 4 }]
          }]
        }"#.as_bytes();
        assert!(parse_manifest_bytes(weapon_pwl_ov, DirHint::Unified).is_err());

        let reuse_stock_model = r#"{
          "weapon": 0,
          "equipments": [{
            "id": 140,
            "model_id": 10,
            "name": "Stock Model Reuse",
            "details": "Reuses built-in model cleanly without overriding it",
            "levels": [{ "attack": 150, "sharpness_type": 12, "sharpness_level": 4 }]
          }]
        }"#.as_bytes();
        let parsed = parse_manifest_bytes(reuse_stock_model, DirHint::Unified).unwrap();
        assert_eq!(parsed.native_weapons[0].base.model_id, 10);
        assert!(parsed.native_weapons[0].primary_model.is_none());

        let armor_model_ov = r#"{
          "armor": [{
            "id": 1290,
            "part": 0,
            "model_id": 120,
            "rarity": 5,
            "name": "Override Helm",
            "details": "Illegal",
            "archive": "arc\\custom\\arm",
            "model": "custom\\arm\\helm",
            "levels": [{ "defense": 10 }]
          }]
        }"#.as_bytes();
        assert!(parse_manifest_bytes(armor_model_ov, DirHint::Unified).is_err());

        let armor_auto_mid = r#"[{
          "id": 1290,
          "part": 0,
          "name": "Auto Model Helm",
          "archive": { "male": "arc\\custom\\m", "female": "arc\\custom\\f" },
          "model": "custom\\arm\\helm",
          "levels": [{ "defense": 20 }]
        }]"#.as_bytes();
        let parsed_arm = parse_manifest_bytes(armor_auto_mid, DirHint::Armor).unwrap();
        assert_eq!(parsed_arm.armor.len(), 1);
        assert!(parsed_arm.armor[0].auto_model_id);
        assert_eq!(parsed_arm.armor[0].model_id, 0);
        assert_eq!(parsed_arm.armor[0].model_overrides.len(), 2);
    }

    #[test]
    fn parses_reverse_derived_from_for_extended_and_native_weapons() {
        let ext_json = r#"{
          "weapon": 16,
          "equipments": [
            {
              "id": 4099,
              "rarity": 6,
              "name": "Convergent Spike",
              "details": "Derived from two parents (array syntax)",
              "derived_from": [
                { "from": 4097, "level": 3, "recipe": { "materials": [[9, 2]] } },
                { "from": 4098, "level": 2, "recipe": { "materials": [[10, 1]] } }
              ],
              "levels": [
                { "attack": 260, "sharpness_type": 68, "sharpness_level": 9 }
              ]
            },
            {
              "id": 4100,
              "rarity": 7,
              "name": "Single Parent Child",
              "details": "Single object derived_from shorthand",
              "derived_from": { "from": 4099, "level": 1, "recipe": { "materials": [[11, 2]] } },
              "levels": [
                { "attack": 310, "sharpness_type": 68, "sharpness_level": 10 }
              ]
            }
          ]
        }"#.as_bytes();

        let parsed = parse_manifest_bytes(ext_json, DirHint::Unified).unwrap();
        assert_eq!(parsed.extended_derivations.len(), 3);
        assert_eq!(parsed.extended_derivations[0].from.get(), 4097);
        assert_eq!(parsed.extended_derivations[0].min_upgrade, 2);
        assert_eq!(parsed.extended_derivations[0].target.get(), 4099);
        assert_eq!(parsed.extended_derivations[1].from.get(), 4098);
        assert_eq!(parsed.extended_derivations[1].min_upgrade, 1);
        assert_eq!(parsed.extended_derivations[1].target.get(), 4099);
        assert_eq!(parsed.extended_derivations[2].from.get(), 4099);
        assert_eq!(parsed.extended_derivations[2].min_upgrade, 0);
        assert_eq!(parsed.extended_derivations[2].target.get(), 4100);

        let nat_json = r#"{
          "weapon": 0,
          "equipments": [
            {
              "id": 141,
              "model_id": 212,
              "name": "Native Child GS",
              "details": "Reverse derivation between appended native weapons",
              "derived_from": { "from": 140, "level": 3, "recipe": { "materials": [[9, 2]] } },
              "levels": [
                { "attack": 280, "sharpness_type": 68, "sharpness_level": 9 }
              ]
            }
          ]
        }"#.as_bytes();

        let parsed_nat = parse_manifest_bytes(nat_json, DirHint::Unified).unwrap();
        assert_eq!(parsed_nat.native_weapons[0].reverse_derivations.len(), 1);
        let (from_idx, lv, ref proc_opt) = parsed_nat.native_weapons[0].reverse_derivations[0];
        assert_eq!((from_idx, lv), (140, 3));
        assert_eq!(proc_opt.unwrap().lv, 1);

        // Built-in GU weapon cannot be modified via child's derived_from.
        let builtin_rev = br#"{
          "weapon": 0,
          "equipments": [{
            "id": 141,
            "name": "Illegal Child",
            "details": "Bad parent",
            "derived_from": { "from": 1, "level": 1 },
            "levels": [{ "attack": 200, "sharpness_type": 12, "sharpness_level": 4 }]
          }]
        }"#;
        assert!(parse_manifest_bytes(builtin_rev, DirHint::Unified).is_err());

        // Legacy aliases (`source`, `lv`, `process`) must fail.
        let legacy_rev = r#"{
          "weapon": 16,
          "equipments": [{
            "id": 4099,
            "name": "Legacy",
            "derived_from": { "source": 4097, "lv": 1, "process": { "materials": [[9, 1]] } },
            "levels": [{ "attack": 100 }]
          }]
        }"#.as_bytes();
        assert!(parse_manifest_bytes(legacy_rev, DirHint::Unified).is_err());

        // Self-derivation, level 0, and duplicate `from` must error.
        let self_rev = r#"{
          "weapon": 16,
          "equipments": [{
            "id": 4099,
            "name": "Self",
            "details": "Bad",
            "derived_from": { "from": 4099, "level": 1, "recipe": {} },
            "levels": [{ "attack": 100 }]
          }]
        }"#.as_bytes();
        assert!(parse_manifest_bytes(self_rev, DirHint::Unified).is_err());

        let zero_lv_rev = r#"{
          "weapon": 16,
          "equipments": [{
            "id": 4099,
            "name": "Zero",
            "details": "Bad",
            "derived_from": { "from": 4097, "level": 0, "recipe": {} },
            "levels": [{ "attack": 100 }]
          }]
        }"#.as_bytes();
        assert!(parse_manifest_bytes(zero_lv_rev, DirHint::Unified).is_err());

        let dup_from_rev = r#"{
          "weapon": 16,
          "equipments": [{
            "id": 4099,
            "name": "Dup",
            "details": "Bad",
            "derived_from": [
              { "from": 4097, "level": 1, "recipe": {} },
              { "from": 4097, "level": 2, "recipe": {} }
            ],
            "levels": [{ "attack": 100 }]
          }]
        }"#.as_bytes();
        assert!(parse_manifest_bytes(dup_from_rev, DirHint::Unified).is_err());
    }

    #[test]
    fn armor_directory_manifest_merges_same_id_and_builds_defense_curves() {
        let armor_dir_json = r#"{
          "part": 0,
          "archive": { "male": "arc\\arm\\m", "female": "arc\\arm\\f" },
          "equipments": [
            {
              "id": 1290,
              "rarity": 8,
              "resistances": [2, -1, 0, 0, 1],
              "name": "Merged Helm",
              "slots": 2,
              "skills": [[10, 4]],
              "model": "arm\\m_helm",
              "levels": [
                { "defense": 80, "upgrade_recipe": { "materials": [[9, 1]] } },
                { "defense": 95, "limit": true, "upgrade_recipe": { "materials": [[10, 2]] } },
                { "defense": 120, "limit": true }
              ],
              "forge_recipe": { "materials": [[9, 2]] },
              "shop": true
            },
            {
              "id": 1290,
              "part": 1,
              "name": "Merged Mail",
              "slots": 1,
              "skills": [[10, 2]],
              "model": "arm\\m_mail",
              "forge_recipe": { "materials": [[9, 3]] }
            },
            {
              "id": 1291,
              "part": 4,
              "name": "Standalone Greaves",
              "levels": [{ "defense": 60 }, { "defense": 70 }]
            }
          ]
        }"#.as_bytes();
        let parsed = parse_manifest_bytes(armor_dir_json, DirHint::Armor).unwrap();
        assert_eq!(parsed.armor.len(), 2);

        let merged = &parsed.armor[0];
        assert_eq!(merged.index, 1290);
        assert!(merged.enabled[ArmorPart::Head.table_index()]);
        assert!(merged.enabled[ArmorPart::Body.table_index()]);
        assert!(!merged.enabled[ArmorPart::Arm.table_index()]);
        assert!(merged.auto_model_id);
        assert_eq!(merged.max_lv, 1);
        assert_eq!(merged.max_lv_for_limit, 2);
        assert_eq!(merged.defense, 80);
        let curve = merged.defense_curve.unwrap();
        assert_eq!(curve[0], 15);
        assert_eq!(curve[1], 25);
        assert_eq!(curve[2..], [0u8; 18]);
        assert_eq!(merged.creates.len(), 2);
        assert_eq!(merged.processes.len(), 2);
        assert_eq!(merged.processes[0].lv, 2);
        assert_eq!(merged.processes[1].lv, 3);
        assert_eq!(merged.shop, Some(NativeShopEntry { open_flag: 0, open_flag2: 0 }));
        assert_eq!(merged.model_overrides.len(), 4);

        let standalone = &parsed.armor[1];
        assert_eq!(standalone.index, 1291);
        assert!(standalone.enabled[ArmorPart::Leg.table_index()]);
        assert!(!standalone.auto_model_id);
        assert_eq!(standalone.defense, 60);
        assert_eq!(standalone.defense_curve.unwrap()[0], 10);

        // Directory separation, same-id conflicts, limit rules, and removed armor keys.
        assert!(parse_manifest_bytes(br#"{ "weapon": 0, "equipments": [] }"#, DirHint::Armor).is_err());
        assert!(parse_manifest_bytes(br#"{ "part": 0, "equipments": [] }"#, DirHint::Weapon).is_err());
        assert!(parse_manifest_bytes(
            br#"{ "archive": { "male": "arc\\m", "female": "arc\\f" }, "equipments": [] }"#,
            DirHint::Weapon
        ).is_err());
        assert!(parse_manifest_bytes(br#"[{ "id": 1292, "part": 5, "name": "Bad", "levels": [{ "defense": 10 }] }]"#, DirHint::Armor).is_err());
        assert!(parse_manifest_bytes(br#"[{ "part": 0, "name": "MissingId", "levels": [{ "defense": 10 }] }]"#, DirHint::Armor).is_err());
        assert!(parse_manifest_bytes(
            br#"[{ "id": 1290, "part": 0, "name": "A", "levels": [{"defense": 10}] }, { "id": 1290, "part": 0, "name": "B" }]"#,
            DirHint::Armor
        ).is_err());
        assert!(parse_manifest_bytes(
            br#"[{ "id": 1290, "part": 0, "rarity": 5, "name": "A", "levels": [{"defense": 10}] }, { "id": 1290, "part": 1, "rarity": 6, "name": "B" }]"#,
            DirHint::Armor
        ).is_err());
        assert!(parse_manifest_bytes(
            br#"[{ "id": 1292, "part": 0, "name": "Lim1", "levels": [{ "defense": 10, "limit": true }] }]"#,
            DirHint::Armor
        ).is_err());
        assert!(parse_manifest_bytes(
            br#"[{ "id": 1292, "part": 0, "name": "LimGap", "levels": [{ "defense": 10 }, { "defense": 20, "limit": true }, { "defense": 30 }] }]"#,
            DirHint::Armor
        ).is_err());
        assert!(parse_manifest_bytes(
            br#"[{ "id": 1292, "part": 0, "name": "DecDef", "levels": [{ "defense": 30 }, { "defense": 20 }] }]"#,
            DirHint::Armor
        ).is_err());
        assert!(parse_manifest_bytes(
            br#"[{ "id": 1292, "part": 0, "name": "FinalUp", "levels": [{ "defense": 10, "upgrade_recipe": { "materials": [[9, 1]] } }] }]"#,
            DirHint::Armor
        ).is_err());
        for legacy_armor in [
            r#"[{ "id": 1292, "part": 0, "name": "x", "max_lv": 5, "levels": [{ "defense": 10 }] }]"#,
            r#"[{ "id": 1292, "part": 0, "name": "x", "defense_table": 1, "levels": [{ "defense": 10 }] }]"#,
            r#"[{ "id": 1292, "part": 0, "name": "x", "defense": 10, "levels": [{ "defense": 10 }] }]"#,
            r#"[{ "id": 1292, "part": 0, "name": "x", "resist": [1,0,0,0,0], "levels": [{ "defense": 10 }] }]"#,
            r#"[{ "id": 1292, "part": 0, "name": "x", "symbol_col": 1, "levels": [{ "defense": 10 }] }]"#,
            r#"[{ "id": 1292, "part": 0, "name": "x", "male_se": 1, "levels": [{ "defense": 10 }] }]"#,
            r#"[{ "parts": { "head": { "name": "x" } } }]"#,
        ] {
            assert!(
                parse_manifest_bytes(legacy_armor.as_bytes(), DirHint::Armor).is_err(),
                "legacy armor payload unexpectedly parsed: {legacy_armor}"
            );
        }
    }

    #[test]
    fn parses_effect_presets_and_bindings_on_new_equipment() {
        let json_nat = r#"{
          "weapon": 0,
          "effect_presets": {
            "base_glow": {
              "template": "mhgu:material_anim",
              "params": { "anim_id": 1, "mat_group": 1, "jump_to_end": true }
            },
            "custom_glow": {
              "preset": "base_glow",
              "params": { "mat_group": 2 }
            }
          },
          "equipments": [
            {
              "id": 140,
              "model_id": 211,
              "name": "Effect GS",
              "details": "Native weapon with effects",
              "effects": [
                "custom_glow",
                { "template": "mhgu:draw_group", "params": { "group": 2 } }
              ],
              "levels": [{ "attack": 240, "sharpness_type": 68, "sharpness_level": 8 }]
            }
          ]
        }"#.as_bytes();

        let parsed = parse_manifest_bytes(json_nat, DirHint::Unified).unwrap();
        assert_eq!(parsed.effect_presets.len(), 2);
        assert_eq!(parsed.effect_presets[0].0, "base_glow");
        assert_eq!(
            parsed.effect_presets[0].1.target_ref,
            BindingRef::Template(String::from("mhgu:material_anim"))
        );
        assert_eq!(
            parsed.effect_presets[1].1.target_ref,
            BindingRef::Preset(String::from("base_glow"))
        );

        assert_eq!(parsed.native_weapons.len(), 1);
        assert_eq!(parsed.native_weapons[0].effects.len(), 2);
        assert_eq!(
            parsed.native_weapons[0].effects[0].target_ref,
            BindingRef::Preset(String::from("custom_glow"))
        );
        assert_eq!(
            parsed.native_weapons[0].effects[1].target_ref,
            BindingRef::Template(String::from("mhgu:draw_group"))
        );

        let json_armor = r#"{
          "armor": [
            {
              "id": 1287,
              "part": 0,
              "model_id": 850,
              "name": "Helm",
              "effects": [
                "base_glow",
                { "template": "mhgu:particle", "params": { "eff_id": 12 } }
              ],
              "levels": [{ "defense": 40 }]
            }
          ]
        }"#.as_bytes();
        let parsed_armor = parse_manifest_bytes(json_armor, DirHint::Unified).unwrap();
        assert_eq!(parsed_armor.armor.len(), 1);
        assert_eq!(parsed_armor.armor[0].effects.len(), 2);
        assert_eq!(parsed_armor.armor[0].effects[0].0, Some(ArmorPart::Head));
        assert_eq!(parsed_armor.armor[0].effects[1].0, Some(ArmorPart::Head));

        let json_ext = r#"{
          "weapon": 16,
          "equipments": [
            {
              "id": 4097,
              "name": "Effect MS",
              "details": "Extended weapon with preset override",
              "effects": [
                { "preset": "custom_glow", "params": { "mat_group": null } }
              ],
              "levels": [{ "attack": 220, "sharpness_type": 68, "sharpness_level": 8 }]
            }
          ]
        }"#.as_bytes();
        let parsed_ext = parse_manifest_bytes(json_ext, DirHint::Unified).unwrap();
        assert_eq!(parsed_ext.extended_weapons.len(), 1);
        assert_eq!(parsed_ext.extended_weapons[0].effects.len(), 1);
        assert!(parsed_ext.extended_weapons[0].effects[0].params.get("mat_group").unwrap().is_null());

        // Alias `presets` works too.
        let alias_json = r#"{
          "presets": {
            "p1": { "template": "mhgu:sound_bank", "params": { "srqr_no": 200 } }
          }
        }"#.as_bytes();
        let alias_parsed = parse_manifest_bytes(alias_json, DirHint::Unified).unwrap();
        assert_eq!(alias_parsed.effect_presets.len(), 1);
        assert_eq!(alias_parsed.effect_presets[0].0, "p1");

        // Invalid entries must fail cleanly.
        let both_ref = r#"{
          "effect_presets": {
            "bad": { "template": "a", "preset": "b" }
          }
        }"#.as_bytes();
        assert!(parse_manifest_bytes(both_ref, DirHint::Unified).is_err());

        let neither_ref = r#"{
          "weapon": 16,
          "equipments": [{
            "id": 4097, "name": "Bad", "details": "Bad",
            "effects": [{ "params": { "x": 1 } }],
            "levels": [{ "attack": 100 }]
          }]
        }"#.as_bytes();
        assert!(parse_manifest_bytes(neither_ref, DirHint::Unified).is_err());

        let bad_params = r#"{
          "effect_presets": {
            "bad": { "template": "a", "params": [1, 2, 3] }
          }
        }"#.as_bytes();
        assert!(parse_manifest_bytes(bad_params, DirHint::Unified).is_err());
    }

    #[test]
    fn parses_trait_presets_and_bindings_on_new_equipment() {
        let json_nat = r#"{
          "weapon": 0,
          "trait_presets": {
            "fast_bladescale": {
              "template": "mhgu:bladescale",
              "params": { "threshold": 21, "restore": 8 }
            },
            "super_bladescale": {
              "preset": "fast_bladescale",
              "params": { "restore_with_skill": 12 }
            }
          },
          "equipments": [
            {
              "id": 140,
              "model_id": 211,
              "name": "Trait GS",
              "details": "Native weapon with traits",
              "traits": [
                "mhgu:deviant_gauge",
                "super_bladescale",
                { "template": "mhgu:chaotic_affinity", "params": { "negative_affinity": 35 } }
              ],
              "levels": [{ "attack": 240, "sharpness_type": 68, "sharpness_level": 8 }]
            }
          ]
        }"#.as_bytes();

        let parsed = parse_manifest_bytes(json_nat, DirHint::Unified).unwrap();
        assert_eq!(parsed.trait_presets.len(), 2);
        assert_eq!(parsed.trait_presets[0].0, "fast_bladescale");
        assert_eq!(parsed.native_weapons[0].traits.len(), 3);
        assert_eq!(
            parsed.native_weapons[0].traits[0].target_ref,
            BindingRef::Auto(String::from("mhgu:deviant_gauge"))
        );
        assert_eq!(
            parsed.native_weapons[0].traits[1].target_ref,
            BindingRef::Auto(String::from("super_bladescale"))
        );
        assert_eq!(
            parsed.native_weapons[0].traits[2].target_ref,
            BindingRef::Template(String::from("mhgu:chaotic_affinity"))
        );

        let json_armor = r#"{
          "armor": [
            {
              "id": 1287,
              "part": 0,
              "model_id": 850,
              "name": "Trait Helm",
              "traits": ["fast_bladescale"],
              "levels": [{ "defense": 40 }]
            },
            {
              "id": 1287,
              "part": 1,
              "name": "Trait Mail",
              "traits": [{ "template": "mhgu:deviant_gauge" }]
            }
          ]
        }"#.as_bytes();
        let parsed_armor = parse_manifest_bytes(json_armor, DirHint::Unified).unwrap();
        assert_eq!(parsed_armor.armor.len(), 1);
        assert_eq!(parsed_armor.armor[0].traits.len(), 2);
        assert_eq!(parsed_armor.armor[0].traits[0].0, Some(ArmorPart::Head));
        assert_eq!(parsed_armor.armor[0].traits[1].0, Some(ArmorPart::Body));

        let json_ext = r#"{
          "weapon": 16,
          "equipments": [
            {
              "id": 4097,
              "name": "Trait MS",
              "details": "Extended weapon with preset override",
              "traits": [
                { "preset": "super_bladescale", "params": { "restore": null } }
              ],
              "levels": [{ "attack": 220, "sharpness_type": 68, "sharpness_level": 8 }]
            }
          ]
        }"#.as_bytes();
        let parsed_ext = parse_manifest_bytes(json_ext, DirHint::Unified).unwrap();
        assert_eq!(parsed_ext.extended_weapons[0].traits.len(), 1);
        assert!(parsed_ext.extended_weapons[0].traits[0].params.get("restore").unwrap().is_null());

        let bad_trait = r#"{
          "trait_presets": {
            "bad": { "template": "a", "preset": "b" }
          }
        }"#.as_bytes();
        assert!(parse_manifest_bytes(bad_trait, DirHint::Unified).is_err());
    }

    #[test]
    fn parses_and_resolves_all_example_manifests() {
        extern crate std;
        use std::path::Path;

        fn collect_json(dir: &Path, root: &Path, out: &mut Vec<(String, Vec<u8>)>) {
            let mut entries: Vec<_> = std::fs::read_dir(dir)
                .expect("read examples/equipment")
                .map(|e| e.expect("dir entry").path())
                .collect();
            entries.sort();
            for path in entries {
                if path.is_dir() {
                    collect_json(&path, root, out);
                } else if path.extension().is_some_and(|e| e == "json") {
                    let rel = path
                        .strip_prefix(root)
                        .expect("strip prefix")
                        .to_string_lossy()
                        .replace('\\', "/");
                    let bytes = std::fs::read(&path).expect("read example json");
                    out.push((rel, bytes));
                }
            }
        }

        let examples_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/equipment");
        let mut files = Vec::new();
        collect_json(&examples_root, &examples_root, &mut files);
        assert!(files.len() >= 9, "expected >= 9 example JSONs, got {}", files.len());

        let mut effect_store = crate::equipment::schema::PresetStore::new();
        let mut trait_store = crate::equipment::schema::PresetStore::new();
        let mut manifests = Vec::new();

        for (rel, bytes) in &files {
            let hint = infer_dir_hint(rel);
            let parsed = parse_manifest_bytes(bytes, hint)
                .unwrap_or_else(|e| panic!("failed parsing example manifest {rel}: {e}"));
            for (name, preset) in &parsed.effect_presets {
                assert!(
                    effect_store.insert(name.clone(), preset.clone()).unwrap(),
                    "duplicate effect preset {name} in {rel}"
                );
            }
            for (name, preset) in &parsed.trait_presets {
                assert!(
                    trait_store.insert(name.clone(), preset.clone()).unwrap(),
                    "duplicate trait preset {name} in {rel}"
                );
            }
            manifests.push((rel.clone(), parsed));
        }

        let known_effects = [
            "mhgu:draw_group",
            "mhgu:material_anim",
            "mhgu:bone_gimmick",
            "mhgu:sound_bank",
            "mhgu:particle",
        ];
        let known_traits = [
            "mhgu:bladescale",
            "mhgu:evade_reload",
            "mhgu:chaotic_affinity",
            "mhgu:deviant_gauge",
            "mhgu:enhanced_close_coating",
            "example:frenzy_guard",
        ];

        for (rel, parsed) in &manifests {
            let mut all_effects = Vec::new();
            let mut all_traits = Vec::new();
            for w in &parsed.native_weapons {
                all_effects.extend(w.effects.iter());
                all_traits.extend(w.traits.iter());
            }
            for w in &parsed.extended_weapons {
                all_effects.extend(w.effects.iter());
                all_traits.extend(w.traits.iter());
            }
            for a in &parsed.armor {
                all_effects.extend(a.effects.iter().map(|(_, b)| b));
                all_traits.extend(a.traits.iter().map(|(_, b)| b));
            }
            for binding in all_effects {
                let (tpl, _) = effect_store
                    .resolve_with_templates(binding, |n| known_effects.contains(&n))
                    .unwrap_or_else(|e| panic!("effect resolve error in {rel}: {e}"))
                    .unwrap_or_else(|| panic!("unresolved effect in {rel}: {binding:?}"));
                assert!(known_effects.contains(&tpl.as_str()), "unexpected effect {tpl} in {rel}");
            }
            for binding in all_traits {
                let (tpl, _) = trait_store
                    .resolve_with_templates(binding, |n| known_traits.contains(&n))
                    .unwrap_or_else(|e| panic!("trait resolve error in {rel}: {e}"))
                    .unwrap_or_else(|| panic!("unresolved trait in {rel}: {binding:?}"));
                assert!(known_traits.contains(&tpl.as_str()), "unexpected trait {tpl} in {rel}");
            }
        }
    }

    #[test]
    fn requires_explicit_stable_ids_and_protects_native_weapon_ranges_while_model_id_auto_assigns() {
        // Explicit valid boundary IDs succeed, and omitted / null `model_id` still auto-assigns.
        let valid_gs = br#"{
          "weapon": 0,
          "equipments": [
            {
              "id": 137,
              "name": "Boundary GS",
              "details": "First valid GS id >= 137 with omitted model_id",
              "archive": "arc\\test\\w00",
              "model": "weapon\\test\\w00\\a",
              "levels": [{ "attack": 200, "sharpness_type": 12, "sharpness_level": 4 }]
            }
          ]
        }"#;
        let parsed_gs = parse_manifest_bytes(valid_gs, DirHint::Unified).unwrap();
        assert_eq!(parsed_gs.native_weapons.len(), 1);
        assert_eq!(parsed_gs.native_weapons[0].base.index, 137);
        assert!(parsed_gs.native_weapons[0].auto_model_id);

        let valid_cb = br#"{
          "weapon": 14,
          "equipments": [
            {
              "id": 81,
              "model_id": null,
              "name": "Boundary CB",
              "details": "First valid CB id >= 81 with null model_id",
              "archive": "arc\\test\\w14",
              "model": "weapon\\test\\w14\\b",
              "levels": [{ "attack": 210, "sharpness_type": 12, "sharpness_level": 4 }]
            }
          ]
        }"#;
        let parsed_cb = parse_manifest_bytes(valid_cb, DirHint::Unified).unwrap();
        assert_eq!(parsed_cb.native_weapons.len(), 1);
        assert_eq!(parsed_cb.native_weapons[0].base.index, 81);
        assert!(parsed_cb.native_weapons[0].auto_model_id);

        let valid_ext = br#"{
          "weapon": 16,
          "equipments": [
            {
              "id": 256,
              "name": "Boundary Ext",
              "details": "First valid extended EquipmentId >= 256",
              "levels": [{ "attack": 220, "sharpness_type": 12, "sharpness_level": 4 }]
            }
          ]
        }"#;
        let parsed_ext = parse_manifest_bytes(valid_ext, DirHint::Unified).unwrap();
        assert_eq!(parsed_ext.extended_weapons[0].equipment.id.get(), 256);

        let valid_armor = br#"{
          "armor": [
            {
              "id": 1287,
              "part": 0,
              "model_id": null,
              "name": "Boundary Armor Helm",
              "archive": "arc\\test\\arm",
              "model": "armor\\test\\helm",
              "levels": [{ "defense": 60 }]
            }
          ]
        }"#;
        let parsed_armor = parse_manifest_bytes(valid_armor, DirHint::Unified).unwrap();
        assert_eq!(parsed_armor.armor[0].index, 1287);
        assert!(parsed_armor.armor[0].auto_model_id);

        let valid_amulet = br#"{
          "amulets": {
            "tiers": [
              { "id": 11, "rarity": 8, "name": "Boundary Amulet", "details": "Explicit id >= 11" }
            ]
          }
        }"#;
        let parsed_amulet = parse_manifest_bytes(valid_amulet, DirHint::Unified).unwrap();
        assert_eq!(parsed_amulet.amulet_tiers[0].index, 11);

        // Omitted / null / 0 / protected built-in `id`s and invalid `model_id: 0` must fail.
        for bad_json in [
            // Native weapon missing / null / 0 / built-in / >65535 id
            r#"{"weapon":0,"equipments":[{"name":"B","details":"B","levels":[{"attack":100,"sharpness_type":12,"sharpness_level":0}]}]}"#,
            r#"{"weapon":0,"equipments":[{"id":null,"name":"B","details":"B","levels":[{"attack":100,"sharpness_type":12,"sharpness_level":0}]}]}"#,
            r#"{"weapon":0,"equipments":[{"id":0,"name":"B","details":"B","levels":[{"attack":100,"sharpness_type":12,"sharpness_level":0}]}]}"#,
            r#"{"weapon":0,"equipments":[{"id":1,"name":"B","details":"B","levels":[{"attack":100,"sharpness_type":12,"sharpness_level":0}]}]}"#,
            r#"{"weapon":0,"equipments":[{"id":136,"name":"B","details":"B","levels":[{"attack":100,"sharpness_type":12,"sharpness_level":0}]}]}"#,
            r#"{"weapon":14,"equipments":[{"id":80,"name":"B","details":"B","levels":[{"attack":100,"sharpness_type":12,"sharpness_level":0}]}]}"#,
            r#"{"weapon":0,"equipments":[{"id":65536,"name":"B","details":"B","levels":[{"attack":100,"sharpness_type":12,"sharpness_level":0}]}]}"#,
            // Extended weapon missing / null / protected native equipment range 0..256
            r#"{"weapon":16,"equipments":[{"name":"B","details":"B","levels":[{"attack":100,"sharpness_type":12,"sharpness_level":0}]}]}"#,
            r#"{"weapon":16,"equipments":[{"id":null,"name":"B","details":"B","levels":[{"attack":100,"sharpness_type":12,"sharpness_level":0}]}]}"#,
            r#"{"weapon":16,"equipments":[{"id":0,"name":"B","details":"B","levels":[{"attack":100,"sharpness_type":12,"sharpness_level":0}]}]}"#,
            r#"{"weapon":16,"equipments":[{"id":1,"name":"B","details":"B","levels":[{"attack":100,"sharpness_type":12,"sharpness_level":0}]}]}"#,
            r#"{"weapon":16,"equipments":[{"id":16,"name":"B","details":"B","levels":[{"attack":100,"sharpness_type":12,"sharpness_level":0}]}]}"#,
            r#"{"weapon":16,"equipments":[{"id":255,"name":"B","details":"B","levels":[{"attack":100,"sharpness_type":12,"sharpness_level":0}]}]}"#,
            // Armor missing / null / 0 / <1287
            r#"{"armor":[{"part":0,"name":"B","levels":[{"defense":50}]}]}"#,
            r#"{"armor":[{"id":null,"part":0,"name":"B","levels":[{"defense":50}]}]}"#,
            r#"{"armor":[{"id":0,"part":0,"name":"B","levels":[{"defense":50}]}]}"#,
            r#"{"armor":[{"id":1286,"part":0,"name":"B","levels":[{"defense":50}]}]}"#,
            // Amulet missing / null / 0 / <11
            r#"{"amulets":{"tiers":[{"rarity":8,"name":"B","details":"B"}]}}"#,
            r#"{"amulets":{"tiers":[{"id":null,"rarity":8,"name":"B","details":"B"}]}}"#,
            r#"{"amulets":{"tiers":[{"id":0,"rarity":8,"name":"B","details":"B"}]}}"#,
            r#"{"amulets":{"tiers":[{"id":10,"rarity":8,"name":"B","details":"B"}]}}"#,
            // Explicit model_id: 0 with custom assets still fails even with valid explicit id
            r#"{"weapon":0,"equipments":[{"id":140,"model_id":0,"name":"B","details":"B","archive":"arc\\b","model":"weapon\\b","levels":[{"attack":100,"sharpness_type":12,"sharpness_level":0}]}]}"#,
            r#"{"weapon":0,"equipments":[{"id":140,"model_id":0,"name":"B","details":"B","pwl":{"gmk_mot_no":1},"levels":[{"attack":100,"sharpness_type":12,"sharpness_level":0}]}]}"#,
            r#"{"armor":[{"id":1287,"part":0,"model_id":0,"name":"B","archive":"arc\\b","model":"armor\\b","levels":[{"defense":50}]}]}"#,
        ] {
            assert!(
                parse_manifest_bytes(bad_json.as_bytes(), DirHint::Unified).is_err(),
                "expected rejection for {bad_json}"
            );
        }
    }
}
