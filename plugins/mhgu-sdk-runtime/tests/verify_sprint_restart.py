"""Replay the braking exit and the adjacent double-flick samples in the built plugins."""
import struct
import sys

from verify_climbing import PLUGINS, WEAPONS, load_hunter
from verify_style import CHANGE_ACTION, setup_controller

sys.path.insert(0, str(PLUGINS.parent / "tools/tests"))
from verify_packed_release import assets

# Brake state, clip, ground sprint state, optional sprint branch inside braking.
CASES = {
    "great-sword-extreme": [(201, 1031, 200, None)],
    "dual-blades-extreme": [(90, 1031, 89, None)],
    "long-sword-extreme": [(86, 1411, 85, None)],
    "sword-shield-extreme": [(54, 1449, 53, None)],
    "gunlance-extreme": [(83, 1031, 82, None)],
    "switch-axe-extreme": [(105, 1480, 103, None), (151, 1056, 148, None)],
    "magnet-spike": [(42, 1431, 40, 41), (46, 1436, 44, 45)],
}

IDLE = (1, 0)


def custom(state):
    return 16, 0x8000 | state


def brake_motion(plugin, clip):
    nx = PLUGINS / plugin / "dist" / plugin / "romfs/nativeNX"
    bank, slot = divmod(clip - 1000, 100)
    archives = {
        "magnet-spike": ("frontier/magnet_spike", "frontier_ms"),
        "tonfa": ("frontier/tonfa", "frontier_tf"),
        "accel-axe": ("xr/accel_axe", "xr_ax"),
    }
    if plugin in archives:
        path, namespace = archives[plugin]
        arc = assets(nx / f"arc/{path}.arc")
        lmt = arc[rf"player\mot\{namespace}\{bank}", 0x76820D81]
    else:
        lmt = next(nx.glob(f"player/mot/*/{bank}.lmt")).read_bytes()
    offset, = struct.unpack_from("<I", lmt, 8 + 4 * slot)
    assert offset, (plugin, clip)
    return lmt, struct.unpack_from("<I", lmt, offset + 8)[0] - 1


