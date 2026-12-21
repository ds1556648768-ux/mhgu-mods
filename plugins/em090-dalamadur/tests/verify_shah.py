"""Additional checks against the loaded GU actors in verify_dalamadur.py --shah."""
import struct
from contextlib import contextmanager

from unicorn import UC_HOOK_CODE, arm_const as arm

from frontier_quest import MESSAGE, quest_messages
from monster_network import MonsterLink


def verify_quest(arc, ext, qdl):
    # m11030 has two independent REM lanes. Its subquest repeats lane 1.
    for offset in (100, 113):
        assert tuple(ext[offset + 5:offset + 8]) == (65, 109, 79)
    links = [qdl[12 + 20*i:28 + 20*i].split(b"\0")[0].decode() for i in range(13)]
    assert links[8:11] == ["rem_700007", "rem_800007", "rem_900007"] and links[12] == links[8]
    rewards = {}
    messages = {}
    for name, kind, *_, unpack in arc:
        leaf = name.split("\\")[-1]
        if leaf in links[8:11]:
            raw = unpack()
            assert raw[8] == {8: 1, 9: 2, 10: 0}[links.index(leaf)]
            rewards[leaf] = list(struct.iter_unpack("<HBB", raw[24:24 + 4 * raw[9]]))
        if kind == MESSAGE:
            lang = name.split("\\")[0]
            fields = quest_messages(unpack())[1]
            assert all(fields[i] for i in (0, 1, 2, 4, 6)) and r"\n" not in fields[2]
            messages[lang] = fields
    assert rewards[links[8]] == [
        (41377, 1, 27), (41383, 1, 22), (41378, 1, 14), (40685, 1, 15),
        (40685, 2, 8), (442, 2, 8), (40686, 1, 4), (41376, 1, 2),
    ]
    assert rewards[links[9]] == [
        (1775, 1, 3), (419, 1, 20), (442, 1, 15), (350, 2, 12),
        (351, 1, 15), (355, 1, 10), (356, 1, 15), (344, 1, 10),
    ]
    assert not rewards[links[10]]
    assert set(messages) == {"chS", "chT", "eng", "fre", "ger", "ita", "spa"}
    assert messages["chS"][6] == "破坏蛇帝龙的背部"
    assert messages["eng"][0] == "Advanced: Eternal Emperor"


def verify_coexistence(g, make_actor, base_pair, shah, shah_tail, surfaces):
    """A second pair must not replace the live encounter or steal its tail."""
    old_surfaces = dict(surfaces)
    head, status = make_actor(base_pair[0], 96)
    tail, rear = make_actor(base_pair[1], 97)
    for actor, st, kind in ((head, status, 96), (tail, rear, 97)):
        g.run(0x6FB14, actor, kind)
        g.put(st + 880, 10000)
        g.put(st + 884, 10000)
        g.run(0xADB3C, actor)

    def hp_bucket(actor, selector):
        return g.run(g.get(g.get(actor) + 133 * 4), actor, selector)

    assert g.get(rear + 23600) == head and g.get(g.get(shah_tail + 5160) + 23600) == shah
    assert len(surfaces) == 16
    g.run(0x9D6F8, tail, 5, 2500, 0)
    assert hp_bucket(head, 2) == hp_bucket(tail, 3) == 2
    assert hp_bucket(shah, 2) == hp_bucket(shah_tail, 3) == 0
    g.run(0x9D6F8, shah, 0, 10000, 0)
    assert hp_bucket(shah, 2) == hp_bucket(shah_tail, 3) == 4
    assert hp_bucket(head, 2) == hp_bucket(tail, 3) == 2
    for actor in (tail, head):
        g.run(0xC9D98, actor)
    assert surfaces == old_surfaces
    assert hp_bucket(shah, 2) == hp_bucket(shah_tail, 3) == 4
    assert g.get(g.get(shah_tail + 5160) + 23600) == shah
    print("Dalamadur and Shah in one process: HP, parent links and teardown isolated")


