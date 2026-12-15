"""Run both live monster callbacks and the GU simulation-to-model path in Unicorn."""

import math
import struct
from contextlib import contextmanager

from unicorn import UC_HOOK_CODE, arm_const as arm


class MotionReplay:
    def __init__(self, game):
        self.g = game
        self.clips = []
        self.blends = []
        self.layers = []
        self.native = False
        # AFF40 and B0170 run GU's primary and paired dispatch. Capture the
        # two submissions, leaving the 726DC weight write intact.
        game.stub(0x72628, self.primary)
        game.stub(0x53A1DC, self.secondary)
        pc = game.trampolines[0xADB3C]
        game.cpu.hook_add(UC_HOOK_CODE, self.tick, begin=pc, end=pc)

    def primary(self, actor, clip, flags, *_):
        self.layers.append((actor, 0, clip, flags))
        self.clips.append((actor, clip))
        bits = self.g.cpu.reg_read(arm.UC_ARM_REG_S0)
        self.blends.append(struct.unpack("<f", struct.pack("<I", bits))[0])
        return 0

    def secondary(self, actor, layer, clip, flags):
        self.layers.append((actor, layer, clip, flags))
        return 1

    def tick(self, cpu, *_):
        if self.native:
            return
        # The fast path omits other GU systems, but runs the registered
        # pre-terrain virtual after clearing the same per-tick flags as A5198.
        actor = cpu.reg_read(arm.UC_ARM_REG_R0)
        status = self.g.get(actor + 5160)
        for offset in (1321, 1468, 2328, 23765):
            cpu.mem_write(status + offset, bytes(1))
        cpu.reg_write(arm.UC_ARM_REG_PC, self.g.get(self.g.get(actor) + 680))

    @contextmanager
    def native_frames(self):
        # Keep GU ADB3C, A5198, A59FC, +680, A6298, BDF1C, BF340, A8138
        # and the actual model matrix writes. Omit unrelated scene/AI/contacts.
        g = self.g
        old = g.get(0x18570D0)
        g.put(0x18570D0, g.alloc(128))
        stubs = set(g.traps)
        for pc in (
            0xA4CC0, 0xA4D50, 0xC0320, 0xC9A2C, 0xC177C, 0x817E8, 0xC8DDC, 0xA5524,
            0xA5694, 0xBEF94, 0xC3144, 0xBADAC, 0xBBF98, 0x7FDA8, 0x7F0CC, 0xA50B4,
            0xA5900, 0x82538, 0xC46C8, 0xBC89C, 0x825FC, 0xA71AC, 0xA66D4,
        ):
            if pc not in stubs:
                g.stub(pc, lambda *_: 0)
        g.stub(0x7E0CC, lambda *_: 1)
        g.stub(0x4971C, lambda *_: 1)
        self.probes = []

        # GU 71A40 -> CA128 converts the status heading to model rotation.
        def trig(fn):
            def compute(*_):
                bits = g.cpu.reg_read(arm.UC_ARM_REG_S0)
                x, = struct.unpack("<f", struct.pack("<I", bits))
                g.cpu.reg_write(arm.UC_ARM_REG_S0, struct.unpack("<I", struct.pack("<f", fn(x)))[0])
            return compute

        g.stub(0x13EFDE8, trig(math.sin))
        g.stub(0x13EFDF4, trig(math.cos))

        def floor(*_):
            self.probes.append(self.floor)
            if self.floor is None:
                return 0
            out = g.get(g.cpu.reg_read(arm.UC_ARM_REG_SP))
            g.cpu.mem_write(out, struct.pack("<f", self.floor))
            return 1

        g.stub(0x49BA8, floor)
        self.native = True
        try:
            yield
        finally:
            self.native = False
            g.put(0x18570D0, old)
            for pc in set(g.traps) - stubs:
                g.cpu.hook_del(g.traps.pop(pc))

    def verify_height(self, actor, clip, origin):
        g = self.g
        status = g.get(actor + 5160)
        slot = g.get(actor) + 680
        callback = g.get(slot)
        assert callback != 0x6C028
        assert self.clips[-1] == (actor, clip) and self.blends[-1] == 0
        g.cpu.mem_write(actor + 28, struct.pack("<f", 4.))
        g.cpu.mem_write(actor + 1204, struct.pack("<HB", clip, 0))
        g.cpu.mem_write(actor + 1280, struct.pack("<f", 4.0))
        assert struct.unpack("<3f", g.cpu.mem_read(status, 12)) == origin
        with self.native_frames():
            # Control: restore only the retail no-op and prove the model does
            # move to the floor on the very next frame, before our post-tick.
            self.floor = 260.0
            g.put(slot, 0x6C028)
            g.stub(0xBE010, lambda *_: 0)  # secondary slope probes need a live stage
            try:
                g.run(0xADB3C, actor)
                assert self.probes and struct.unpack("<f", g.cpu.mem_read(actor + 228, 4))[0] == 260.0
            finally:
                g.put(slot, callback)
                g.cpu.hook_del(g.traps.pop(0xBE010))
            g.cpu.mem_write(status + 64, struct.pack("<3f", *origin))
            for self.floor, cached in ((260.0, 0.0), (None, 0.0), (None, -720.0)):
                self.probes.clear()
                g.cpu.mem_write(status + 1460, struct.pack("<f", cached))
                g.run(0xADB3C, actor)
                assert not self.probes
                assert g.cpu.mem_read(status + 800, 12) == bytes(12)
                for base in (status + 64, actor + 64, actor + 224):
                    xyz = struct.unpack("<3f", g.cpu.mem_read(base, 12))
                    assert xyz == origin, (clip, hex(base), xyz, origin)
                yaw = (49014 if clip == 573 else 32258) * math.tau / 65536
                forward = struct.unpack("<3f", g.cpu.mem_read(actor + 208, 12))
                assert math.dist(forward, (math.sin(yaw), 0., math.cos(yaw))) < .001, (clip, forward)
                assert self.clips[-1] == (actor, clip)
        g.cpu.mem_write(actor + 1204, struct.pack("<HB", 0, 4))
        g.cpu.mem_write(actor + 28, bytes(4))

    def verify_dives(self, body, rear, query, resumes, check_beam):
        """Recorded 771E60/8A1604 calls, including the timer-only ticks."""
        g = self.g
        actors = (body, rear)
        roots = (
            (8921, -14539, 1773, 49014), (-1474, -14250, 11693, 31175),
            (-9810, -14100, 4360, 18933), (5224, -17332, -3455, 60111),
            (-3321, -17949, 10261, 32258),
        )

        def root(actor):
            status = g.get(actor + 5160)
            return (*struct.unpack("<3f", g.cpu.mem_read(status + 64, 12)), g.get(status + 84))

        def step(clip=None, *, ticks=1, blend=0):
            before = len(self.clips)
            for _ in range(ticks):
                for actor in actors:
                    g.run(0xADB3C, actor)
            expected = [] if clip is None else [(body, clip), (rear, clip + 100)]
            assert self.clips[before:] == expected, (slot, expected, self.clips[before:])
            if expected:
                assert self.blends[before:] == [blend, blend], (slot, self.blends[before:])
                for actor, motion in expected:
                    g.cpu.mem_write(actor + 1204, struct.pack("<HB", motion, 4))
                    g.cpu.mem_write(actor + 1280, bytes(4))

        def delay(frames, clip):
            if frames:
                step(ticks=frames // 4 - 1)
            step(clip)

        plans = [
            (65 + 5 * i + n, src, pre, wait, [n])
            for i, (src, pre, lunges, beams) in enumerate(
                ((2, 563, 540, 660), (0, None, 420, 540), (1, 579, 480, 600))
            )
            for n, wait in enumerate((lunges, lunges, lunges, beams, beams))
        ] + [
            (80, 2, 563, 660, [3, 4]), (81, 2, 563, 660, [3, 0]),
            (82, 1, 579, 600, [3, 0]), (83, 2, 563, 540, [1, 2]),
            (84, 2, 563, 660, [3, 4, 2]), (85, 2, 563, 660, [4, 3, 2]),
        ]
        for slot, stance, prelude, wait, poses in plans:
            for actor in actors:
                assert g.run(0x76154, actor, 7, slot, 0, 0) == 1
                g.cpu.mem_write(actor + 1206, bytes([4]))
            resumes.clear()
            step(prelude, blend=20)
            assert g.run(query, body, 0) == stance
            step(ticks=wait // 4)
            for index, pose in enumerate(poses):
                beam = pose >= 3
                attack = 576 if beam else 573
                if index == 1:
                    step()  # first submerge end arms inter-attack timer
                    delay(120 if slot == 83 else 0, attack)
                else:
                    step(attack)
                assert root(body) == roots[pose], (slot, index, root(body))
                assert root(rear) == (0, 0, 0, 0)
                if slot == 80:
                    check_beam(pose == 4)
                    g.cpu.mem_write(body + 1206, bytes([4]))
                submerge = 577 if beam else 574
                if len(poses) > 1 and index == 0:
                    step(submerge)
                else:
                    step()
                    if len(poses) == 1:
                        delay(480 if beam else 420, submerge)
                    elif index + 1 < len(poses):
                        delay(0, submerge)
                    else:
                        delay(660 if beam else 540, submerge)
            step(575)
            assert root(body) == root(rear) == (0, 0, 0, 0)
            assert g.run(query, body, 0) == 0 and not resumes
            step(ticks=2)
            assert resumes == [body, rear], (slot, resumes)

    def verify_recoveries(self, body, rear, query, resumes):
        g = self.g

        def enter(actor, group, slot, part=0):
            assert g.run(0x76154, actor, group, slot, 0, 0) == 1
            g.cpu.mem_write(g.get(actor + 5160) + 23755, bytes([part << 3]))
            g.cpu.mem_write(actor + 1204, bytes(3))
            g.cpu.mem_write(actor + 1280, bytes(4))

        def tick(actor, clip=None, blend=20, ticks=1):
            before = len(self.clips)
            for _ in range(ticks):
                g.run(0xADB3C, actor)
            if clip is None:
                assert len(self.clips) == before, self.clips[before:]
            else:
                assert self.clips[before:] == [(actor, clip)], (clip, self.clips[before:])
                assert self.blends[before:] == [blend]
                g.cpu.mem_write(actor + 1204, struct.pack("<HB", clip, 4))

        for slot, clips, destination in (
            (0, (2, 3, 61), 1), (1, (22, 62), 2), (2, (42, 63), 0),
            (3, (2, 3, 64), 2), (4, (22, 65), 0), (5, (42, 66), 1),
        ):
            for actor in (body, rear):
                enter(actor, 2, slot)
            for index, clip in enumerate(clips):
                tick(body, clip, 0 if index else 20)
                tick(rear, clip + 100)
                assert g.run(query, body, 0) == (destination if clip >= 61 else slot % 3)

        for slot in (20, 24):
            enter(body, 7, slot)
            resumes.clear()
            tick(body, 533)
            tick(body)
            tick(body, 535, 8)
            assert not resumes
            tick(body, ticks=2)
            assert resumes == [body]
        # Weights measured at 4U 948800 for targets to both sides and in
        # between. GU's continuous bearing can differ by one angle unit.
        status = g.get(body + 5160)
        g.cpu.mem_write(status + 564, bytes(1))
        for slot, first, second, x, z, expected in (
            (21, 534, 537, 1000, 2000, .25053), (23, 534, 537, 3000, 4000, .90635),
            (25, 534, 537, 3000, 0, 0), (26, 534, 537, -2000, 3000, .41485),
            (40, 553, 554, 1000, 2000, .49188), (44, 553, 554, 0, 0, 1),
            (87, 542, 547, 3000, 4000, .89052),
        ):
            enter(body, 7, slot)
            self.layers.clear()
            resumes.clear()
            g.cpu.mem_write(status + 464, struct.pack("<3f", x, 0., z))
            tick(body, first)
            assert self.layers == [(body, 0, first, 17), (body, 1, second, 17)]
            weight, = struct.unpack("<f", g.cpu.mem_read(body + 1592, 4))
            assert abs(weight - expected) < .0002, (slot, weight, expected)
            tick(body, ticks=2)
            assert resumes == [body]
        # On a model without the second layer the primary remains usable.
        g.put(body + 1188, 1)
        self.layers.clear()
        enter(body, 7, 87)
        tick(body, 542)
        assert self.layers == [(body, 0, 542, 0)]
        g.put(body + 1188, 2)
        g.cpu.mem_write(status + 564, bytes([255]))
        for slot, last in ((1, 615), (2, 617)):
            enter(rear, 7, slot)
            tick(rear, 614)
            tick(rear, ticks=90)
            tick(rear, last, 0)

        for stance in (0, 1, 2):
            enter(body, 1, stance)
            tick(body, 1 + 20 * stance)
            for actor, base in ((body, 769 + stance * 20), (rear, 869 + stance * 20)):
                for slot, part in ((7, 1), (114, 0), (180, 0), (210, 0), (7, 0), (20, 0), (148, 1)):
                    enter(actor, 10, slot, part)
                    resumes.clear()
                    down = slot in (20, 148) or (stance == 0 and slot in (7, 180, 210) and part == 0)
                    if down:
                        tick(actor, base + 1, 50)
                        # Finishing the fall and changing the damage part must not
                        # bypass or reselect the recovery captured on entry.
                        g.cpu.mem_write(g.get(actor + 5160) + 23755, bytes([8]))
                        tick(actor, ticks=(330 if stance == 2 else 315) - 1)
                        tick(actor, base + 2, 50)
                    else:
                        tick(actor, base + (3 if stance == 0 and slot == 114 else 0), 50)
                    assert not resumes
                    tick(actor, ticks=2)
                    assert resumes == [actor]

    def verify_waits(self, body, rear, query_rear, resumes):
        g = self.g

        def enter(actor, group, slot, live):
            assert g.run(0x76154, actor, group, slot, 0, 0) == 1
            g.cpu.mem_write(actor + 1204, struct.pack("<HB", live, 0))
            g.run(0xADB3C, actor)

        # 920058 preserves the current sample across repeated idle polls,
        # the first stance-change clip and the wait for a stage break.
        before = len(self.clips)
        for i in range(3):
            resumes.clear()
            enter(rear, 1, 6 + i, 101 + i * 20)
            for _ in range(14):
                g.run(0xADB3C, rear)
            assert not resumes
            g.run(0xADB3C, rear)
            assert resumes == [rear]
        enter(body, 7, 60, 1)
        enter(body, 2, 0, 2)
        enter(rear, 2, 0, 102)
        assert len(self.clips) == before
        for actor in (body, rear):
            g.cpu.mem_write(actor + 1206, bytes([4]))
            g.run(0xADB3C, actor)
        assert self.clips[before:] == [(body, 3), (rear, 103)]

        # A missing ACK must not start a solo dive. Neither actor should
        # abandon the wait just because the current idle reached its end.
        for actor, slot in ((body, 66), (rear, 52)):
            resumes.clear()
            enter(actor, 1, slot, 41 if actor == body else 141)
            g.cpu.mem_write(actor + 1206, bytes([4]))
            before = len(self.clips)
            for _ in range(449):
                g.run(0xADB3C, actor)
            assert not resumes
            g.run(0xADB3C, actor)
            assert resumes == [actor] and len(self.clips) == before
            assert g.cpu.mem_read(actor + 29664, 2) == bytes([1, slot])
            assert g.run(query_rear, rear, 1) == 0

        # The rear confirms 7:65, then a hit takes the front out of the
        # handshake. The pending rear must drop the motion without playing 663.
        enter(body, 1, 66, 41)
        enter(rear, 1, 52, 141)
        assert g.cpu.mem_read(rear + 29664, 2) == bytes([7, 65])
        resumes.clear()
        enter(body, 10, 7, 41)
        before = len(self.clips)
        g.run(0xADB3C, rear)
        assert len(self.clips) == before and resumes == [rear]

    def verify_idle_wrap(self, body, rear):
        """An idle end is a pulse. Missing it by one tick used to cost a whole loop."""
        g = self.g
        actors = (body, rear)
        for slot, start, expect, order in (
            (70, (216, 220), 106, actors), (70, (220, 216), 265, actors),
            (70, (0, 340), 160, actors), (74, (96, 100), 136, actors[::-1]),
        ):
            for actor, wait in ((body, slot + 4), (rear, 50)):
                assert g.run(0x76154, actor, 1, wait, 0, 0) == 1
                g.run(0xADB3C, actor)
            g.run(0xADB3C, body)
            for i, actor in enumerate(actors):
                assert g.cpu.mem_read(actor + 29664, 2) == bytes((7, slot))
                # LMT 1/101 have samples 0..640 and loop back to zero.
                g.put(actor + 1188, 1)
                g.cpu.mem_write(actor + 28, struct.pack("<f", 4.))
                g.put(actor + 1204, 1 + 100 * i)
                g.put(actor + 1208, 0)
                g.put(actor + 1212, 0)
                g.cpu.mem_write(actor + 1276, struct.pack("<5f", start[i], start[i], 640., 0., 1.))
            for actor in order:
                g.run(0xADB3C, actor)
            launch = {}
            for t in range(1, expect + 2):
                for actor in order:
                    if actor in launch:
                        continue
                    g.run(0x951A80, actor)  # actual GU loop and end-flag update
                    before = len(self.clips)
                    g.run(0xADB3C, actor)
                    if len(self.clips) != before:
                        clip = (573 if slot == 70 else 576) + 100 * (actor == rear)
                        assert self.clips[before:] == [(actor, clip)]
                        launch[actor] = t
            assert launch == {body: expect, rear: expect + int(order[0] == rear)}, (slot, start, launch)
            # Interrupt once the two independently clocked actors are in the air.
            for actor in actors:
                g.put(actor + 1188, 2)
                g.cpu.mem_write(actor + 28, bytes(4))
                g.cpu.mem_write(actor + 1276, bytes(20))
            assert g.run(0x76154, body, 10, 7, 0, 0) == 1
            g.run(0xADB3C, body)
            g.run(0xADB3C, rear)
            assert self.clips[-1] == (rear, 101) and self.blends[-1] == 0
            assert g.cpu.mem_read(g.get(body + 5160) + 64, 12) == bytes(12)
