"""Replay actual GU spawn, command binding and native weapon dispatch through HunterPartyV1."""

import struct
import sys
from functools import cache
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(ROOT / "plugins/great-sword-extreme/tests"))
from unicorn import UC_HOOK_CODE
from unicorn import arm_const as arm
from verify_climbing import WEAPONS, command_rows, install_commands
from verify_style import (
    CHANGE_ACTION,
    COMMAND_BIND,
    COMMAND_UPDATE,
    DISPATCH,
    GAME_STYLE,
    MANAGER,
    STYLE_IDS,
    WEAPON_DISPATCH,
    api_for,
    boot,
    character_save,
    select_character,
    setup_controller,
)


@cache
def retail(kind, style):
    suffix = (b"_guild", b"_old", b"_airhike", b"_bushi", b"_kizuna", b"_tatsujin")
    entries = []
    for row, times in command_rows(f"w{kind:02}_m{style}.arc", [(0, 0)], suffix)[0]:
        group, slot, flags, cond = [
            struct.unpack_from("<H", row, b)[0] for b in (504, 510, 516, 522)
        ]
        cmd = struct.unpack_from("<I", row, 528)[0]
        if (
            group == 16
            and (cond == 8 or ((kind, style) == (13, 2) and cond == 12))
            and flags == 0
        ):
            entries.append((slot, cmd, row, times))
    return min(entries)


vts = [
    0x1749A88,
    0x174A354,
    0x174AC20,
    0x174B4F0,
    0x174BDC4,
    0,
    0x174C694,
    0x174CF64,
    0x174D838,
    0x174E110,
    0x174E9E0,
    0x174F2B4,
    0x174FB80,
    0x1750450,
    0x1750D20,
]
allocators = [
    0x2B33B4,
    0x2B36D0,
    0x2B3A3C,
    0x2B3D50,
    0x2B40AC,
    0,
    0x2B450C,
    0x2B4958,
    0x2B4CF8,
    0x2B5104,
    0x2B549C,
    0x2B5888,
    0x2B5C90,
    0x2B6088,
    0x2B6418,
]


class Party:
    def __init__(self, g):
        self.g = g
        # Lazy hooks, installed only after the first valid reservation.
        g.inline_hooks = g.inline_hooks | {0x27BCD0, 0x27C97C}
        g.grid_hooks = g.grid_hooks | {0x27BCD0, 0x27C97C}
        api = api_for(g, b"mhgu::HunterPartyV1", b"HPT1")
        (
            self.snapshot,
            self.member,
            self.loadout,
            self.equipment,
            self.prepare,
            self.cancel,
            self.enable,
            self.aim,
            self.style,
            self.prepare_from,
            self.spawn,
        ) = struct.unpack("<11I", g.cpu.mem_read(api, 44))
        self.key = g.alloc(12)
        self.record = g.alloc(8)
        self.config = g.alloc(16)
        self.poll = g.alloc(4)
        self.samples = {}
        self.polls = []

        def sample(key, out, *_):
            actor = g.get(key)
            self.polls.append(actor)
            assert g.cpu.mem_read(key + 9, 1)[0] == 2
            assert len(self.samples.get(actor, bytes(56))) == 56
            g.cpu.mem_write(out, self.samples.get(actor, bytes(56)))

        g.stub(self.poll, sample)

    def config_write(self, item=0, upgrade=0, style=0, jewels=(0, 0, 0)):
        self.g.cpu.mem_write(
            self.config, struct.pack("<6HI", item, upgrade, *jewels, style, self.poll)
        )

    def bind(self, i, eq, *args, **kwargs):
        self.config_write(*args, **kwargs)
        return self.g.run(self.prepare, i, eq, self.config)

    def copy(self, i, actor, *args, **kwargs):
        self.identity(actor)
        self.config_write(*args, **kwargs)
        return self.g.run(self.prepare_from, i, self.key, self.config)

    def identity(self, actor):
        assert self.g.run(self.member, actor, self.key)
        return struct.unpack("<IIBB", self.g.cpu.mem_read(self.key, 10))

    def queue(
        self, actor, held=0, yaw=0, strength=0, aim=None, common=0, weapon=0, arts=0
    ):
        self.samples[actor] = struct.pack(
            "<4H3f9I",
            held,
            yaw,
            strength,
            int(aim is not None),
            *(aim or [0.0] * 3),
            common,
            0,
            0,
            0,
            weapon,
            0,
            0,
            0,
            arts,
        )

    def sample(self, actor, *args, **kwargs):
        self.queue(actor, *args, **kwargs)
        self.g.run(0x27C97C, actor)

    def style_id(self, actor):
        self.identity(actor)
        return self.g.run(self.style, self.key)

    def gear(self, actor):
        self.identity(actor)
        assert self.g.run(self.loadout, self.key, self.record)
        return struct.unpack("<4H", self.g.cpu.mem_read(self.record, 8))


