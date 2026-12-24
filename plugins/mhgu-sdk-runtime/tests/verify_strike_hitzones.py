"""Replay independent strikes and style HDP templates through GU's damage resolvers."""
from pathlib import Path
from types import SimpleNamespace
import struct
import sys
import zlib

from unicorn import UC_HOOK_CODE
from unicorn.arm_const import UC_ARM_REG_S0, UC_ARM_REG_S1

PLUGINS = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(PLUGINS / "great-sword-extreme/tests"))
from damage_target import damage_target
from verify_style import (
    MANAGER, PROVIDER, api_for, boot, character_save, quest_entries, select_character,
    style_descriptor,
)
from verify_weapon_styles import CASES

IMPACT, SLASH = 1, 2
WEIGHTS = 11120
STYLES = {name + "-extreme": (weapon, style, vt) for name, weapon, style, vt, *_ in CASES}


def retail_hdp(weapon):
    return next(zlib.decompress(blob) for name, kind, blob in quest_entries(f"w{weapon:02}.arc")
                if kind == 0x4E2EF008 and name.endswith(f"pl_we{weapon:02}_hitdata".encode()))


def equip_templates(g, actor, weapon, shape):
    data = retail_hdp(weapon)
    raw, bank, vt = g.alloc(len(data)), g.alloc(112), g.alloc(72)
    g.cpu.mem_write(raw, data)
    g.put(bank, vt)
    g.put(vt + 64, 0x270D8C)
    g.put(vt + 68, 0x270D98)
    g.put(bank + 100, raw)
    g.put(bank + 104, raw + 16)
    g.put(actor + 12696, bank)
    g.put(actor + 12700, shape)


def template_attacks(g, actor, weapon, shape):
    equip_templates(g, actor, weapon, shape)
    attack = g.alloc(24)
    submit = g.get(api_for(g, b"mhgu::StyleRegistryV4", b"SRG4") + 8)
    with_stun = g.get(api_for(g, b"mhgu::StyleStunAttackV1", b"STA1"))

    def arm(state, template, secondary):
        hit = actor + (12504 if secondary else 12320)
        shield = weapon == 1 and template == 3
        g.run(0x1687A8, hit)
        flags = 7 | (0x80000000 if secondary else 0)
        g.cpu.mem_write(attack, struct.pack("<HHffIII", template, 100, 0., 6., flags, shape, int(shield)))
        g.cpu.mem_write(actor + 9478, struct.pack("<H2xH", 16, 0x8000 + state))
        if shield:
            assert g.run(with_stun, actor, attack, 12)
        else:
            assert g.run(submit, actor, attack)
        assert g.get(hit + 64) & 3 == (IMPACT if shield else SLASH)
        g.cpu.mem_write(actor + 9478, struct.pack("<H2xH", 1, 0))
        return hit

    return arm


