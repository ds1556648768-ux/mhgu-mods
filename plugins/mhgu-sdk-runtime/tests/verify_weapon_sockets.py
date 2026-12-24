"""Replay GU part binding and sheathed transforms against a different backing class."""
from verify_weapon_ids import (
    FIRST, ROOT, SAVE, TYPES, boot, character_save, select_character, setup,
)


def verify_sockets(g, cases, *, carry=None):
    manager, actor, vt, args = (g.alloc(n) for n in (40032, 16000, 128, 40))
    eq = manager + 124
    g.put(0x1885B58, manager)
    g.put(actor + 5060, eq)
    g.put(actor + 5064, 1)
    g.put(eq + 1292, actor)
    resources = {}

    def request(_, kind, path, flags):
        ptr = g.alloc(560)
        resources[ptr] = g.string(path)
        g.put(ptr + 80, 1)
        return ptr

    rm, rt, load, bind, attach = (g.alloc(n) for n in (4, 56, 4, 4, 4))
    g.put(0x2126A64, rm)
    g.put(rm, rt)
    g.put(rt + 48, load)
    g.stub(load, request)
    g.put(vt + 88, bind)
    g.put(vt + 72, attach)
    g.stub(bind, lambda p, mesh, *_: g.put(p + 240, mesh))
    g.stub(attach, lambda p, owner, joint, _: g.put(p + 52, joint))
    g.stub(0x13EFF20, lambda dst, n, value, _: g.cpu.mem_write(dst, bytes([value & 255]) * n))
    g.stub(0x957480, lambda p, n, *_: g.put(p + 1188, n))
    for pc in (0x957400, 0x954640, 0x887648, 0x887660):
        g.stub(pc, lambda *_: 0)
    g.stub(0x13EFF80, lambda *_: 1)
    g.stub(0x13EFF8C, lambda p, *_: g.put(p, 1))
    # Keep GU's actual Euler angles at the rotation setter boundary.
    g.stub(0x8A7DC4, lambda p, xyz, *_: g.cpu.mem_write(p + 80, bytes(g.cpu.mem_read(xyz, 12))))

    def new_part():
        p = g.alloc(5152)
        g.put(p, vt)
        g.put(p + 48, actor)
        g.put(p + 4984, 3)
        g.put(p + 4988, 1)
        return p

    def pose(pc, part, kind):
        g.run(pc, part, actor, kind)
        return g.get(part + 52), bytes(g.cpu.mem_read(part + 64, 44))

    hands = [new_part(), new_part()]
    for i, part in enumerate(hands):
        g.put(actor + 9120 + 4 * i, part)
    for wid, kind, paths in cases:
        g.files[SAVE] = character_save({}, equipment=wid)
        select_character(g, 0)
        expected_carry = (carry or {}).get(kind, 0)
        # Use a different weapon underneath, even for w09.
        backing = 11 if kind == 9 else 9
        g.put(eq + 28, 7 + backing | (1 << 16))
        g.cpu.mem_write(eq + 1236, bytes([backing]))
        insect_before = g.get(hands[1] + 240)
        for i in range(len(paths)):
            p = hands[i]
            g.put(p + 4984, 3)
            g.run(0x288D10, actor, 7 + i, p)
            assert resources[g.get(p + 4996)] == paths[i]
        for i, path in enumerate(paths):
            p = hands[i]
            g.put(args, i)
            g.put(args + 12, 1)  # Stale carry type from the preceding equipment.
            g.put(args + 16, g.get(p + 4996))
            g.put(p + 4984, 5)
            g.thread += 4
            g.run(0x307F18, p, args)
            if i == 0 and len(paths) == 2:
                assert g.get(hands[1] + 5072) == g.run(0x277830, 0, kind, 1)
            assert resources[g.get(p + 240)] == path
            target = g.run(0x277830, 0, kind, i)
            assert g.get(p + 5072) == target and g.get(p + 5112) == expected_carry, (wid, i)
            actual = pose(g.hooks[0x3078B8], p, target)
            g.thread -= 4
            assert g.cpu.mem_read(eq + 1236, 1) == bytes([backing])
            g.cpu.mem_write(eq + 1236, bytes([kind]))
            reference = new_part()
            g.put(reference + 5112, expected_carry)
            expected = pose(g.originals[0x3078B8], reference, target)
            g.cpu.mem_write(eq + 1236, bytes([backing]))
            assert actual == expected, (wid, i, actual, expected)
        if kind == 13:
            assert g.get(hands[1] + 240) == insect_before
            assert r"weapon\test\not_a_kinsect" not in resources.values()

    # Unequipping the SDK item must restore the retail part and carry parameters.
    g.files[SAVE] = character_save({})
    select_character(g, 0)
    g.put(eq + 28, 7 | (1 << 16))
    g.cpu.mem_write(eq + 1236, b"\0")
    g.put(args, 0)
    g.put(args + 12, 0)
    stock = g.alloc(560)
    g.put(args + 16, stock)
    g.run(0x307F18, hands[0], args)
    assert g.get(hands[0] + 240) == stock and g.get(hands[0] + 5072) == 0
    assert pose(g.hooks[0x3078B8], hands[0], 0) == pose(g.originals[0x3078B8], new_part(), 0)


if __name__ == "__main__":
    elf = (ROOT / "research/mhgu/main.elf").read_bytes()
    verify_sockets(boot(elf, character_save({}), order=("registry",)), [])
    models = {}
    cases = []
    for kind in TYPES:
        paths = [rf"weapon\test\w{kind:02}"]
        if kind in (1, 3, 7, 9, 10, 11, 14):
            paths.append(paths[0] + "_off")
        models[kind] = dict(archive=r"arc\test", model=paths[0])
        if len(paths) == 2:
            models[kind]["offhand_model"] = paths[1]
        cases.append((FIRST + kind, kind, paths))
    # An offhand path on a glaive must never replace GU's current insect.
    models[13]["offhand_model"] = r"weapon\test\not_a_kinsect"
    models[0]["pwl"] = dict(carry_type=6)
    models[1]["pwl"] = dict(carry_type=4)  # Only three alternate carry rows exist.
    game, _, _ = setup(elf, models=models)
    # Seed the last GS carry row (GU static initializer 3094D4).
    game.put(0x1887DE0 + 32, 2)
    verify_sockets(game, cases, carry={0: 6})
    print("Stock SDK and 14 high-ID classes: primary/offhand binding, carry poses and retail restore passed")