def check(elf, kind, player, start, remote=-1, *, buttons=False):
    vt = vts[kind]
    g = boot(elf, None, ("registry",))
    h = Hunt(g, player)
    manager, party = h.manager, h.party
    actors = []
    styles = [(start + i) % 6 for i in range(4)]
    for i in range(4):
        eq = h.record(i, kind, styles[i])
        if i != player:
            assert g.run(party.equipment, i) == eq
            assert not party.bind(i, eq + 1376)
            ticket = party.bind(i, eq)
            assert ticket and not party.bind(i, eq)
            if i == remote:
                assert g.run(party.cancel, ticket)
        else:
            assert not party.bind(i, eq)
        actor = h.spawn(i, eq)
        actors.append(actor)
        assert g.get(actor + 5060) == eq
        assert g.run(GAME_STYLE, actor) == styles[i]
        assert not party.bind(i, eq)
        assert g.cpu.mem_read(actor + 4177, 1)[0] == i
        action(g, actor, 16, 0)
    assert g.run(0x276278, manager) == actors[player]
    assert g.get(vt + 800) == 0x2B8178
    handler = g.get(vt + 804)
    lookups = []

    def lookup(_, key, *args):
        lookups.append(key)
        out = g.alloc(124)
        g.put(out + 104, 1)
        pointers = g.alloc(4)
        g.put(out + 116, pointers)
        g.put(pointers, g.alloc(28))
        return out

    g.stub(0x152960, lookup)
    for i, actor in enumerate(actors):
        assert g.run(DISPATCH, actor, until=handler) == actor, (kind, i, hex(handler))
        assert (
            g.get(actor + 5060)
            == (manager + 124 if i == player else manager + 1500 + 1376 * i)
            and g.run(GAME_STYLE, actor) == styles[i]
        )
        identity = party.identity(actor)
        assert identity[0] == actor and identity[2:] == (
            i,
            1 if i == player else 0 if i == remote else 2,
        )
        assert party.gear(actor)[:3] == (kind, 1, styles[i])
    cases = [retail(kind, s) for s in styles]
    for addr in (
        0x27D5C4,
        0x3A5ED0,
        0x5584A0,
        0x27FE18,
        0x53B55C,
        0x2A0624,
        0x2AC690,
        0x27C8F8,
        0xE6890,
        0x2827B4,
        0x227B3C,
        0x2F722C,
        0x2C7E28,
    ):
        if addr not in g.traps:
            g.stub(addr, lambda *_: 0)
    for off in (
        432,
        628,
        1012,
        1356,
        1780,
        1792,
        1796,
        1732,
        1744,
        1748,
        1736,
        1740,
        1724,
        1120,
        1812,
    ):
        if g.get(vt + off) not in g.traps:
            g.stub(g.get(vt + off), lambda *_: 0)
    # Test command banks separately from physical mapping.
    if not buttons:
        g.stub(g.originals[0x27EBBC], lambda *_: 0)
        g.stub(0x27CA28, lambda *_: 0)
        g.stub(g.get(vt + 556), lambda *_: 0)
    else:
        g.stub(0x65F8A0, lambda *_: 1)
    held = {}
    for i, actor in enumerate(actors):
        if i != player:
            g.put(actor + 5156, 0x80808080)
            g.run(0x27C97C, actor)
            assert g.get(actor + 5156) != 0x80808080
            if i == remote or not buttons:
                assert not g.get(actor + 5156)
        assert g.run(0x27BCD0, actor) == int(i == player)
        assert g.run(0x276278, manager) == actors[player]
        g.put(actor + 5078, 100)
        g.put(actor + 1188, 1)
        g.put(actor + 28, 0x40000000)
        g.cpu.mem_write(actor + 9478, struct.pack("<H2xH", 2, 0))
        g.cpu.mem_write(actor + 5, b"\x01")
        g.cpu.mem_write(actor + 10057, b"\x01")
        g.cpu.mem_write(actor + 1276, struct.pack("<3f", 0.0, 2.0, 100.0))
        g.cpu.mem_write(actor + 5328, struct.pack("<2f", 2.0, 2.0))
        lookups.clear()
        g.run(0x29B514, actor)
        if i == remote:
            assert lookups == [] and not g.get(actor + 9456)
            continue
        assert lookups == [21 + styles[i], 27 + kind * 6 + styles[i]], (i, lookups)
        slot, cmd, row, times = cases[i]
        install_commands(g, actor, 9456, 2000, {2000: [(row, times)]})
        g.run(COMMAND_BIND, actor, 2000, 0)
        assert g.get(actor + 9384) and g.get(actor + 9388) == 2000
        held[actor] = g.get(actor + 9384)
    assert len(set(held.values())) == 4 - int(remote >= 0)
    for i, actor in enumerate(actors):
        g.put(actor + 5156, 0)
        g.run(COMMAND_UPDATE, actor)
        assert state(g, actor) == (2, 0), (kind, "neutral", i, state(g, actor))
    if buttons:
        actor = actors[(player + 1) % 4]
        others = [a for a in actors if a != actor]
        untouched = [bytes(g.cpu.mem_read(a + 5108, 112)) for a in others]
        pad = g.get(0x188C670)
        g.cpu.mem_write(g.get(0x1897F78) + 17403, b"\1")
        baseline = bytes(g.cpu.mem_read(actor, 14000))
        point = g.alloc(12)
        for click in (False, True):
            g.cpu.mem_write(actor, baseline)
            raw = struct.pack(
                "<3I", 0x04000180 if click else 0, 0, 0x04000180 if click else 0
            )
            g.cpu.mem_write(pad + 27548, raw)
            party.sample(actor, 0x20, 0x4321, 150, (3, 4, 5), arts=2)
            party.identity(actor)
            assert g.run(party.aim, party.key, point)
            assert struct.unpack("<3f", g.cpu.mem_read(point, 12)) == (3.0, 4.0, 5.0)
            assert g.run(0x27F5D0, actor) == 0x4321 and g.half(actor + 5136) == 128
            assert g.get(actor + 5180) & 7 == 2
            assert g.get(actor + 5116) == 0x20 and g.get(actor + 5124) == 0x20
            assert g.get(actor + 5140) & (1 << 30)
            assert g.cpu.mem_read(pad + 27548, 12) == raw
            mapped = bytes(g.cpu.mem_read(actor + 5108, 112))
            if not click:
                expected = mapped
            else:
                assert mapped == expected, (kind, mapped.hex(), expected.hex())
            party.sample(actor, 0x20)
            assert not g.get(actor + 5124) and g.get(actor + 5128) == 0x20
            assert not g.run(party.aim, party.key, point)
            party.sample(actor)
            assert g.get(actor + 5120) == 0x20 and not g.get(actor + 5116)
            assert not g.get(actor + 5180) & 7
        n = len(party.polls)
        for field, value in ((5220, 0x3F800000), (5232, 1)):
            g.put(actor + field, value)
            party.sample(actor, 0x100)
            assert len(party.polls) == n and g.cpu.mem_read(actor + 5108, 112) == bytes(
                112
            )
            g.put(actor + field, 0)
        assert [bytes(g.cpu.mem_read(a + 5108, 112)) for a in others] == untouched
        return
    # GU's real quest update, through the command pass before 282DA8.
    # Stand in for animation, status effects and world terrain queries.
    for off in (1484, 612, 1408, 1280):
        fn = g.get(vt + off)
        if fn not in g.traps:
            g.stub(fn, lambda *_: 0)
    for fn in (g.originals[0x29CEC4], 0x2FFEDC, 0x2FAD3C, 0x50028C):
        if fn not in g.traps:
            g.stub(fn, lambda *_: 0)
    for i in [(player + 3) % 4, (player + 1) % 4, (player + 2) % 4, player]:
        slot, cmd, row, times = cases[i]
        actor = actors[i]
        states = [state(g, a) for a in actors]
        if i == player:
            g.put(actor + 5136, 120)
            g.put(actor + 5156, 1 << cmd)
            result = g.run(COMMAND_UPDATE, actor)
        else:
            n = len(party.polls)
            party.queue(actor, strength=120, weapon=1 << cmd)
            result = g.run(0x29B8E8, actor, until=0x29BE8C)
            assert result == actor and party.polls[n:] == (
                [] if i == remote else [actor]
            )
        expected = states.copy()
        if i != remote:
            expected[i] = (16, slot)
        assert [state(g, a) for a in actors] == expected, (
            kind,
            i,
            "state",
            result,
            expected,
            [state(g, a) for a in actors],
        )
        assert g.get(actor + 5068) & 1 == int(i == player)
        if i != remote:
            assert g.run(DISPATCH, actor, until=handler) == actor
    assert g.run(0x276278, manager) == actors[player]
    assert [g.run(GAME_STYLE, actor) for actor in actors] == styles