def check_templates(g, actor, weapon, shape, settle, samples):
    arm = template_attacks(g, actor, weapon, shape)
    # Use non-default values to expose a missing binding even for 100/0 styles.
    g.put(actor + WEIGHTS, 0xA5005152)
    if not samples:
        rows = {0: (1, 5, 6), 1: (1, 3, 14), 11: (1, 2, 61, 62)}.get(weapon, (1,))
        samples = []
        for row in rows:
            shield = weapon == 1 and row == 3
            secondary = shield or (weapon == 11 and row in (2, 61))
            expected = (125 if weapon == 1 else 100, 0)
            if shield:
                expected = (0, 100)
            zones = [(cut, blunt, (cut * expected[0] + blunt * expected[1]) // 100)
                     for cut, blunt in ((20, 60), (60, 20))]
            samples.append((10, row, secondary, expected, zones))
    for state, row, secondary, expected, zones in samples:
        hit = arm(state, row, secondary)
        for cut, blunt, weighted in zones:
            amount = {20: 21, 60: 78, 25: 26, 75: 98}[weighted]
            buildup = (amount, 0) if expected[1] else (0, amount)
            settle(hit, cut, blunt, expected, amount, buildup, 12 if expected[1] else 0)
    if weapon == 1:
        # S10's shield and blade remain independent after changing actions.
        shield = arm(10, 3, True)
        blade = arm(10, 1, False)
        settle(shield, 60, 0, (0, 100), 0, (0, 0), 12)
        settle(blade, 60, 20, (125, 0), 98, (0, 98), 0)
        settle(shield, 20, 60, (0, 100), 78, (78, 0), 12)
        # 40 * 1.25 is a 50% damage term, but 40 is still below the skill threshold.
        settle(blade, 40, 60, (125, 0), 52, (0, 52), 0)
        # A native hit has reused the first hand. Its original 106 applies.
        g.run(0x29B12C, actor, 255, 255)
        g.cpu.mem_write(blade + 52, struct.pack("<H", g.half(blade + 52) ^ 1))
        settle(blade, 20, 60, (106, 0), 22, (0, 22), 0)
    print(f"GU w{weapon:02} checked {len(samples)} HDP submissions on both hitzones")


def setup(image, plugin=None, equipment=None, reverse=False, *, unbound=False):
    template = plugin in STYLES
    weapon, style, vtable = STYLES.get(plugin, (0, 17 if plugin == "tonfa" else 16, 0x1749A88))
    styles = {weapon: style} if template or unbound else {}
    g = boot(image, character_save(styles, equipment=equipment), order=())
    hooks = {0x178030, 0x1748A8, 0x17885C, 0x16C0C0, 0x170968, 0x9D6F8}
    g.inline_hooks |= hooks
    g.grid_hooks |= hooks
    modules = [(PROVIDER, 0x9000000)]
    if plugin:
        nro = PLUGINS / plugin / "dist" / plugin / "romfs/nativeNX/plugins" / (plugin.replace("-", "_") + ".nro")
        modules.append((nro, 0x9200000))
    for path, base in reversed(modules) if reverse else modules:
        exports = g.load(path, base)
        for cb in ("forge_onLoad", "forge_onInit"):
            g.run(exports[cb], MANAGER)
    if unbound:
        register = g.get(api_for(g, b"mhgu::StyleRegistryV4", b"SRG4"))
        desc = style_descriptor(g, style, weapon)
        g.cpu.mem_write(desc + 16, b"\x01")
        assert g.run(register, desc, 0, 0) == 0
    select_character(g, 0)
    mgr, actor, vt = (g.alloc(n) for n in (40032, 14000, 2224))
    equip = mgr + 124
    g.put(0x1885B58, mgr)
    g.put(mgr + 28, actor)
    g.cpu.mem_write(vt, bytes(g.cpu.mem_read(vtable, 2224)))
    g.cpu.mem_write(equip + 1236, bytes([weapon]))
    g.put(actor, vt)
    g.put(actor + 5060, equip)
    g.put(actor + 5068, 1)
    g.put(actor + 5104, 3)
    g.put(equip + 800, 100)
    g.cpu.mem_write(actor + 9478, struct.pack("<H2xH", 16, 0x8013))
    g.stub(0x3F8398, lambda *_: 0)
    g.stub(0x65FA04, lambda *_: 0x800)
    g.stub(0x13EFDC4, lambda dest, n, *_: g.cpu.mem_write(dest, bytes(n)))
    for addr in (0x887648, 0x887660, 0x27B918, 0x2AD288, 0x27C90C, 0x2864D4, 0x2864E0,
                 0xBAD1C, 0x1720D4, 0x3A8D68):
        g.stub(addr, lambda *_: 0)
    g.stub(0x2864C4, lambda _, skill, *args: int(skill == 146))  # Weakness Exploit
    g.put(actor + WEIGHTS, 0xA5000000)
    g.run(0x29B12C, actor, 255, 255)
    assert g.get(actor + WEIGHTS) == 0xA5000000 | (106 if weapon == 1 else 100)

    monster, status, table, part, manager, _ = damage_target(g, vt, native_affinity=True)
    for addr in (0x178030, 0x710F0):
        g.cpu.hook_del(g.traps.pop(addr))
    g.put(monster + 46576, 57)
    g.put(table + 1036, 0x9D8B4)
    channels = g.alloc(3)
    g.cpu.mem_write(channels, bytes([0, 1, 255]))
    g.put(g.get(monster + 30188) + 108, channels)
    zone = g.run(0xBAB60, monster, 0)
    shape, shape_vt, lookup, group, rows, entry = (g.alloc(n) for n in (112, 72, 4, 12, 4, 32))
    g.put(shape, shape_vt)
    g.put(shape_vt + 68, lookup)
    g.stub(lookup, lambda *_: group)
    g.put(group + 4, 1)
    g.put(group + 8, rows)
    g.put(rows, entry)
    sphere = struct.pack("<B3x7f", 1, 5., 0., 0., 0., 0., 0., 0.)
    g.cpu.mem_write(manager + 28, sphere)
    g.cpu.mem_write(manager + 8240, sphere)
    return SimpleNamespace(g=g, actor=actor, equip=equip, vt=vt, weapon=weapon, style=style,
                           monster=monster, status=status, part=part, zone=zone, manager=manager,
                           shape=shape, group=group, entry=entry)


def replay(image, plugin=None, equipment=None, reverse=False, *, samples=(), unbound=False):
    scene = setup(image, plugin, equipment, reverse, unbound=unbound)
    g, actor, equip, vt = scene.g, scene.actor, scene.equip, scene.vt
    weapon, style, template = scene.weapon, scene.style, plugin in STYLES
    monster, status, part, zone = scene.monster, scene.status, scene.part, scene.zone
    manager, shape, entry = scene.manager, scene.shape, scene.entry
    weights, events, callback_weights = [], [], []

    def sample(cpu, *_):
        weights.append(tuple(struct.unpack("<f", struct.pack("<I", cpu.reg_read(reg)))[0]
                             for reg in (UC_ARM_REG_S0, UC_ARM_REG_S1)))

    g.cpu.hook_add(UC_HOOK_CODE, sample, begin=0x16DC6C, end=0x16DC6C)
    listener = g.alloc(4)
    g.stub(listener, lambda event, *_: events.append(struct.unpack("<fI5xB", g.cpu.mem_read(event + 12, 14))))
    assert g.run(g.get(api_for(g, b"mhgu::HunterDamageV2", b"HDM2")), listener)
    first, second = actor + 12320, actor + 12504
    for hit in (first, second):
        g.run(0x1687A8, hit)
    strike = g.alloc(20)
    melee = api_for(g, b"mhgu::IndependentMelee", b"IMEL")
    submit = g.get(melee)
    tagged = g.get(api_for(g, b"mhgu::StrikePart", b"SPRT") + 4)
    if plugin:
        callback = g.alloc(4)
        g.stub(callback, lambda owner, *_: callback_weights.append(g.get(owner + WEIGHTS)))
        assert g.run(g.get(melee + 4), style, callback)

    def arm(hit, kind, group=None, stun=12, state=19):
        g.cpu.mem_write(actor + 9478, struct.pack("<H2xH", 16, 0x8000 + state))
        g.cpu.mem_write(strike, struct.pack("<2fHBx5B", 0., 6., 100, 0, kind, stun, 0, 0, 0))
        if group is None:
            assert g.run(submit, actor, strike, shape, 0)
        else:
            assert g.run(tagged, actor, strike, shape, group, 1)
        assert g.get(hit + 64) & 3 == kind

    def settle(hit, cut, blunt, expected, amount, buildup, ko, *, stale=False):
        before = g.get(actor + WEIGHTS)
        g.run(0x9D67C, monster)
        g.cpu.mem_write(zone, bytes([cut, blunt, 10, 0, 0, 0, 0, 0, 100]))
        g.cpu.mem_write(hit + 144, struct.pack("<HH", 0, 20))
        g.put(hit + 48, g.get(hit + 48) | 0x20000)
        weights.clear()
        events.clear()
        callback_weights.clear()
        g.run(0x16C0C0, manager, hit, monster)
        assert g.get(actor + WEIGHTS) == before
        notify = plugin and not template and not stale
        assert callback_weights == ([before] if notify else []), callback_weights
        physical = blunt if expected[1] else cut
        affinity = 1.25 if physical >= 45 else 1.
        actual = (weights, events, g.half(status + 1160), g.half(status + 1176),
                  g.half(status + 1192), g.half(status + 1234))
        assert actual == ([expected], [(affinity, amount, physical)] if amount else [],
                          amount, *buildup, ko), (plugin, cut, blunt, actual)
        assert g.cpu.mem_read(hit + 84, 1)[0] == (2 if physical >= 45 else 0)

    if unbound:
        # An independent style using a retail template without a weight
        # registration must preserve the current hunter coefficients.
        g.run(0x29B12C, actor, 106, 0)
        blade = template_attacks(g, actor, weapon, shape)(10, 1, False)
        settle(blade, 20, 60, (106, 0), 22, (0, 22), 0)
        print("SDK with unconfigured style: retail template kept native weights")
    elif template:
        check_templates(g, actor, weapon, shape, settle, samples)
        if weapon == 11:
            # w11's 11BAD38 selects the offhand by the shape's joint (8).
            # A failed poison roll must leave that hand empty, never dragon.
            g.cpu.mem_write(equip + 834, struct.pack("<hh", 4, 6))
            g.cpu.mem_write(equip + 804, struct.pack("<hh", 38, 25))
            g.stub(0x302208, lambda *_: roll)
            attack = template_attacks(g, actor, weapon, shape)
            for joint, roll, expected in ((7, 1, (0x80, 38)), (8, 1, (2, 25)), (8, 0, (0, 0))):
                g.put(entry, joint)
                hit = attack(10, 2 if joint == 8 else 1, joint == 8)
                actual = (g.get(hit + 72), g.half(hit + 80))
                assert actual == expected, (joint, roll, actual)
    elif samples:
        # Use fixed power to isolate the physical channel from action bonuses.
        for state, kind, expected, zones in samples:
            g.run(0x1687A8, first)
            arm(first, kind, 0 if plugin == "tonfa" else None, stun=0, state=state)
            for cut, blunt, physical in zones:
                assert physical == (blunt if expected[1] else cut), (state, kind, expected, physical)
                amount = {20: 21, 60: 78}[physical]
                buildup = (amount, 0) if kind == IMPACT else (0, amount)
                settle(first, cut, blunt, expected, amount, buildup, 0)
        print(plugin, len(samples), "source events matched GU weights, affinity and part buildup")
    elif not plugin:
        # Row 1 of each retail weapon. Let GU populate both the HDP flags
        # and the hunter's per-weapon defaults without any registered style.
        for weapon, expected, damage, buildup, ko in (
            (0, (100., 0.), 10, (0, 10), 0),
            (2, (0., 100.), 11, (11, 0), 22),
        ):
            data = retail_hdp(weapon)
            row = g.alloc(56)
            g.cpu.mem_write(row, data[72:128])
            g.cpu.mem_write(equip + 1236, bytes([weapon]))
            g.run(0x29B12C, actor, 255, 255)
            g.run(0x168960, first, 0, actor, row, shape, 0, 15, 1)
            g.put(first + 48, 0x20)
            settle(first, 20, 60, expected, damage, buildup, ko)
        print("SDK alone: native Great Sword and Hammer hitzones passed")
    else:
        arm(first, IMPACT, 2 if plugin == "tonfa" else None, state=19 if plugin == "tonfa" else 79)
        if plugin == "tonfa":
            arm(second, IMPACT, 0, stun=0)
        else:
            arm(second, SLASH, stun=0, state=78)
        settle(first, 20, 60, (0., 100.), 78, (78, 0), 12)
        if plugin == "tonfa":
            settle(second, 60, 20, (0., 100.), 21, (21, 0), 0)
        else:
            settle(second, 60, 20, (100., 0.), 78, (0, 78), 0)
        settle(first, 60, 20, (0., 100.), 21, (21, 0), 12)
        # The alternate GU path also needs the correct weight in the selected byte.
        factor, element = g.alloc(4), g.alloc(4)
        weights.clear()
        g.run(0x1748A8, manager, first, monster, part, entry, actor, factor, element)
        assert weights == [(0., 100.)] and g.get(actor + WEIGHTS) == 0xA5000064
        assert abs(struct.unpack("<f", g.cpu.mem_read(factor, 4))[0] - .21) < 1e-5
        # A zero blunt hitzone must not let the same swing cut a second monster.
        settle(first, 60, 0, (0., 100.), 0, (0, 0), 12)
        settle(first, 20, 60, (0., 100.), 78, (78, 0), 12)
        # The setter applies the native 0x4000 bonus once. A surviving
        # contact keeps its channel when the actor has returned to idle.
        status_query, old = g.alloc(4), g.get(vt + 432)
        g.stub(status_query, lambda owner, _, mask, high: int(mask == 0x4000 and not high))
        g.put(vt + 432, status_query)
        g.run(0x29B12C, actor, 255, 255)
        assert g.get(actor + WEIGHTS) == 0xA500006E
        g.cpu.mem_write(actor + 9478, struct.pack("<H2xH", 1, 0))
        settle(first, 60, 20, (0., 110.), 23, (23, 0), 12)
        g.put(vt + 432, old)
        g.run(0x29B12C, actor, 255, 255)
        # A new native contact in a previously registered slot must keep GU's weights.
        g.cpu.mem_write(first + 52, struct.pack("<H", g.half(first + 52) ^ 1))
        settle(first, 20, 60, (100., 0.), 21, (0, 0), 12, stale=True)
        if plugin == "magnet-spike":
            # One SDT part flag, two action-specific weight pairs. Reuse both
            # slots and settle after the actor has returned to the slash form.
            for hit in (first, second):
                g.run(0x1687A8, hit)
            arm(first, SLASH, stun=0, state=157)
            arm(second, SLASH, stun=0, state=105)
            settle(first, 20, 60, (0., 100.), 78, (0, 78), 0)
            settle(second, 20, 60, (100., 0.), 21, (0, 21), 0)
            settle(first, 60, 20, (0., 100.), 21, (0, 21), 0)
            assert g.get(first + 64) & 3 == SLASH
        # Both independent submission APIs must keep the primary channel,
        # even if another nonzero element is present in the hunter stats.
        g.cpu.mem_write(equip + 834, struct.pack("<hh", 1, 4))
        g.cpu.mem_write(equip + 804, struct.pack("<hh", 40, 16))
        for group in (None, 0):
            g.run(0x1687A8, first)
            arm(first, IMPACT, group)
            assert (g.get(first + 72), g.half(first + 80)) == (0x10, 40)
        print(plugin, "content first" if reverse else "SDK first", "melee hitzones and attributes passed")


if __name__ == "__main__":
    image = (PLUGINS.parent / "research/mhgu/main.elf").read_bytes()
    replay(image)
    replay(image, unbound=True)
    for name in STYLES:
        for reverse in (False, True):
            replay(image, name, reverse=reverse)
    for name, equipment in (("magnet-spike", 0x1001), ("tonfa", 0x1101)):
        for reverse in (False, True):
            replay(image, name, equipment, reverse)
