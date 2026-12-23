"""Replay the packaged models, GU weapon controllers and SDK template dispatch."""
from collections import Counter
import json
import math
import struct

from unicorn.arm_const import UC_ARM_REG_SP

from verify_relics import NX, PWL_FNS, REPO, character_save, game, make_table_obj, select_character
from verify_equipment_effects import (
    EFFECT_LAZY_HOOKS, PARTICLE_RELEASE_HOOK, eef1_fns, make_quest_actor_and_tables, pack_target_words,
)
from verify_style import SAVE
from verify_packed_release import KINDS, assets, verify_relics

PEL = r"effect\frontier_relics\g302"


def verify_tracks():
    bank = assets(NX / "arc/frontier/relics.arc")

    def u32(data, at):
        return struct.unpack_from("<I", data, at)[0]

    def clips(model, slot):
        mrl = bank[rf"weapon\frontier\relics\{model}", KINDS[".mrl"]]
        row = u32(mrl, 24) + slot * 60
        offset = u32(mrl, row + 56)
        assert offset
        data = mrl[offset:offset + u32(mrl, row + 48)]
        for i in range(u32(data, 0)):
            entry = u32(data, 4 + 4 * i)
            duration, flags, _, _, track = struct.unpack_from("<5I", data, entry)
            assert (flags >> 2) & 65535 == 1
            info = u32(data, track + 4)
            fmt = {0: "<If", 6: "<I5f"}[info & 15]
            keys = [struct.unpack_from(fmt, data, track + 12 + j * struct.calcsize(fmt))
                    for j in range(info >> 8)]
            yield duration, flags & 3, keys

    # Vita object controllers 171–173 scroll two sword surfaces on draw.
    for model in ("wh058", "wi550"):
        for slot, frames, divisor in ((3, 90, -310), (4, 64, -250)):
            reset, (duration, flags, keys) = clips(model, slot)
            assert reset == (1, 0, [(0, 0, 0, 1, 1, 0)])
            assert (duration, flags) == (frames, 0) and keys[0] == reset[2][0]
            assert len(keys) == 2 and keys[1][0] == frames and keys[1][2:] == (0, 1, 1, 0)
            assert math.isclose(keys[1][1], frames / divisor, rel_tol=1e-6)

    # 543 and 544 have opposite phases, including the Lv.50 mesh variant.
    for model, slot in (("wi865", 2), ("wi867", 1), ("wk477", 1)):
        for hand, alpha in (("", (255, 130, 255)), ("_off", (130, 255, 130))):
            (duration, flags, keys), = clips(model + hand, slot)
            assert (duration, flags) == (40, 3)
            assert [t for t, _ in keys] == [0, 20, 40]
            assert tuple(round(a * 255) for _, a in keys) == alpha

    # Each split emitter must preserve the last colour and the original clock
    # when its short lead-in hands off to the persistent layer.
    previous = None
    splits = uv_tracks = 0
    for i in range(55):
        data = bank[rf"effect\frontier_relics\e{i}", KINDS[".efl"]]
        assert struct.unpack_from("<f", data, 12)[0] == 30
        model = 48 + (u32(data, 52) >> 8)
        delay = u32(data, 48 + u32(data, 64) + 100)
        life = u32(data, 48 + (u32(data, 56) >> 8) + 4)
        rgba = model + struct.unpack_from("<H", data, model + 66)[0]
        colors = [struct.unpack_from("<I4s", data, rgba + 4 + 12 * j) for j in range(data[rgba])]
        assert colors[0][0] == 0
        if previous:
            assert previous == (delay, colors[0][1]), (i, previous, delay, colors)
            assert life == 65535 and u32(data, rgba) & (1 << 30)
            splits += 1
        previous = (delay + life, colors[-1][1]) if life < 65535 else None
        uv = struct.unpack_from("<H", data, model + 308)[0]
        if uv:
            for axis in (48, 52):
                track = model + u32(data, model + uv + axis)
                assert u32(data, track) & (1 << 30)
                keys = [struct.unpack_from("<If", data, track + 4 + j * 12)
                        for j in range(data[track])]
                assert keys[0][0] == 0 and keys[-1][0] > 0 and keys[0][1] == keys[-1][1]
            uv_tracks += 1
    assert previous is None and (splits, uv_tracks) == (21, 40)
    print(f"Packaged MRL draw/reset clips, inverse blade glow, {splits} EFL fades and {uv_tracks} UV loops passed")


