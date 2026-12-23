"""Replay GU 826B4 with the packaged SDK and stock or replacement rEnemyCmd."""
import argparse
import struct
from pathlib import Path
from gu_replay import StrictGame as Game, MANAGER, SDK_NRO

ROOT = Path(__file__).resolve().parents[3]
PREFIX = "app:/nativeNX/enemy/em001_00/main."
UEM001_VTABLE = 0x179ACF8


def directories(image):
    for table in range(21):
        count, rows = struct.unpack_from("<II", image, 16 + 16 * table)
        yield [struct.unpack_from("<II", image, rows + 16 * i) for i in range(count)]


def fixture():
    # One group:slot action. Leave the other twenty tables empty.
    header = b"EMC\0\x04\x08\x12\x20" + struct.pack("<II", 21, 0)
    directory = struct.pack("<4I", 1, 352, 0, 0) + struct.pack("<4I", 0, 352, 0, 0) * 20
    original = header + directory + struct.pack("<4I", 4, 368, 0, 0) + bytes([0, 4, 5, 255])
    return original


def run(image, replacement=None, suffix="emc", expected=None, owned=True, other_files=None):
    g = Game((ROOT / "research/mhgu/main.elf").read_bytes())
    g.grid_hooks = g.grid_hooks | {0x7109C, 0x82F80}
    g.inline_hooks = g.inline_hooks | g.grid_hooks
    mount = g.alloc(4)
    g.cpu.mem_write(mount, b"app\0")
    exports = g.load(SDK_NRO, 0x9000000, {"forge_fs_getRomFsMountPoint": lambda *_: mount})
    for cb in ("forge_onLoad", "forge_onInit"):
        g.run(exports[cb], MANAGER)
    g.io_mount = True
    for ext, data in (other_files or {}).items():
        g.files[PREFIX + ext] = data
    if replacement is not None:
        g.files[PREFIX + suffix] = replacement
    actor, status, resource = [g.alloc(size) for size in (50000, 25000, 192)]
    blob = g.alloc(len(image))
    g.cpu.mem_write(blob, image)
    for i, rows in enumerate(directories(image)):
        if rows:
            entries = g.alloc(4 * (len(rows) + 1))
            g.put(resource + 104 + 4 * i, entries)
            for j, (_, off) in enumerate(rows):
                g.put(entries + 4 * j, blob + off)
    # Populate the class name normally registered at game startup.
    dti = g.run(g.get(UEM001_VTABLE + 20))
    name = g.alloc(16)
    g.cpu.mem_write(name, b"uEm001_00\0")
    g.put(dti + 4, name)
    g.put(actor, UEM001_VTABLE)
    g.put(actor + 5160, status)
    g.put(actor + 30196, resource)
    g.put(actor + 46576, 1)
    g.cpu.mem_write(actor + 29728, bytes([int(owned)]))
    g.stub(g.get(UEM001_VTABLE + 776), lambda *_: 0)
    g.run(0x826B4, actor, count=500_000_000)
    actual = g.get(actor + 29428)
    assert (actual != resource + 104) == (expected is not None), g.logs
    assert g.get(actor + 29432) == g.get(g.get(actual))
    for i, rows in enumerate(directories(expected or image)):
        table = g.get(actual + 4 * i)
        assert bool(table) == bool(rows)
        for j, (size, off) in enumerate(rows):
            pointer = g.get(table + 4 * j)
            assert g.cpu.mem_read(pointer, size) == (expected or image)[off:off+size]
        if rows:
            assert g.get(table + 4 * len(rows)) == 0
    return g, actor


def first_action(g, actor, index=0):
    from unicorn import UC_HOOK_CODE
    from unicorn.arm_const import UC_ARM_REG_R0, UC_ARM_REG_R1, UC_ARM_REG_R2
    # A fixed scene without external target actors. Run the original EMC
    # interpreter and stop once its action handler has decoded group and slot.
    g.put(0x188CA48, g.alloc(256))  # 3F8344 advances the scene RNG at +32.
    empty_record = g.alloc(32)
    g.stub(0x48CBA4, lambda *_: empty_record)
    g.stub(0xC6E14, lambda *_: 0)
    g.stub(0xC46C8, lambda *_: 0)
    g.stub(0x13EFDD0, lambda dst, src, size, _: g.cpu.mem_write(dst, bytes(g.cpu.mem_read(src,size))) or dst)
    targets, trace = [], []
    g.stub(0x862CC, lambda owner, args, mode, _: targets.append((bytes(g.cpu.mem_read(args,4)), mode)) or 0)
    tables = g.get(actor + 29428)
    g.put(actor + 29432, g.get(g.get(tables) + 4 * index))
    g.cpu.mem_write(actor + 29436, bytes([0, index]))

    def dispatch(cpu, *_):
        table, state = g.cpu.mem_read(actor + 29436, 2)
        start = g.get(g.get(tables + 4*table) + 4*state)
        trace.append((table, state, g.get(actor + 29432) - start, cpu.reg_read(UC_ARM_REG_R0)))

    g.cpu.hook_add(UC_HOOK_CODE, dispatch, begin=0x83794, end=0x83794)
    g.run(0x82F80, actor, 0, g.alloc(4), until=0x85A00)
    return trace, targets, (g.cpu.reg_read(UC_ARM_REG_R1), g.cpu.reg_read(UC_ARM_REG_R2))


