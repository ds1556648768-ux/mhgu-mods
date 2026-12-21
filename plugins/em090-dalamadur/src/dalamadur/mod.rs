//! Dalamadur (蛇王龙). MH4U em024 / em083.
use crate::port as fx;
use crate::{
    common::{self, Assets, Pair, Surfaces, note_text},
    port,
};
use mhgu_sdk::{
    gather::GatherDropRow,
    monster::{
        MonsterDefinition, MonsterEntity,
        species::{
            SpeciesDefinition, SpeciesIcon,
            notes::{MonsterNote, NoteText, NoteUnlock},
        },
    },
    sound::Bank,
};

mod behavior;
pub(crate) use behavior::sync_parts;

// 1001486 (HR) / 1002936 (G).
static HEAD_DROPS_HR: [GatherDropRow; 3] = [
    GatherDropRow::new(20, 1, 40679),
    GatherDropRow::new(80, 1, 40681),
    GatherDropRow::END,
];

static HEAD_DROPS_G: [GatherDropRow; 3] = [
    GatherDropRow::new(20, 1, 40679),
    GatherDropRow::new(80, 1, 41370),
    GatherDropRow::END,
];

pub(crate) static PAIR: Pair = Pair::new(Assets {
    body: port::SPECIES_BODY,
    tail: port::SPECIES_TAIL,
    parent_joint: port::TAIL_PARENT_JOINT,
    body_sound: Bank::new(port::SOUND_BODY),
    tail_sound: Bank::new(port::SOUND_TAIL),
    effects: &fx::EFFECTS,
    spans: fx::MEF_SPANS,
    physical: fx::logical_to_physical,
    heat_fx: [fx::FX_HEAT_ENRAGED, fx::FX_HEAT_COILED],
    aura_hit: fx::FX_AURA_HIT,
    beam_fx: fx::FX_HYPERBEAM,
    beam_rows: [fx::HDE_SHELL_BEAM_NORMAL, fx::HDE_SHELL_BEAM_SURGE],
    tremor_row: port::entity_tail::HDE_TAIL_TREMOR,
    impact_rows: [fx::HDE_METEOR_IMPACT, fx::HDE_LIGHT_IMPACT],
    breath: common::breath::Resources {
        multi: fx::HDE_BREATH_MULTI,
        single: fx::HDE_BREATH_SINGLE,
        impact: fx::HDE_BREATH_IMPACT,
        chain: fx::HDE_BREATH_CHAIN,
        flight_fx: fx::FX_BREATH,
        wall_multi_fx: fx::FX_BREATH_HIT_MULTI,
        wall_single_fx: fx::FX_BREATH_HIT_SINGLE,
        floor_fx: fx::FX_BREATH_FLOOR,
        chain_fx: fx::FX_BREATH_CHAIN,
    },
    head_drops: [&HEAD_DROPS_HR, &HEAD_DROPS_G],
    meteor_fx: [
        fx::FX_EM024_003,
        fx::FX_METEOR_HIT,
        fx::FX_EM024_006,
        fx::FX_EM024_007,
    ],
    meteor_rows: [fx::HDE_SHELL_METEOR_HEAVY, fx::HDE_SHELL_METEOR_LIGHT],
    surfaces: Surfaces::new(
        port::SURFACE_SETS_BODY[1],
        port::SURFACE_SETS_TAIL[1],
        port::STRIPS_BODY[1],
        port::STRIPS_TAIL[1],
    ),
});

const NAME: NoteText = note_text(c"ダラ・アマデュラ", c"Dalamadur", c"蛇王龍", c"蛇王龙");
const BODY_ICON: SpeciesIcon = SpeciesIcon::Texture {
    code: 14024,
    path: c"GUI\\mh4u\\species\\em096_00",
};
const TAIL_ICON: SpeciesIcon = SpeciesIcon::Texture {
    code: 14083,
    path: c"GUI\\mh4u\\species\\em097_00",
};

// GU MonsterNote family 13 = Elder Dragon (古龍種, verified on em012/em013/em027/em072/em084 at 0x162D9F0).
static NOTE: MonsterNote = MonsterNote {
    description: note_text(
        c"おとぎ話に語られる巨大な古龍。\r\n千剣山に巻き付くほどの巨躯を持ち、\r\n一振りで山々を砕く圧倒的な力を誇る。",
        c"A colossal Elder Dragon spoken of in ancient\r\nmyths. Coiled around Speartip Crag, a single\r\nsweep of its body can shatter mountains.",
        c"傳說於古老神話中的超巨大古龍。\r\n盤踞千劍山的龐大身軀僅一擊便足以\r\n粉碎群山，並能召喚落星與蒼藍烈焰。",
        c"传说于古老神话中的超巨大古龙。\r\n盘踞千剑山的庞大身躯仅一击便足以\r\n粉碎群山，并能召唤落星与苍蓝烈焰。",
    ),
    tips: note_text(
        c"盤踞中は身体を登って背びれや頭を攻撃可能。\r\n胸部の蒼炎による熱ダメージや横掃光線、\r\n落下する凶星に注意。罠・捕獲・毒・麻痺・睡眠は無効。",
        c"Climb its coiled body to strike the back and head.\r\nBeware blue-flame heat, sweeping hyperbeams,\r\nand falling meteors. Immune to traps and ailments except Blast.",
        c"盤踞時可攀爬蛇軀攻擊背鰭與頭部。\r\n需警惕胸口蒼炎熱傷、橫掃光束與落星隕石。\r\n陷阱、捕獲與爆破以外的異常狀態均無效。",
        c"盘踞时可攀爬蛇躯攻击背鳍与头部。\r\n需警惕胸口苍炎热伤、横扫光束与落星陨石。\r\n陷阱、捕获与爆破以外的异常状态均无效。",
    ),
    unlock: NoteUnlock::AfterHunt,
    family: Some(13),
    danger: 8,
    capturable: false,
};

static BODY: SpeciesDefinition = common::species(
    port::SPECIES_BODY,
    port::RESOURCES_BODY,
    NAME,
    BODY_ICON,
    true,
);
static TAIL: SpeciesDefinition = common::species(
    port::SPECIES_TAIL,
    port::RESOURCES_TAIL,
    NAME,
    TAIL_ICON,
    false,
);
static ACTORS: [MonsterEntity; 2] = common::entities(&BODY, &TAIL, &NOTE);
static DEFINITION: MonsterDefinition = MonsterDefinition {
    entities: &ACTORS,
    on_destroy: Some(on_destroy),
};

extern "C" fn on_destroy(actor: u32) {
    common::encounter::on_actor_destroyed(&PAIR, actor);
}

pub(crate) fn bind() -> bool {
    common::bind(&DEFINITION)
}