def verify_emc(g, body, tail, kowares, folder):
    from monster_replay import verify_mh4u_emc
    from verify_monster_emc import directories

    for actor, tag, num in ((body, "em096_01", 58), (tail, "em097_01", 16)):
        image = (folder / tag / "main.emc").read_bytes()
        assert len(verify_mh4u_emc(g, image)) == num
        blob = g.alloc(len(image))
        g.cpu.mem_write(blob, image)
        tables = g.alloc(84)
        for table, rows in enumerate(directories(image)):
            if rows:
                entries = g.alloc(4 * (len(rows) + 1))
                g.put(tables + 4 * table, entries)
                for i, (size, offset) in enumerate(rows):
                    if size:
                        g.put(entries + 4 * i, blob + offset)
        g.put(actor + 29428, tables)
    # GU 82F80 reads the packed state, executes the macro calls and invokes
    # the registered query functions. Stop after decoding the next action.
    old = set(g.traps)
    scene = g.get(0x188CA48)
    g.put(0x188CA48, g.alloc(256))
    record = g.alloc(32)
    g.stub(0x48CBA4, lambda *_: record)
    for pc in (0xC6E14, 0xC46C8, 0x862CC):
        g.stub(pc, lambda *_: 0)
    g.stub(0x13EFDD0, lambda dst, src, size, *_: g.cpu.mem_write(
        dst, bytes(g.cpu.mem_read(src, size))) or dst)

    def next_action(actor):
        status = g.get(actor + 5160)
        g.cpu.mem_write(status + 704, bytes([1]))
        g.cpu.mem_write(status + 560, bytes([1, 0, 0, 0, 0]))
        # Start a fresh pass at state 0, independent of the previous return stack.
        g.cpu.mem_write(actor + 29432, bytes(160))
        g.put(actor + 29432, g.get(g.get(g.get(actor + 29428))))
        g.run(0x82F80, actor, 0, g.alloc(4), until=0x85A00)
        return g.cpu.reg_read(arm.UC_ARM_REG_R1), g.cpu.reg_read(arm.UC_ARM_REG_R2)

    try:
        # At half HP the first two intact rocks take precedence over the
        # regular attack lists. A ready front also switches the rear script.
        assert next_action(body) == (1, 60)
        enter(g, body, 60, 1)
        assert next_action(tail) == (1, 50)
        g.cpu.mem_write(kowares[0] + 388, bytes([6]))
        assert next_action(body) == (1, 61)
        g.run(0x9D6F8, body, 0, 6600, 0)
        g.cpu.mem_write(kowares[1] + 388, bytes([6]))
        query = g.get(g.get(body) + 532)
        assert g.run(query, body, 2) == 5
        assert next_action(body) == (1, 53)
        # At 3400/20000 there is no floor. A transition at 3399 holds
        # the ratio for damage from both halves until a different action.
        status = g.get(body + 5160)
        enter(g, body, 53, 1)
        assert g.get(status + 880) == 3400
        g.run(0x9D6F8, body, 0, 1, 0)
        assert g.run(query, body, 2) == 6
        enter(g, body, 3, 2)
        assert g.get(status + 880) == 3399
        g.run(0x9D6F8, tail, 5, 200, 0)
        g.run(0x9D6F8, body, 0, 100, 0)
        sample(g, body, 2, 8)
        # 920104 truncates the single-precision product, here
        # 0.16994999349 * 20000 = 3398.999755859375.
        assert g.get(status + 880) == 3398, g.get(status + 880)
        enter(g, body, 0, 0)
        g.run(0x9D6F8, body, 0, 100, 0)
        sample(g, body, 1, 4)
        assert g.get(status + 880) == 3298
        assert next_action(body) == (1, 53)
        enter(g, body, 65)
        assert next_action(body) == (1, 62)
        print("Shah GU EMC: 58 front and 16 rear actions, handshake and three collapse branches OK")
    finally:
        for k in kowares:
            g.cpu.mem_write(k + 388, bytes(1))
        for pc in set(g.traps) - old:
            g.cpu.hook_del(g.traps.pop(pc))
        g.put(0x188CA48, scene)


def sample(g, actor, clip, frame, ended=False):
    g.cpu.mem_write(actor + 1204, struct.pack("<HB", clip, 4 if ended else 0))
    g.cpu.mem_write(actor + 1280, struct.pack("<f", frame))
    g.run(0xADB3C, actor)


def enter(g, actor, slot, group=7):
    assert g.run(0x76154, actor, group, slot, 0, 0) == 1
    sample(g, actor, 1 if g.half(actor + 46576) == 352 else 101, 0)


