"""Build a Rust EQM1 client and exercise the same bindings through old EEF1 / ETR1 NROs."""
import json
from pathlib import Path
from tempfile import TemporaryDirectory

from gu_replay import MANAGER, build_probe
from verify_equipment_effects import (
    EFFECT_LAZY_HOOKS, eef1_fns, init_tables, make_quest_actor_and_tables, pack_target_words,
)
from verify_equipment_registry import (
    BASE_FNS, EQUIPMENT_HOOKS, LEVEL_FNS, MSG_FNS, PWL_FNS, cstr, install_fake_heap, make_table_obj,
)
from verify_equipment_traits import TRAIT_LAZY_HOOKS, etr1_fns
from verify_weapon_ids import HOOKS, PROVIDER, ROOT, SAVE, boot, character_save, entry, select_character
from verify_menu import register_weapon

PROBE = r'''#![no_std]
#![deny(deprecated)]
use core::sync::atomic::{AtomicU32, Ordering};
use mhgu_sdk::{
    amulet::AmuletTierRegistration, armor::{ArmorPart, ArmorSeriesRegistration},
    equipment::{self, EquipmentManager, EquipmentSlot, EquipmentTarget, EquipmentView, ParamView, TemplateId},
    weapon::EquipmentId,
    equipment::effects::EffectTemplate,
    equipment::traits::TraitTemplate,
};

static TEMPLATES: AtomicU32 = AtomicU32::new(0);
static STARTS: AtomicU32 = AtomicU32::new(0);

#[forge::entry]
fn start() {
    equipment::when_ready(register);
}

unsafe extern "C" fn from_target(t: EquipmentTarget, _: *const ParamView) -> usize {
    (usize::from(t.model_id) << 16) | usize::from(t.id)
}

// Re-enter the same registry from a trait query. Holding the instance lock would deadlock.
unsafe extern "C" fn named(handle: usize) -> bool {
    let Some(id) = EquipmentId::new(handle as u16) else { return false };
    let manager = EquipmentManager::current().unwrap();
    let target = manager.weapons().target(id).unwrap();
    let tid = TemplateId(TEMPLATES.load(Ordering::Acquire) >> 16);
    manager.traits().resolve_for_target(target, tid) == Some(handle)
}

static EFFECT: EffectTemplate = EffectTemplate::new(c"test:fx", &[], from_target);
static TRAIT: TraitTemplate = {
    let mut t = TraitTemplate::new(c"test:trait", &[], from_target);
    t.query_named = Some(named);
    t
};

extern "C" fn register() {
    let manager = EquipmentManager::current().unwrap();
    let a = manager.effects().register_template(&EFFECT).unwrap();
    let b = manager.traits().register_template(&TRAIT).unwrap();
    TEMPLATES.store(a.get() | b.get() << 16, Ordering::Release);
    STARTS.fetch_add(1, Ordering::Relaxed);
}

#[unsafe(no_mangle)]
pub extern "C" fn templates() -> u32 {
    if STARTS.load(Ordering::Acquire) != 1 { return 0; }
    TEMPLATES.load(Ordering::Acquire)
}

#[unsafe(no_mangle)]
pub extern "C" fn register_set() -> bool {
    let manager = EquipmentManager::current().unwrap();
    for (index, model_id) in [(1287, 850), (1288, 851)] {
        let mut armor = ArmorSeriesRegistration {
            index, model_id, max_lv: 8, ..Default::default()
        };
        for part in &mut armor.parts { part.enabled = true; }
        if manager.armor().register(&armor) != Ok(index) { return false; }
    }
    manager.amulets().register_tier(&AmuletTierRegistration {
        index: 140, ..Default::default()
    }) == Ok(140)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn check_set(actor: u32, first: u32) -> u32 {
    let manager = EquipmentManager::current().unwrap();
    for slot in EquipmentSlot::ALL {
        let index = slot.index() as u32;
        let Some(view) = (unsafe { manager.equipped(actor, slot) }) else { return index + 10; };
        if view.slot() != slot || unsafe { manager.record(first + 44 * index) } != Some(view) {
            return index + 20;
        }
        let displayed = unsafe { manager.displayed(actor, slot) };
        match view {
            EquipmentView::Weapon {class: 0, id: 140, model_id: 211, level: 1} => (),
            EquipmentView::Armor {part, series: 1287, model_id: 850, level} if level == index as u16 => {
                let expected = EquipmentView::Armor {part, series: 1288, model_id: 851, level};
                if displayed != Some(expected) { return 30 + index; }
            }
            EquipmentView::Amulet {tier: 140} if view.target().is_none() && displayed == Some(view) => (),
            _ => return 40 + index,
        }
    }
    // The same trait and effect names can resolve different armor series on one actor.
    let fx = manager.effects();
    let tr = manager.traits();
    let guard = EquipmentTarget::armor_part(1287, Some(ArmorPart::Head), 0);
    let skin = EquipmentTarget::armor_part(1288, None, 0);
    fx.attach_json(skin, c"test:fx", b"{}", false).unwrap();
    tr.attach_json(guard, c"test:trait", b"{}", false).unwrap();
    let a = TemplateId(templates() & 65535);
    let b = TemplateId(templates() >> 16);
    if unsafe { fx.resolve_for_actor(actor, a) } != Some(851 << 16 | 1288) { return 50; }
    if unsafe { tr.resolve_for_actor(actor, b) } != Some(850 << 16 | 1287) { return 51; }
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn empty(actor: u32) -> bool {
    let manager = EquipmentManager::current().unwrap();
    EquipmentSlot::ALL.into_iter().all(|slot|
        unsafe { manager.equipped(actor, slot).is_none() && manager.displayed(actor, slot).is_none() }
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn grant_and_upgrade(id: u16) -> u32 {
    let manager = EquipmentManager::current().unwrap();
    let id = EquipmentId::new(id).unwrap();
    let instance = manager.weapons().grant(id).unwrap();
    let first = manager.weapons().instance(instance).unwrap();
    if first.equipment != id || first.upgrade != 0 || !manager.weapons().upgrade(instance) { return 0; }
    let second = manager.weapons().instance(instance).unwrap();
    if second.upgrade != 1 || manager.weapons().level(id, 1).is_none() { return 0; }
    instance
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn attach(id: u16, record: u32) -> u32 {
    let manager = EquipmentManager::current().unwrap();
    let target = if record != 0 {
        unsafe { manager.record(record) }.and_then(EquipmentView::target)
    } else {
        EquipmentId::new(id).and_then(|id| manager.weapons().target(id))
    };
    let Some(target) = target else { return 0; };
    u32::from(manager.effects().attach_json(target, c"test:fx", b"{}", false).is_ok())
        | u32::from(manager.traits().attach_json(target, c"test:trait", b"{}", false).is_ok()) << 1
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn check(actor: u32, expected_class: u16, level: u16, record: u32) -> usize {
    let manager = EquipmentManager::current().unwrap();
    let Some(view) = (unsafe { manager.equipped(actor, EquipmentSlot::Weapon) }) else { return 0; };
    let EquipmentView::Weapon {class, level: shown, ..} = view else { return 1; };
    if class != expected_class || shown != level { return 1; }
    let target = view.target().unwrap();
    if unsafe { manager.record(record) } != Some(view) ||
       unsafe { manager.displayed(actor, view.slot()) } != Some(view) { return 2; }
    if let Some(id) = EquipmentId::new(target.id) {
        if manager.weapons().target(id) != Some(target) { return 3; }
        let def = manager.weapons().definition(id).unwrap();
        let owned = manager.weapons().equipped_instance().unwrap();
        if def.id != id || def.weapon.get() != expected_class || owned.equipment != id ||
           owned.upgrade + 1 != shown || manager.weapons().instance(owned.id) != Some(owned) ||
           manager.weapons().equipped() != Some(def.weapon) || manager.weapons().level(id, owned.upgrade).is_none() {
            return 6;
        }
    }
    let a = TemplateId(templates() & 65535);
    let b = TemplateId(templates() >> 16);
    let fx = manager.effects();
    let tr = manager.traits();
    let resolved = fx.resolve_for_target(target, a);
    if resolved != tr.resolve_for_target(target, b) { return 4; }
    if resolved != unsafe { fx.resolve_for_actor(actor, a) }
        || resolved != unsafe { tr.resolve_for_actor(actor, b) } { return 5; }
    resolved.unwrap_or(0)
}
'''


