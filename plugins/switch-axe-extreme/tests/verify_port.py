"""Exercise the release NRO with GU 1.4 code, synthetic hunters and in-memory saves."""
from pathlib import Path
import struct
import sys

ROOT = Path(__file__).resolve().parents[1]
REPO = ROOT.parents[1]
sys.path.insert(0, str(ROOT.parent / "great-sword-extreme/tests"))
sys.path.insert(0, str(ROOT.parent / "mhgu-sdk-runtime/tests"))
from verify_style import character_save, BLOCK, CHANGE_ACTION, api_for, boot, hunters, load_registered_style, service, setup_controller

def verify_second_contact(g, actor, frame, dt):
    from unicorn import arm_const as arm

    # A fresh monster sphere intersects GU's hunter capsule. Observe the
    # damage handler after the real dispatch, target filters and overlap test.
    manager, hit = g.alloc(10400), g.alloc(184)
    resource, vtable, group, rows, getter = [g.alloc(n) for n in (4, 72, 12, 4, 4)]
    g.put(manager + 8224, hit)
    g.put(hit + 132, resource)
    g.put(resource, vtable)
    g.put(vtable + 68, getter)
    g.stub(getter, lambda *_: group)
    g.put(group + 4, 1)
    g.put(group + 8, rows)
    g.put(rows, resource)
    g.cpu.mem_write(manager + 28, struct.pack("<B3x7f", 2, 2, 0, -3, 0, 0, 3, 0))
    g.cpu.mem_write(manager + 8240, struct.pack("<B3x4f", 1, 2, 1, 0, 0))
    g.cpu.mem_write(hit + 5, bytes([1, 0, g.cpu.mem_read(actor + 4180, 1)[0], 1]))
    g.cpu.mem_write(hit + 52, struct.pack("<H", 1234))
    g.cpu.mem_write(hit + 16, b"\x01")
    saved = {off: bytes(g.cpu.mem_read(actor + off, size)) for off, size in (
        (28, 4), (5072, 5), (9473, 1), (9488, 4), (10058, 1), (11072, 4),
        (12768, 1), (12896, 4))}
    g.put(actor + 12896, 0)
    g.put(actor + 5072, 3)
    g.cpu.mem_write(actor + 5076, b"\x01")
    g.cpu.mem_write(actor + 9473, b"\x02")
    calls = []
    g.stub(0x178B00, lambda _, strike, target, __: calls.append((strike, target)) or 0)
    notify = g.get(g.get(actor) + 152)
    g.stub(notify, lambda *_: 0)

    def eligible(kind=0):
        g.cpu.mem_write(hit + 58, bytes([kind]))
        calls.clear()
        # Start after scene-wide queue cleanup, finish after the first hunter.
        g.cpu.reg_write(arm.UC_ARM_REG_R4, manager)
        g.run(0x16B16C, until=0x16B3F0)
        assert calls in ([], [(hit, actor)]), calls
        return bool(calls)

    try:
        def timer():
            return struct.unpack("<f", g.cpu.mem_read(actor + 11072, 4))[0]

        # Logged 173: impact at 58, GU finishes recoil on its next
        # update, the last SDT 14 spawns at 70 and contacts at 73.
        assert timer() == 8.
        entered = 58 + dt
        for source_frame in range(entered, 77, dt):
            if source_frame > entered:
                g.cpu.reg_write(arm.UC_ARM_REG_S0, 0x3F800000)
                g.run(0x53AA84, actor, actor + 11072)
                frame(source_frame - entered)
            expected = 8 - (source_frame - entered) if source_frame < 62 else 76 - source_frame
            assert timer() == expected, (dt, source_frame, timer())
            assert eligible() == (source_frame == 76), (dt, source_frame)
        flags = g.get(actor + 9488)
        g.put(actor + 9488, flags | 0x40000000)
        assert not eligible() and eligible(0x12)
        g.cpu.mem_write(actor + 10058, b"\x01")
        assert not eligible(0x12)
        g.cpu.mem_write(actor + 10058, b"\0")
        g.put(actor + 9488, flags)
        g.cpu.mem_write(actor + 12768, b"\x01")
        assert not eligible() and eligible(0x41)
        g.put(actor + 11072, 0x40000000)
        assert not eligible(0x41)
    finally:
        for pc in (getter, notify, 0x178B00):
            g.cpu.hook_del(g.traps.pop(pc))
        for off, value in saved.items():
            g.cpu.mem_write(actor + off, value)