def verify_tail_tremor(g, tail, create):
    """Only one vertical shock at the strike, independent of tail joint motion."""
    hits, shakes = [], []
    camera = g.get(0x184D750)
    g.put(0x184D750, g.alloc(128))

    def shake(manager, preset, flags, actor):
        assert manager == g.get(0x184D750) and flags == 0
        pos = g.get(g.cpu.reg_read(arm.UC_ARM_REG_SP))
        shakes.append((actor, preset, struct.unpack("<3f", g.cpu.mem_read(pos, 12))))
        return 1

    def on_spawn(cpu, *_):
        actor, args = (cpu.reg_read(r) for r in (arm.UC_ARM_REG_R0, arm.UC_ARM_REG_R1))
        if actor == tail:
            hits.append(struct.unpack("<HH3ffffI", cpu.mem_read(args, 32)))

    g.stub(0x19148, shake)
    hook = g.cpu.hook_add(UC_HOOK_CODE, on_spawn, begin=create, end=create)
    try:
        enter(g, tail, 0)
        sample(g, tail, 613, 217)
        assert not hits
        for frame in (220, 220, 224):
            sample(g, tail, 613, frame)
        assert hits == [(23, 0, -805., 489., -1105., 1., 0., 2., 0)], hits
        assert shakes == [(tail, 6, (-1006., 1500., -1105.))], shakes
    finally:
        g.cpu.hook_del(hook)
        g.cpu.hook_del(g.traps.pop(0x19148))
        g.put(0x184D750, camera)


def verify_contacts(g, body, tail, events, create):
    """Check both channels and discrete sweeps against 76C7B4, 771E60 and 8A1604."""
    close = (None, None, None)
    for actor, slot, clip, primary, secondary in (
            (body, 0, 513, 47, None), (body, 1, 516, 7, 48),
            (body, 20, 533, 2, 42), (body, 21, 534, 43, None),
            (body, 22, 536, 4, None), (body, 40, 553, 3, None),
            (body, 41, 555, 57, None), (body, 42, 557, 51, 52),
            (body, 86, 522, 47, None), (body, 87, 542, 43, None),
            (body, 88, 559, 49, None), (tail, 0, 613, 1, 7),
            (tail, 1, 614, 2, None), (tail, 3, 616, 21, None),
            (tail, 20, 633, 3, None), (tail, 21, 634, 9, None),
            (tail, 40, 653, 4, None), (tail, 61, 624, 6, None)):
        events.clear()
        enter(g, actor, slot)
        sample(g, actor, clip, 0)
        sample(g, actor, clip, 0)
        want = [close, (0, primary, 1)]
        if secondary is not None:
            want.append((1, secondary, 1))
        assert [event[1:] for event in events if event[0] == actor] == want, (clip, events)
    for actor, slot, clip, markers in (
            (body, 20, 533, [(290, 0, 59), (356, 0, None), (386, 0, 55), (418, 0, None)]),
            (body, 40, 553, [(290, 0, 60), (300, 1, 44), (350, 1, None),
                             (358, 0, None), (380, 1, 45), (420, 1, None)]),
            (body, 42, 557, [(110, 0, 53), (128, 0, None), (180, 0, 5), (290, 0, None)]),
            (body, 62, 564, [(488, 0, 63), (498, 0, None), (688, 0, 63), (704, 0, None)]),
            (tail, 60, 623, [(1220, 0, 5), (1300, 0, None)])):
        enter(g, actor, slot)
        if clip == 564:
            sample(g, actor, 563, 1000, True)
        events.clear()
        for marker, channel, row in markers:
            sample(g, actor, clip, marker - 1)
            assert not events, (clip, marker, events)
            for _ in range(2):
                sample(g, actor, clip, marker + 2)
            flags = None if row is None else 1 if row == 60 else 0x802
            assert events == [(actor, channel, row, flags)], (clip, marker, events)
            events.clear()
    enter(g, body, 20)
    sample(g, body, 533, 292)
    events.clear()
    enter(g, body, 20)
    sample(g, body, 533, 200)
    assert [e[1:] for e in events] == [close, (0, 2, 1), (1, 42, 1)], events
    # GU 7DC2C skips the 488-frame ETD delay for a manually opened
    # attack. Exercise the actual GU helper, then its single-channel cleanup.
    for pc in (0x7DC2C, 0x7E048, 0x7E084):
        g.cpu.hook_del(g.traps.pop(pc))
    status = g.get(body + 5160)
    assert g.run(0x7DC2C, body, 1, 63, 0x802) == 1
    assert g.half(status + 2830) & 2 and g.get(status + 2640 + 92) == 0
    assert g.cpu.mem_read(status + 2645, 1) == b"\1"
    g.run(0x7E048, body, 1)
    assert g.half(status + 2830) == 0 and g.cpu.mem_read(status + 2645, 1) == b"\0"
    # Keep native open/close for the rest of the run, including interruption.
    enter(g, body, 20)
    sample(g, body, 533, 292)
    assert g.half(status + 2828) & 2
    enter(g, body, 0, 0)
    assert g.half(status + 2828) == 0 and g.cpu.mem_read(status + 2461, 1) == b"\0"
    verify_tail_tremor(g, tail, create)
    enter(g, tail, 0, 0)
    print("Shah front and rear HDE markers, held contacts, tail shock and repeated entries OK")