def pack_fixture(scripts):
    image = bytearray(b"EMC\0\x04\x08\x12\x20" + struct.pack("<II", 21, 0) + bytes(21*16))
    for i, rows in enumerate(scripts):
        directory = len(image)
        struct.pack_into("<II", image, 16 + i*16, len(rows), directory)
        image.extend(bytes(len(rows)*16))
        for j, data in enumerate(rows):
            struct.pack_into("<II", image, directory+16*j, len(data), len(image))
            image.extend(data)
        image.extend(bytes((-len(image))%4))
    return bytes(image)


def control_flow():
    # tbl0[0] checks the current target, then calls state 1. Its macro
    # contains a 0x20 too. Both nested scripts must finish before the caller attacks.
    scripts = [[bytes.fromhex("48 01 00 00 00 00 20 01 00 04 05 ff"), bytes.fromhex("14 00 ff")],
               [bytes.fromhex("20 00 ff")]] + [[] for _ in range(19)]
    image = pack_fixture(scripts)
    expected = first_action(*run(image))
    loaded = first_action(*run(image, image, expected=image))
    assert loaded == expected
    source = b"""version 1; species 1;
        state { follow_target = 1; }
        think {
            state[0] { self.check_current_target(); self.select_target(TargetSlot::Primary, TargetFilter::PlayerOrPalico,0,0); run state.follow_target; action[4:5](); }
            state.follow_target { followup(); }
        }
        fn followup() { advance 0; }"""
    assert first_action(*run(image, source, "em", image)) == expected
    trace, targets, action = loaded
    assert [(table, slot, op) for table, slot, _, op in trace] == [
        (0, 0, 0x48), (0, 0, 1), (0, 0, 0x20), (0, 1, 0x14),
        (1, 0, 0x20), (1, 0, 0xff), (0, 1, 0xff), (0, 0, 0),
    ], trace
    assert targets == [(bytes(4), 1)] and action == (4, 5)


def named_functions():
    # outer is declared first, but inner reserves slot zero. Its explicit
    # return skips action 4:8 and resumes inside outer at action 4:7.
    scripts = [[bytes.fromhex("14 01 00 04 05 ff")],
               [bytes.fromhex("ff 00 04 08 ff"), bytes.fromhex("14 00 00 04 07 ff")]]
    image = pack_fixture(scripts + [[] for _ in range(19)])
    source = b"""version 1; species 1;
        state[0] { outer(); action[4:5](); }
        fn outer() { inner(); action[4:7](); }
        @slot(0) fn inner() { return; action[4:8](); }"""
    trace, _, action = first_action(*run(image, source, "em", image))
    assert [(table, slot, op) for table, slot, _, op in trace] == [
        (0, 0, 0x14), (1, 1, 0x14), (1, 0, 0xff), (1, 1, 0),
    ], trace
    assert action == (4, 7)


def repeat_flow():
    # The stock 31 FF handler decrements its count and rewinds to the saved PC.
    script = bytes.fromhex("31 00 01 02 64 07 31 ff 65 00 65 01 07 00 04 06 65 ff ff")
    image = pack_fixture([[script]] + [[] for _ in range(20)])
    source = b"""version 1; species 1; think { state[0] {
        repeat RepeatMode::Count 2 { script.local_value = 7; }
        if script.local_value == 7 { action[4:6](); }
    } }"""
    result = first_action(*run(image, source, "em", image))
    assert result == first_action(*run(image))
    assert [op for _, _, _, op in result[0]] == [0x31,0x64,0x31,0x64,0x31,0x65,0], result
    assert result[2] == (4,6)