def main(*, distance_only=False):
    g = boot((REPO / "research/mhgu/main.elf").read_bytes(), character_save({8: 13}), ("registry",))
    desc = load_registered_style(g, ROOT / "dist/switch-axe-extreme/romfs/nativeNX/plugins/switch_axe_extreme.nro")
    _, selected = service(g)
    assert (g.get(desc), g.get(desc+4), g.run(selected,8), g.run(selected,7)) == (13,8,13,0)
    actor, eq, remote = hunters(g)
    g.cpu.mem_write(eq+1236, bytes([8]))
    g.put(actor,0x174d838)
    set_action = setup_controller(g,actor)
    g.put(actor+240,g.alloc(128))
    inputs = g.alloc(40)
    tick = g.style_update(desc)
    def frame(n):
        g.cpu.mem_write(actor+1280, struct.pack("<f",n))
        g.run(tick,actor,inputs)
    def state():
        return g.half(actor+9482)-0x8000
    g.stub(0x2b6e5c,lambda *_:set_action(1,0))
    g.stub(0x2a69dc,lambda *_:0)
    g.cpu.hook_del(g.traps.pop(0x283238))
    g.cpu.mem_write(actor+5088,struct.pack('<f',900.))
    g.cpu.mem_write(actor+1284,struct.pack('<f',180.))
    if distance_only:
        def num(address, value):
            g.cpu.mem_write(address, struct.pack("<f", value))
        def half(address, value):
            g.cpu.mem_write(address, struct.pack("<H", value))
        def enter(id):
            set_action(16, 0x8000 + id)
            frame(0)
        skill = 0
        g.cpu.hook_del(g.traps.pop(0x2864C4))
        g.stub(0x2864C4, lambda _, candidate, *__: int(skill == candidate))
        # 812132C4 gives the four steps 200 / (12-4) per Vita tick,
        # and the six fade slashes 150 / (18-10). GU delta 2 is one tick.
        num(actor + 28, 2.)
        half(actor + 4076, 0)
        for state, start, dx, dz in (
            (36, 4, -25, 0), (37, 4, 25, 0), (119, 4, -25, 0), (120, 4, 25, 0),
            (106, 10, 0, -18.75), (107, 10, 18.75, 0), (108, 10, -18.75, 0),
            (152, 10, 0, -18.75), (153, 10, 18.75, 0), (154, 10, -18.75, 0),
        ):
            for skill in (0, 166, 267, 285, 318):
                for playhead in (start - 2, start, start + 8):
                    enter(state)
                    g.cpu.mem_write(actor + 64, bytes(12))
                    num(actor + 1276, playhead + 2)
                    frame(playhead)
                    actual = struct.unpack("<3f", g.cpu.mem_read(actor + 64, 12))
                    expected = (dx, 0., dz) if skill and playhead == start else (0., 0., 0.)
                    assert actual == expected, (state, skill, playhead, actual, expected)
        print("GU evade distance: ten axe/sword actions, four skill sources and window boundaries passed.")
        return
    set_action(1,0)
    g.put(inputs+16,1<<14)
    frame(0)
    assert (state(),g.half(actor+1204))==(0,1401)
    g.put(inputs+16,0)
    frame(56)
    g.put(inputs+16,1<<14)
    frame(58)
    g.put(inputs+16,0)
    assert state()==0
    frame(80)
    assert (state(),g.half(actor+1204))==(40,1410)
    set_action(1,0)
    g.put(inputs+36,1)
    frame(0)
    g.put(inputs+36,0)
    assert state()==89
    out=g.alloc(16)
    assert g.run(g.get(desc+60),actor,out)==3
    frame(24)
    assert g.run(g.get(desc+60),actor,out)==1
    reg=api_for(g,b"mhgu::StyleRegistryV4",b"SRG4")
    # GU 2F0670 settles the in-place GP directly without native recoil or costs.
    g.put(actor + 5068, 1)
    g.stub(g.originals[CHANGE_ACTION], lambda _, group, slot, __: set_action(group, slot) or 1)
    recoil = []
    g.stub(0x2C4EEC, lambda *_: recoil.append(True) or 0)
    damage, absorbed = g.alloc(4), g.alloc(4)
    g.put(damage, 35)
    def impact(owner):
        g.put(damage, 35)
        g.cpu.mem_write(actor + 12826, struct.pack("<H", owner))
        return g.run(0x2F0670, actor, 0, damage, absorbed)

    from weapon_feedback import Feedback, load_pad_bank
    feedback = Feedback(g, actor)
    original_manager = g.get(0x2126A64)
    manager, vt, load = (g.alloc(n) for n in (16, 64, 4))
    g.put(0x2126A64, manager)
    g.put(manager, vt)
    g.put(vt + 48, load)
    g.stub(load, lambda _, kind, name, __: load_pad_bank(g, name) if kind == 0x2125D8C else 0)
    assert g.run(BLOCK, actor, 0) == 0  # outside the window
    skills = set()
    g.cpu.hook_del(g.traps.pop(0x2864C4))
    g.stub(0x2864C4, lambda _, skill, *__: int(skill in skills))
    for skill, end in ((0, 24), (169, 26), (168, 28), (279, 28), (297, 28)):
        skills.clear()
        skills.add(skill)
        set_action(16, 0x8000 + 89)
        frame(0)
        frame(end - 1)
        assert g.run(BLOCK, actor, 0) == 1
        frame(end)
        assert g.run(BLOCK, actor, 0) == 0
    skills.clear()
    set_action(16, 0x8000 + 89)
    frame(0)
    # A successful collision probe cannot authorize native recoil after a
    # second probe rejects the hit before invoking the weapon policy.
    assert g.run(BLOCK, actor, 0) == 1
    assert g.run(CHANGE_ACTION, actor, 32, 3, 0) == 0
    g.cpu.mem_write(actor + 12828, struct.pack("<h", -1))
    assert g.run(BLOCK, actor, 0) == 0
    assert g.run(CHANGE_ACTION, actor, 32, 3, 0) == 0
    assert state() == 89
    g.cpu.mem_write(actor + 12828, bytes(2))
    assert impact(0xffff) == 1
    frame(8)
    assert state() == 58
    assert not feedback.waves
    for dt in (1, 2):
        g.cpu.mem_write(actor + 28, struct.pack("<f", dt))
        set_action(16,0x8000+89)
        frame(0)
        assert g.run(g.originals[BLOCK], actor, 0) == 0  # stock w08
        assert g.run(BLOCK, actor, 0x4001) == 0
        assert g.run(BLOCK, actor, 0x4000) == 1
        for flags, kind, power, expected in (
            (0, 0x19, 0, 0), (0x100, 0, 0, 0), (0, 0, -1, 0),
            (0x20, 0, 0, 0), (0x40, 0, 0, 1),
        ):
            g.cpu.mem_write(actor + 12820, struct.pack("<HB", flags, kind))
            g.cpu.mem_write(actor + 12828, struct.pack("<h", power))
            assert g.run(BLOCK, actor, 0x8000 if flags == 0x40 else 0) == expected
        g.cpu.mem_write(actor + 12820, struct.pack("<H", 0x20))
        skills.add(171)
        assert g.run(BLOCK, actor, 0) == 1
        skills.clear()
        g.cpu.mem_write(actor + 12820, bytes(2))
        assert impact(123) == 1
        assert (g.half(actor+9478), g.half(actor+9482)) == (16, 0x8000 + 89)
        assert g.get(damage) == 0
        frame(8)
        assert state()==90
        verify_second_contact(g, actor, frame, dt)
        assert feedback.waves == [(67, .25)]
        feedback.waves.clear()
    set_action(1,0)
    g.put(inputs,1<<8)
    frame(0)
    g.put(inputs,0)
    assert state()==94
    frame(124)
    assert (state(),g.half(actor+1204))==(110,1476)
    frame(180)
    assert g.half(actor+9478)==1
    g.put(inputs+16,1<<2)
    frame(0)
    assert state()==78
    for owner, follow in ((0xffff, 59), (123, 92)):
        set_action(16, 0x8000 + 91)
        frame(0)
        assert impact(owner) == 1
        frame(8)
        assert state() == follow
        assert feedback.waves == ([(67, .25)] if owner == 123 else [])
        feedback.waves.clear()
    verify_second_contact(g, actor, frame, 2)
    feedback.close()
    g.put(0x2126A64, original_manager)
    assert not recoil
    assert impact(123) == 0  # success animation itself cannot absorb a second hit
    assert g.get(damage) == 35
    g.cpu.hook_del(g.traps.pop(0x27E608))
    g.cpu.hook_del(g.traps.pop(0x27F5D0))
    yaw = 0
    g.stub(0x27F5D0, lambda *_: -yaw & 65535)
    for guard, monster, other, slash in ((89, 90, 58, 106), (91, 92, 59, 152)):
        for yaw, offset in ((-0x4000, 1), (0x4000, 2), (0x8000, 0)):
            for owner, recovery in ((123, monster), (0xffff, other)):
                set_action(16, 0x8000 + guard)
                g.put(actor + 4076, 0)
                g.cpu.mem_write(actor + 5136, struct.pack("<h", 100))
                frame(0)
                assert impact(owner) == 1
                g.put(inputs + 16, 1 << 6)  # w08's combined X+A command
                frame(8)
                assert state() == recovery
                g.put(inputs + 16, 0)
                if owner == 123:
                    frame(8)
                    assert state() == recovery
                g.cpu.mem_write(actor + 5136, b"\0\0")
                frame(10)
                assert state() == slash + offset, (owner, recovery, yaw, state())
    # Walk freely between monster charges. The new direction can arrive on
    # the guard update, before GU has run its walk handler for that input.
    g.cpu.hook_del(g.traps.pop(0x27F5D0))
    g.cpu.mem_write(actor + 11990, b"\x01")
    g.put(actor + 12016, 0)
    g.put(inputs + 16, 0)
    for guard in (89, 91):
        g.put(actor + 4076, 0)
        g.put(actor + 5280, 0)
        set_action(16, 0x8000 + guard)
        frame(0)
        for i, facing in enumerate((0, 0x8000, 0)):
            if i:
                frame(180)
                assert (g.half(actor + 9478), g.half(actor + 9482)) == (1, 0)
                set_action(2, 30)
                g.put(actor + 9488, 0)
                g.put(actor + 11072, 0)
                g.cpu.mem_write(actor + 5132, struct.pack("<H2xh", facing + 0x4000, 100))
                g.put(inputs + 36, 1)
                frame(4)
                g.put(inputs + 36, 0)
                g.cpu.mem_write(actor + 5136, bytes(2))
            frame(8)
            assert state() == guard and g.run(0x2A680C, actor) == 0
            assert g.run(BLOCK, actor, facing) == 1, (guard, i, g.get(actor + 4076), g.get(actor + 5280))
            assert g.get(actor + 4076) == g.get(actor + 5280) == facing
            assert g.run(BLOCK, actor, facing ^ 0x8000) == 0
            g.cpu.mem_write(actor + 12824, struct.pack("<H", facing))
            assert impact(123) == 1 and g.get(damage) == 0
            frame(8)
            assert state() == guard + 1
    g.stub(0x27F5D0, lambda *_: 0)
    print("GU switch axe: absorption after recovery and walk reversal in both forms passed")
    g.stub(0x27E608, lambda *_: 0)
    g.cpu.hook_del(g.traps.pop(g.originals[CHANGE_ACTION]))
    print("GU absorption: stock w08 rejection, guard window, facing, axe and sword recoil follow-ups passed.")
    from verify_hud import replay
    replay(g, actor, lambda: g.exit_controller(tick, actor))
    from verify_branches import replay as branches
    branches(g, REPO, actor, remote, tick, inputs, set_action, reg)
    from verify_routes import replay as routes
    routes(REPO, ROOT)
    from verify_stance import replay as stance
    stance(REPO, ROOT)
    from verify_weapon_styles import replay as weapon_styles
    weapon_styles(REPO)
    print("GU NRO: weapon selection, axe strike, buffered combo, guard window, absorption, light-sword stance and sword attack passed.")

if __name__=="__main__":
    main(distance_only=True)
    main()