def verify_zones(g, body, tail, hunter, hunter_mgr):
    """Query the real GU 979CC for the same position in different SBC zones."""
    g.put(0x1885B58, hunter_mgr)
    g.stub(0xC2EB4, lambda *_: hunter)
    try:
        for actor, selector, expected in ((body, 3, [4, 1, 0, 0, 2, 1, 1, 0, 2, 3, 0]),
                                          (tail, 4, [4, 1, 0, 0, 2, 1, 1, 0, 1, 3, 0])):
            query = g.get(g.get(actor) + 133 * 4)
            st = g.get(actor + 5160)
            saved = bytes(g.cpu.mem_read(st + 560, 5))
            g.cpu.mem_write(st + 560, bytes([1, 0, 0, 0, 0]))
            for zone, value in enumerate(expected):
                g.cpu.mem_write(hunter + 4197, bytes([zone]))
                assert g.run(query, actor, selector) == value, (zone, selector)
            g.cpu.mem_write(hunter + 4197, b"\7")
            g.cpu.mem_write(hunter + 10057, b"\x40")
            assert g.run(query, actor, selector) == (3 if actor == body else 0)
            g.cpu.mem_write(hunter + 10057, bytes(1))
            g.cpu.mem_write(st + 560, saved)
            assert g.run(query, actor, selector) == 0
    finally:
        g.cpu.hook_del(g.traps.pop(0xC2EB4))
        g.put(0x1885B58, 0)


class Arena:
    """Script native segment results. GU still owns the collision contacts."""
    def __init__(self, g):
        self.game = g
        self.shot = None
        self.gap = None
        self.floor = 0.
        self.probes = []
        g.stub(0x1838FC, self.trace)

    def trace(self, manager, end, start, area, *_):
        g = self.game
        stack = g.cpu.reg_read(arm.UC_ARM_REG_SP)
        out, contact, layers, mask = struct.unpack("<4I", g.cpu.mem_read(stack, 16))
        assert (manager, area, contact, mask) == (g.get(0x21270E0), 1, 0, 64)
        a, b = (struct.unpack("<3f", g.cpu.mem_read(ptr, 12)) for ptr in (start, end))
        if self.shot and (layers == 48 or a[1] - b[1] == 1200):
            return self.shot(a, b, layers, out)
        if layers == 48:
            return 0
        assert layers == 16 and a[0] == b[0] and a[2] == b[2] and a[1] >= b[1]
        self.probes.append((a, b))
        if (a[0], a[2]) == self.gap or not b[1] <= self.floor <= a[1]:
            return 0
        g.cpu.mem_write(out, struct.pack("<4f", a[0], self.floor, a[2], 0))
        return 16


@contextmanager
def trace_shots(g, create, sweep, arena):
    launched, segments, moves = [], [], []

    def on_spawn(cpu, *_):
        ptr = cpu.reg_read(arm.UC_ARM_REG_R1)
        row = g.half(ptr)
        if row in (73, 74, 76, 78):
            launched.append((row, struct.unpack("<3f", cpu.mem_read(ptr + 4, 12))))

    def on_sweep(cpu, *_):
        moves.append(struct.unpack("<3f", cpu.mem_read(cpu.reg_read(arm.UC_ARM_REG_R2), 12)))

    def trace(a, b, layers, out):
        if layers == 16:
            assert a[0] == b[0] and a[2] == b[2] and a[1] - b[1] == 1200
            if trace.gap and a[0] == 3600:
                return 0
            g.cpu.mem_write(out, struct.pack("<4f", a[0], -263, a[2], 0))
            return 16
        assert layers == 48
        segments.append((a, b))
        if len(segments) == 3:
            g.cpu.mem_write(out, struct.pack("<4f", *((x + y) / 2 for x, y in zip(a, b)), 0))
            return trace.kind
        return 0

    trace.gap = False
    trace.kind = 32
    hooks = [g.cpu.hook_add(UC_HOOK_CODE, handler, begin=pc, end=pc)
             for handler, pc in ((on_spawn, create), (on_sweep, sweep))]
    arena.shot = trace
    try:
        yield launched, segments, moves, trace
    finally:
        arena.shot = None
        for hook in hooks:
            g.cpu.hook_del(hook)