EXTRA = {"magnet-spike": 0x1001, "tonfa": 0x1101, "accel-axe": 0x1201}
STYLES = {**STYLE_IDS, "magnet-spike": 16, "tonfa": 17, "accel-axe": 18}


def action(g, actor, group, slot):
    g.cpu.mem_write(actor + 9478, struct.pack("<H2xH", group, slot))
    g.cpu.mem_write(actor + 5, b"\0")
    return 1


def state(g, actor):
    return g.half(actor + 9478), g.half(actor + 9482)


def replace(g, addr, fn):
    if addr in g.traps:
        g.cpu.hook_del(g.traps.pop(addr))
    g.stub(addr, fn)


class Hunt:
    """Real manager layout. Stand in for allocation and visual/stat builders only."""

    def __init__(self, g, player=0):
        self.g = g
        self.player = player
        self.manager = g.alloc(40032)
        self.scene = g.alloc(1024)
        g.put(0x1885B58, self.manager)
        g.put(0x188CA48, self.scene)
        g.put(self.scene + 48, player)
        g.put(0x1897F78, g.alloc(17600))
        g.put(0x188C670, g.alloc(27704))
        g.put(0x2126504, g.alloc(128))
        self.occupied = set()
        self.party = Party(g)
        self.applied = []
        for kind, vt in enumerate(vts):
            if vt:
                g.put(g.run(g.get(vt + 20)) + 16, 0x1886BB8)
                g.stub(allocators[kind], lambda *_: self.allocating)
                g.stub(
                    allocators[kind] + 60, lambda obj, *_, vt=vt: g.put(obj, vt) or obj
                )
        for addr in (
            0x288248,
            0x27ACD8,
            0x26E580,
            0x26FC24,
            0x887648,
            0x887660,
            0x13F03C,
            0x950BCC,
        ):
            replace(g, addr, lambda *_: 0)
        replace(g, 0x13EFD7C, lambda dst, n, *_: g.cpu.mem_write(dst, bytes(n)))
        replace(g, 0x13EFDC4, lambda dst, n, *_: g.cpu.mem_write(dst, bytes(n)))
        replace(
            g,
            0x13EFDD0,
            lambda dst, src, n, _: g.cpu.mem_write(dst, bytes(g.cpu.mem_read(src, n))),
        )
        replace(g, 0x22D8B4, lambda _, i, *__: int(i in self.occupied))
        g.stub(0x276478, lambda k, a, e, *_: self.applied.append((k, a, e)))
        g.stub(g.originals[0x27A858], lambda *_: 0)
        g.stub(g.originals[0x2B2928], lambda *_: 0)
        g.stub(g.originals[0x29B7D4], lambda *_: 7)

    def record(self, i, kind=0, style=0):
        g = self.g
        eq = self.manager + (124 if i == self.player else 1500 + 1376 * i)
        g.put(eq + 1284, 8)
        g.put(eq + 28, (1 << 16) | (7 + kind))
        g.cpu.mem_write(eq + 1236, bytes([kind]))
        g.cpu.mem_write(eq + 1241, bytes([style]))
        return eq

    def spawn(self, i, eq, *, kind=None, actor=None):
        g = self.g
        self.allocating = actor or g.alloc(24000)
        a = g.run(0x275A68, self.manager, i, 0, eq)
        kind = kind if kind is not None else g.cpu.mem_read(eq + 1236, 1)[0]
        assert a == self.allocating and g.get(a) == vts[kind], (
            i,
            kind,
            hex(a),
            hex(g.get(a)),
        )
        record = g.get(a + 5060)
        assert self.applied[-1] == (kind, a, record), (
            self.applied[-1],
            (kind, a, record),
        )
        assert g.get(record + 1292) == a
        assert g.get(a + 5068) & 1 == int(i == self.player)
        assert g.get(self.manager + 28 + 4 * i) == a
        g.put(a + 240, g.alloc(128))
        g.put(a + 5078, 100)
        g.put(a + 5088, 0x44610000)
        g.put(a + 1284, 0x43700000)
        g.put(a + 1188, 1)
        g.put(a + 28, 0x40000000)
        g.cpu.mem_write(a + 10068, b"\3")
        action(g, a, 1, 0)
        return a

    def retire(self, a):
        i = self.party.identity(a)[2]
        self.g.run(0x27A858, a)
        self.g.put(self.manager + 28 + 4 * i, 0)
        assert not self.g.run(self.party.member, a, self.party.key)


def weapon_nro(plugin):
    return (
        ROOT
        / "plugins"
        / plugin
        / "dist"
        / plugin
        / "romfs/nativeNX/plugins"
        / (plugin.replace("-", "_") + ".nro")
    )


def packaged(elf, plugin, kind, player=0):
    item = EXTRA.get(plugin)
    style = STYLES[plugin]
    save = character_save({} if item else {kind: style}, equipment=item)
    g = boot(elf, save, ("registry",))
    nro = weapon_nro(plugin)
    callbacks = {}

    def capture(key, api, reg):
        at = g.get(api)
        return g.cpu.hook_add(
            UC_HOOK_CODE,
            lambda cpu, *_: callbacks.update({key: cpu.reg_read(reg)}),
            begin=at,
            end=at,
        )

    hooks = [
        capture(
            "style",
            api_for(g, b"mhgu::WeaponRegistryV9", b"WPN9")
            if item
            else api_for(g, b"mhgu::StyleRegistryV4", b"SRG4"),
            arm.UC_ARM_REG_R1 if item else arm.UC_ARM_REG_R0,
        )
    ]
    if item:
        hooks.append(
            capture(
                "meter", api_for(g, b"mhgu::WeaponMeter", b"WMTR"), arm.UC_ARM_REG_R1
            )
        )
    exports = g.load(nro, 0x9200000)
    for cb in ("forge_onLoad", "forge_onInit"):
        g.run(exports[cb], MANAGER)
    for hook in hooks:
        g.cpu.hook_del(hook)
    select_character(g, 0)
    assert g.get(callbacks["style"]) == style, plugin
    h = Hunt(g, player)
    h.callbacks = callbacks
    return h


