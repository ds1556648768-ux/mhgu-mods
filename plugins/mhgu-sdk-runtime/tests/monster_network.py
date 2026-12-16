"""Drive the two GU monster packet formats in a packaged ARM replay."""

import struct
from contextlib import contextmanager


class MonsterLink:
    def __init__(self, game, actor):
        self.g, self.actor = game, actor
        self.status = game.get(actor + 5160)
        self.controller = 1
        self.saved = {}
        self.sent = []
        self.actions = []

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
        g.stub(0xCC154, lambda *_: 0)
        return self

    def __exit__(self, *_):
        self.g.cpu.hook_del(self.g.traps.pop(0xCC154))
        for addr, value in self.saved.items():
            self.g.cpu.mem_write(addr, value)

    def owned(self, value):
        self.g.cpu.mem_write(self.actor + 29728, bytes([value]))

    def pack(self, slot, *, group=3, registered=True):
        g = self.g
        self.owned(True)
        data, packet = g.alloc(192), g.alloc(204)
        g.cpu.mem_write(data, bytes([0, self.controller, 5, 1]))
        g.run(0xCB1F8, self.actor, 0, data + 4)
        g.cpu.mem_write(data + 69, bytes([slot]))
        g.cpu.mem_write(data + 107, bytes([group]))
        g.put(data + 112, 0x5A512345)
        g.cpu.mem_write(data + 132, b"GU")
        g.run(g.hooks[0x1EB1E8], packet, data)
        assert g.get(packet + 64) == 0x5A512345
        assert bytes(g.cpu.mem_read(packet + 150, 4)) == (b"GUR1" if registered else b"GU\0\0")
        return bytes(g.cpu.mem_read(packet, 204))

    def action(self, wire):
        g = self.g
        self.owned(False)
        data, packet = g.alloc(192), g.alloc(204)
        g.cpu.mem_write(packet, wire)
        g.run(0x1EB4FC, packet, data)
        assert bytes(g.cpu.mem_read(data + 132, 20)) == wire[150:170]
        g.run(g.hooks[0xCC154], self.actor, data, self.controller)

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