def scoped_script_values():
    script = bytes.fromhex("5a 02 0b 3c 07 60 03 5b 00 02 5b 01 0b 3d 00 3d 01 07 "
                           "5e 00 00 04 07 5e ff 3d ff 5b ff 00 04 05 ff")
    image = pack_fixture([[script]] + [[] for _ in range(20)])
    source = b"""version 1; species 1; state[0] {
        self.script_vars[2] = 11; script.state_parameter = 7; script.repeat_counter = 3;
        if self.script_vars[2] == 11 { if script.state_parameter == 7 {
            if self.at_next_area() { action[4:7](); }
        } }
        action[4:5]();
    }"""
    for next_area, destination, expected in [(2, 4, 7), (4, 2, 5)]:
        g, actor = run(image, source, "em", image)
        g.cpu.mem_write(actor + 4180, bytes([2]))
        g.cpu.mem_write(actor + 29688, bytes([next_area, destination]))
        assert first_action(g, actor)[2] == (4, expected)
        assert g.cpu.mem_read(actor + 0x7304, 1) == bytes([7])
        assert g.cpu.mem_read(actor + 0x7305 + 2, 1) == bytes([11])
        assert g.cpu.mem_read(g.get(actor + 5160) + 0x5CCB, 1) == bytes([3])


def target_counter():
    script = bytes.fromhex("86 00 00 04 07 86 ff 00 04 05 ff")
    image = pack_fixture([[script]] + [[] for _ in range(20)])
    source = b"""version 1; species 1; state[0] {
        if self.target_counter_clear() { action[4:7](); } action[4:5]();
    }"""
    for species, target_kind, count, expected in [(1, 1, 0, 7), (1, 1, 2, 5), (1, 1, -1, 7),
                                                   (2, 1, 2, 7), (1, 2, 2, 7)]:
        g, actor = run(image, source, "em", image)
        manager = g.alloc(0x3000)
        g.put(0x1851FE0, manager)
        status = g.get(actor + 5160)
        g.cpu.mem_write(status + 560, bytes([target_kind]))
        g.cpu.mem_write(status + 564, bytes([2]))
        # Four species rows, with four signed player counters per row.
        g.cpu.mem_write(manager + 0x28E6, struct.pack("<H4b", species, 0, 0, count, 0))
        assert first_action(g, actor)[2] == (4, expected), (species, target_kind, count)


def species_query():
    script = bytes.fromhex("6f 00 02 6f 01 02 00 04 07 6f 02 00 04 06 6f ff ff")
    image = pack_fixture([[script]] + [[] for _ in range(20)])
    source = b"""version 1; species 1; state[0] {
        if self.query(2) == AreaPair::Matched {
            action[4:7]();
        } else { action[4:6](); }
    }"""
    for stage, area, expected in [(11, 5, 7), (182, 8, 7), (182, 5, 6)]:
        g, actor = run(image, source, "em", image)
        g.cpu.mem_write(actor + 4179, bytes([stage, area]))
        assert first_action(g, actor)[2] == (4, expected), (stage, area)


def query_variant_and_area_route():
    script = bytes.fromhex("6f 00 0c 6f 01 01 92 00 92 01 04 54 00 00 04 07 "
                           "54 02 00 04 06 54 ff 92 ff 6f ff 00 04 05 ff")
    image = pack_fixture([[script]] + [[] for _ in range(20)])
    source = b"""version 1; species 1; state[0] {
        if self.query(12) {
            if self.variant == 4 {
                if self.has_cross_area_route() { action[4:7](); }
                else { action[4:6](); }
            }
        }
        action[4:5]();
    }"""
    for flag, variant, route, expected in [(0,4,1,5), (1,3,1,5), (1,4,0,6), (1,4,1,7)]:
        g, actor = run(image, source, "em", image)
        private = g.alloc(256)
        g.put(actor + 51904, private)
        g.cpu.mem_write(private + 128, bytes([flag]))
        g.cpu.mem_write(actor + 46581, bytes([variant]))
        g.cpu.mem_write(actor + 29684, bytes([route]))
        assert first_action(g, actor)[2] == (4, expected), (flag, variant, route)