def verify_mixed(elf):
    # All four hunters have a native w00 carrier. The player's preference
    # must not leak into either simulation or the advertised remote record.
    g = boot(elf, character_save({0: 10}), ("registry",))
    styles = {}
    playbacks = {}

    def collect(service, magic, reg, sink, *, playback=False):
        at = g.get(api_for(g, service, magic))

        def capture(cpu, *_):
            value = cpu.reg_read(reg)
            ident = cpu.reg_read(arm.UC_ARM_REG_R0) if playback else g.get(value)
            sink[ident] = value

        return g.cpu.hook_add(UC_HOOK_CODE, capture, begin=at, end=at)

    hooks = [
        collect(b"mhgu::StyleRegistryV4", b"SRG4", arm.UC_ARM_REG_R0, styles),
        collect(b"mhgu::WeaponRegistryV9", b"WPN9", arm.UC_ARM_REG_R1, styles),
        collect(
            b"mhgu::StylePlaybackV1",
            b"SPB1",
            arm.UC_ARM_REG_R1,
            playbacks,
            playback=True,
        ),
    ]
    for i, name in enumerate(STYLES):
        nro = weapon_nro(name)
        exports = g.load(nro, 0x9400000 + i * 0x400000)
        for cb in ("forge_onLoad", "forge_onInit"):
            g.run(exports[cb], MANAGER)
    for hook in hooks:
        g.cpu.hook_del(hook)
    select_character(g, 0)
    assert set(styles) == set(playbacks) == set(STYLES.values())
    h = Hunt(g)
    p = h.party
    h.occupied.add(3)
    g.put(0x18843F0, g.alloc(0x16280))
    for address in (0x4D31E8, 0x4D399C, 0xE174C, 0x561F44, 0x2861C4):
        replace(g, address, lambda *_: 0)
    replace(
        g,
        0x13EFE3C,
        lambda dst, src, n, _: g.cpu.mem_write(dst, bytes(g.cpu.mem_read(src, n))),
    )
    packet = g.alloc(1472)
    g.cpu.mem_write(packet + 8, bytes(g.cpu.mem_read(h.record(3), 1376)))
    g.put(packet + 1400, 0x98000000 | (EXTRA["accel-axe"] << 1))
    g.run(0x202894, g.alloc(128), packet, 3)
    actors = []
    for i, name in enumerate(
        ("great-sword-extreme", "tonfa", "magnet-spike", "accel-axe")
    ):
        eq = h.record(i)
        if i in (1, 2):
            assert p.bind(i, eq, EXTRA[name])
        a = h.spawn(i, eq)
        actors.append(a)
        assert p.identity(a)[2:] == (i, (1, 2, 2, 0)[i])
        assert p.gear(a) == (
            0 if i == 0 else STYLES[name],
            EXTRA.get(name, 1),
            STYLES[name],
            0,
        ), (i, name, p.gear(a))
        assert p.style_id(a) == STYLES[name]
    setup_controller(g, actors[0])
    g.stub(g.originals[DISPATCH], lambda *_: 0)
    g.stub(
        g.originals[CHANGE_ACTION], lambda a, group, slot, _: action(g, a, group, slot)
    )
    calls = []

    def audit(addr, event):
        g.cpu.hook_add(
            UC_HOOK_CODE,
            lambda cpu, *_: calls.append((event, cpu.reg_read(arm.UC_ARM_REG_R0))),
            begin=addr,
            end=addr,
        )

    for ident, style in styles.items():
        audit(g.get(g.get(style + 20)), ident)
        audit(g.get(playbacks[ident]), -ident)
    for i in (0, 2, 1, 3):
        g.run(DISPATCH, actors[i])
    assert calls == [(10, actors[0]), (16, actors[2]), (17, actors[1])], calls
    action(g, actors[3], 16, 0x8000)
    replace(g, 0x53A06C, lambda a, _, clip, __: g.put(a + 1204, clip & 0xFFFF) or 1)
    g.run(WEAPON_DISPATCH, actors[3])
    assert calls[-1] == (-18, actors[3]), calls
    h.retire(actors[1])
    assert [p.style_id(actors[i]) for i in (2, 3, 0)] == [16, 18, 10]
    print(
        "Nine modules together: Great Sword player, Tonfa and Magnet Spike simulations and tagged Accel Axe peer passed"
    )


def verify_equipped(elf, plugin, kind):
    h = packaged(elf, plugin, kind, player=2)
    g, p = h.g, h.party
    item = EXTRA.get(plugin, 0)
    style = STYLES[plugin]
    actors = []
    for i in range(4):
        eq = h.record(i, kind, 3)
        if i in (0, 1):
            assert not p.bind(i, eq, item, style=99)
            assert p.bind(i, eq, item, style=style), (plugin, i)
        actor = h.spawn(i, eq)
        actors.append(actor)
        expected = style if i != 3 else 3
        assert p.gear(actor)[:3] == (
            style if item and i != 3 else kind,
            item if item and i != 3 else 1,
            expected,
        ), (plugin, i, p.gear(actor))
        assert p.style_id(actor) == (style if i != 3 else 0)
        assert p.identity(actor)[2:] == (i, (2, 2, 1, 0)[i])
        assert (g.get(actor + 5060) != eq) == bool(item and i != 3)
    player = actors[2]
    assert g.run(0x276278, h.manager) == player
    # Neither the manager record nor an expanded private copy may be
    # advertised instead of the player, even if a caller passes it explicitly.
    sent = []
    for address in (0x202640, 0x202764):
        g.stub(g.originals[address], lambda _, eq, *__: sent.append(eq) or 1)
        for i in (0, 1):
            assert not g.run(address, 0, g.get(actors[i] + 5060), 0, 3)
            assert not g.run(address, 0, h.manager + 1500 + i * 1376, 0, 3)
        assert not sent
        assert g.run(address, 0, g.get(player + 5060), 0, 3)
        assert len(sent) == 1
        sent.clear()
    setup_controller(g, player)
    g.stub(g.originals[DISPATCH], lambda *_: 0)
    g.stub(
        g.originals[CHANGE_ACTION], lambda a, group, slot, _: action(g, a, group, slot)
    )
    controls = g.get(h.callbacks["style"] + 20)
    calls = []
    g.observe_controller(controls, lambda label, actor: calls.append((label, actor)))
    for i in [2, 0, 1, 3, 1, 0, 2]:
        g.run(DISPATCH, actors[i])
    assert calls == [("update", actors[i]) for i in [2, 0, 1, 1, 0, 2]], (plugin, calls)
    if item:
        out = g.alloc(2048)

        def meter(a):
            g.run(h.callbacks["meter"], out, a)
            return bytes(g.cpu.mem_read(out, 6))

        before = meter(player)
        assert before != bytes(6)
        for a in (actors[0], actors[1], actors[3]):
            assert meter(a) == bytes(6), (plugin, a, meter(a))
        assert before == meter(player)
    old = p.identity(actors[0])
    h.retire(actors[0])
    assert calls[-1] == ("exit", actors[0]), calls
    assert p.style_id(actors[1]) == p.style_id(player) == style
    eq = h.record(0, kind, 1)
    a = h.spawn(0, eq, actor=actors[0])
    assert p.identity(a)[1] != old[1] and p.identity(a)[3] == 0
    assert p.style_id(a) == 0
    assert g.run(0x276278, h.manager) == player
    print(
        plugin,
        "two simulations, player in slot 2, unadvertised peer, independent retirement and reuse passed",
    )


