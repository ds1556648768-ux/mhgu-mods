"""Compare GU release decisions to the original FZ branch dispatcher."""

import math
import struct
from unicorn.arm_const import UC_ARM_REG_S0, UC_ARM_REG_S1, UC_ARM_REG_SP

from verify_assets import Machine, MEM


class Frontier:
    def __init__(self, elf):
        self.m = m = Machine(elf, True)
        self.actor = MEM + 0x10000
        m.trap(0x81818BF8, lambda *_: MEM + 0x20000)
        m.trap(0x8120F46A, lambda *_: MEM + 0x201C0)
        # 206..209 occur exclusively behind condition 9 in the shipped table.
        for style, expected in ((0, 2), (3, 0)):
            m.c.mem_write(self.actor + 3394, bytes([style]))
            assert m.call(0x8121B618, self.actor, 9) == expected
        m.trap(0x817C5C40, lambda *_: 0)
        m.trap(0x8181784E, lambda *_: 0)
        m.trap(0x8182B4AA, lambda *_: 0)
        m.trap(0x81212140, lambda *_: self.level)
        m.trap(0x8120F53E, lambda *_: 2 if self.sword else 1)
        m.trap(0x81212380, lambda *_: self.tier)

        def stick(_, out, *__):
            m.c.mem_write(out, struct.pack("<H", self.yaw & 65535))
            return int(self.yaw != 0)

        m.trap(0x8172C2D4, stick)
        m.trap(
            0x8182D1D8, lambda _, group, action, weapon: self.selected.append(action)
        )

    def command(self, commands, yaw, *, stick=True, button=214, stamina=450):
        """Run the actual FZ input selector with the selected button pressed."""
        m = self.m
        self.yaw = yaw
        for address, value in (
            (0x8172C1A8, 100 if stick else 0), (0x8184373A, 75),
            (0x81818AAC, stamina), (0x8172C370, 1), (0x817C45EC, 1), (0x81F04590, 0),
        ):
            m.trap(address, lambda *_, value=value: value)
        m.trap(0x8172B7D8, lambda candidate, *_: int(candidate == button))
        m.trap(0x8172B7E8, lambda candidate, *_: int(candidate == button))
        mask = sum(1 << command for command in commands)
        return m.call(0x8121B914, self.actor, mask, mask)

    def light_sword_chords(self, data, state, samples):
        """Replay the native w12 motion and branch dispatch for one sword combo."""
        m, actor = self.m, self.actor
        ext, form, directory, weapons, states, rows, steps = (
            MEM + offset for offset in (0x20000, 0x201C0, 0x30000, 0x31000, 0x32000, 0x34000, 0x35000)
        )
        m.put(0x82BB48C0, directory)
        m.put(directory + 0x614, weapons)
        m.put(weapons + 12 * 8, 178)
        m.put(weapons + 12 * 8 + 4, states)
        desc = 16 + 24 * state
        for field, (destination, width) in enumerate(((steps, 12), (rows, 40))):
            count, offset = struct.unpack_from("<2I", data, desc + 8 * field)
            m.c.mem_write(states + 24 * state + 8 * field, struct.pack("<2I", count, destination))
            m.c.mem_write(destination, data[offset : offset + width * count])
        m.c.mem_write(actor, bytes(4176))
        m.c.mem_write(ext + 28, bytes(16))
        for offset, value in ((3, 12), (20, state), (820, 1), (3394, 3), (3406, 255)):
            m.c.mem_write(actor + offset, bytes([value]))
        m.c.mem_write(actor + 3990, struct.pack("<H", 1))
        m.put(form + 4, 2)
        self.sword = True
        for address in (0x81901066, 0x817420EE, 0x8174214E, 0x817420DE, 0x81ECC418):
            m.trap(address, lambda *_: 0)
        for address in (0x8182B54E, 0x8183EF72, 0x8112FCDC, 0x81210CBC):
            m.trap(address, lambda *_: 1)
        for address in (0x8121097C, 0x81210358):
            m.trap(address, lambda *_: 100)
        m.trap(0x8183E574, lambda _, clip, blend, start: m.c.mem_write(
            actor + 476, struct.pack("<f", start)
        ))
        selected = []
        m.trap(0x81214070, lambda _, target, *__: selected.append(target))
        for frame, pressed, ended in samples:
            self.command((5, 17, 18, 19), -0x4000, button=214 if pressed else 0)
            m.trap(0x8172C370, lambda *_: 0)
            m.c.mem_write(actor + 476, struct.pack("<f", frame))
            if ended:
                m.put(actor + 468, 0)
                m.call(0x81815D60, actor, 0, 0)
            m.call(0x81815F30, actor, 0x8121B619, 0x8121BF53, 0x81214071)
            if selected:
                return selected[0]
        return state

    def release(self, branch, *, sword=False, level=0, tier=1, yaw=0, facing=0):
        self.sword, self.level, self.tier, self.yaw = sword, level, tier, yaw
        self.selected = []
        self.m.c.mem_write(self.actor + 14, struct.pack("<H", facing))
        self.m.call(0x81214070, self.actor, branch)
        (action,) = self.selected
        return action, int.from_bytes(self.m.c.mem_read(self.actor + 14, 2), "little")

    def turn(self, previous, branch, yaw, facing):
        self.yaw = yaw
        self.m.put(0x82BB48C0, MEM + 0x30000)
        self.m.put(MEM + 0x30000 + 2692, MEM + 0x31000)
        # These moving releases are eligible for the pre-transition turn.
        self.m.trap(0x81FFE920, lambda *_: 0xFFFFFFFF)
        self.m.c.mem_write(self.actor, b"\x01")
        self.m.c.mem_write(self.actor + 22, bytes([previous]))
        self.m.c.mem_write(self.actor + 14, struct.pack("<H", facing))
        self.m.call(0x81213F18, self.actor, branch)
        return int.from_bytes(self.m.c.mem_read(self.actor + 14, 2), "little")

    def sprint_facing(self, target):
        m = self.m
        m.trap(0x817C7966, lambda *_: 1)
        m.trap(0x817C5810, lambda *_: target & 65535)
        m.trap(0x8122A4EC, lambda *_: 0)
        m.c.mem_write(self.actor, b"\1")
        m.put(self.actor + 164, 0)
        m.c.mem_write(self.actor + 14, bytes(2))
        m.c.reg_write(UC_ARM_REG_S0, 0)
        m.call(0x81817490, self.actor, 800, 910)
        return int.from_bytes(m.c.mem_read(self.actor + 14, 2), "little")


