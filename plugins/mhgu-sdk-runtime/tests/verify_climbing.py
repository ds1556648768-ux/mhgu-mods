"""Replay GU ledge entry, wall movement and shared knife actions."""
import re
import struct
import sys
import zlib
from pathlib import Path
from unicorn import UC_HOOK_CODE
from unicorn.arm_const import UC_ARM_REG_R1, UC_ARM_REG_S0, UC_ARM_REG_SP

PLUGINS = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(PLUGINS / "great-sword-extreme/tests"))
from verify_style import (
    CHANGE_ACTION, COMMAND_BIND, COMMAND_UPDATE, DECODE, DISPATCH, ENCODE, MANAGER, STYLE_IDS,
    api_for, boot, character_save, hunters, load_registered_style, quest_entries, select_character,
)

WEAPONS = (
    (None, 0, 0x1749A88),
    ("magnet-spike", 0, 0x1749A88), ("tonfa", 0, 0x1749A88),
    ("great-sword-extreme", 0, 0x1749A88), ("sword-shield-extreme", 1, 0x174A354),
    ("long-sword-extreme", 7, 0x174CF64), ("switch-axe-extreme", 8, 0x174D838),
    ("gunlance-extreme", 9, 0x174E110), ("dual-blades-extreme", 11, 0x174F2B4),
)


def motion_lengths(weapon):
    clips = {}
    tag = f"w{weapon:02}"
    for arc, banks in (("com", {b"co_0": 0, b"co_2": 2}), (tag, {tag.encode(): 5})):
        for name, kind, raw in quest_entries(arc + ".arc"):
            bank = banks.get(name.rsplit(b"\\", 1)[-1])
            if kind != 0x76820D81 or bank is None:
                continue
            lmt = zlib.decompress(raw)
            count, = struct.unpack_from("<H", lmt, 6)
            for slot, offset in enumerate(struct.unpack_from(f"<{count}I", lmt, 8)):
                if offset:
                    clips[1000 * bank + slot] = struct.unpack_from("<Ii", lmt, offset + 8)
    return clips


def command_rows(arc, tables, suffix=b"_guild"):
    resources = {name: zlib.decompress(raw) for name, kind, raw in quest_entries(arc)
                 if kind in (0x4B4C2BD3, 0x5139901D)}
    directory = next(raw for name, raw in resources.items() if name.endswith(suffix))
    refs = list(re.finditer(rb"rPlBaseCmd\0(player[\\a-zA-Z\d_]+)\0", directory))
    rows = {}
    for table_id, first in tables:
        count, = struct.unpack_from("<I", directory, refs[first].start() - 22)
        rows[table_id] = [
            (resources[ref[1]], struct.unpack_from("<IfIfIf", directory, ref.end())[1::2])
            for ref in refs[first:first + count]
        ]
    return rows


def install_commands(g, actor, field, first, rows):
    count = max(rows) - first + 1
    directory, tables = g.alloc(120), g.alloc(count * 4)
    g.put(directory + 104, count)
    g.put(directory + 116, tables)
    g.put(actor + field, directory)
    for table_id, commands in rows.items():
        table, entries = g.alloc(24), g.alloc(4 * len(commands))
        g.cpu.mem_write(table, struct.pack("<6I", 0, 0, len(commands), len(commands), 0, entries))
        g.put(tables + (table_id - first) * 4, table)
        for index, (row, times) in enumerate(commands):
            entry, resource = g.alloc(24), g.alloc(124)
            g.put(entries + index * 4, entry)
            g.cpu.mem_write(entry, struct.pack("<3I3f", 0, 1, resource, *times))
            fields = [struct.unpack_from("<H", row, i)[0] for i in (504, 510, 516, 522)]
            args = [struct.unpack_from("<I", row, i)[0] for i in (528, 536, 544, 552)]
            g.cpu.mem_write(resource + 100, struct.pack("<4H4I", *fields, *args))