@contextmanager
def verify_audio(g, body, banks):
    """GU checks area and cue lookup and populates a real 4EEAA4 request."""
    old = g.get(0x1896F5C)
    audio = g.alloc(2800)
    g.put(0x1896F5C, audio)
    slot = audio + 236
    bank = next(v for path, v in banks.items() if path.endswith("snd_em096_01"))
    requests = []

    def drain(*_):
        if not g.cpu.mem_read(slot, 1)[0]:
            return
        assert g.cpu.mem_read(slot + 2, 2) == bytes([8, 1])
        assert g.get(slot + 20) == g.get(slot + 28) == body
        assert g.get(slot + 32) == bank
        requests.append((g.get(slot + 16) - 4096, struct.unpack("<3f", g.cpu.mem_read(slot + 4, 12))))
        g.put(slot, 0)

    hook = g.cpu.hook_add(UC_HOOK_CODE, drain, begin=0x4EEAA4, end=0x4EEAA4)
    try:
        yield
        drain()
        codes = {cue for cue, _ in requests}
        assert {202, 203, 204, 205, 210, 213, 214, 215, 216} <= codes, codes
        assert 200 not in codes
        assert (202, (3100., -263., 131.)) in requests
        assert (203, (3100., -263., 431.)) in requests
        for cue in (213, 214):
            assert (cue, (-1646., 0., 3188.)) in requests
        print("Shah GU audio: converted SRQR bank, actor, mixer group and world positions OK")
    finally:
        g.cpu.hook_del(hook)
        g.put(0x1896F5C, old)