def native_action_rewrite(g, actor):
    from unicorn import UC_HOOK_CODE
    from unicorn.arm_const import UC_ARM_REG_R1, UC_ARM_REG_R2, UC_ARM_REG_R6, UC_ARM_REG_R10
    assert 0x764B4 not in g.hooks
    assert g.cpu.mem_read(0x764B4, 8) == bytes.fromhex("09 00 a0 e1 33 ff 2f e1")
    # Use the original uEm001_00 virtual implementation. Set its private flag
    # and stub only the external target reset and the low-health query.
    private = g.alloc(256)
    g.put(actor + 51904, private)
    g.cpu.mem_write(private + 128, bytes([1]))
    g.stub(0xC46C8, lambda *_: 0)
    g.stub(0x817A4, lambda *_: 0)
    trace = []

    def iteration(cpu, *_):
        trace.append(tuple(cpu.mem_read(cpu.reg_read(reg), 1)[0] for reg in (UC_ARM_REG_R1, UC_ARM_REG_R2)))

    g.cpu.hook_add(UC_HOOK_CODE, iteration, begin=0x764B4, end=0x764B4)
    g.run(g.hooks[0x76154], actor, 2, 7, 1, 0, until=0x764DC)
    assert trace == [(2, 7), (2, 8)], trace
    assert (g.cpu.reg_read(UC_ARM_REG_R6) & 255, g.cpu.reg_read(UC_ARM_REG_R10) & 255) == (2, 8)


def health_ratio_branches():
    script = bytes.fromhex("5f 00 5f 01 28 00 04 07 5f ff 00 04 05 ff")
    image = pack_fixture([[script]] + [[] for _ in range(20)])
    source = b"""version 1; species 1; state[0] {
        if self.health_ratio() <= 40% { action[4:7](); } action[4:5]();
    }"""
    for current, native_action in [(80, 7), (81, 7), (82, 5)]:
        g, actor = run(image, source, "em", image)
        g.cpu.mem_write(g.get(actor + 5160) + 880, struct.pack("<ii", current, 200))
        assert first_action(g, actor)[2] == (4, native_action)


if __name__ == "__main__":
    ap = argparse.ArgumentParser()
    ap.add_argument("--profile", type=Path, help="exported uEm001_00 .emc file with a sibling .em source")
    args = ap.parse_args()
    image = fixture()
    edited = image[:-2] + bytes([6, 255])
    native_action_rewrite(*run(image))
    em = b"version 1; species 1; state[0] { action[4:6](); }"
    assert first_action(*run(image, em, "em", edited, other_files={"emc": image}))[2] == (4, 6)
    obsolete = em + b" remap { on action[2:7] => replace(action[4:6]); }"
    native_action_rewrite(*run(image, obsolete, "em"))
    run(image, em.replace(b"species 1", b"species 2"), "em")
    run(image, em, "em", owned=False)
    run(image, b"EMC\0", "emc")
    control_flow()
    named_functions()
    repeat_flow()
    scoped_script_values()
    target_counter()
    health_ratio_branches()
    species_query()
    query_variant_and_area_route()
    native_action_rewrite(*run(image, em, "em", edited))
    native_action_rewrite(*run(image, edited, expected=edited))
    too_short = bytearray(image)
    struct.pack_into("<I", too_short, 16, 0)
    run(image, bytes(too_short))
    # A live continuation keeps its old script after the source disappears.
    # Reusing the same address after native destruction must resolve afresh.
    g, actor = run(image, em, "em", edited)
    old_tables = g.get(actor + 29428)
    g.stub(0xC9D98, lambda *_: 0)
    g.files[PREFIX + "em"] = obsolete
    g.run(g.hooks[0xC9D98], actor)
    assert g.run(0x7109C, actor) == old_tables
    g.files[PREFIX + "em"] = b"version 1; species 1; fn unused() {}"
    g.run(g.hooks[0xC9D98], actor)
    assert g.run(0x7109C, actor) == old_tables
    del g.files[PREFIX + "em"]
    assert g.run(0x7109C, actor) == old_tables
    g.run(g.hooks[0xC9D98], actor)
    assert g.run(0x7109C, actor) == g.get(actor + 30196) + 104
    run(image, em.replace(b"action[4:6]()", b"unknown()"), "em")
    if args.profile:
        payload = args.profile.read_bytes()
        src = args.profile.with_suffix(".em").read_bytes()
        from_source = run(payload, src, "em", payload)
        for index in (12, 30):
            stock = first_action(*run(payload), index)
            restored = first_action(*run(payload, payload, expected=payload), index)
            assert restored == stock and stock[0] and stock[2] == (4,24)
            if index == 12:
                assert first_action(*from_source, index) == stock

    print("GU EMC initialization, control flow, species query, native slot 127 action dispatch and fallbacks passed")
