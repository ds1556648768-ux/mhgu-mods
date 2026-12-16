"""Drive the two GU monster packet formats in a packaged ARM replay."""

import struct
from contextlib import contextmanager

from unicorn import arm_const as arm


def cross_part_threshold(game, actor, part):
    """Run GU's capped increment, durability reset and DTP checks in 97DDC order."""
    before = game.run(0x9D428, actor, part)
    game.run(0x99D64, actor, part, 1)
    game.run(0x99DB8, actor, part, 1)
    game.run(0x99F98, actor, part)
    assert game.run(0x9D428, actor, part) == min(before + 1, 14)


def advance_ailment(game, actor, frames):
    """Run C8DDC's native countdown between controlled motion samples."""
    timer = game.get(actor + 5160) + 24076
    delta = game.get(actor + 28)
    try:
        game.put(actor + 28, 0x3F800000)
        for _ in range(frames):
            game.cpu.reg_write(arm.UC_ARM_REG_S0, 0x3F800000)
            game.run(0x72128, actor, timer)
        return struct.unpack("<f", game.cpu.mem_read(timer, 4))[0]
    finally:
        game.put(actor + 28, delta)


def verify_stun_clock(game, actor, tick, clips, duration, sequence):
    """Start on the fall and finish on the first frame of the rise."""
    status = game.get(actor + 5160)
    fall, prone, rise = sequence
    prior = game.cpu.mem_read(status + 23936, 1)[0]
    # The native update can run before the first local animation tick.
    assert advance_ailment(game, actor, 3) == duration - 3
    tick()
    assert clips[-1] == fall and game.half(status + 24072) & 16
    assert advance_ailment(game, actor, 17) == duration - 20
    tick(True)
    assert clips[-1] == prone
    # The fall must not shorten the prone loop on either peer.
    remaining = advance_ailment(game, actor, duration - 1)
    tick()
    assert (remaining, clips[-1]) == (1, prone), (remaining, clips[-1])
    assert advance_ailment(game, actor, 1) == 0
    tick()
    assert clips[-1] == rise and not game.half(status + 24072) & 16
    assert game.cpu.mem_read(status + 23936, 1)[0] == min(prior + 1, 30)