def verify(probe, client_first):
    elf = (ROOT / "research/mhgu/main.elf").read_bytes()
    g = boot(elf, character_save({}), order=())
    install_fake_heap(g)
    hooks = EQUIPMENT_HOOKS.union(HOOKS, EFFECT_LAZY_HOOKS, TRAIT_LAZY_HOOKS)
    g.inline_hooks = g.inline_hooks.union(hooks)
    g.grid_hooks = g.grid_hooks.union(hooks)
    low = dict(entry(140), model_id=211)
    high = entry(10140)
    high.pop("model_id")
    high.update(pwl=dict(gmk_mot_no=0, disp_type=0, carry_type=0, sub_param=[0] * 4),
                traits=[{"template": "mhgu:chaotic_affinity", "params": {"negative_affinity": 35}}])
    g.romfs["app:/nativeNX/table/equipment/weapon/w00.json"] = json.dumps(
        dict(weapon=0, equipments=[low, high])).encode()
    g.romfs["app:/nativeNX/table/equipment/weapon/w11.json"] = json.dumps(
        dict(weapon=11, equipments=[dict(entry(140, kind=11), model_id=239)])).encode()
    modules = [(PROVIDER, 0x9000000), (probe, 0x9200000)]
    for path, address in modules[::-1] if client_first else modules:
        exports = g.load(path, address)
        for callback in ("forge_onLoad", "forge_onInit"):
            g.run(exports[callback], MANAGER)
        if path == probe:
            plugin = exports
            if client_first:
                assert not g.run(plugin["templates"])
    select_character(g, 0)
    register_weapon(g)
    assert g.run(plugin["register_set"]), g.logs[-4:]
    env = make_quest_actor_and_tables(g)
    tables, actor = env["s_equip"], env["actor"]
    local = env["manager"] + 124
    g.put(actor + 5060, local)
    g.stub(0x276278, lambda *_: actor)
    g.stub(0x275A30, lambda *_: local)
    for slot, spec, count in ((30, BASE_FNS, 126), (44, LEVEL_FNS, 1), (58, MSG_FNS, 126)):
        g.put(tables + 4 * slot, make_table_obj(g, spec[11], count))
    templates = g.run(plugin["templates"])
    assert templates & 65535 and templates >> 16
    legacy = [(eef1_fns(g), "test:fx", templates & 65535), (etr1_fns(g), "test:trait", templates >> 16)]
    for api, template, _ in legacy:
        for kind, wid in ((0, 3), (1, 10140), (0, 4097)):
            assert g.run(api["attach_json"], *pack_target_words(0, kind, wid),
                         cstr(g, template), 0, 0, 0) != 0
    put = plugin["attach"]
    get = plugin["check"]
    assert not g.run(put, 140, 0)    # class-local row cannot be guessed from the number
    assert not g.run(put, 65535, 0)  # no registration
    for wid in (10140, 4097):
        assert g.run(put, wid, 0) == 3, (wid, g.logs[-4:])
    for api, _, tid in legacy:
        assert not g.run(api["resolve_for_target"], *pack_target_words(1, 0, 10140), tid)
    init_tables(g, env)
    g.put(tables + 4 * 97, make_table_obj(g, PWL_FNS, 200))
    g.run(0x13C630, tables)
    assert g.run(plugin["empty"], actor)
    g.put(local + 28, 7 | (3 << 16))
    assert not g.run(put, 0, local + 24)  # built-in equipment remains read-only
    # A low weapon row and an unrelated amulet tier share number 140.
    g.put(local + 28, 7 | (140 << 16))
    for index in range(1, 6):
        g.put(local + 28 + 44 * index, index | ((index - 1) << 5) | (1287 << 16))
        g.put(local + 32 + 44 * index, 1288)
    g.put(local + 28 + 44 * 6, 6 | (140 << 16))
    result = g.run(plugin["check_set"], actor, local + 24)
    assert result == 0, (result, g.logs[-5:])
    # Previously built EEF1 clients request a weapon-only match.
    assert g.run(legacy[0][0]["resolve_for_actor"], actor, legacy[0][2]) == 0
    assert g.run(legacy[1][0]["resolve_for_actor"], actor, legacy[1][2]) == (850 << 16 | 1287)
    g.cpu.mem_write(local + 68, bytes(44 * 6))
    for kind, wid, model, rank in ((0, 140, 211, 0), (11, 140, 239, 1),
                                   (0, 10140, 212, 1), (16, 4097, 0, 3)):
        g.files[SAVE] = character_save({}, equipment=wid if wid > 255 else None, upgrade=rank)
        select_character(g, 0)
        g.put(local + 1236, kind if wid < 256 else 0)
        g.put(local + 28, (7 + kind | rank << 5 | wid << 16) if wid < 256 else (7 | 140 << 16))
        if wid < 256:
            assert g.run(put, 0, local + 24) == 3, (kind, wid, g.logs[-4:])
        expected = model << 16 | wid
        actual = g.run(get, actor, kind, rank + 1, local + 24)
        assert actual == expected, (kind, wid, hex(actual), hex(expected), g.logs[-4:])
        for api, _, tid in legacy:
            target = pack_target_words(1, 0, wid) if wid > 255 else pack_target_words(0, kind, wid)
            assert g.run(api["resolve_for_target"], *target, tid) == expected
            assert g.run(api["resolve_for_actor"], actor, tid) == expected
        if wid == 10140:
            base = g.run(0x13F03C, tables, local + 24)
            assert g.run(g.get(g.get(base) + 184), base) == 3
            assert g.run(0xDE16C, local + 24) == 3 and g.run(0xDE1C0, local + 24)
            assert g.run(0xDE21C, local + 24) == 35
            assert g.run(0xDBB98, local + 24) == 1
    for wid in (4097, 10140):
        assert g.run(plugin["grant_and_upgrade"], wid)
    g.put(actor + 5068, 8)
    assert not g.run(get, actor, 16, 4, local + 24)
    print(f"EQM1 client_first={client_first}: all seven slots, transmog, local/global IDs, levels, re-entry, EEF1/ETR1 passed")


if __name__ == "__main__":
    with TemporaryDirectory() as tmp:
        probe = build_probe(Path(tmp), "equipment-manager-probe", PROBE)
        for order in (False, True):
            verify(probe, order)