def verify_contacts(g, actors):
    from verify_style import BLOCK

    take = g.get(api_for(g, b"mhgu::GuardFollowupV1", b"GFU1"))
    g.stub(g.originals[BLOCK], lambda *_: 1)
    for i, a in enumerate(actors):
        action(g, a, 32, 0)
        g.cpu.mem_write(a + 12826, struct.pack("<H", 0xFFFF if i % 2 else i))
        assert g.run(BLOCK, a, 0) == 1
    for i in (2, 3, 1, 0):
        a = actors[i]
        action(g, a, 32, 3)
        assert g.run(take, a) == (1 if i % 2 else 2)
        assert g.run(take, a) == 0

    # Queue two contacts on each of four hunters before resolving any.
    # Each one-shot blade callback and each delayed stop belongs to its issuer.
    watch = g.get(api_for(g, b"mhgu::BladeImpactV1", b"BIM1"))
    callback, part, target, factor = (g.alloc(n) for n in (4, 32, 128, 4))
    impacts = []
    g.stub(callback, lambda a, *_: impacts.append(a))
    g.put(factor, 0x3F800000)
    for addr in (0x178030, 0x16DB68, 0x29CEC4):
        replace(g, g.originals[addr], lambda *_: 0)
    for i, a in enumerate(actors):
        action(g, a, 16, 0x8000)
        for hand, offset in enumerate((12320, 12504)):
            hit = a + offset
            g.put(hit + 112, a)
            g.put(hit + 48, 8)
            g.put(hit + 52, 7)
            g.put(hit + 108, 0x91 + i + hand * 4)
        g.run(watch, a, i % 2, callback)
    for offset in (12320, 12504):
        for a in actors:
            g.run(
                g.hooks[0x178030], 0, a + offset, target, part, part, a, factor, factor
            )
    assert impacts == [actors[i] for i in (0, 2, 1, 3)], impacts
    for hand, offset in enumerate((12504, 12320)):
        for a in actors:
            g.run(g.hooks[0x16DB68], 0, a + offset)
        for i in (1, 0, 3, 2):
            a = actors[i]
            g.run(g.hooks[0x29CEC4], a)
            n = (1 + i + (1 - hand) * 4) * 2
            assert struct.unpack("<f", g.cpu.mem_read(a + 10156, 4)) == (float(n),), (
                i,
                offset,
                g.get(a + 10156),
            )
            g.put(a + 10156, 0)
            g.run(g.hooks[0x29CEC4], a)
            assert not g.get(a + 10156)
    print(
        "Four interleaved guards, first blade impacts and eight outstanding hitstop contacts passed"
    )


def verify_field_carry(g, client, actors):
    # No input hook is installed. Only an explicit consumer can enter
    # the field carry. Run GU's actual prop setup after action selection.
    begin, end = client["begin_carry"], client["end_carry"]
    changed = []

    def move(actor, group, slot, flags):
        assert flags == 0
        changed.append((actor, group, slot))
        return action(g, actor, group, slot)

    replace(g, 0x2AB670, move)
    for a in actors:
        action(g, a, 1, 0)
        g.cpu.mem_write(a + 5078, struct.pack("<h", 100))
        g.cpu.mem_write(a + 9504, struct.pack("<H", 97))
        g.cpu.mem_write(a + 10057, b"\0")
        g.cpu.mem_write(a + 12958, bytes(10))
    remote = actors[3]
    assert not g.run(begin, remote) and not changed
    for a in actors[:3]:
        assert g.run(begin, a) and state(g, a) == (4096, 9)
        assert g.run(0x2FFD60, a) == 2 and not g.get(a + 12964)
        assert not g.run(begin, a)
        g.run(end)
        assert state(g, a) == (1, 0) and not g.half(a + 12960)
        assert g.half(a + 9504) == 97
    assert len(changed) == 6
    # Dropping an old token cannot cancel a damage reaction or touch
    # a retail prop. Leave one token until after address reuse.
    player = actors[2]
    assert g.run(begin, player)
    action(g, player, 64, 25)
    g.run(end)
    assert state(g, player) == (64, 25)
    action(g, player, 1, 0)
    g.cpu.mem_write(player + 12960, bytes(2))
    assert g.run(begin, player)
    prop = g.alloc(5600)
    g.put(player + 12964, prop)
    g.run(end)
    assert state(g, player) == (4096, 9) and g.get(player + 12964) == prop
    assert g.half(player + 12960) == 2
    g.cpu.mem_write(player + 12958, bytes(10))
    action(g, player, 1, 0)
    assert g.run(begin, actors[0])