def create_expanded_hunter(g, manager, slot, actor, source, *, native_kind=None):
    # Run the native factory, equipment binding and base-record constructor.
    # Supply the scene allocator, model builder and computed-stat buffers.
    g.put(manager + 28 + slot * 4, 0)
    g.stub(0x3F8398, lambda *_: 0)
    g.stub(0x22D8B4, lambda _, member, *__: int(member == slot))
    g.stub(0x26FDDC, lambda *_: 1)
    g.stub(0x13EFD7C, lambda dst, size, *_: g.cpu.mem_write(dst, bytes(size)))
    g.stub(0x13EFDD0, lambda dst, src, size, _: g.cpu.mem_write(dst, bytes(g.cpu.mem_read(src, size))))
    g.stub(0x2B33B4, lambda *_: actor)
    for address in (0x2B33F0, 0x288248, 0x27ACD8, 0x26E580, 0x26FC24):
        g.stub(address, lambda *_: 0)
    applied = []
    g.stub(0x276478, lambda kind, owner, equipment, _: applied.append((kind, owner, equipment)))
    assert g.run(0x275A68, manager, slot, 0, source) == actor
    equipment = g.get(actor + 5060)
    assert equipment != source and g.get(equipment + 1292) == actor
    if native_kind is not None:
        assert applied == [(native_kind, actor, equipment)], (native_kind, applied)
        assert g.half(equipment + 28) == 7 + native_kind and g.half(equipment + 30) == 1
        assert g.cpu.mem_read(equipment + 1236, 1) == bytes([native_kind])
        assert g.cpu.mem_read(equipment + 1241, 1) == g.cpu.mem_read(source + 1241, 1)
        return equipment
    assert applied == [(0, actor, equipment)]
    assert g.half(equipment + 28) == 7 and g.half(equipment + 30) == 0
    assert g.cpu.mem_read(equipment + 1236, 1) == bytes(1)
    assert g.cpu.mem_read(equipment + 1241, 1) == bytes(1)
    return equipment


def load_hunter(elf, plugin, weapon, vtable):
    equipment_id = {"magnet-spike": 0x1001, "tonfa": 0x1101, "accel-axe": 0x1201}.get(plugin)
    styles = {weapon: STYLE_IDS[plugin]} if plugin and not equipment_id else {}
    g = boot(elf, character_save(styles, equipment=equipment_id), ("registry",))
    descriptor = None
    if plugin:
        nro = PLUGINS / plugin / "dist" / plugin / "romfs/nativeNX/plugins" / (plugin.replace("-", "_") + ".nro")
        if equipment_id:
            register = g.get(api_for(g, b"mhgu::WeaponRegistryV9", b"WPN9"))
            descriptors = []
            hook = g.cpu.hook_add(
                UC_HOOK_CODE, lambda cpu, *_: descriptors.append(cpu.reg_read(UC_ARM_REG_R1)),
                begin=register, end=register,
            )
            exports = g.load(nro, 0x9200000)
            for callback in ("forge_onLoad", "forge_onInit"):
                g.run(exports[callback], MANAGER)
            g.cpu.hook_del(hook)
            descriptor, = descriptors
        else:
            descriptor = load_registered_style(g, nro)
    select_character(g, 0)
    actor, eq, _ = hunters(g)
    g.cpu.mem_write(eq + 1236, bytes([weapon]))
    g.cpu.mem_write(eq + 1241, bytes(1))
    g.put(actor, vtable)
    backing = None
    if equipment_id:
        manager = g.get(0x1885B58)
        backing = manager + 124
        g.put(backing + 28, 0x00130108)
        g.cpu.mem_write(backing + 1236, b"\x01")
        g.cpu.mem_write(backing + 1241, b"\x05")
        eq = create_expanded_hunter(g, manager, 0, actor, backing)
    g.put(actor + 5068, 1)
    g.put(actor + 240, g.alloc(128))
    g.put(actor + 1188, 1)
    g.cpu.mem_write(actor + 28, struct.pack("<f", 2))
    g.cpu.mem_write(actor + 5078, struct.pack("<h", 100))
    return g, actor, eq, descriptor, backing