def replay(g, repo, actor, remote, tick, inputs, set_action):
    reference = Frontier(repo / "research/mhfz/eboot.bin.elf")

    def half(p, v):
        g.cpu.mem_write(p, struct.pack("<H", v & 65535))

    def num(p, v):
        g.cpu.mem_write(p, struct.pack("<f", v))

    def clear_input():
        g.cpu.mem_write(inputs, bytes(40))
        half(actor + 5136, 0)

    def frame(n):
        num(actor + 1280, n)
        g.run(tick, actor, inputs)

    def enter(id):
        set_action(16, 0x8000 + id)
        frame(0)

    def current():
        return g.half(actor + 9482) - 0x8000

    def stub(addr, fn):
        if addr in g.traps:
            g.cpu.hook_del(g.traps.pop(addr))
        g.stub(addr, fn)

    clear_input()
    g.cpu.hook_del(g.traps.pop(0x27E608))
    skill = 0
    stub(0x2864C4, lambda _, candidate, *__: int(skill == candidate))
    evades = []
    stub(0x2A645C, lambda owner, kind, *_: evades.append(("blight", owner, kind)) or 0)
    stub(0x2DF834, lambda owner, kind, *_: evades.append(("fire", owner, kind)) or 0)
    stub(0x2DF9D0, lambda owner, kind, *_: evades.append(("scale", owner, kind)) or 0)
    # Compare the two independent hunter timers to the original w12 handlers.
    m, hunter = reference.m, reference.actor
    m.c.mem_write(hunter, b"\x01")

    def check_timers(state):
        for fz, gu in ((1262, 11072), (1264, 10288)):
            ticks, = struct.unpack("<H", m.c.mem_read(hunter + fz, 2))
            frames, = struct.unpack("<f", g.cpu.mem_read(actor + gu, 4))
            assert frames == ticks * 2, (state, gu, frames, ticks)

    for guard, success in ((89, 90), (91, 92)):
        for remaining in (0, 23):
            for offset in (1262, 1264):
                m.c.mem_write(hunter + offset, struct.pack("<H", remaining))
            num(actor + 11072, remaining * 2)
            num(actor + 10288, remaining * 2)
            enter(guard)
            m.call(0x8121C830, hunter, 20)
            m.call(0x8121C8B4, hunter, 0)

            check_timers(guard)
            num(actor + 11072, remaining * 2)
            num(actor + 10288, 0)
            m.c.mem_write(hunter + 1262, struct.pack("<H", remaining))
            m.c.mem_write(hunter + 1264, bytes(2))
            num(actor + 28, 2.)
            enter(success)
            m.call(0x818173A8, hunter, 2)
            check_timers(success)
            frame(2)
            m.call(0x8121C846, hunter, 7)
            check_timers(success)
            # A later recovery sample only renews poise.
            num(actor + 11072, 0)
            num(actor + 10288, 0)
            m.c.mem_write(hunter + 1262, bytes(2))
            frame(8)
            check_timers(success)

    for state in (36, 37, 58, 106, 107, 108, 119, 120, 152, 153, 154, 167):
        evades.clear()
        num(actor + 5088, 900)
        num(actor + 11072, 0)
        enter(state)
        frame(0)
        expected = [] if state in (58, 167) else [
            ("blight", actor, 1), ("fire", actor, 2), ("scale", actor, 0),
        ]
        assert evades == expected, (state, evades)
        timer, = struct.unpack("<f", g.cpu.mem_read(actor + 11072, 4))
        assert timer == {58: 14., 167: 60.}.get(state, 18.), state
    num(actor + 5088, 900)
    for skill, lower, upper in ((0, 60, 270), (152, 48, 216), (153, 72, 324)):
        fz_skill = {0: None, 152: 0x12e, 153: 0x130}[skill]
        reference.m.trap(0x8114690c, lambda _, id, *__: int(id == fz_skill))
        reference.m.call(0x8181848c, reference.actor)
        expected_rate = reference.m.c.mem_read(reference.actor + 3108, 4)
        for state in (123, 124, 128, 129):
            clear_input()
            num(actor + 5296, 1)
            enter(state)
            assert g.cpu.mem_read(actor + 5296, 4) == expected_rate
        num(actor + 5296, 1)
        for sword in (False, True):
            for elapsed, level in (
                (lower - 1, 1),
                (lower, 2),
                (upper - 1, 2),
                (upper, 3),
            ):
                for branch in (211, 212, 214):
                    clear_input()
                    num(actor + 28, 0)
                    if sword:
                        # Each independent charge case needs its own light reserve.
                        g.exit_controller(tick, 0)
                        enter(110)  # Complete the light-sword transformation first.
                    enter(162 if sword else 111)
                    walking = branch == 212
                    holding = (
                        (164 if walking else 163)
                        if sword
                        else (113 if walking else 112)
                    )
                    enter(holding)
                    if walking:
                        half(inputs + 34, 80)
                        half(actor + 5136, 80)
                    if branch == 214:
                        g.put(inputs, 1 << 27)
                        g.put(inputs + 16, 1 << 2)
                    num(actor + 28, elapsed)
                    frame(70)
                    expected, _ = reference.release(branch, sword=sword, level=level)
                    assert current() == expected, (
                        branch,
                        sword,
                        skill,
                        elapsed,
                        current(),
                        expected,
                    )

    # Record the row submitted by the NRO, and feed actual GU contact callbacks
    # separately from animation time. Only authored blade rows 24/25 count.
    clear_input()
    shape, manager, vt, load = [g.alloc(n) for n in (128, 32, 64, 4)]
    g.put(shape + 80, 1)
    g.put(manager, vt)
    g.put(vt + 48, load)
    g.put(0x2126A64, manager)
    g.stub(load, lambda _, kind, name, __: shape if kind == 0x1857810 else 0)
    strikes = []
    # Keep HIT1 preparation and first-impact registration live. Only the
    # retail HDP lookup and construction are substituted in this branch test.
    template = g.alloc(56)
    for owner in (actor, remote):
        g.put(owner + 12700, shape)
    stub(g.originals[0x2A8A88], lambda *_: template)
    stub(g.get(g.get(actor) + 1992), lambda *_: 0)

    def construct(owner, *_):
        hit = g.get(g.cpu.reg_read(UC_ARM_REG_SP))
        strikes.append(owner)
        g.cpu.mem_write(hit + 5, b"\1")
        g.put(hit + 12, owner)
        half(hit + 52, len(strikes))

    stub(0x2B72D4, construct)
    stub(g.originals[0x178030], lambda *_: 0)
    part, target, factor = [g.alloc(32) for _ in range(3)]
    num(factor, 1)
    num(actor + 28, 0)

    def hit():
        g.run(g.hooks[0x178030], 0, actor + 12320, target, part, 0, actor, factor, 0)

    from weapon_feedback import Feedback
    feedback = Feedback(g, actor)
    for ratio, kind in ((.44, 8), (.45, 0)):
        g.exit_controller(tick, 0)
        enter(0)
        frame(56)
        num(factor, ratio)
        feedback.requests.clear()
        hit()
        hit()
        assert feedback.requests == [(actor, kind, 0)], (ratio, feedback.requests)
    num(factor, 1)
    enter(75)
    feedback.requests.clear()
    for n in (25, 26, 69, 70, 143, 144, 144):
        frame(n)
    assert [kind for _, kind, _ in feedback.requests] == [8, 8, 13]
    assert not feedback.waves
    feedback.close()

    facing = 0x0300
    yaw = 0
    stub(0x27E608, lambda *_: int(yaw != 0))
    stub(0x27F5D0, lambda *_: (facing - yaw) & 65535)
    for hits in (0, 2, 4, 1):
        for yaw in (0, 0x1FFF, 0x2000, 0x6000, 0x6001, -0x2000, -0x6000, -0x6001):
            clear_input()
            g.exit_controller(tick, 0)  # Fresh quest gauges for each independent release.
            enter(70)
            frame(70)
            assert strikes and strikes[-1] == actor
            for _ in range(hits):
                hit()
            # The controller consumes confirmed contacts on its next tick.
            frame(72)
            enter(72)
            # State 72 can release early with back + X; plain X at 208 works
            # for every yaw without relying on a direction-specific opener.
            half(actor + 4076, facing)
            half(actor + 5280, facing)
            half(inputs + 34, 80 if yaw else 0)
            g.put(inputs + 16, 1 << 14)
            frame(208)
            expected = reference.release(
                210,
                tier=3 if hits >= 4 else 2 if hits >= 2 else 1,
                yaw=yaw,
                facing=facing,
            )
            assert (current(), g.half(actor + 4076)) == expected, (
                hits,
                yaw,
                current(),
                expected,
            )
            assert g.half(actor + 5280) == expected[1]
    clear_input()

    # The receiving registry dispatches the accepted network action for a peer
    # independently of the local player's weapon. Motion and contacts stay on
    # that actor even if the local player never selected this style.
    roster = g.get(0x1885B58)
    g.put(roster + 32, remote)
    g.put(remote, 0x174D838)
    g.put(remote + 240, g.alloc(128))
    eq = g.alloc(1600)
    g.put(remote + 5060, eq)
    g.cpu.mem_write(eq + 1236, b"\x08")
    num(remote + 1284, 180)
    num(remote + 28, 2)
    # GU 1FED90 encodes the action sent by a hunter. 1FF308 applies the
    # packet to the corresponding hunter on the receiving machine.
    session, packet = g.alloc(128), g.alloc(200)
    g.put(0x188CA48, session)
    g.cpu.mem_write(session + 77, b"\x01")  # Display the room shared by these hunters.
    for addr in (
        0x2AC690,
        0x2E9B7C,
        0x27C8F8,
        0xE6890,
        0x2827B4,
        0x227B3C,
        0x280548,
        0x2FFC1C,
        0x2FF984,
        0xE174C,
    ):
        stub(addr, lambda *_: 0)
    for offset in (164, 884, 1132, 348, 376, 508, 2056, 612, 1828, 1356, 1992):
        stub(g.get(0x174D838 + offset), lambda *_: 0)
    stub(0x13EFDC4, lambda p, n, *_: g.cpu.mem_write(p, bytes(n)))
    sender = g.alloc(14000)
    g.put(sender, 0x174D838)
    g.put(sender + 5060, eq)
    for p in (actor, sender, remote):
        g.cpu.mem_write(p + 4177, b"\x01")
        g.cpu.mem_write(p + 4180, b"\x01")
    stub(g.get(0x174D838 + 136), lambda *_: 1)
    # The local slot equips another weapon; the receiving style comes from the peer.
    g.cpu.mem_write(g.get(actor + 5060) + 1236, b"\x00")

    def receive(p, action, *, yaw=0):
        half(sender + 9478, 16)
        half(sender + 9482, 0x8000 + action)
        half(sender + 5280, yaw)
        g.run(0x1FED90, packet, sender, 0)
        assert g.half(packet + 56) == 0x8000 + action
        g.run(0x1FF308, packet, p)
        assert (
            g.half(p + 9482) == 0x8000 + action and g.cpu.mem_read(p + 5, 1) == b"\0"
        ), (g.half(p + 9478), g.half(p + 9482), g.cpu.mem_read(p + 5, 1))
        g.run(g.hooks[0x2B8178], p)

    def play(p, _, request, __):
        half(p + 1204, request)
        g.put(p + 1280, g.cpu.reg_read(UC_ARM_REG_S1))
        return 1

    stub(0x53A06C, play)
    for action, clip in ((179, 1055), (178, 1479)):
        receive(remote, action)
        start, = struct.unpack("<f", g.cpu.mem_read(remote + 1280, 4))
        assert (g.half(remote + 1204), start) == (clip, 90.)
        assert g.get(remote + 13096) == 1
    # The native action packet must retain the preceding custom sprint slot
    # on the receiving hunter so the common sheathe can choose clip 1499.
    half(sender + 9478, 1)
    half(sender + 9482, 2)
    g.run(0x1FED90, packet, sender, 0)
    g.run(g.hooks[0x1FF308], packet, remote)
    assert tuple(g.half(remote + off) for off in (9478, 9480, 9482, 9484)) == (
        1, 16, 2, 0x8000 + 178,
    )
    count = len(strikes)
    receive(remote, 0)
    assert g.half(remote + 1204) == 1401 and g.half(remote + 9482) == 0x8000
    num(remote + 1280, 56)
    g.run(g.hooks[0x2B8178], remote)
    assert len(strikes) == count + 1 and strikes[-1] == remote
    g.run(g.hooks[0x2B8178], remote)
    assert len(strikes) == count + 1
    print(
        "FZ/GU: release thresholds, both forms, side turns, per-discharge contacts and peer sprint resumes passed."
    )

    def sync_light(state=78):
        # Construct the packet from the selected local style, then join the peer
        # directly in a light-sword action without replaying the unlock.
        local_eq = g.get(actor + 5060)
        g.cpu.mem_write(local_eq + 1236, bytes([8]))
        g.put(actor, 0x174D838)
        g.exit_controller(tick, 0)
        num(actor + 28, 0)
        clear_input()
        enter(94)
        enter(110)
        enter(state)
        g.run(g.hooks[0x1FED90], packet, actor, 0)
        value = g.get(packet + 16)
        assert (value >> 16) & 15 == 12, hex(value)
        assert g.half(packet + 56) == 0x8000 + state
        g.run(g.hooks[0x1FF308], packet, remote)
        g.run(g.hooks[0x2B8178], remote)
        g.cpu.mem_write(local_eq + 1236, b"\0")

    verify_swing_fx(g, remote, eq, receive, load, stub, shape, sync_light)
    verify_peer_damage(g, remote, receive, load, stub, eq)


