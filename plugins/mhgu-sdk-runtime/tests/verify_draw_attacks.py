"""Replay Extreme draw hits through GU's real affinity and KO calculation."""

import itertools
import struct
import zlib

from unicorn import UC_HOOK_CODE, arm_const as arm

from verify_weapon_arts import Scene, float_bits
from verify_style import CHANGE_ACTION, DB_DRAW_ROUTE, SA_DRAW_ROUTE, SNS_DRAW_ROUTE, quest_entries


class DrawScene(Scene):
    def __init__(self, weapon, name, vtable):
        super().__init__(weapon, name, vtable)
        g, actor = self.g, self.actor
        self.skills = set()
        self.hits = []
        self.walking = False

        def change(_, group, slot, flags):
            self.action(group, slot)
            # The registry's lifecycle test runs 2AB670 itself to verify this flag.
            pose = g.cpu.mem_read(actor + 10057, 1)[0] & ~14
            g.cpu.mem_write(actor + 10057, bytes([pose | (8 if flags & 0x80 else 0)]))

        def accept_command(*_):
            table = g.get(actor + 9384)
            command = g.get(g.get(g.get(table + 20)) + 8) + 100
            group, slot, flags = struct.unpack("<3H", g.cpu.mem_read(command, 6))
            if group == 0 or group & 0x8000:
                return 0
            change(actor, group, slot, flags)
            return 1

        self.stub(g.originals[CHANGE_ACTION], change)
        self.stub(0x2E9D54, accept_command)
        for addr in (0x2A2444, 0x2A2560):
            g.cpu.hook_del(g.traps.pop(addr))
        self.stub(0x27E608, lambda *_: int(self.walking))
        self.stub(0x27B918, lambda *_: 1)
        self.stub(0x2864C4, lambda _, skill, *rest: int(skill in self.skills))

        hdp = next(zlib.decompress(data) for name, kind, data in quest_entries(f"w{weapon:02}.arc")
                   if kind == 0x4E2EF008 and name.endswith(f"pl_we{weapon:02}_hitdata".encode()))
        raw, bank, vtable, shape = (g.alloc(size) for size in (len(hdp), 112, 72, 112))
        g.cpu.mem_write(raw, hdp)
        g.put(bank, vtable)
        g.put(vtable + 64, 0x270D8C)
        g.put(vtable + 68, 0x270D98)
        g.put(bank + 100, raw)
        g.put(bank + 104, raw + 16)
        g.put(actor + 12696, bank)
        g.put(actor + 12700, shape)
        g.put(actor + 5078, 100)
        g.put(actor + 5104, 4)
        g.cpu.mem_write(actor + 1206, b"\0")
        self.stub(0x13EFDC4, lambda dest, size, *_: g.cpu.mem_write(dest, bytes(size)))
        for addr in (0x887648, 0x887660, 0x2AD288):
            self.stub(addr, lambda *_: 0)
        for offset in (12320, 12504):
            g.run(0x1687A8, actor + offset)
        serials = itertools.count(1)
        self.stub(0x16B920, lambda *_: next(serials))
        # Provide an inert shape group for the live hit builder.
        manager, manager_vt, load, shape_vt, getter, group = (
            g.alloc(size) for size in (32, 64, 4, 72, 4, 16)
        )
        g.put(0x2126A64, manager)
        g.put(manager, manager_vt)
        g.put(manager_vt + 48, load)
        g.put(shape, shape_vt)
        g.put(shape_vt + 68, getter)
        g.put(group + 4, 3)
        g.put(group + 8, g.alloc(12))
        g.put(shape + 80, 1)
        self.stub(getter, lambda *_: group)
        self.stub(load, lambda _, kind, *__: shape if kind == 0x1857810 else 0)
        g.cpu.hook_add(UC_HOOK_CODE, self.capture, begin=0x2B76CC, end=0x2B76CC)

    def capture(self, cpu, *_):
        self.hits.append(cpu.reg_read(arm.UC_ARM_REG_R1))

    def change(self, group, slot, flags=0):
        self.g.run(self.g.hooks[CHANGE_ACTION], self.actor, group, slot, flags)

    def active(self):
        return self.g.half(self.actor + 9482)

    def marked_draw(self):
        return self.g.run(0x2A263C, self.actor) == 1

    def idle(self, drawn):
        self.change(1, 0)
        self.g.cpu.mem_write(self.actor + 10057, bytes([int(drawn)]))
        self.g.cpu.mem_write(self.actor + 1206, b"\0")

    def draw(self, route, kind):
        g = self.g
        ptr = g.run(g.hooks[route], self.actor, kind)
        self.change(*struct.unpack("<3H", g.cpu.mem_read(ptr, 6)))

    def frame(self, frame):
        g, actor = self.g, self.actor
        g.put(actor + 1280, float_bits(frame))
        g.put(actor + 1276, float_bits(frame + 2))
        self.hits.clear()
        self.tick()
        return [(g.half(hit + 144), g.cpu.mem_read(hit + 86, 1)[0]) for hit in self.hits]