def verify(elf):
    g, _ = game(elf)
    env = make_quest_actor_and_tables(g)
    manager, actor, tables = env["manager"], env["actor"], env["s_equip"]
    equip = manager + 124
    g.put(actor + 5060, equip)
    observer = [actor]
    g.stub(0x276278, lambda *_: observer[0])
    g.stub(0x275A30, lambda *_: equip)
    g.put(equip + 28, 16 | (1 << 16))
    g.cpu.mem_write(equip + 1236, b"\x09")
    vt = g.get(actor)
    charge = [0]
    for offset, fn in [(136, lambda *_: 1), (1684, lambda *_: int(charge[0] > 0)),
                       (2024, lambda *_: charge[0]), (440, lambda *_: 0),
                       (360, lambda *_: 0), (1220, lambda *_: 0)]:
        p = g.alloc(4)
        g.put(vt + offset, p)
        g.stub(p, fn)
    g.stub(0x53A058, lambda *_: env["motion"][0])
    g.put(0x1888AA0, 1)
    rows = {}
    for kind in (0, 1, 11):
        pwl = make_table_obj(g, PWL_FNS, 200)
        g.put(tables + 4 * (97 + kind), pwl)
        table = json.loads((NX / f"table/equipment/weapon/w{kind:02}/frontier_relics.json").read_bytes())
        for row in table["equipments"]:
            rows[row["id"]] = (kind, row)
    g.run(0x13C630, tables)
    assert EFFECT_LAZY_HOOKS.issubset(g.hooks), g.logs[-15:]
    assert PARTICLE_RELEASE_HOOK in g.hooks
    eef = eef1_fns(g)
    resources = {}

    def request(_, dti, name, _flags):
        key = (dti, g.string(name))
        if key not in resources:
            resources[key] = g.alloc(640)
            g.put(resources[key] + 80, 1)
        return resources[key]

    rm, rt, load = (g.alloc(n) for n in (4, 56, 4))
    g.put(0x2126A64, rm)
    g.put(rm, rt)
    g.put(rt + 48, load)
    g.stub(load, request)
    part_vt, bind, parent, args = (g.alloc(n) for n in (360, 4, 4, 40))
    g.put(part_vt + 88, bind)
    g.put(part_vt + 304, parent)
    g.stub(bind, lambda p, mesh, *_: g.put(p + 240, mesh))
    g.stub(parent, lambda p, *_: p + 256)
    hands = [g.alloc(5200), g.alloc(5200)]
    for i, p in enumerate(hands):
        g.put(actor + 9120 + 4 * i, p)
        g.put(p, part_vt)
        g.put(p + 48, actor)
        g.put(p + 1172, 1)
        g.put(p + 1176, 1)
    main, off = hands
    g.stub(0x13EFF20, lambda dst, n, value, _: g.cpu.mem_write(dst, bytes([value & 255]) * n))
    g.stub(0x957480, lambda p, n, *_: g.put(p + 1188, n))
    for pc in (0x957400, 0x954640, 0x887648, 0x887660, 0x306E98, 0x308B3C,
               0x93AF60, 0x88F62C, g.trampolines[0x303C10], g.trampolines[0x3078B8]):
        g.stub(pc, lambda *_: 0)
    g.stub(0x13F614, lambda *_: 0)
    g.stub(g.trampolines[0x29B7D4], lambda *_: 7)
    mat = g.alloc(160)
    g.put(main + 252, 1)
    g.put(mat + 116, g.alloc(64))
    clips = []
    g.stub(0x890ADC, lambda *_: mat)
    g.stub(0xB0CAB0, lambda p, slot, clip, _: clips.append(clip))
    g.put(0x188A0D4, g.alloc(128))
    g.put(0x2126F48, g.alloc(16))
    handle = g.alloc(16)
    g.put(handle + 4, 9)
    def acquire(_manager, pel, *_):
        name = next(name for (dti, name), address in resources.items() if dti == 0x1889FDC and pel == address)
        g.put(handle + 8, int(name.rsplit("\\g", 1)[1]))
        return handle

    g.stub(0x3268D8, acquire)
    g.stub(0x326C78, lambda *_: 0)
    g.stub(0x3288C4, lambda size, *_: g.alloc(size))
    g.stub(0x328900, lambda *_: 0)
    living, spawned = {}, []

    def spawn(_, unit, _id, _flag):
        proof = unit + 128
        assert g.get(proof + 4) == 0xA8 and g.half(proof + 66) == 0
        assert g.get(proof + 192) == main + 256
        selector = g.get(g.cpu.reg_read(UC_ARM_REG_SP))
        spawned.append(selector)
        living[unit] = (g.get(handle + 8), selector)
        return 1

    g.stub(0x3267D0, spawn)
    g.stub(0x32A400, lambda u, *_: living.pop(u) and 0)
    g.stub(g.trampolines[PARTICLE_RELEASE_HOOK], lambda *_: 0)

    def equip_weapon(wid, level=1):
        kind, row = rows[wid]
        g.files[SAVE] = character_save({}, equipment=wid, upgrade=level - 1)
        select_character(g, 0)
        assert g.run(0xDB028, equip + 24) == level
        base = g.run(0x13F03C, tables, equip + 24)
        model = g.half(base + 8)
        assert model >= 200
        g.put(main + 4992, model)
        g.put(off + 4992, model)
        # Real GU 307F18 derives the controller from the actual weapon class.
        g.run(0x307F18, main, args)
        assert g.get(main + 5072) == g.run(0x277830, manager, kind, 0)
        assert g.cpu.mem_read(main + 5081, 1) == b"\1"
        assert g.cpu.mem_read(equip + 1236, 1) == b"\x09"
        assert not living
        clips.clear()
        spawned.clear()
        if any(b["template"] == "mhgu:particle" for b in row.get("effects", [])):
            # The two spellings must select the same native instance.
            native = pack_target_words(0, kind, wid, model)
            fallback = pack_target_words(1, 0, wid)
            lookup = eef["resolve_for_target"]
            # Template IDs are assigned in built-in registration order.
            h = g.run(lookup, *native, 5)
            assert h and h == g.run(lookup, *fallback, 5) == g.run(eef["resolve_for_actor"], actor, 5)

    def tick(drawn, stage=0, *, part=main):
        env["drawn"][0] = int(drawn)
        charge[0] = stage
        g.run(0x3077F0, part)
        return g.get(part + 5088)

    def expect(*selectors, group=302):
        expected = Counter((group, i) for i in selectors)
        assert Counter(living.values()) == expected, (expected, living, spawned, g.logs[-5:])

    equip_weapon(10113)
    assert g.run(0x29B7D4, actor) == 7 and (0x1889FDC, PEL) in resources
    assert tick(False) & 1
    assert g.get(main + 272) & 12 == 0
    assert tick(True) & 2
    assert g.get(main + 272) & 12 == 12 and clips == [0, 1], clips
    expect()
    assert tick(True, 1) & (1 << 10)
    expect(0, 2, 3)
    assert tick(True, 2) & (1 << 11)
    expect(0, 2, 3)
    assert tick(True, 3) & (1 << 12)
    expect(0, 1, 2, 3)
    tick(True, 3)
    assert sorted(spawned) == [0, 1, 2, 3] and clips == [0, 1]
    tick(False)
    expect()
    assert clips == [0, 1, 0]
    print("GU 307F18/3077F0/30A8B0: draw clips, charge 1/2/3, joint pose and release passed")

    for level in (1, 2, 3):
        equip_weapon(10115, level)
        tick(False)
        if level < 3:
            expect()
        else:
            expect(4, group=904)
        tick(True, 3)
        expect(*range(4), group=904 if level == 3 else 302)
        tick(True, 4)
        expect(0, 2, 3, group=904 if level == 3 else 302)
    equip_weapon(10106)
    tick(False)
    expect()
    assert g.get(main + 272) & 2 == 0
    tick(True)
    expect(*range(5), group=1203)
    assert g.get(main + 272) & 2
    # A spent intro must not be re-emitted while the sustained layers live.
    unit = next(iter(living))
    living.pop(unit)
    g.run(PARTICLE_RELEASE_HOOK, unit)
    tick(True)
    expect(1, 2, 3, 4, group=1203)
    g.run(0x303C10, main)
    expect()

    for level in (1, 2, 3):
        equip_weapon(10117, level)
        tick(True)
        tick(True, part=off)
        if level == 3:
            expect(*range(10), group=907)
            assert g.get(main + 272) & 3 == 2 and g.get(off + 272) & 15 == 12
        else:
            expect(*range(6), group=906)
            assert g.get(main + 272) & 3 == 1 and g.get(off + 272) & 15 == 3
        equip_weapon(10118, level)
        tick(True)
        tick(True, part=off)
        expect(*range(10), group=908 if level == 3 else 907)
        tick(False)
        if level == 3:
            expect(10, group=908)
        else:
            expect()
    equip_weapon(10116)
    tick(False)
    expect(10, group=1311)
    tick(True)
    tick(True, part=off)
    expect(*range(10), group=1311)
    print("GU sword/shield: draw, sheathe, separate hand groups and level changes passed")

    for level in (1, 2, 3):
        equip_weapon(10120, level)
        for part in hands:
            tick(True, part=part)
            assert g.get(part + 272) & 7 == (6 if level == 3 else 1)
        expect()
        equip_weapon(10121, level)
        tick(True)
        tick(False)
        if level == 3:
            expect(0, group=1117)
        else:
            expect()
    equip_weapon(10119)
    for drawn in (False, True, False):
        for part in hands:
            tick(drawn, part=part)
        expect(0, 1, group=1312)
    observer[0] = g.alloc(5000)
    g.cpu.mem_write(observer[0] + 4180, b"\1")
    tick(False)
    expect()
    g.cpu.mem_write(observer[0] + 4180, b"\0")
    tick(False)
    expect(0, 1, group=1312)
    observer[0] = actor
    equip_weapon(10107)
    tick(False)
    expect()
    print("GU dual blades: both model variants, persistent layers, non-effect equipment passed")

    # A non-quest DTI, with the real GU lobby and model-viewer controller roles.
    nonquest, get_type = g.alloc(32), g.alloc(4)
    g.put(vt + 20, get_type)
    g.stub(get_type, lambda *_: nonquest)
    for role in (1, 3):
        g.put(actor + 5064, role)
        for wid, level, group, selectors in (
            (10115, 3, 904, [4]), (10116, 1, 1311, [10]),
            (10118, 3, 908, [10]), (10119, 1, 1312, [0, 1]), (10121, 3, 1117, [0]),
        ):
            equip_weapon(wid, level)
            tick(False)
            expect(*selectors, group=group)
        equip_weapon(10106)
        tick(True, 3)
        expect()
    print("Lobby and viewer: persistent/sheathed light, no combat draw or charge, area gating passed")


if __name__ == "__main__":
    verify_relics(NX)
    verify_tracks()
    verify((REPO / "research/mhgu/main.elf").read_bytes())
