"""4U uMhRadialBlurFilter clock and GU uRadialBlurFilter lifetime."""

import struct

from verify_shah import enter, sample
from verify_source import Retail, MANAGER, PRIVATE


def verify(g, body, remap):
    # Keep GU's actual DTI constructor, sUnit line and deleting destructor.
    # Texture allocation and the GPU queue are substituted.
    old = {addr: g.get(addr) for addr in (0x2126F48, 0x2126998, 0x188CA48)}
    manager = g.calloc(1, 3600)
    system = g.calloc(1, 160)
    renderer = 0x12000000
    g.cpu.mem_map(renderer, 0x450000)
    g.put(0x2126998, renderer)
    g.put(renderer + 4438880, renderer + 512)
    g.put(renderer + 512 + 760, 2)
    g.put(0x2126F48, manager)
    g.put(0x188CA48, system)
    g.put(system + 28, 5)
    g.put(system + 73, 1)
    line = manager + 24 * 17
    g.put(manager + 0x61C, 32)
    g.put(line + 48, 0x3F800000)
    vtable, texture, dummy, release = [g.calloc(1, n) for n in (120, 104, 4, 4)]
    g.put(manager, vtable)
    g.put(vtable + 48, dummy)
    g.put(texture + 24, release)
    targets, freed = [], []

    def init(addr, cls, name, dim):
        assert g.string(name) == "OcclusionFactor" and dim == 1
        g.put(addr, texture)
        targets.append(addr)
        return addr

    stubs = {
        dummy: lambda *_: 0,
        0xB0804C: g.alloc,
        0xB091EC: init,
        release: lambda addr, *_: freed.append(addr),
    }
    for addr, fn in stubs.items():
        assert addr not in g.traps
        g.stub(addr, fn)

    def head():
        return g.get(line + 40)

    def retire(unit):
        assert g.get(unit + 12) & 7 == 3
        for _ in range(2):
            g.run(0xC07640, manager, 17)
        assert head() == g.get(line + 44) == 0
        assert targets == freed

    source = Retail()
    source.put(MANAGER + 0x4000 + 3216, 1)
    source.put(PRIVATE + 196, 1, "B")
    source.put(PRIVATE + 20, 4.0, "f")
    source.run(0x3E3B14, PRIVATE)
    try:
        enter(g, body, 3, 1)
        sample(g, body, 2, 167)
        assert not head()
        sample(g, body, 2, 168)
        unit = head()
        assert unit and g.get(unit) == 0x178A1E4, (unit, targets)
        physical = remap[5]
        assert struct.unpack("<3f", g.cpu.mem_read(unit + 80, 12)) == (
            100 * physical,
            10 * physical,
            physical,
        )
        assert (g.half(unit + 48), g.get(unit + 52), g.get(unit + 128) & 0xFFFFFF) == (5, 20000, 0x010401)
        assert g.cpu.mem_read(unit + 108, 4) == source.cpu.mem_read(PRIVATE + 132, 4)
        assert g.get(unit + 136) == 0 and g.get(unit + 148) == 0x461C4000
        assert g.get(unit + 216) == targets[0]
        g.run(0xC07640, manager, 17)
        assert g.get(unit + 12) & 0x4807 == 0x4802
        # Same sampled animation frame can span several simulation steps.
        for tick in range(1, 40):
            source.run(0x3E3B14, PRIVATE)
            sample(g, body, 2, 168)
            x, y = struct.unpack("<ff", source.cpu.mem_read(PRIVATE + 104, 8))
            assert len(targets) == 1
            if not x:
                break
            (width,) = struct.unpack("<f", g.cpu.mem_read(unit + 136, 4))
            assert abs(width + x) < 1e-7 and x == y, (tick, width, x, y)
        else:
            raise AssertionError("4U filter did not finish")
        retire(unit)
        # The transition wind-up uses the same effect. Changing area closes
        # it, and firing in an area outside the current view allocates none.
        enter(g, body, 1, 2)
        sample(g, body, 22, 228)
        unit = head()
        assert unit and len(targets) == 2
        g.put(system + 73, 0)
        sample(g, body, 22, 230)
        retire(unit)
        enter(g, body, 5, 1)
        sample(g, body, 42, 210)
        assert not head() and len(targets) == 2
        # Native scene destruction can run before plugin teardown.
        g.put(system + 73, 1)
        enter(g, body, 5, 1)
        sample(g, body, 42, 210)
        unit = head()
        assert unit and len(targets) == 3
        g.run(0x1EBB4, unit)
        retire(unit)
        g.put(unit + 136, 0xDEADBEEF)
        sample(g, body, 42, 211)
        assert g.get(unit + 136) == 0xDEADBEEF
        print(f"4U 3E3B14 vs GU 8B8A9C/C07640: {tick} ticks, wind-ups, area and early release OK")
    finally:
        for addr, value in old.items():
            g.put(addr, value)
        for addr in stubs:
            g.cpu.hook_del(g.traps.pop(addr))
        g.cpu.mem_unmap(renderer, 0x450000)