def ground_draws():
    cases = (
        # Weapon, style, name, hunter vtable, draw selector and kind, state, frames, KO and hits.
        # Clip 1437 starts at 8, already inside SDT 179 (shield, 4..18).
        # SDT 22 (blade) starts later, at frame 28.
        (1, "sword-shield", 0x174A354, SNS_DRAW_ROUTE, 0, 9, (0, 80, 8, 27, 28), 30, 1, [5]),
        (8, "switch-axe", 0x174D838, SA_DRAW_ROUTE, 0, 10, (0, 80, 38, 40), 30, 1, []),
        # The light-sword draw is selected by the controller after unlock.
        (8, "switch-axe", 0x174D838, None, 0x8004, 4, (0, 46, 38), 30, 1, []),
        (9, "gunlance", 0x174E110, 0x11A9D08, 0, 20, (0, 85, 42), 30, 1, []),
        (9, "gunlance", 0x174E110, 0x11A9D08, 3, 29, (0, 90, 40), 30, 1, []),
        (11, "dual-blades", 0x174F2B4, DB_DRAW_ROUTE, 0, 16, (0, 86, 28, 36), 8, 2, []),
        # GU's sheathed-run slot 73 becomes the Frontier dash slash.
        (11, "dual-blades", 0x174F2B4, None, 73, 82, (4,), 8, 1, []),
    )
    # Source SDT ticks by state, including the paired shield/blade opener.
    ticks = {(1, 9): (0, 2), (8, 10): (3,), (8, 4): (1,), (9, 20): (2,), (9, 29): (2,),
             (11, 16): (1, 1), (11, 82): (2,)}
    for weapon, name, vt, route, kind, state, frames, ko, hits, shield_stuns in cases:
        s = DrawScene(weapon, name, vt)
        for drawn, skills in ((False, {91}), (False, {92}), (False, {91, 92}), (True, {91, 92})):
            s.skills = skills
            s.idle(drawn)
            if drawn:
                s.change(16, 0x8000 + state)
            elif route is None:
                s.change(16, kind)
            else:
                if (weapon, state) == (9, 29):
                    s.g.put(s.actor + 5108, 0x120)
                s.draw(route, kind)
                s.g.put(s.actor + 5108, 0)
            assert s.active() == 0x8000 + state, (name, hex(s.active()))
            contacts = []
            hitstop = []
            for frame in frames:
                sampled = s.frame(frame)
                if weapon == 1:
                    assert len(sampled) == int(frame in (8, 28)), (name, frame, sampled)
                contacts.extend(sampled)
                hitstop.extend(s.g.cpu.mem_read(hit + 108, 1)[0] for hit in s.hits)
            affinity = 100 if 91 in skills and not drawn else 0
            stun = ko if 92 in skills and not drawn else 0
            # Shield rows use weapon affinity and retain their own KO amount.
            expected = [(affinity, value) for value in shield_stuns] + [(affinity, stun)] * hits
            assert contacts == expected, (name, drawn, skills, contacts, expected)
            assert tuple(value & 127 for value in hitstop) == ticks[weapon, state], (name, state, hitstop)