def replay(elf, plugin, weapon, vtable, case, elapsed):
    brake, clip, sprint, continuation = case
    g, actor, _, descriptor, _ = load_hunter(elf, plugin, weapon, vtable)
    apply_action = setup_controller(g, actor)
    finishes = []

    def state():
        return g.half(actor + 9478), g.half(actor + 9482)

    def finish(*_):
        finishes.append(state())
        apply_action(*IDLE)
        return 1

    g.stub(g.originals[CHANGE_ACTION], lambda _, group, slot, __: apply_action(group, slot) or 1)
    # Supply the scene's idle transition and initialization after 2B6E5C.
    g.stub(g.get(vtable + 1676) & ~1, finish)
    g.stub(0x53A058, lambda *_: 5001 if state() == IDLE else 0)
    for address in (0x2A8B34, 0x27D5C4, 0x3A5ED0, 0x5584A0, 0x27FE18, 0x27DB78, 0x65FA04):
        if address not in g.traps:
            g.stub(address, lambda *_: 0)
    g.put(0x188C670, g.alloc(27704))
    g.put(0x1897F78, g.alloc(17600))
    g.put(0x2126504, g.alloc(128))
    clock = g.alloc(128)
    g.put(0x2126764, clock)
    g.cpu.mem_write(clock + 104, struct.pack("<f", elapsed))
    g.cpu.mem_write(actor + 28, struct.pack("<f", elapsed))
    g.put(actor + 10057, 1)

    lmt, last = brake_motion(plugin, clip)
    if plugin == "great-sword-extreme":
        # The great sword encoder resolves this bank through the LMT cache.
        manager, table, load, resource, data = [g.alloc(n) for n in (16, 52, 4, 112, len(lmt))]
        g.cpu.mem_write(data, lmt)
        g.put(resource + 80, 1)
        g.put(resource + 100, data)
        g.put(0x2126A64, manager)
        g.put(manager, table)
        g.put(table + 48, load)
        g.stub(load, lambda _, kind, *__: resource if kind == 0x2125210 else 0)
        g.stub(0x957400, lambda model, asset, index, _: g.put(model + 3844 + index * 4, asset))

    controller = g.style_update(descriptor)
    inputs = g.alloc(40)
    strength = 0
    g.cpu.hook_del(g.traps.pop(0x27E608))
    g.stub(0x27E608, lambda *_: int(strength >= 48))

    def tick(stick, frame=0., *, end_flag=False, stamina=1000.):
        nonlocal strength
        strength = stick
        g.cpu.mem_write(inputs + 32, struct.pack("<Hh", 0, stick))
        g.cpu.mem_write(actor + 5136, struct.pack("<H", stick))
        g.cpu.mem_write(actor + 5088, struct.pack("<2f", stamina, 1000.))
        g.cpu.mem_write(actor + 1268, bytes(4))
        g.cpu.mem_write(actor + 1276, struct.pack("<3f", frame + elapsed, frame, last))
        g.cpu.mem_write(actor + 1206, bytes([4 if end_flag else 0]))
        if state() == IDLE:
            g.cpu.mem_write(actor + 5, b"\x01")
        g.run(controller, actor, inputs)
        return state()

    if brake == 151:
        brake_end = last
        last = 240
        apply_action(*custom(94))  # Complete the light-sword unlock.
        assert tick(0) == custom(94)
        assert tick(0, 124.) == custom(110)
        tick(0, 180.)
        last = brake_end

    if continuation is not None:
        # Frontier's command 1 can queue before the window opens at frame 30.
        apply_action(*custom(brake))
        assert tick(0) == custom(brake)
        assert tick(100, 30 - 3 * elapsed) == custom(brake)
        assert tick(0, 30 - 2 * elapsed) == custom(brake)
        assert tick(100, 30 - elapsed) == custom(brake)
        assert tick(100, 30) == custom(continuation)
        tick(0)

    for timing in ("before", "on", "end-flag", "after", "no stamina"):
        context = (plugin, brake, elapsed, timing)
        # Each run leaves the retained stick neutral before the next first push.
        apply_action(*custom(brake))
        assert tick(0) == custom(brake), context
        assert g.half(actor + 1204) == clip, context
        assert tick(100, last - 6 * elapsed) == custom(brake), context
        assert tick(0, last - 4 * elapsed) == custom(brake), context
        finishes.clear()
        if timing == "before":
            assert tick(100, last - elapsed) == custom(continuation or brake), context
            if continuation is None:
                assert tick(100, last, end_flag=True) == IDLE, context
                assert finishes == [custom(brake)], (context, finishes)
                assert tick(100) == IDLE, context
            else:
                assert not finishes, (context, finishes)
        elif timing == "after":
            assert tick(0, last, end_flag=True) == IDLE, context
            assert tick(100) == custom(sprint), context
            assert finishes == [custom(brake)], (context, finishes)
        else:
            stamina = 0. if timing == "no stamina" else 1000.
            expected = IDLE if stamina == 0. else custom(sprint)
            frame = last - elapsed if timing == "end-flag" else last
            actual = tick(100, frame, end_flag=timing == "end-flag", stamina=stamina)
            assert actual == expected, (context, actual, expected)
            assert finishes == [custom(brake)], (context, finishes)
            if stamina == 0.:
                assert tick(100) == IDLE, context
        tick(0)


if __name__ == "__main__":
    elf = (PLUGINS.parent / "research/mhgu/main.elf").read_bytes()
    for plugin, weapon, vtable in WEAPONS:
        if plugin in CASES:
            for case in CASES[plugin]:
                for elapsed in (1., 2.):
                    replay(elf, plugin, weapon, vtable, case, elapsed)
            print(f"{plugin}: brake exit, continuation windows and stamina passed at 30/60 Hz")