def verify_client(elf, probe):
    from verify_style import PROVIDER, PROVIDER_BASE

    modules = ((PROVIDER, PROVIDER_BASE), (probe, 0x9200000))
    for order in (modules, modules[::-1]):
        g = boot(elf, character_save({0: 40}), ())
        for path, base in order:
            exports = g.load(path, base)
            if path == probe:
                client = exports
            for name in ("forge_onLoad", "forge_onInit"):
                g.run(exports[name], MANAGER)
        select_character(g, 0)
        h = Hunt(g, player=2)
        p = h.party
        player = h.spawn(2, h.record(2, style=3))
        assert p.style_id(player) == 40
        # Registering the style alone never opts a single-instance plugin in.
        source = h.record(0, style=1)
        assert not g.run(client["create"], 0, player, 40)
        assert not g.run(p.enable, 65535)
        assert g.run(client["enable"])
        g.stub(g.get(vts[0] + 596), lambda *_: 0)
        g.stub(g.originals[0x27EBBC], lambda *_: 0)
        g.stub(0x27CA28, lambda *_: 0)
        g.stub(g.get(vts[0] + 556), lambda *_: 0)
        actors = [None, None, player, None]
        for i in (0, 1):
            a = h.allocating = g.alloc(24000)
            assert g.run(client["create"], i, player, 0 if i == 0 else 40) == a
            actors[i] = a
            assert p.gear(a)[2] == (1 if i == 0 else 40)
            assert p.style_id(a) == (0 if i == 0 else 40)
            g.run(0x27C97C, a)
            assert g.half(a + 5112) == 0x20
        actors[3] = h.spawn(3, h.record(3, style=5))
        line = g.run(client["exercise"])
        assert not line, ("hunter_party_probe.rs", line)
        manager = g.alloc(10000)
        g.stub(g.originals[0x16ABAC], lambda *_: 0)
        g.run(0x16ABAC, manager)
        assert [g.run(client["contacts"], a) for a in actors] == [0, 1, 1, 0]
        verify_field_carry(g, client, actors)
        # Turn the remote and stock slots into new controlled hunters at
        # the same addresses. No old state, no fallback to the player's style.
        for i in (0, 3):
            a = actors[i]
            assert g.run(client["count"], a) == 10 + i
            h.retire(a)
            eq = h.record(i)
            g.run(0x26FD98, eq)
            assert p.bind(i, eq, style=40)
            g.cpu.mem_write(a, bytes(24000))
            h.spawn(i, eq, actor=a)
            assert g.run(client["count"], a) == 0
            if i == 0:
                action(g, a, 4096, 1)
                g.cpu.mem_write(a + 12960, struct.pack("<H", 2))
                g.run(client["end_carry"])
                assert state(g, a) == (4096, 1) and g.half(a + 12960) == 2
                g.cpu.mem_write(a + 12960, bytes(2))
                action(g, a, 1, 0)
        assert g.run(client["count"], actors[1]) == 11
        g.run(0x16ABAC, manager)
        assert [g.run(client["contacts"], a) for a in actors] == [1, 2, 2, 1]
        verify_contacts(g, actors)
        # Bind a different extension row for each slot with all four pointers
        # live. GU also evaluates ordinary native tables in check().
        g.stub(g.originals[COMMAND_BIND], lambda a, *_, g=g: g.put(a + 9384, 0))
        for a in reversed(actors):
            g.run(COMMAND_BIND, a, 2000, 0)
        tables = [g.get(a + 9384) for a in actors]
        assert all(tables) and len(set(tables)) == 4, tables
        for i, table in enumerate(tables):
            assert g.get(table + 8) == 1
            row = g.get(g.get(g.get(table + 20)) + 8) + 100
            assert (g.half(row), g.half(row + 2), g.half(row + 6), g.get(row + 8)) == (
                1,
                10 + i,
                0xFFF,
                i,
            )
        assert (
            g.get(player + 5060) == h.manager + 124
            and g.get(actors[0] + 5060) == source
        )
    print(
        "External Rust consumer in both load orders, field carry, style opt-in, roster, state reentry, collision callbacks and four stable tables passed"
    )


def verify_modes(elf):
    from verify_controllers import GROUP, SLOT, UNPACK

    g = boot(elf, None, ("registry",))
    h = Hunt(g, player=2)
    p = h.party
    assert 0x27BCD0 not in g.hooks and 0x27C97C not in g.hooks
    actors = []
    for index in range(4):
        eq = h.record(index)
        if index < 2:
            assert p.bind(index, eq)
        actors.append(h.spawn(index, eq))
    first, second, player, peer = actors
    api = api_for(g, b"mhgu::ControllerManagerV1", b"HCM1")
    register, start, release, sync = struct.unpack("<4I", g.cpu.mem_read(api, 16))

    def stub(callback):
        address = g.alloc(4)
        g.stub(address, callback)
        return address

    ticks, entries, exits, sends, lenses, native, received = [], [], [], [], [], [], []

    def enter(actor, remote, value, _):
        entries.append((actor, remote, value))
        g.cpu.mem_write(actor + 5, b"\1")
        return 1

    def tick(actor, inputs, *_):
        ticks.append((actor, g.get(inputs), g.get(inputs + 16)))
        return 0

    def unpack(packet, actor, *_):
        native.append((actor, UNPACK))
        return action(g, actor, g.half(packet + 54), g.half(packet + 56))

    mode = g.hunter_controller(
        g.controller_group(42, 10),
        1,
        stub(tick),
        stub(lambda a, why, *_: exits.append((a, why))),
        slot=SLOT,
        packet=GROUP,
        enter=stub(enter),
        lens=stub(lambda a, *_: lenses.append(a)),
        receive=stub(lambda a, value, *_: received.append((a, value))),
    )
    assert g.run(register, mode)
    g.stub(
        g.originals[CHANGE_ACTION], lambda a, group, slot, _: action(g, a, group, slot)
    )
    g.stub(g.originals[UNPACK], unpack)
    g.stub(g.originals[0x1FFFF4], lambda _, a, *__: native.append((a, 0x1FFFF4)) or 7)
    g.stub(
        g.originals[0x202894],
        lambda _, packet, index, __: native.append((actors[index], 0x202894)),
    )
    g.stub(g.originals[0x26E64], lambda *_: 0)
    process = g.alloc(128)
    g.put(process + 16, 1)
    g.put(process + 36, 1)
    g.put(0x18843F0, g.alloc(64))
    replace(g, 0x227B3C, lambda *_: process)
    replace(g, 0x1FFBF8, lambda _, a, *__: sends.append(a))
    for i, a in enumerate(actors):
        assert bool(g.run(start, mode, a, 10 + i)) == (a != peer)
    assert sends == [player] and entries == [
        (a, 0, 10 + i) for i, a in enumerate(actors[:3])
    ]
    packet = g.alloc(1700)

    def wire(serial):
        g.put(packet + 16, serial << 20)
        g.cpu.mem_write(packet + 54, struct.pack("<HH", GROUP, 20 + serial))
        for a in (first, second, peer):
            g.run(UNPACK, packet, a)

    wire(1)
    assert entries[-1] == (peer, 1, 21) and len(entries) == 4, entries
    assert native == [(peer, UNPACK)]
    wire(2)
    assert received == [(peer, 22)] and len(native) == 1
    camera = g.alloc(3000)
    g.put(camera, 0x1730D0C)
    g.put(camera + 152, 1)
    for i, a in enumerate(actors):
        assert state(g, a) == (16, SLOT)
        assert bool(g.run(sync, mode, a, 40 + i)) == (a == player)
        g.put(camera + 2140, a)
        g.run(0x26E64, camera, 3)
        if i < 2:
            p.sample(a, common=1 << i, weapon=4 << i)
        else:
            g.put(a + 5140, 1 << i)
            g.put(a + 5156, 4 << i)
        g.run(WEAPON_DISPATCH, a)
    assert ticks == [(a, 1 << i, 4 << i) for i, a in enumerate(actors[:3])] + [
        (peer, 0, 0)
    ], ticks
    assert lenses == [player] and sends == [player, player], (lenses, sends)
    for i in (0, 1, 3):
        g.run(0x1FFFF4, packet, actors[i])
        g.run(0x202894, 0, packet, i)
    assert native == [(peer, address) for address in (UNPACK, 0x1FFFF4, 0x202894)], (
        native
    )
    g.run(release, mode, first)
    assert (
        state(g, first) == (1, 0)
        and exits == [(first, 0)]
        and sends == [player, player]
    )
    assert all(state(g, a) == (16, SLOT) for a in [second, player, peer])
    print(
        "One controller in all roles, per-member input, player-only camera and network, remote action/position/profile passed"
    )