def verify_breath(g, body, create, sweep, emitted, route, arena, contact):
    status = g.get(body + 5160)
    saved = bytes(g.cpu.mem_read(status + 464, 104))
    g.cpu.mem_write(status + 564, bytes(1))
    g.cpu.mem_write(status + 464, struct.pack("<3f", 3100., -363., 3131.))
    with trace_shots(g, create, sweep, arena) as (launched, segments, moves, trace):
        for slot, clip, frame, expected in (
                (0, 513, 318, 74), (2, 513, 318, 73), (3, 513, 318, 74), (4, 513, 318, 73),
                (21, 534, 382, 74), (23, 534, 382, 73), (25, 534, 382, 74), (26, 534, 382, 73),
                (41, 555, 380, 74), (43, 555, 380, 73), (45, 555, 380, 74), (46, 555, 380, 73),
                (86, 522, 210, 74), (87, 542, 212, 74), (88, 559, 204, 74)):
            enter(g, body, slot)
            launched.clear()
            segments.clear()
            before = len(emitted)
            sample(g, body, clip, frame - 1)
            assert not launched
            sample(g, body, clip, frame + 1)
            origin = (3100., 610., 281.) if slot == 86 else (3100., -263., 131.)
            assert launched == [(expected, origin)], (slot, launched)
            sample(g, body, clip, frame + 1)
            assert len(segments) == 3 and segments[0][0] == origin, (slot, segments)
            assert all(end == (x, y, z + 120) for (x, y, z), end in segments), segments
            impact = (origin[0], origin[1], origin[2] + 300.)
            assert launched == [(expected, origin), (76, impact)], (slot, launched)
            assert impact in moves
            fx = [r for r, _ in emitted[before:]]
            assert fx.count(route("BREATH")) == 1, fx
            assert fx.count(route("BREATH_HIT_88" if expected == 73 else "BREATH_HIT_89")) == 1, fx
            sample(g, body, clip, frame + 4)
            assert len(launched) == 2
        # A floor hit follows 1019A70 rather than 1019C60. Weak shots
        # switch EFL layer and strong shots reproject each of four blasts.
        trace.kind = 16
        for slot, gap in ((0, False), (2, False), (2, True)):
            trace.gap = gap
            enter(g, body, slot)
            launched.clear()
            segments.clear()
            before = len(emitted)
            sample(g, body, 513, 318)
            sample(g, body, 513, 319)
            assert len(segments) == 3
            if slot == 0:
                assert launched[1:] == [(76, (3100., -263., 431.))]
                assert route("BREATH_FLOOR") in [r for r, _ in emitted[before:]]
                continue
            assert len(launched) == 1
            pattern = [(0, 3100., 431.), (25, 3600., 551.), (40, 2530., 611.), (55, 3100., 931.)]
            for elapsed in range(4, 65, 4):
                sample(g, body, 513, 319 + elapsed)
                expected = [(78, (x, -263., z)) for time, x, z in pattern
                            if time < elapsed and not (gap and x == 3600)]
                assert launched[1:] == expected, (elapsed, launched, expected)
            assert [r for r, _ in emitted[before:]].count(route("BREATH_CHAIN")) == 4 - int(gap)
        # A diagonal shot locks its original yaw. Change the target
        # immediately after launch and check both side offsets in world space.
        trace.gap = False
        enter(g, body, 2)
        launched.clear()
        segments.clear()
        g.cpu.mem_write(status + 464, struct.pack("<3f", 6100., -363., 3131.))
        sample(g, body, 513, 318)
        g.cpu.mem_write(status + 464, struct.pack("<3f", 3100., -363., 3131.))
        for frame in range(322, 383, 4):
            sample(g, body, 513, frame)
        assert [row for row, _ in launched] == [73, 78, 78, 78, 78], launched
        for (_, (x, y, z)), (dx, dz) in zip(launched[1:], ((0, 0), (500, 120), (-570, 180), (0, 500))):
            assert abs(x - 3100 - (300 + dx + dz) * .5 ** .5) < .15, launched
            assert abs(z - 131 - (300 - dx + dz) * .5 ** .5) < .15 and y == -263., launched

        # An actor hit is type 2. There is no terrain query or chain,
        # even for the strong shot. verify_world_sweep covers MWS1 itself.
        for slot, row, hit in ((0, 74, "BREATH_HIT_89"), (2, 73, "BREATH_HIT_88")):
            enter(g, body, slot)
            launched.clear()
            segments.clear()
            before = len(emitted)
            sample(g, body, 513, 318)
            g.stub(contact, lambda actor, identity, *_: 2 if actor == body and identity else -1)
            try:
                sample(g, body, 513, 322)
            finally:
                g.cpu.hook_del(g.traps.pop(contact))
            sample(g, body, 513, 326)
            assert not segments and [kind for kind, _ in launched] == [row], (launched, segments)
            assert [r for r, _ in emitted[before:]].count(route(hit)) == 1
    g.cpu.mem_write(status + 464, saved)
    g.cpu.mem_write(status + 564, b"\xff")
    enter(g, body, 0, 0)
    print("Shah breathing attacks, direct and wall hits, floor chains and gaps OK")