def replay(elf, rows, plugin, weapon, vtable):
    g, actor, eq, descriptor, backing = load_hunter(elf, plugin, weapon, vtable)

    def state():
        return g.half(actor + 9478), g.half(actor + 9482)

    def set_action(group, slot):
        g.cpu.mem_write(actor + 9478, struct.pack("<H2xH", group, slot))
        g.put(actor + 4, 0)

    def phase():
        return g.cpu.mem_read(actor + 5, 1)[0]

    def enter_climb():
        count = len(style_ticks)
        g.run(DISPATCH, actor)
        assert len(style_ticks) == count, (plugin, style_ticks[count:])

    style_ticks = []
    if plugin:
        controller = g.style_update(descriptor)
        g.cpu.hook_add(
            UC_HOOK_CODE, lambda *_: style_ticks.append((state(), phase())),
            begin=controller, end=controller,
        )

    # Leave binding, condition evaluation, action routing, and dispatch live.
    # Supply scene probes, playback and the final write of a successful change.
    g.stub(g.originals[CHANGE_ACTION], lambda _, group, slot, flags: set_action(group, slot) or 1)
    motions = []
    for address in (0x281998, 0x281C30, 0x281D08, 0x281A70):
        g.stub(address, lambda _, clip, *__: motions.append(clip))
    g.stub(0x53A058, lambda *_: motions[-1] if motions else 0)
    for address in (0x13EFD70, 0x2A0624, 0x2B72D4, g.get(vtable + 1992), 0x2E08D0, 0x27D5C4,
                    0x3A5ED0, 0x5584A0):
        g.stub(address, lambda *_: 0)
    if weapon == 9:
        g.put(0x1897F78, g.alloc(17600))
    for offset in (752, 756, 808, 812):
        g.stub(g.get(vtable + offset), lambda *_: 0)
    g.put(0x2126504, g.alloc(128))  # Neutral quest camera.
    lengths = motion_lengths(weapon)

    def sample(frame, step=2, *, signal_end=True):
        clip = motions[-1]
        length, loop = lengths[clip]
        packed = g.run(ENCODE, actor, clip)
        assert g.run(DECODE, actor, packed) == clip, (plugin, clip, packed)
        assert packed == (clip // 1000) * 256 + clip % 1000, (plugin, clip, packed)
        end = length - 1
        ended = loop < 0 and frame >= end
        g.cpu.mem_write(actor + 1204, struct.pack("<HB", packed, 4 * (ended and signal_end)))
        previous = min(max(0, frame - step), end)
        g.cpu.mem_write(actor + 1276, struct.pack("<3f", previous, min(frame, end), end))
        g.cpu.mem_write(actor + 5328, struct.pack("<2f", frame, step))

    top = False
    g.stub(0x2A8384, lambda *_: int(top))

    for slot in (8, 9, 10, 11):
        for contact, top in ((True, False), (True, True), (False, False)):
            set_action(1, slot)
            motions.clear()
            g.put(actor + 10096, 64 if contact else 0)
            g.cpu.mem_write(actor + 68, struct.pack("<f", 100))
            g.cpu.mem_write(actor + 10057, b"\1")
            g.put(actor + 5116, 0x40)
            g.put(actor + 5140, 0x80000001)
            enter_climb()
            shoulder = g.get(actor + 5140)
            sample(lengths[motions[-1]][0] - 1)
            g.run(DISPATCH, actor)
            assert shoulder == 0x80000001, (plugin, slot, hex(shoulder))
            if slot == 8:
                assert state() == (1, 9) and motions == [36], (plugin, state(), motions)
            else:
                if not contact or (slot == 9 and top):
                    expected = (4, 5)
                elif slot == 10 and top:
                    expected = (1, 140)
                else:
                    expected = (1, slot)
                assert state() == expected, (plugin, slot, contact, top, state())
                assert motions == {9: [95, 113], 10: [34], 11: [35]}[slot], (plugin, slot, motions)

    top = True
    g.stub(0x2E8C24, lambda _, out, *__: g.put(out, g.get(actor + 68)) or 1)
    # Drive the native height-interpolation phases to the top, then let the
    # original action choose its own grounded exit from the stick sample.
    for slot, height, clips, walk in ((140, 170, [73, 71], 18),):
        for moving in (False, True):
            set_action(1, slot)
            motions.clear()
            g.cpu.mem_write(actor + 10057, bytes(1))
            g.cpu.mem_write(actor + 5136, struct.pack("<h", 120 if moving else 0))
            g.put(actor + 5140, 0)
            g.put(actor + 68, 0)
            g.cpu.mem_write(actor + 11972, struct.pack("<f", height))
            enter_climb()
            start = 0
            for frame in range(0, 240, 2):
                sample(frame - start)
                count = len(motions)
                g.run(DISPATCH, actor)
                if len(motions) != count:
                    start = frame
                if state() != (1, slot):
                    break
            assert state() == ((2, walk) if moving else (1, 0)), (plugin, slot, moving, state())
            assert motions == clips, (plugin, slot, motions)

    # Install complete retail tables so GU evaluates competing rows in order.
    install_commands(g, actor, 9452, 1000, rows)

    def bind(table_id, frame):
        g.run(COMMAND_BIND, actor, table_id, 0)
        g.cpu.mem_write(actor + 5328, struct.pack("<2f", frame, 2))
        g.cpu.mem_write(actor + 1276, struct.pack("<3f", frame, frame, 100))

    # Retail left-stick directions on the wall, with camera and hunter aligned.
    for slot, yaw in ((10, 0x4000), (11, 0xC000), (32, 0), (33, 0x8000)):
        set_action(1, 9)
        g.put(actor + 5140, 0)
        g.put(actor + 5280, 0)
        g.cpu.mem_write(actor + 5132, struct.pack("<2Hh", yaw, 0, 120))
        bind(1015, 0)
        g.run(COMMAND_UPDATE, actor)
        assert state() == (1, slot), (plugin, slot, hex(yaw), state())

    for table_id, frame, source, slot, clip in (
        (1015, 0, (1, 9), 801, 2170), (1018, 42, (1, 34), 809, 2170),
        (1030, 18, (16, 801), 802, 2178), (1031, 26, (16, 802), 806, 2179),
        (1050, 0, (1, 115), 807, 2180),
    ):
        set_action(*source)
        bind(table_id, frame)
        g.cpu.mem_write(actor + 5136, bytes(2))
        g.put(actor + 5140, 1 << 30)
        motions.clear()
        g.run(COMMAND_UPDATE, actor)
        assert state() == (16, slot), (plugin, table_id, state(), slot)
        g.put(actor + 5140, 0)
        g.put(actor + 10096, 64)
        g.run(DISPATCH, actor)
        assert motions == [clip], (plugin, slot, motions)
        sample(lengths[clip][0] - 1)
        g.run(DISPATCH, actor)
        assert state() == ((1, 115) if slot == 807 else (1, 9)), (plugin, slot, state())

    tables = ((2000, 0), (2018, 89), (2019, 90)) if weapon == 0 else ((2000, 0),)
    install_commands(g, actor, 9456, 2000, command_rows(f"w{weapon:02}_m0.arc", tables))
    # GU reloads these directories after hunter creation. Keep the backing
    # equipment intact and let 29B514 select the actual directory by category.
    common, weapon_dir = g.get(actor + 9452), g.get(actor + 9456)
    for address in (0x887648, 0x887660):
        g.stub(address, lambda *_: 0)
    lookups = []

    def directory(_, key, *__):
        lookups.append(key)
        return {21: common, 27 + 6 * weapon: weapon_dir}.get(key, 0)

    g.stub(0x152960, directory)
    g.run(0x29B514, actor)
    assert lookups == [21, 27 + 6 * weapon], (plugin, lookups)
    assert (g.get(actor + 9452), g.get(actor + 9456)) == (common, weapon_dir)
    assert g.cpu.mem_read(eq + 1236, 1) == bytes([weapon])
    g.cpu.hook_del(g.traps.pop(g.originals[CHANGE_ACTION]))
    g.stub(0x53B55C, lambda *_: 0)  # Scene effect lookup during native action cleanup.
    for address in (0x2A8384, 0x2E8C24, 0x2A0624):
        g.cpu.hook_del(g.traps.pop(address))
    # Keep the GU height checks live. Supply a scene ray ahead of the hunter
    # and a separate floor ray underfoot.
    ahead = floor = None

    def ledge_ray(*_):
        contact = g.get(g.cpu.reg_read(UC_ARM_REG_SP) + 4)
        g.cpu.mem_write(contact, bytes([ahead is not None]))
        if ahead is not None:
            g.cpu.reg_write(UC_ARM_REG_S0, struct.unpack("<I", struct.pack("<f", ahead))[0])

    def floor_ray(*_):
        if floor is None:
            return 0
        out = g.get(g.cpu.reg_read(UC_ARM_REG_SP) + 4)
        g.cpu.mem_write(out, struct.pack("<f", floor))
        return 1

    g.stub(0x1813BC, ledge_ray)
    g.stub(0x18192C, floor_ray)
    g.stub(0x181EF0, lambda *_: 0)
    g.stub(0x182374, lambda *_: 0)
    g.stub(0x13EFDE8, lambda *_: g.cpu.reg_write(UC_ARM_REG_S0, 0))
    g.stub(0x13EFDF4, lambda *_: g.cpu.reg_write(UC_ARM_REG_S0, 0x3F800000))
    g.stub(0x281B4C, lambda _, clip, *__: motions.append(clip))
    g.stub(g.get(vtable + 652), lambda *_: 0)
    ray_contact = g.alloc(1)
    # Walk requests depend on the carrier and form. The terrain motions and
    # transitions originate from the GU command and action dispatchers.
    ledges = (
        (True, None, None, [], 30), (True, 320, None, [], 30),
        (True, 100, 137, [5061], 30), (True, 210, 138, [121], 30),
        (True, 290, 139, [122, 121], 30),
        (False, None, None, [], 1), (False, 320, None, [], 1),
        (False, 100, 4, [70], 12), (False, 210, 5, [71], 18),
        (False, 290, 29, [72, 71], 18),
    )
    for drawn, ahead, slot, clips, exit_walk in ledges:
        for walk, delta, moving in ((0, 2., False), (30, 0.5, True)):
            walk = 3 * int(walk != 0) if not drawn else walk
            set_action(2, walk)
            motions.clear()
            g.cpu.mem_write(actor + 28, struct.pack("<f", delta))
            g.put(actor + 68, 0)
            g.put(actor + 4100, 0)
            g.put(actor + 4076, 0)
            g.put(actor + 5280, 0)
            g.cpu.mem_write(actor + 5108, bytes(24))
            g.cpu.mem_write(actor + 5140, bytes(32))
            g.put(actor + 10096, 0)
            g.put(actor + 11956, 0)
            g.cpu.mem_write(actor + 11984, bytes(1))
            g.cpu.mem_write(actor + 10057, bytes([drawn]))
            g.cpu.mem_write(actor + 5132, struct.pack("<H2xh", 0x4000, 120))
            floor = 0
            g.run(DISPATCH, actor)
            table_id = 2000 if drawn else 1001 if walk == 3 else 1000
            assert g.get(actor + 9388) == table_id, (plugin, state(), g.get(actor + 9388))
            g.cpu.mem_write(actor + 1276, struct.pack("<3f", 0, 2, 100))
            g.cpu.mem_write(actor + 5328, struct.pack("<2f", 2, 2))
            if ahead is None:
                # Populate GU's forward-ray cache, then turn toward a place with no ledge.
                g.put(actor + 4076, 0x4000)
                ahead = 210
                g.run(0x2A81DC, actor, ray_contact, 0)
                assert g.cpu.mem_read(ray_contact, 1) == b"\1"
                ahead = None
                g.put(actor + 4076, 0)
            g.run(COMMAND_UPDATE, actor)
            if slot is None:
                if ahead is None:
                    # GU can choose an old hit. Its entry probe must reject
                    # the ledge without starting the rise.
                    assert state() == ((1, 138) if drawn else (1, 5)), state()
                    enter_climb()
                    assert state() == (1, 0), state()
                    assert g.get(actor + 68) == 0
                else:
                    assert state() in ((2, 0), (2, walk), (2, exit_walk)), (plugin, ahead, state())
                continue
            assert state() == (1, slot), (plugin, ahead, state())
            motions.clear()
            enter_climb()
            assert motions == clips[:1] and phase() == 1
            g.cpu.mem_write(actor + 5136, struct.pack("<h", 120 if moving else 0))

            def start_layer(clip):
                # Supply the clip header and initial blend. GU advances the
                # layer with 951A80 and writes the end flag itself.
                packed = g.run(ENCODE, actor, clip)
                assert g.run(DECODE, actor, packed) == clip
                assert packed == (clip // 1000) * 256 + clip % 1000
                length, loop = lengths[clip]
                assert loop < 0
                g.put(actor + 1204, packed | 0x01020000)
                g.put(actor + 1212, 4)
                g.cpu.mem_write(actor + 1264, struct.pack("<8f", 4., 4., 1., 0., 0.,
                                                         length - 1, 0., 1.))

            start_layer(motions[-1])
            top_height = struct.pack("<f", ahead)
            saw_rise = False
            for _ in range(int(220 / delta)):
                g.put(actor + 4100, g.get(actor + 68))
                previous, _, _, _, speed = struct.unpack("<5f", g.cpu.mem_read(actor + 1276, 20))
                # 27B9C8 copies the next playhead and the expected delta for
                # 2DF06C before the actor dispatches its current action.
                g.cpu.mem_write(actor + 5328, struct.pack("<2f", previous, speed * delta + 0.0001))
                if g.cpu.mem_read(actor + 68, 4) == top_height:
                    floor = ahead
                if weapon == 0:
                    g.run(COMMAND_UPDATE, actor)
                count = len(motions)
                enter_climb()
                if state() != (1, slot):
                    break
                if len(motions) != count:
                    start_layer(motions[-1])
                y, = struct.unpack("<f", g.cpu.mem_read(actor + 68, 4))
                saw_rise |= 0. < y < ahead
                g.put(actor + 1292, g.get(actor + 5296))
                g.run(0x2E7AA0, actor, 1)
                g.run(0x2E846C, actor)
                g.run(0x951A80, actor)
            exit_state = (2, exit_walk) if moving else (1, 0)
            assert saw_rise and state() == exit_state, (plugin, ahead, moving, state(), motions)
            assert g.cpu.mem_read(actor + 68, 4) == top_height, (plugin, ahead, state())
            assert motions == clips, (plugin, ahead, motions)
            assert g.cpu.mem_read(eq + 1236, 1) == bytes([weapon])
            if backing is not None and slot == 5:
                # Keep the action GU chose at the crest. Its next movement
                # table must accept the next step even if the stick was released.
                first_ledge = ahead
                ahead = first_ledge + 100
                g.cpu.mem_write(actor + 5136, struct.pack("<h", 120))
                for _ in range(6):
                    # 29B8E8 resets both scene probe caches per hunter update.
                    g.put(actor + 11956, 0)
                    g.cpu.mem_write(actor + 11984, bytes(1))
                    g.run(DISPATCH, actor)
                    g.run(0x951A80, actor)
                    g.run(COMMAND_UPDATE, actor)
                    if state() == (1, 4):
                        break
                assert state() == (1, 4), (plugin, moving, state(), g.get(actor + 9388))
                enter_climb()
                assert phase() == 1 and motions[-1] == 70, (plugin, state(), motions[-1])
                ahead = first_ledge

    if backing is not None:
        assert g.get(backing + 28) == 0x00130108
        assert g.cpu.mem_read(backing + 1236, 1) == b"\x01"
        assert g.cpu.mem_read(backing + 1241, 1) == b"\x05"
    print(f"{plugin or 'SDK only'}: ledge entry, wall movement and recovery passed", flush=True)


if __name__ == "__main__":
    elf = (PLUGINS.parent / "research/mhgu/main.elf").read_bytes()
    rows = command_rows(
        "com_m0.arc", ((1000, 0), (1001, 30), (1015, 106), (1018, 131),
                       (1030, 194), (1031, 199), (1050, 255)),
    )
    for selection in WEAPONS:
        replay(elf, rows, *selection)