def verify_tickets(elf):
    h = packaged(elf, "tonfa", 0)
    g, p = h.g, h.party
    player = h.spawn(0, h.record(0, 1, 2), kind=0)
    eq = h.manager + 124
    template = bytes(g.cpu.mem_read(eq, 1376))
    dest = h.manager + 1500 + 1376
    g.put(0x18843F0, g.alloc(4096))
    h.occupied.add(1)
    assert not p.copy(1, player, 0x1101)
    h.occupied.clear()
    for i in (0, 4, 255):
        assert not p.copy(i, player, 0x1101)
    for bad in (
        {"item": 1},
        {"item": 0xFFFF},
        {"item": 0x1101, "upgrade": 99},
        {"item": 0x1101, "style": 16},
        {"item": 0x1101, "jewels": (65535, 0, 0)},
    ):
        assert not p.copy(1, player, **bad), bad
    assert not g.run(p.equipment, 1)
    t = p.copy(1, player, 0x1101)
    assert t and g.run(p.equipment, 1) == dest
    assert g.get(dest + 1292) == 0 and g.get(dest + 28) == g.get(eq + 28)
    assert not p.copy(1, player, 0x1101)
    assert g.run(p.cancel, t) and not g.run(p.cancel, t)
    assert not g.run(p.equipment, 1) and not g.run(p.spawn, t, p.key)
    # Recheck occupancy just before spawn.
    t = p.copy(1, player, 0x1101)
    h.occupied.add(1)
    before = bytes(g.cpu.mem_read(dest, 1376))
    assert not g.run(p.spawn, t, p.key) and not g.run(p.cancel, t)
    assert bytes(g.cpu.mem_read(dest, 1376)) == before
    h.occupied.clear()
    g.run(0x26FDE8, dest, 0)
    # Same slot was linked to a different actor before the manager changed.
    t = p.copy(1, player, 0x1101)
    assert t
    g.put(dest + 1292, player)
    assert not g.run(p.spawn, t, p.key) and g.get(dest + 1292) == player
    assert g.run(0x26FDDC, dest)
    g.run(0x26FD98, dest)
    g.run(0x26FDE8, dest, 0)
    # The factory can fail before 26FD90 runs. The next creation must be clean.
    t = p.copy(1, player, 0x1101)
    h.allocating = 0
    assert not g.run(p.spawn, t, p.key)
    assert not g.run(p.equipment, 1) and not g.run(p.cancel, t)
    added = []
    g.stub(g.get(vts[0] + 596), lambda a, mode, *_: added.append((a, mode)))
    a = h.allocating = g.alloc(24000)
    t = p.copy(1, player, 0x1101)
    assert g.run(p.spawn, t, p.key) and not g.run(p.spawn, t, p.key)
    assert added == [(a, 0)] and p.gear(a) == (17, 0x1101, 17, 0)
    assert bytes(g.cpu.mem_read(eq, 1376)) == template
    # GU 27697C destroys, copies, and recreates using the same manager slot.
    # Keep the factory and copy code real, supplying a destructor and scene services.
    old = p.identity(a)
    saved = g.alloc(12)
    g.cpu.mem_write(saved, bytes(g.cpu.mem_read(p.key, 12)))
    g.put(vts[0] + 64, 0x27A858)
    g.stub(0x27C734, lambda *_: 0)
    g.stub(0x258FFC, lambda *_: 0)
    b = h.allocating = g.alloc(24000)
    g.run(0x27697C, h.manager, a, g.get(a + 5060))
    assert g.get(h.manager + 32) == b and p.gear(b) == (17, 0x1101, 17, 0)
    assert p.identity(b)[1] != old[1] and not g.run(p.loadout, saved, p.record)
    assert added == [(a, 0), (b, 0)]
    h.retire(b)
    assert not g.run(p.equipment, 1)
    assert bytes(g.cpu.mem_read(eq, 1376)) == template
    print(
        "Live template, occupied slot, invalid loadout, cancellation, failed spawn, recreate and stale key passed"
    )


def verify_native_recreation(elf):
    g = boot(elf, None, ("registry",))
    h = Hunt(g)
    p = h.party
    player = h.spawn(0, h.record(0))
    g.stub(g.get(vts[0] + 596), lambda *_: 0)
    g.put(vts[0] + 64, 0x27A858)
    g.stub(0x27C734, lambda *_: 0)
    g.stub(0x258FFC, lambda *_: 0)
    for i in (1, 2):
        eq = h.manager + 1500 + 1376 * i
        if i == 1:
            assert p.bind(i, h.record(i))
        else:
            assert p.copy(i, player)
        a = h.spawn(i, eq)
        old = p.identity(a)
        assert old[3] == 2 and g.get(eq + 1292) == a
        b = h.allocating = g.alloc(24000)
        g.run(0x27697C, h.manager, a, eq)
        key = p.identity(b)
        assert key[1] != old[1] and key[2:] == (i, 2) and g.get(eq + 1292) == b
    print(
        "Both ready and template-derived native records keep simulation across GU recreation"
    )