def dual_blade_openings():
    scene = DrawScene(11, "dual-blades", 0x174F2B4)
    g, actor = scene.g, scene.actor
    g.cpu.mem_write(actor + 5078, struct.pack("<3h", 100, 100, 100))
    rows = []
    def start(_, layer, request, flags):
        blend = g.cpu.reg_read(arm.UC_ARM_REG_S0)
        start = g.cpu.reg_read(arm.UC_ARM_REG_S1)
        rows.append((request & 65535, blend, start))
        g.put(actor + 1204, (request & 65535) | 0x01020000)
        g.put(actor + 1212, 4)
        g.cpu.mem_write(actor + 1264, struct.pack("<8I", blend, blend, float_bits(1),
                                                  start, start, float_bits(160), 0, float_bits(1)))
        return 1
    scene.stub(0x53A06C, start)
    # These are w06 action-table openings, in GU 60 Hz frame units.
    for mode, button, state, clip, blend in (
        (0, 0, 0, 1401, 4), (0, 1, 4, 1411, 6),
        (1, 0, 0, 1401, 4), (1, 1, 8, 1411, 6),
        (2, 0, 0, 1401, 4), (2, 1, 8, 1411, 6),
        (3, 0, 0, 1401, 4), (3, 1, 72, 1444, 4),
    ):
        g.put(scene.inputs + 16, 0)
        if mode == 3 and button:
            scene.activate_demon(0)
        scene.activate_demon(mode)
        scene.idle(True)
        if mode == 3:
            # Earn exactly 40 flame points before testing suspension.
            g.put(actor + 28, float_bits(80))
            scene.tick()
            before = scene.flame()
            assert before == 40, before
            g.run(scene.suspend, actor)
            assert scene.demon_phase() == mode and scene.flame() == before
        g.put(scene.inputs + 16, 1 << button)
        g.put(actor + 28, float_bits(2))
        rows.clear()
        scene.tick()
        assert scene.active() == 0x8000 + state
        assert rows == [(clip, float_bits(blend), 0)], rows
        for remaining in range(blend - 2, -1, -2):
            g.run(g.hooks[0x951A80], actor)
            assert g.get(actor + 1268) == float_bits(remaining)
            assert g.get(actor + 1276) == float_bits(0 if remaining else 2)
    print("Dual Blades: stationary X/A enter their clip directly in all four modes; first pose and release clock passed")


def gunlance_draw_chord():
    s = DrawScene(9, "gunlance", 0x174E110)
    g, actor = s.g, s.actor
    s.skills = {91, 92}
    for group, slot in ((1, 0), (2, 1)):
        s.idle(False)
        s.change(group, slot)
        if group == 1:
            g.cpu.mem_write(actor + 5108, struct.pack("<H2xH", 0x120, 0x120))
        else:
            g.put(actor + 5116, 0x120)
            g.put(actor + 5124, 0x120)
        assert not s.frame(0)
        assert s.active() == 0x801D and s.marked_draw()
        g.cpu.mem_write(actor + 5108, bytes(20))
        g.cpu.mem_write(actor + 1206, b"\x04")
        assert s.frame(90) == [(100, 30)]


def gunlance_blade_element():
    s = DrawScene(9, "gunlance", 0x174E110)
    g, actor = s.g, s.actor
    properties = g.get(actor + 5060) + 800
    for element, strength, mask in ((0, 0, 0), (3, 24, 0x40)):
        g.cpu.mem_write(properties + 34, struct.pack("<h", element))
        g.cpu.mem_write(properties + 4, struct.pack("<h", strength))
        s.idle(True)
        s.change(16, 0x8000)
        s.frame(0)
        hit, = s.hits
        assert (g.get(hit + 72), g.half(hit + 80)) == (mask, strength)
    g.cpu.mem_write(properties + 56, struct.pack("<h", 3))
    s.change(16, 0x801C)
    s.frame(0)
    for _ in range(2):
        s.frame(100)
        g.cpu.mem_write(actor + 1206, b"\x04")
        s.frame(147)
        g.cpu.mem_write(actor + 1206, b"\0")
    s.change(16, 0x8000)
    s.frame(0)
    assert s.hits == [actor + 12320, actor + 12504], s.hits
    assert [(g.half(hit + 56), g.get(hit + 72), g.half(hit + 80)) for hit in s.hits] == [
        (33, 0x40, 24), (5, 0x40, 14),
    ]
    # Dragon Breath adds GU's red heat modifier to both contacts only for
    # the lock. The elemental blade remains active after the tier expires.
    s.action(16, 77)
    g.cpu.mem_write(actor + 5, b"\1")
    g.put(actor + 13156, 300)
    g.put(actor + 5328, float_bits(204))
    g.put(actor + 5332, float_bits(1))
    g.run(g.hooks[0x11AF240], actor, 0)
    for elapsed, powers in ((1, (39, 6)), (1799, (33, 5))):
        g.put(actor + 28, float_bits(elapsed))
        s.action(16, 0x8000)
        s.frame(0)
        assert s.hits == [actor + 12320, actor + 12504]
        assert tuple(g.half(hit + 56) for hit in s.hits) == powers
        assert [g.half(hit + 80) for hit in s.hits] == [24, 14]
    print("Gunlance: thrust, ignition hit, Dragon Breath red heat and expiry passed")