def verify_sword_rotation_keys(g, root, assets, routes, effects):
    from verify_assets import Machine, MEM, arm

    fz = Machine(root.parents[1] / "research/mhfz/eboot.bin.elf", True)
    result, random = g.alloc(16), g.alloc(16)
    g.cpu.mem_write(random, struct.pack("<4f", .5, .5, .5, .5))
    for bank in range(4016, 4020):
        data = (assets / f"{bank}.bank").read_bytes()
        tables = []
        offset = 28
        for i, width in enumerate((112, 24, 16, 16, 56, 140)):
            count, = struct.unpack_from("<H", data, 2 + i*2)
            tables.append([data[p:p+width] for p in range(offset, offset+count*width, width)])
            offset += count*width
        emitters, vectors, _, _, definitions, _ = tables
        for selector in (0, 31):
            first, count = routes[bank, selector]
            pairs = [(e, d) for e in emitters if struct.unpack_from("<H", e, 80)[0] == selector
                     for d in definitions if e[76:78] == d[4:6]]
            assert len(pairs) == count
            for layer, (emitter, definition) in enumerate(pairs, first):
                curve, = struct.unpack_from("<H", definition, 38)
                if not curve:
                    continue
                keys = [v for v in vectors if v[18] == curve]
                base = struct.unpack_from("<3f", emitter, 24)
                rate, = struct.unpack_from("<f", emitter, 92)
                last, = struct.unpack_from("<I", keys[-1], 12)
                fz.c.mem_write(MEM, b"".join(keys))
                block = (effects / f"e{layer}.efl").read_bytes()[48:]
                model = struct.unpack_from("<I", block, 4)[0] >> 8
                rotation = model + struct.unpack_from("<H", block, model+304)[0]
                p = g.alloc(len(block))
                g.cpu.mem_write(p, block)
                delay, = struct.unpack_from("<H", emitter, 78)
                for age in (1, 2, 3, 5, 6, 10):
                    fz.c.reg_write(arm.UC_ARM_REG_S0, struct.unpack("<I", struct.pack("<f", rate))[0])
                    fz.call(0x81F4784A, MEM, len(keys), last, age & ~1)
                    xyz = [struct.unpack("<f", struct.pack("<I", fz.c.reg_read(reg)))[0]
                           for reg in (arm.UC_ARM_REG_S0, arm.UC_ARM_REG_S1, arm.UC_ARM_REG_S2)]
                    expected = [a + math.radians(b) for a, b in zip(base, xyz)]
                    g.run(0xAFB2BC, result, p + rotation, delay + age, random, 0)
                    actual = struct.unpack("<3f", g.cpu.mem_read(result, 12))
                    assert math.dist(actual, expected) < .001, (bank, selector, layer, age, actual, expected)