def verify_native_instances(elf):
    from verify_weapon_ids import FIRST, TYPES, setup

    g, _, _ = setup(elf)
    g.cpu.hook_del(g.traps.pop(0x276278))
    h = Hunt(g)
    p = h.party
    for kind in TYPES:
        source = h.record(1, 0, 5)
        assert p.bind(1, source, FIRST + kind, upgrade=1)
        actor = h.spawn(1, source, kind=kind)
        assert p.gear(actor) == (kind, FIRST + kind, 5, 1), (kind, p.gear(actor))
        # The quest copy packs class in bits 0..4 and upgrade in bits 5..9.
        carrier = g.half(g.get(actor + 5060) + 28)
        assert (carrier & 31, carrier >> 5) == (7 + kind, 1)
        assert g.half(source + 28) == 7 and g.half(source + 30) == 1
        h.retire(actor)
    print(
        "Fourteen native weapon classes, full-width IDs and independent upgrades passed"
    )


def bind_great_sword(g):
    # The great sword checks clip availability before action::enter.
    from verify_style import NX, bind_motion_headers

    def load(_, kind, name, flags):
        if kind != 0x2125210:
            return 0
        path = g.string(name).replace("\\", "/")
        data = (NX / (path + ".lmt")).read_bytes()
        slots = struct.unpack_from("<H", data, 6)[0]
        obj, hdr = g.alloc(104), g.alloc(8 + slots * 4)
        g.cpu.mem_write(hdr, data[: 8 + slots * 4])
        g.put(obj + 80, 1)
        g.put(obj + 84, 1)
        g.put(obj + 100, hdr)
        bind_motion_headers(g, hdr, data)
        return obj

    mgr, vt, fn = g.alloc(16), g.alloc(64), g.alloc(4)
    g.put(0x2126A64, mgr)
    g.put(mgr, vt)
    g.put(vt + 48, fn)
    g.stub(fn, load)


FIRST_CLIPS = {
    "magnet-spike": (1049, 1048),
    "tonfa": (1401, 1410),
    "great-sword-extreme": (1401, 1406),
    "sword-shield-extreme": (1401, 1418),
    "long-sword-extreme": (1401, 1430),
    "switch-axe-extreme": (1401, 1402),
    "gunlance-extreme": (1405, 1410),
    "dual-blades-extreme": (1401, 1411),
    "accel-axe": (1401, 1404),
}


def moves(elf, plugin, kind):
    h = packaged(elf, plugin, kind)
    g, p = h.g, h.party
    item = EXTRA.get(plugin, 0)
    style = STYLES[plugin]
    actors = [h.spawn(0, h.record(0, kind))]
    for index in (1, 2):
        eq = h.record(index, kind)
        assert p.bind(index, eq, item, style=style)
        actors.append(h.spawn(index, eq))
    me, a, b = actors
    setup_controller(g, me)
    if plugin == "great-sword-extreme":
        bind_great_sword(g)
    motions = []

    def play(owner, _, clip, __):
        assert owner in actors
        motions.append((actors.index(owner), clip & 0xFFFF))
        g.cpu.mem_write(owner + 1204, struct.pack("<H", clip & 0xFFFF))
        g.put(owner + 1280, 0)
        return 1

    def transition(owner, *_):
        table = g.get(owner + 9384)
        entry = g.get(g.get(table + 20))
        row = g.get(entry + 8) + 100
        group, slot = g.half(row), g.half(row + 2)
        if group & 0x8000:
            return 0
        return action(g, owner, group, slot)

    replace(g, 0x53A058, lambda owner, *_: g.half(owner + 1204) or 5001)
    replace(g, 0x53A06C, play)
    replace(g, 0x2E9D54, transition)
    g.stub(g.originals[DISPATCH], lambda *_: 0)
    g.stub(
        g.originals[CHANGE_ACTION], lambda a, group, slot, _: action(g, a, group, slot)
    )
    for address in (
        0x27D5C4,
        0x3A5ED0,
        0x5584A0,
        0x27FE18,
        0x27DB78,
        0x2A0624,
        0x2B72D4,
        0x2A2DB4,
        0x2E08D0,
    ):
        replace(g, address, lambda *_: 0)
    for who in actors:
        g.cpu.mem_write(who + 5, b"\1")
        g.cpu.mem_write(who + 10057, b"\1")
        g.put(who + 5092, 0x44BB8000)
        g.put(who + 13100, 100)
        g.put(who + 5328, 0x40000000)
        g.put(who + 5332, 0x40000000)
        g.run(DISPATCH, who)

    def tick(who, key, frame):
        p.sample(who, key)
        g.cpu.mem_write(who + 1280, struct.pack("<f", frame))
        g.run(WEAPON_DISPATCH if g.half(who + 9482) >= 0x8000 else DISPATCH, who)

    for t in range(5):
        for who, key in [(a, 0x20), (b, 0x100)]:
            other = a if who == b else b
            before = (
                bytes(g.cpu.mem_read(other + 5108, 112)),
                state(g, other),
                g.half(other + 1204),
            )
            tick(who, key if t == 0 else 0, t)
            assert before == (
                bytes(g.cpu.mem_read(other + 5108, 112)),
                state(g, other),
                g.half(other + 1204),
            )
            assert state(g, me) == (1, 0)
    x, a = FIRST_CLIPS[plugin]
    assert motions == [(1, x), (2, a)], (plugin, motions)
    print(plugin, "independent X / A inputs and motion requests passed", x, a)


if __name__ == "__main__":
    elf = (ROOT / "research/mhgu/main.elf").read_bytes()
    for kind, vt in enumerate(vts):
        if vt:
            for start in range(6):
                check(elf, kind, kind % 4, start)
            check(elf, kind, kind % 4, 0, (kind + 3) % 4)
            check(elf, kind, kind % 4, 0, buttons=True)
    print(
        "14 native weapon classes, six mixed styles and independent commands in all four slots; player, simulations and peer passed"
    )

    from tempfile import TemporaryDirectory

    from gu_replay import build_probe

    with TemporaryDirectory() as directory:
        probe = build_probe(
            Path(directory),
            "hunter-party-probe",
            Path(__file__).with_name("hunter_party_probe.rs").read_text(),
        )
        verify_client(elf, probe)
    verify_mixed(elf)
    verify_modes(elf)
    verify_tickets(elf)
    verify_native_instances(elf)
    verify_native_recreation(elf)
    for name, kind, _ in (*WEAPONS[1:], ("accel-axe", 0, 0)):
        verify_equipped(elf, name, kind)
        moves(elf, name, kind)