def verify_hot_ground(g, body, tail, hunter, hunter_mgr, hits, fx, route, kowares, zones, motion_route):
    """Real checked packets select the hot parts, not a write to the mod state."""
    status = g.get(body + 5160)
    saved = g.get(0x1851FE0), bytes(g.cpu.mem_read(status + 438, 2))
    roster = g.alloc(64)
    g.put(0x1851FE0, roster)
    g.put(roster + 28, body)
    g.put(roster + 32, tail)
    g.cpu.mem_write(status + 438, struct.pack("<H", 1))
    g.put(0x1885B58, hunter_mgr)
    # Centroids of actual walkable triangles in m60a01d-a-g00.
    # The platform around the first patch is in object group 5.
    lower = (124.535, 2.060, 761.371)
    upper = (-344.210, 658.940, 2279.638)
    east = (127.059, 214.278, 2258.233)
    g.cpu.mem_write(hunter + 64, struct.pack("<3f", *lower))
    hits.clear()
    with MonsterLink(g, body) as link:
        with link.snapshots():
            enter(g, body, 60, 1)
            assert link.sent
            wire = bytearray(link.sent[-1])
            assert wire[36:39] == bytes(3)
        seq = wire[35] | wire[39] << 8

        def set_heat(mask, patch=0, remaining=0):
            nonlocal seq
            # Intervening locally generated snapshots advance the same
            # stream, even when their network send hook is disconnected.
            seq += 512
            wire[35], wire[39] = seq & 255, seq >> 8
            wire[36:39] = (mask | patch << 5 | remaining << 7).to_bytes(3, "little")
            link.owned(False)
            link.receive(bytes(wire))
            link.owned(True)

        # 7753F4 uses draw 2 for count, then draws from FDCAB4. First
        # case rejects the back when only one part is selected. The third
        # starts with every part hot and exercises all three skipped draws.
        old_flags = wire[32]
        old_seed = bytes(g.cpu.mem_read(body + 29672, 2))
        cases = (
            (0, (2, 3, 61), 267, 3, 4), (1, (22, 62), 2, 3, 20),
            (2, (42, 63), 39, 31, 30), (3, (2, 3, 64), 2, 3, 28),
            (4, (22, 65), 0, 3, 29), (5, (42, 66), 39, 3, 31),
        )
        for slot, clips, seed, previous, expected in cases:
            wire[32] = old_flags & ~7 | (0, 1, 2, 0, 1, 2)[slot] | (4 if slot >= 3 else 0)
            set_heat(previous)
            with link.snapshots():
                n = len(link.sent)
                enter(g, body, slot, 2)
                g.cpu.mem_write(body + 29672, struct.pack("<H", seed))
                for clip in clips[:-1]:
                    sample(g, body, clip, 500, True)
                sample(g, body, clips[-1], 200)
                assert all(pkt[36] == previous for pkt in link.sent[n:]), (slot, link.sent[n:])
                n = len(link.sent)
                sample(g, body, clips[-1], 950, True)
                assert len(link.sent) > n and link.sent[-1][36] == expected, (slot, link.sent[n:])
                # Repeating the end sample with a different seed must
                # not consume another draw.
                g.cpu.mem_write(body + 29672, struct.pack("<H", 54))
                for _ in range(3):
                    sample(g, body, clips[-1], 950, True)
                assert link.sent[-1][36] == expected, (slot, link.sent[n:])
            enter(g, body, 0, 0)
        wire[32] = old_flags
        g.cpu.mem_write(body + 29672, old_seed)

        def air(zone, jumping=False, upper=None):
            g.cpu.mem_write(hunter + 4197, bytes([zone]))
            g.cpu.mem_write(hunter + 4260, bytes([upper is not None]))
            g.cpu.mem_write(hunter + 4277, bytes([upper or 0]))
            g.cpu.mem_write(hunter + 10057, bytes([64 if jumping else 0]))

        def idle(n=1):
            for _ in range(n):
                sample(g, body, 1, 0)

        # Cold claws do not scorch. After k02, even a hot claw cannot
        # create the first patch. Do not inherit the head's bit here.
        cold_claw = motion_route(536, 275, 12)
        hot_claw = motion_route(536, 59, 11)
        air(2)
        for mask, broken in ((1, 0), (2, 6)):
            before = len(fx)
            set_heat(mask)
            enter(g, body, 0, 0)
            g.cpu.mem_write(kowares[1] + 388, bytes([broken]))
            enter(g, body, 22)
            sample(g, body, 536, 274)
            sample(g, body, 536, 276)
            routes = [r for r, _ in fx[before:]]
            assert not hits and route("200") not in routes
            assert cold_claw in routes and hot_claw not in routes, routes
        g.cpu.mem_write(kowares[1] + 388, bytes(1))
        before = len(fx)
        enter(g, body, 0, 0)
        set_heat(31)
        enter(g, body, 22)
        sample(g, body, 536, 269)
        assert not hits
        g.put(hunter + 10328, 0x100)
        sample(g, body, 536, 271)
        assert not hits, "GU heat immunity did not block the floor damage"
        g.put(hunter + 10328, 0)
        sample(g, body, 536, 271)
        assert hits == [(hunter, 0xFFFFFFFE)], (hits, zones[body], fx[before:])
        routes = [r for r, _ in fx[before:]]
        assert routes.count(route("200")) == 1 and hot_claw in routes and cold_claw not in routes
        assert zones[body] == [(0, 1), (1, 4), (2, 5), (3, 7), (4, 6)]
        with link.snapshots():
            enter(g, body, 60, 1)
            packed = int.from_bytes(link.sent[-1][36:39], "little")
            assert (packed & 127) == (31 | (1 << 5))
            assert packed >> 7 == 1192, packed
        enter(g, body, 0, 0)
        air(5)
        idle(10)
        assert len(hits) == 1
        air(2, True, 4)
        idle(10)
        assert len(hits) == 1
        air(5, True, 2)
        idle(8)
        assert len(hits) == 2
        # All three scorched surfaces occupy the same slot. A replacement
        # changes both the live area and the active EFL, even on a replica.
        for slot, clip, marker, position, good, bad, effect in (
            (40, 553, 220, upper, (6, False), (5, False), "203"),
            (42, 557, 145, east, (5, False), (5, True), "204"),
        ):
            g.cpu.mem_write(hunter + 64, struct.pack("<3f", *position))
            air(*bad)
            enter(g, body, slot)
            before = len(fx)
            sample(g, body, clip, marker - 1)
            sample(g, body, clip, marker + 1)
            assert [r for r, _ in fx[before:]].count(route(effect)) == 1
            enter(g, body, 0, 0)
            count = len(hits)
            idle(10)
            assert len(hits) == count
            air(*good)
            idle(8)
            assert len(hits) == count + 1
        set_heat(0, 2, 8)
        air(6)
        g.cpu.mem_write(hunter + 64, struct.pack("<3f", *upper))
        idle()
        count = len(hits)
        idle(12)
        assert len(hits) == count  # expired after two ticks, no extra damage
        air(0)
        set_heat(0)
        enter(g, body, 0, 0)
        assert zones[body] == [(0, 0), (2, 2), (3, 3), (4, 3)]
    g.put(0x1885B58, 0)
    g.put(0x1851FE0, saved[0])
    g.cpu.mem_write(status + 438, saved[1])
    print("Shah six heat transitions, three floor volumes, stage gate, snapshots and expiration OK")