def verify_swing_fx(g, actor, eq, receive, load, stub, shape, sync_light):
    from unicorn import arm_const
    from pathlib import Path

    root = Path(__file__).resolve().parents[1]
    assets = root / "target/assets/effects"
    keys = struct.iter_unpack("<HH", (assets / "selectors.bin").read_bytes())
    routes = dict(
        zip(keys, struct.iter_unpack("<HH", (assets / "routes.bin").read_bytes()))
    )
    sizes = {}
    for phi, bank in enumerate((4019, 4018, 4016, 4018, 4017, 4016)):
        for sel in (0, 13, 26, 27, 31):
            first, count = routes[bank, sel]
            assert count and first + count < 65536
            sizes[phi, sel] = range(first, first + count)
    effects = root / "dist/switch-axe-extreme/romfs/nativeNX/effect/frontier_sa"
    verify_sword_rotation_keys(g, root, assets, routes, effects)
    for layers in (sizes[phi, sel] for phi in range(6) for sel in (0, 13, 31)):
        for layer in layers:
            efl = (effects / f"e{layer}.efl").read_bytes()
            model = 48 + (struct.unpack_from("<I", efl, 52)[0] >> 8)
            assert struct.unpack_from("<I", efl, model + 256)[0] & 15 == 0, layer
    # GU proof records at the native spawn boundary, including the 1.1x
    # scale for sword mode. No renderer or audio engine is required.
    handle, unit, pel = [g.alloc(n) for n in (32, 416, 128)]
    g.put(pel + 80, 1)
    stub(
        load,
        lambda _, kind, *__: (
            pel if kind == 0x1889FDC else shape if kind == 0x1857810 else 0
        ),
    )
    g.put(0x188A0D4, g.alloc(128))
    g.put(0x2126F48, g.alloc(128))
    stub(0x3268D8, lambda *_: handle)
    stub(0x3288C4, lambda *_: unit)
    stub(0x328900, lambda *_: g.cpu.mem_write(unit, bytes(416)))
    stub(0x326C78, lambda *_: 0)
    # The network fixture stubs actor virtuals; restore the equipped-property query.
    g.cpu.hook_del(g.traps.pop(0x27C708))
    spawned = []
    proofs = {}

    def spawn(_, instance, *__):
        selector = g.get(g.cpu.reg_read(arm_const.UC_ARM_REG_SP))
        proof = instance + 128
        proofs[selector] = bytes(g.cpu.mem_read(proof, 200))
        spawned.append(
            (
                selector,
                g.get(proof + 4),
                *[
                    struct.unpack("<3f", g.cpu.mem_read(proof + off, 12))
                    for off in (176, 32, 48)
                ],
            )
        )
        return 1

    stub(0x3267D0, spawn)

    def frame(n):
        g.cpu.mem_write(actor + 1280, struct.pack("<f", n))
        g.run(g.hooks[0x2B8178], actor)

    def assert_swing(angles, pitch, yaw, roll):
        # Recover two columns of GU's Ry * Rx * Rz emitter basis and compare
        # them with FZ's local X/Z rotation followed by the hunter yaw.
        a, b, c = map(math.radians, angles)
        p, y, r = map(math.radians, (pitch, yaw, roll))
        x = (
            math.cos(b) * math.cos(c) + math.sin(b) * math.sin(a) * math.sin(c),
            math.cos(a) * math.sin(c),
            -math.sin(b) * math.cos(c) + math.cos(b) * math.sin(a) * math.sin(c),
        )
        z = (math.sin(b) * math.cos(a), -math.sin(a), math.cos(b) * math.cos(a))
        expected_x = (math.cos(y) * math.cos(r), math.sin(r), -math.sin(y) * math.cos(r))
        expected_z = (
            math.cos(y) * math.sin(r) * math.sin(p) + math.sin(y) * math.cos(p),
            -math.cos(r) * math.sin(p),
            -math.sin(y) * math.sin(r) * math.sin(p) + math.cos(y) * math.cos(p),
        )
        assert math.dist(x, expected_x) < 0.0003, (angles, pitch, yaw, roll)
        assert math.dist(z, expected_z) < 0.0003, (angles, pitch, yaw, roll)

    for phi in range(6):
        g.cpu.mem_write(eq + 854, struct.pack("<h", phi))
        for state, loop_state, sel in ((116, 117, 13), (155, 156, 31)):
            receive(actor, state)
            for phase in (0, 1):
                if phase:
                    receive(actor, loop_state)
                    frame(71)
                for i, n in enumerate((25, 55)):
                    spawned.clear()
                    frame(n)
                    take = [s for s in spawned if s[0] in sizes[phi, sel]]
                    assert [s[0] for s in take] == list(sizes[phi, sel]), (
                        phi,
                        state,
                        phase,
                        n,
                        take,
                    )
                    _, flags, pos, angles, scale = take[0]
                    assert flags == 0x4000001A
                    if sel == 13:
                        expected = (
                            ((220, 370, 50), (-310, 320, 50)),
                            ((240, 320, 80), (-320, 230, 120)),
                        )[phase][i]
                        pitch = ((15, 10), (5, -5))[phase][i]
                        roll = ((140, 240), (130, 250))[phase][i]
                        factor = 1.0
                    else:
                        expected = (0, 120, 20)
                        pitch = 0
                        roll = ((140, 250), (130, 240))[phase][i]
                        factor = 1.1
                    assert pos == expected, (pos, expected)
                    assert_swing(angles, pitch, 0, roll)
                    assert all(abs(v - factor) < 0.00001 for v in scale)

    root_position = (230, 46, -370)
    g.cpu.mem_write(actor + 64, struct.pack("<3f", *root_position))
    arcs = []
    for facing in (0, 45, 90):
        yaw = math.radians(facing)
        sine, cosine = math.sin(yaw), math.cos(yaw)
        g.cpu.mem_write(eq + 854, b"\0\0")
        for state, selector, hits in (
            (5, 0, ((40, 197, (0, 130, 50), 1),)),
            (6, 0, ((48, 20, (-20, 150, 0), 1),)),
            (78, 0, ((44, 315, (0, 140, 100), 1), (88, 45, (0, 140, 100), 1))),
            (85, 0, ((24, 90, (0, 100, 150), 1), (70, 6, (0, 100, 150), 1))),
            (149, 31, ((24, 267, (0, 100, 100), 1.1), (74, 262, (0, 110, 0), 1.3))),
        ):
            sync_light(state)
            g.cpu.mem_write(actor + 4076, struct.pack("<H", facing * 65536 // 360))
            layers = sizes[0, selector]
            for n, roll, (x, y, z), factor in hits:
                spawned.clear()
                g.cpu.mem_write(actor + 1276, struct.pack("<f", n))
                frame(n - 1)
                assert not any(s[0] in layers for s in spawned), (state, n, "early")

                spawned.clear()
                g.cpu.mem_write(actor + 1276, struct.pack("<f", n + 1))
                frame(n)
                take = [s for s in spawned if s[0] in layers]
                assert [s[0] for s in take] == list(layers), (state, n, take)
                _, flags, position, angles, scale = take[0]
                dx, dz = cosine * x + sine * z, cosine * z - sine * x
                expected = tuple(a + b for a, b in zip(root_position, (dx, y, dz)))
                assert flags == 0x4000001A and math.dist(position, expected) < .01
                assert_swing(angles, 0, facing, roll)
                assert all(abs(v - factor) < .00001 for v in scale)
                arcs.append((layers.start, proofs[layers.start], expected, facing, roll))

                spawned.clear()
                frame(n)
                assert not any(s[0] in layers for s in spawned), (state, n, "duplicate")
    g.cpu.mem_write(actor + 64, bytes(12))
    g.cpu.mem_write(actor + 4076, b"\0\0")
    from verify_phial_follow import swing_arcs
    from verify_phial import replay as verify_phials
    swing_arcs(root, arcs)

    verify_phials(g, root, actor, eq, receive, routes, stub, sync_light, shape)
    mesh = (
        root / "dist/switch-axe-extreme/romfs/nativeNX/effect/frontier_sa/m265.mrl"
    ).read_bytes()
    _, _, nm, nt, _, tex, mat = struct.unpack_from("<7I", mesh)
    assert (nm, nt) == (2, 2)
    for i in range(2):
        row = mat + 60 * i
        size = struct.unpack_from("<I", mesh, row + 8)[0]
        block = struct.unpack_from("<I", mesh, row + 52)[0]
        count = struct.unpack_from("<I", mesh, row + 24)[0] & 4095
        assert (
            block + size <= len(mesh)
            and b"effect\\frontier_sa\\" in mesh[tex + 76 * i : tex + 76 * (i + 1)]
        )
        slots = [
            v
            for tag, v, _ in struct.iter_unpack(
                "<III", mesh[block : block + 12 * count]
            )
            if tag & 15 == 3 and v
        ]
        assert slots == [1 + i], slots
    print(
        "GU particles: light A-A and X-X at three headings, both charged swing phases,"
        " six equipped phial values and the two-material mesh passed."
    )


def verify_peer_damage(g, actor, receive, load, stub, equip):
    import zlib
    from pathlib import Path
    from damage_target import damage_target
    from verify_style import quest_arc

    # Restore the registry's real attack constructor and use its stock w08 HDP.
    for address in (0x2B72D4, g.originals[0x2A8A88]):
        g.cpu.hook_del(g.traps.pop(address))
    arc = quest_arc("w08.arc").read_bytes()
    entries = (
        struct.unpack_from("<64s4I", arc, 12 + 80 * i)
        for i in range(struct.unpack_from("<H", arc, 6)[0])
    )
    _, _, packed, _, start = next(
        row
        for row in entries
        if row[1] == 0x4E2EF008 and row[0].rstrip(b"\0").endswith(b"pl_we08_hitdata")
    )
    hdp = zlib.decompress(arc[start : start + packed])
    bank, vt, data = [g.alloc(n) for n in (112, 76, len(hdp))]
    g.cpu.mem_write(data, hdp)
    g.put(bank, vt)
    g.put(vt + 64, 0x270D8C)
    g.put(vt + 68, 0x270D98)
    g.put(bank + 100, data)
    g.put(bank + 104, data + 16)
    g.put(actor + 12696, bank)
    root = Path(__file__).resolve().parents[1]
    raw = (
        root
        / "dist/switch-axe-extreme/romfs/nativeNX/player/hit/frontier_sa/hit_106_0.hts"
    ).read_bytes()
    shape, src, vt, getter = [g.alloc(n) for n in (112, len(raw), 76, 4)]
    g.cpu.mem_write(src, raw)
    g.put(shape, vt)
    g.put(vt + 68, getter)
    g.put(shape + 80, 1)
    g.put(shape + 100, src)
    for addr in (0x7AF3A0, 0x7AF37C):
        stub(addr, lambda n, *_: g.alloc(n))
    assert g.run(0x16A1D8, shape) == 1
    stub(getter, lambda p, i, *_: g.get(g.get(p + 104)) if i == 0 else 0)
    stub(
        load,
        lambda _, kind, path, __: (
            shape
            if kind == 0x1857810 and g.string(path).endswith(
                (r"frontier_sa\hit_106_0", r"frontier_sa\hit_106_2")
            )
            else 0
        ),
    )
    g.put(actor + 12700, shape)
    for addr in (0x887648, 0x2B76CC):
        stub(addr, lambda *_: 0)
    stub(0x16B920, lambda *_: 17)
    hit = actor + 12320
    g.run(0x1687A8, hit)
    g.cpu.mem_write(equip + 800, struct.pack("<h", 100))
    g.cpu.mem_write(actor + 5078, struct.pack("<h", 100))

    def contact(state, frame):
        receive(actor, state)
        g.cpu.mem_write(actor + 1280, struct.pack("<f", frame))
        g.run(g.hooks[0x2B8178], actor)
        return g.cpu.mem_read(hit + 108, 1)[0]

    hitstop = 16 + 56 + 37  # Native w08 HDP row 1.
    assert hdp[hitstop] == 5
    for state in (106, 107, 108, 152, 153, 154):
        assert contact(state, 10.) == 0x81, state
        for grade in (3, 4):
            g.cpu.mem_write(hit + 6, bytes([grade]))
            g.run(g.hooks[0x16DB68], 0, hit)
            assert struct.unpack("<2f", g.cpu.mem_read(actor + 10156, 8)) == (2., 0.)
    for template in (8, 1):
        g.cpu.mem_write(data + hitstop, bytes([template]))
        assert contact(106, 10.) == 0x81
        assert contact(0, 56.) == 0x83
    g.cpu.mem_write(data + hitstop, bytes([5]))
    g.cpu.mem_write(actor + 10156, bytes(8))
    print("GU peer: all six slash dodges and axe overhead use their Frontier hitstop.")

    monster, status, _, _, collision, credit = damage_target(g, g.get(actor))
    assert contact(0, 56.) == 0x83
    assert (g.get(hit + 12), g.get(hit + 132), g.half(hit + 52)) == (actor, shape, 17)
    # Supply the live bone mapping used by GU to expand the shipped HTS.
    mapping, matrices = g.alloc(256), g.alloc(512)
    g.put(actor + 1172, matrices)
    g.put(actor + 1176, mapping)
    g.cpu.mem_write(mapping, bytes([1]) * 256)
    g.cpu.mem_write(
        matrices + 176,
        struct.pack("<16f", 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 100, 90, 300, 1),
    )
    assert g.run(0x1696FC, hit) > 0
    _, radius, x, y, z = struct.unpack("<B3x4f", g.cpu.mem_read(collision + 8240, 20))
    assert radius > 0
    g.cpu.mem_write(collision + 28, struct.pack("<B3x4f", 1, 2, x, y, z))
    before = g.get(status + 880)
    g.run(0x16C0C0, collision, hit, monster)
    damage = g.half(status + 1160)
    assert damage > 0 and credit[-1] == (0, 1, damage), (credit, damage)
    g.run(0x97DDC, monster)
    assert g.get(status + 880) == before - damage
    print(f"GU peer: slot 1's axe hit reduced target HP by {damage}.")
