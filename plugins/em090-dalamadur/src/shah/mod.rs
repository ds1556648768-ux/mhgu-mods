//! Shah Dalamadur (蛇帝龙). MH4U em110 / em111.
use crate::port::entity_shah as fx;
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

pub(crate) mod overheat;

// 4U 1003BD8 -> 1002A42. Shah has a separate eye as well as a blade.
static HEAD_DROPS: [GatherDropRow; 3] = [
    GatherDropRow::new(20, 1, 41379),
    GatherDropRow::new(80, 1, 41378),
    GatherDropRow::END,
];

pub(crate) static PAIR: Pair = Pair::new(Assets {
    body: port::SPECIES_SHAH,
    tail: port::SPECIES_SHAH_TAIL,
    parent_joint: port::SHAH_TAIL_PARENT_JOINT,
    body_sound: Bank::new(port::SOUND_SHAH),
    tail_sound: Bank::new(port::SOUND_SHAH_TAIL),
    effects: &fx::EFFECTS,
    spans: fx::MEF_SPANS,
    physical: fx::logical_to_physical,
    heat_fx: [fx::FX_HEAT_ENRAGED, fx::FX_HEAT_COILED],
    aura_hit: fx::FX_AURA_HIT,
    beam_fx: fx::FX_HYPERBEAM,
    beam_rows: [fx::HDE_SHELL_BEAM_NORMAL, fx::HDE_SHELL_BEAM_SURGE],
    tremor_row: port::entity_shah_tail::HDE_TAIL_TREMOR,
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
    head_drops: [&HEAD_DROPS; 2],
    meteor_fx: [
        fx::FX_EM110_003,
        fx::FX_METEOR_HIT,
        fx::FX_EM110_006,
        fx::FX_EM110_007,
    ],
    meteor_rows: [fx::HDE_SHELL_METEOR_HEAVY, fx::HDE_SHELL_METEOR_LIGHT],
    surfaces: Surfaces::new(
        port::SURFACE_SETS_SHAH[1],
        port::SURFACE_SETS_SHAH_TAIL[1],
        port::STRIPS_SHAH[1],
        port::STRIPS_SHAH_TAIL[1],
    ),
});

const NAME: NoteText = note_text(
    c"ダラ・アマデュラ亜種",
    c"Shah Dalamadur",
    c"蛇帝龍",
    c"蛇帝龙",
);
const BODY_ICON: SpeciesIcon = SpeciesIcon::Texture {
    code: 14110,
    path: c"GUI\\mh4u\\species\\em096_01",
};
const TAIL_ICON: SpeciesIcon = SpeciesIcon::Texture {
    code: 14111,
    path: c"GUI\\mh4u\\species\\em097_01",
};

static NOTE: MonsterNote = MonsterNote {
    description: note_text(
        c"紅い棘を背に連ねた蛇王龍の亜種。\r\n脱皮を経た白い体を千剣山に巻きつけ、\r\n灼熱の息吹で岩をも溶かす。",
        c"A pale subspecies of Dalamadur with a row\r\nof crimson spines. It coils around Speartip\r\nCrag and melts the rock with its breath.",
        c"背上排列著赤紅棘刺的蛇王龍亞種。\r\n蛻皮後的白色巨軀盤繞千劍山，\r\n灼熱的吐息連岩石也能熔化。",
        c"背上排列着赤红棘刺的蛇王龙亚种。\r\n蜕皮后的白色巨躯盘绕千剑山，\r\n灼热的吐息连岩石也能熔化。",
    ),
    tips: note_text(
        c"姿勢を変えると赤熱する部位も変わる。\r\n柔らかくなった部分を狙おう。\r\n攻撃の後も地面に残る熱に注意。",
        c"Watch for glowing parts as it changes stance.\r\nThese spots soften in the heat. Stay clear\r\nof the ground scorched by its attacks.",
        c"變換姿勢後，赤熱的部位也會改變。\r\n瞄準發紅變軟的部位，\r\n並避開攻擊後仍然灼熱的地面。",
        c"变换姿势后，赤热的部位也会改变。\r\n瞄准发红变软的部位，\r\n并避开攻击后仍然灼热的地面。",
    ),
    unlock: NoteUnlock::AfterHunt,
    family: Some(13),
    danger: 8,
    capturable: false,
};

static BODY: SpeciesDefinition = common::species(
    port::SPECIES_SHAH,
    port::RESOURCES_SHAH,
    NAME,
    BODY_ICON,
    true,
);
static TAIL: SpeciesDefinition = common::species(
    port::SPECIES_SHAH_TAIL,
    port::RESOURCES_SHAH_TAIL,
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