def verify_mining_shower(g, body, manager, create):
    """4U 77274C sets a 7200-frame cooldown; only rock 2 is mineable."""
    status = g.get(body + 5160)
    saved = bytes(g.cpu.mem_read(status + 464, 104))
    seed = bytes(g.cpu.mem_read(body + 29672, 2))
    old = g.get(0x188AD90)
    quest, desc = g.alloc(256), g.alloc(256)
    g.put(0x188AD90, quest)
    g.put(quest + 164, desc)
    g.cpu.mem_write(desc + 44, bytes([4]))
    g.cpu.mem_write(status + 564, bytes(1))
    g.cpu.mem_write(status + 464, struct.pack("<3f", 432., 89., 678.))
    launches = []

    def on_spawn(cpu, *_):
        ptr = cpu.reg_read(arm.UC_ARM_REG_R1)
        if g.half(ptr) == 71:
            launches.append(struct.unpack("<3f", cpu.mem_read(ptr + 4, 12)))

    def advance(ticks):
        for _ in range(ticks):
            # A native frame consumes the dynamic surface matrix queue.
            # This replay drives only the actor, not the stage's update.
            g.put(g.get(0x21270E0) + 28356, 0)
            sample(g, body, 2, 125)

    def shower():
        launches.clear()
        assert g.run(0x76154, body, 1, 9, 0, 0) == 1
        g.cpu.mem_write(body + 29672, struct.pack("<H", 2))
        advance(56)
        assert not launches, launches
        advance(1)
        assert launches == [(432., 9089., 678.)], launches
        advance(20)
        assert len(launches) == 2
        return launches[1]

    hook = g.cpu.hook_add(UC_HOOK_CODE, on_spawn, begin=create, end=create)
    try:
        assert not g.get(manager + 92)
        assert shower() == (-1646., 10000., 3188.), launches
        advance(26)
        assert not g.get(manager + 92)
        advance(1)
        node = g.get(manager + 92)
        assert node and g.half(node + 80) == 1
        assert struct.unpack("<3f", g.cpu.mem_read(node + 4, 12)) == (-1646., 0., 3188.)
        assert struct.unpack("<f", g.cpu.mem_read(node + 64, 4))[0] == 1800
        assert list(struct.iter_unpack("<BBH", g.cpu.mem_read(g.get(node + 56), 16))) == [
            (80, 1, 40687), (12, 1, 330), (8, 1, 333), (255, 255, 0)]
        assert shower() == (1212., 10000., 338.), launches
        advance(448 - 77)
        assert g.get(manager + 92) == node
        advance(1)
        assert not g.get(manager + 92)
        # Advance precisely to the original cooldown boundary.
        advance(1800 - 104 - 449)
        assert shower() == (-1646., 10000., 3188.), launches
        enter(g, body, 0, 0)
    finally:
        g.cpu.hook_del(hook)
        g.put(0x188AD90, old)
        g.cpu.mem_write(status + 464, saved)
        g.cpu.mem_write(body + 29672, seed)
    print("Shah meteor: aim, mining table, native node expiry and mode-3 cooldown OK")