def gunlance_deflection():
    vtable = 0x174E110
    s = DrawScene(9, "gunlance", vtable)
    g, actor = s.g, s.actor
    for offset in (440, 520):
        s.stub(g.get(vtable + offset), lambda *_: 0)
    s.stub(g.get(vtable + 508), lambda *_: 4)
    s.stub(0xDF814, lambda *_: g.get(actor + 5060))
    s.stub(0xDD4C4, lambda *_: 0)
    s.stub(g.originals[0x178030], lambda *_: 0)
    target, part, factor = (g.alloc(size) for size in (16, 16, 4))
    g.put(factor, float_bits(0.1))

    for state, queued_shell, expected in ((0, False, 7), (6, False, 7),
                                          (6, True, 1), (29, False, 29)):
        s.idle(True)
        s.change(16, 0x8000 + state)
        s.frame(0)
        if state == 29:
            g.cpu.mem_write(actor + 1206, b"\x04")
            s.frame(90)
            g.cpu.mem_write(actor + 1206, b"\0")
        hit, = s.hits
        if queued_shell:
            g.cpu.mem_write(actor + 11140, b"\x05")
            g.run(0x2AD4F4, actor, 5)
            g.put(s.inputs + 16, 1 << 2)
            s.frame(24)
            g.put(s.inputs + 16, 0)
            assert s.active() == 0x8000 + state
        g.run(g.hooks[0x178030], 0, hit, target, part, part, actor, factor, factor)
        s.frame(42 if state == 29 else 36)
        assert s.active() == 0x8000 + expected, (state, queued_shell, hex(s.active()))
    print("Gunlance: real blade submissions recoil on hard hits, with sweep and queued-shell exemptions")


def aerial_hitstop():
    s = DrawScene(11, "dual-blades", 0x174F2B4)
    s.idle(True)
    s.change(16, 0x8000 + 78)
    s.frame(0)
    for frame, hand in ((24, 12320), (30, 12504), (38, 12320), (46, 12504), (54, 12320)):
        s.frame(frame)
        assert s.hits == [s.actor + hand], (frame, s.hits)
        hit = s.hits[0]
        # SDT rows 242/243 both carry two ticks. Native HDP 61/62 differ.
        assert s.g.cpu.mem_read(hit + 108, 1) == b"\x82"
        for grade in (3, 4):
            s.g.cpu.mem_write(hit + 6, bytes([grade]))
            s.g.run(s.g.hooks[0x16DB68], 0, hit)
            assert struct.unpack("<2f", s.g.cpu.mem_read(s.actor + 10156, 8)) == (4., 0.)
        s.g.cpu.mem_write(s.actor + 10156, bytes(8))


def axe_charge():
    s = DrawScene(8, "switch-axe", 0x174D838)
    g = s.g
    s.skills = {91, 92}
    g.put(s.actor + 28, float_bits(2))
    for drawn, walking, alternate, release, impact in (
        (False, False, False, 121, 56),
        (False, False, False, 116, 24),
        (False, True, False, 122, 24),
        (False, False, True, 125, 14),
        (True, False, False, 116, 24),
    ):
        s.walking = False
        s.idle(drawn)
        s.change(16, 0x8000 + 111)
        g.put(s.inputs, (1 << 27) if release != 121 else 0)
        s.frame(0)
        assert s.marked_draw() != drawn
        if release == 121:
            for frame in (20, 40):
                s.frame(frame)
        else:
            s.walking = walking
            s.frame(40 if walking else 56)
            assert s.active() == 0x8000 + (113 if walking else 112)
            assert s.marked_draw() != drawn
            if walking:
                for frame, moving in ((42, False), (44, True)):
                    s.walking = moving
                    s.frame(frame)
                    assert s.active() == 0x8000 + (113 if moving else 112)
                    assert s.marked_draw() != drawn
            for frame in range(62, 128, 2):
                s.frame(frame)
            g.put(s.inputs, (1 << 27) if alternate else 0)
            g.put(s.inputs + 16, (1 << 2) if alternate else 0)
            s.frame(128)
            g.put(s.inputs, 0)
            g.put(s.inputs + 16, 0)
        assert s.active() == 0x8000 + release, (release, hex(s.active()))
        assert s.marked_draw() != drawn
        assert s.frame(impact) == ([(0, 0)] if drawn else [(100, 30)]), release
        s.change(16, 0x8000 + 10)
        assert not s.marked_draw()
        contacts = [hit for frame in (0, 80, 38, 40) for hit in s.frame(frame)]
        assert contacts == [(0, 0)], (release, contacts)


if __name__ == "__main__":
    ground_draws()
    gunlance_draw_chord()
    gunlance_blade_element()
    gunlance_deflection()
    dual_blade_openings()
    aerial_hitstop()
    axe_charge()
    print("GU draw skills: blade affinity, conditional KO and Switch Axe charge releases passed")