class MonsterLink:
    def __init__(self, game, actor, *, native_pose=False):
        self.g, self.actor = game, actor
        self.status = game.get(actor + 5160)
        self.native_pose = native_pose
        self.controller = 1
        self.saved = {}
        self.sent = []
        self.actions = []
        self.notices = []

    def __enter__(self):
        g = self.g
        for addr, n in ((self.actor + 29728, 1), (self.actor + 29732, 1),
                        (self.status + 424, 1), (self.status + 438, 2)):
            self.saved[addr] = bytes(g.cpu.mem_read(addr, n))
        g.cpu.mem_write(self.actor + 29732, bytes([self.controller]))
        g.cpu.mem_write(self.status + 424, bytes([self.saved[self.status + 424][0] | 8]))
        assert g.half(self.status + 438) != 65535
        # The surrounding test enters the decoded action via its own tick helper.
        assert 0xCC154 not in g.trampolines and 0xCC154 not in g.traps
        if not self.native_pose:
            # Distinguish native dispatch from rejection by a checked codec.
            g.stub(0xCC154, lambda *_: 1)
        return self

    def __exit__(self, *_):
        if not self.native_pose:
            self.g.cpu.hook_del(self.g.traps.pop(0xCC154))
        for addr, value in self.saved.items():
            self.g.cpu.mem_write(addr, value)

    def owned(self, value):
        self.g.cpu.mem_write(self.actor + 29728, bytes([value]))

    def receive_reaction(self, slot):
        # CC154 dispatches the accepted group-10 action and suspends EMC.
        self.owned(False)
        self.g.run(0x76154, self.actor, 10, slot, 4, 0)
        self.g.run(0x82524, self.actor, 0)

    def verify_sleep_takeover(self, tick, clips, fall, asleep):
        g, actor = self.g, self.actor
        # Both actions may arrive before the next local animation update.
        self.receive_reaction(29)
        initial = g.get(self.status + 24076)
        advance_ailment(g, actor, 3)
        self.receive_reaction(30)
        assert g.get(self.status + 24076) == initial, "sleep duration depended on a local fall tick"
        tick()
        assert clips[-1] == asleep
        self.receive_reaction(69)
        tick()

        # The owner's next action can arrive before the local fall ends.
        self.receive_reaction(29)
        tick()
        initial = g.get(self.status + 24076)
        advance_ailment(g, actor, 20)
        self.receive_reaction(30)
        tick()
        assert clips[-1] == asleep and g.get(self.status + 24076) == initial
        self.receive_reaction(69)
        tick()

        self.receive_reaction(29)
        tick()
        duration, = struct.unpack("<f", g.cpu.mem_read(self.status + 24076, 4))
        assert duration > 20 and clips[-1] == fall
        assert advance_ailment(g, actor, 20) == duration - 20
        tick(True)
        assert tuple(g.cpu.mem_read(actor + 29664, 2)) == (10, 29)
        g.run(0xB161C, actor, self.controller)
        tick()  # The only end pulse arrived before the takeover.
        assert tuple(g.cpu.mem_read(actor + 29664, 2)) == (10, 30)
        assert g.cpu.mem_read(self.status + 24076, 4) == struct.pack("<f", duration)
        tick()
        assert clips[-1] == asleep
        g.put(self.status + 24076, 0)
        tick()
        assert tuple(g.cpu.mem_read(actor + 29664, 2)) == (10, 69)

    def pose(self):
        return struct.unpack("<3f8xI", self.g.cpu.mem_read(self.status + 64, 24))

    def pack(self, slot, *, group=3, registered=True):
        g = self.g
        self.owned(True)
        data, packet = g.alloc(192), g.alloc(204)
        g.cpu.mem_write(data, bytes([0, self.controller, 5, 1]))
        g.run(0xCB1F8, self.actor, 0, data + 4)
        g.cpu.mem_write(data + 69, bytes([slot]))
        g.cpu.mem_write(data + 107, bytes([group]))
        if self.native_pose:
            # Supply CB330's type-1 inputs for the current pose and a hunter
            # target. 76154 stages its new seed at +29678 before accepting it
            # at +29672. This fixture starts with the accepted word.
            def copy(offset, address, size):
                g.cpu.mem_write(data + offset, bytes(g.cpu.mem_read(address, size)))

            copy(28, self.status + 64, 12)
            copy(44, self.status + 464, 12)
            copy(94, self.status + 84, 2)
            copy(98, self.actor + 29672, 2)
            copy(105, self.actor + 4180, 1)
            copy(128, self.status + 564, 1)
            copy(152, self.status + 560, 1)
            copy(154, self.status + 562, 1)
            copy(180, self.actor + 5124, 4)
        g.put(data + 112, 0x5A512345)
        g.cpu.mem_write(data + 132, b"GU")
        g.run(g.hooks[0x1EB1E8], packet, data)
        assert g.get(packet + 64) == 0x5A512345
        assert bytes(g.cpu.mem_read(packet + 150, 4)) == (b"GUR1" if registered else b"GU\0\0")
        return bytes(g.cpu.mem_read(packet, 204))

    def pack_entry(self, group, slot):
        """Run CB330 with the live actor, including native part and status fields."""
        g, a = self.g, self.actor
        self.owned(True)
        staged = bytes(g.cpu.mem_read(a + 29675, 2))
        before = len(self.actions)
        try:
            g.cpu.mem_write(a + 29675, bytes([group, slot]))
            g.run(0xCB330, a, self.controller, 5, 1)
        finally:
            g.cpu.mem_write(a + 29675, staged)
        assert len(self.actions) == before + 1
        return self.actions[-1]

    def action(self, wire, *, before_entry=False):
        g = self.g
        assert self.native_pose or not before_entry
        self.owned(False)
        data, packet = g.alloc(192), g.alloc(204)
        g.cpu.mem_write(packet, wire)
        g.run(0x1EB4FC, packet, data)
        assert bytes(g.cpu.mem_read(data + 132, 20)) == wire[150:170]
        # Synthetic pose packets stop after the two target slots. With a full
        # CB330 payload, run CC154 through CB22C up to the action dispatcher.
        if self.native_pose:
            # A block translated for the full path can span the pose stop.
            g.cpu.ctl_remove_cache(0xCC154, 0xCC86C)
            g.run(g.hooks[0xCC154], self.actor, data, self.controller,
                  until=0xCC854 if before_entry else 0xCC500)
            if before_entry:
                # Stop on BL 76154, before Forge's entry hook can run.
                args = (arm.UC_ARM_REG_R0, arm.UC_ARM_REG_R1, arm.UC_ARM_REG_R2, arm.UC_ARM_REG_R3)
                assert tuple(g.cpu.reg_read(r) for r in args) == (self.actor, wire[89], wire[90], 4)
            return True
        return bool(g.run(g.hooks[0xCC154], self.actor, data, self.controller))

    def receive_breaks(self, notice):
        """CCDE4 receives the 12-byte payload of a native type 5, subtype 2 packet."""
        assert len(notice) == 12 and notice[3] == 5 and notice[8] == 2
        self.owned(False)
        payload = self.g.alloc(12)
        self.g.cpu.mem_write(payload, notice)
        self.g.run(0xCCDE4, self.actor, payload)

    @contextmanager
    def snapshots(self):
        g = self.g
        network, process = g.alloc(1604), g.alloc(48)
        before = g.get(0x18843F0), g.get(0x185A994)
        g.put(0x18843F0, network)
        room = g.alloc(240)
        g.put(network + 520, room)
        g.put(room + 232, 2)
        g.cpu.mem_write(network + 1598, b"\1")
        g.put(network + 992 + 4 * 60, process)
        g.put(network + 992 + 4 * 64, process)
        g.put(network + 992 + 4 * 68, process)
        g.cpu.mem_write(process + 16, b"\1")
        g.put(process + 36, 1)
        g.put(0x185A994, g.alloc(4))
        def send(sender, target, packet, priority):
            assert (sender, target, priority) == (process, 1, 16)
            if g.get(packet) == 0x1741484:
                assert bytes(g.cpu.mem_read(packet + 152, 2)) == b"R1"
                self.actions.append(bytes(g.cpu.mem_read(packet, 204)))
                return 1
            if g.get(packet) == 0x1741544:
                self.notices.append(bytes(g.cpu.mem_read(packet + 8, 12)))
                return 1
            assert g.get(packet) == 0x1741604
            assert bytes(g.cpu.mem_read(packet + 16, 4)) == b"MRS1"
            self.sent.append(bytes(g.cpu.mem_read(packet, 48)))
            return 1
        for addr, callback in ((0x49694, lambda *_: self.controller), (0x9FC3D8, send),
                               (0x65B14, lambda *_: 0)):
            assert addr not in g.traps
            g.stub(addr, callback)
        try:
            yield
        finally:
            for addr in (0x49694, 0x9FC3D8, 0x65B14):
                g.cpu.hook_del(g.traps.pop(addr))
            g.put(0x18843F0, before[0])
            g.put(0x185A994, before[1])

    def receive(self, wire, source=1):
        packet = self.g.alloc(48)
        self.g.cpu.mem_write(packet, wire)
        assert self.g.run(self.g.hooks[0x1F51F4], 0, packet, 1, source) == 1
