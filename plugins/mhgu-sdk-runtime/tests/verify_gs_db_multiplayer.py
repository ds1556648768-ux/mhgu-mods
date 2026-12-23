"""Run W00/W11 netPlAction and the receiving game's weapon and damage dispatchers."""
import itertools
import math
import re
from unicorn import arm_const as arm
import struct
import sys
import zlib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(ROOT / "plugins/great-sword-extreme/tests"))
from damage_target import damage_target
from verify_style import (
    DISPATCH, ENCODE, STYLE_IDS, bind_motion_headers, boot, character_save,
    load_registered_style, quest_entries,
)


def network_scene(weapon, name, vtable, *, resources=None, motion_headers=False):
    g = boot((ROOT / "research/mhgu/main.elf").read_bytes(), character_save({weapon: STYLE_IDS[name]}), ("registry",))
    nx = ROOT / "plugins" / name / "dist" / name / "romfs/nativeNX"
    if weapon == 1:
        g.inline_hooks.add(0x116D464)
    desc = load_registered_style(g, nx / "plugins" / (name.replace("-", "_") + ".nro"))
    def half(addr, value):
        g.cpu.mem_write(addr, struct.pack("<H", value))
    def number(addr, value):
        g.cpu.mem_write(addr, struct.pack("<f", value))
    def zero(*_):
        return 0
    manager, session, packet = [g.alloc(n) for n in (12508, 128, 200)]
    g.put(0x1885B58, manager)
    g.put(0x188CA48, session)
    for pc in (0x2AC690, 0x2E9B7C, 0x27C8F8, 0xE6890, 0x2827B4, 0x227B3C, 0x280548,
               0x2FFC1C, 0x2FF984, 0xE174C, 0x282FD8, 0x2A2560, 0x887648, 0x887660,
               0x2B76CC, 0x2864C4, 0x2A264C):
        g.stub(pc, zero)
    for vt in (164, 884, 1132, 348, 376, 508, 2020, 2024, 612, 1828, 1356, 1992):
        g.stub(g.get(vtable + vt), zero)
    for addr in (0x2A2444, g.get(vtable + 136)):
        g.stub(addr, lambda *_: 1)
    g.stub(0x13EFDC4, lambda p, n, *_: g.cpu.mem_write(p, bytes(n)))
    g.stub(0x53A06C, lambda p, _, req, __: half(p + 1204, req & 65535) or 1)
    seq = itertools.count(1)
    g.stub(0x16B920, lambda *_: next(seq))
    for pc in (0x7AF3A0, 0x7AF37C):
        g.stub(pc, lambda size, *_: g.alloc(size))

    # Imported trigonometry for GU's oriented blade shapes.
    for pc, fn in ((0x13EFDE8, math.sin), (0x13EFDF4, math.cos)):
        def trig(*_, fn=fn):
            angle, = struct.unpack("<f", struct.pack("<I", g.cpu.reg_read(arm.UC_ARM_REG_S0)))
            bits, = struct.unpack("<I", struct.pack("<f", fn(angle)))
            g.cpu.reg_write(arm.UC_ARM_REG_S0, bits)
        g.stub(pc, trig)

    def resource(data):
        obj, raw, vt = [g.alloc(n) for n in (112, len(data), 80)]
        g.cpu.mem_write(raw, data)
        g.put(obj, vt)
        g.put(obj + 80, 1)
        g.put(obj + 100, raw)
        return obj, raw, vt

    files = {kind: zlib.decompress(blob)
             for _, kind, blob in quest_entries(f"w{weapon:02}.arc")
             if kind in (0x4E2EF008, 0x5653C1B0)}
    hdp, raw, vt = resource(files[0x4E2EF008])
    g.put(vt + 64, 0x270D8C)
    g.put(vt + 68, 0x270D98)
    g.put(hdp + 104, raw + 16)
    def shape(data):
        obj, _, vt = resource(data)
        assert g.run(0x16A1D8, obj) == 1
        getter = g.alloc(4)
        g.stub(getter, lambda obj, i, *_: g.get(g.get(obj + 104) + 4*i))
        g.put(vt + 68, getter)
        return obj
    stock = shape(files[0x5653C1B0])
    rm, rvt, loader = [g.alloc(n) for n in (16, 64, 4)]
    g.put(0x2126A64, rm)
    g.put(rm, rvt)
    g.put(rvt + 48, loader)
    shapes = {path: shape(path.read_bytes()) for path in (nx / "player/hit").rglob("*.hts")}
    def load(_, kind, name, flags):
        path = nx / g.string(name).replace("\\", "/")
        if kind == 0x2125210:
            raw = path.with_suffix(".lmt").read_bytes()
            count = struct.unpack_from("<H", raw, 6)[0]
            obj, header, _ = resource(raw[:8 + 4*count])
            if motion_headers:
                bind_motion_headers(g, header, raw)
            return obj
        if kind == 0x1857810:
            return shapes[path.with_suffix(".hts")]
        return resources.get(kind, 0) if resources is not None else 0
    g.stub(loader, load)
    def hunter(slot):
        actor, eq = g.alloc(14000), g.alloc(1600)
        g.put(actor, vtable)
        g.put(actor + 5060, eq)
        half(eq + 800, 100)
        g.cpu.mem_write(eq + 1236, bytes([weapon]))
        g.cpu.mem_write(actor + 4177, bytes([slot]))
        g.put(actor + 240, g.alloc(128))
        number(actor + 28, 2)
        number(actor + 1284, 240)
        half(actor + 5078, 100)
        g.put(actor + 12696, hdp)
        g.put(actor + 12700, stock)
        for hand in (12320, 12504):
            g.run(0x1687A8, actor + hand)
        return actor
    local, guest, second, sender = [hunter(i) for i in (0, 1, 2, 1)]
    g.cpu.mem_write(g.get(local + 5060) + 1236, b"\x08")
    for index, actor in enumerate((local, guest, second)):
        g.put(manager + 28 + index*4, actor)
    monster, status, _, _, collision, credit = damage_target(g, vtable)

    return g, nx, desc, manager, session, packet, local, guest, second, sender, (monster, status, collision, credit)


def replay(weapon, name, vtable):
    g, nx, desc, manager, _, packet, local, guest, second, sender, target = network_scene(
        weapon, name, vtable
    )
    monster, status, collision, credit = target

    def half(addr, value):
        g.cpu.mem_write(addr, struct.pack("<H", value))

    def number(addr, value):
        g.cpu.mem_write(addr, struct.pack("<f", value))

    def zero(*_):
        return 0

    def receive(actor, move, bits=None, flags=0):
        half(sender + 9478, 16)
        half(sender + 9482, 0x8000 + move)
        g.run(0x1FED90, packet, sender, flags)
        assert g.half(packet + 56) == 0x8000 + move
        if bits is not None:
            g.put(packet + 16, g.get(packet + 16) | ((8 | bits) << 16))
        g.run(0x1FF308, packet, actor)
        assert g.half(actor + 9482) == 0x8000 + move
        number(actor + 1280, 0)
        g.run(0x282DA8, actor)
        assert g.cpu.mem_read(actor + 5, 1) == b"\1"
    def hit_frame(actor, frame, hand):
        number(actor + 1280, frame)
        g.run(0x282DA8, actor)
        hit = actor + hand
        assert g.get(hit + 12) == actor and g.half(hit + 56) > 0, (name, frame, hand)
        serial = g.half(hit + 52)
        g.run(0x282DA8, actor)
        assert g.half(hit + 52) == serial
        return hit

    for actor in (guest, second):
        receive(actor, 0, 0)
        assert g.half(actor + 1204) == (1406 if weapon == 0 else 1401)
    for index, actor in enumerate((guest, second), 1):
        hit = hit_frame(actor, 0, 12320)
        mapping, matrices = g.alloc(256), g.alloc(512)
        g.put(actor + 1176, mapping)
        g.put(actor + 1172, matrices)
        g.cpu.mem_write(mapping, bytes([1])*256)
        g.cpu.mem_write(matrices + 176, struct.pack("<16f",1,0,0,0,0,1,0,0,0,0,1,0,10,90,100*index,1))
        g.put(collision + 10288, 0)
        assert g.run(0x1696FC, hit) > 0
        xyz = g.cpu.mem_read(collision + 8248, 12)
        g.cpu.mem_write(collision + 28, struct.pack("<B3xf", 1, 2) + bytes(xyz))
        before = g.get(status + 880)
        g.run(0x16C0C0, collision, hit, monster)
        damage = g.half(status + 1160)
        assert damage > 0 and credit[-1] == (0, index, damage), credit
        g.run(0x97DDC, monster)
        assert g.get(status + 880) == before - damage
        g.run(0x9D67C, monster)
    if weapon == 0:
        for flags in (0x80, 0):
            receive(guest, 58, 4, flags)
            assert g.run(0x2A263C, guest) == int(flags != 0)
        for actor, level in ((guest, 3), (second, 0)):
            receive(actor, 29, level)
            row = (3, 91, 92, 93)[level]
            data = (ROOT / "plugins" / name / "target/assets/great_sword.fgsa").read_bytes()
            offset, = struct.unpack_from("<I", data, 12)
            expected, = struct.unpack_from("<H", data, offset + 40*row + 4)
            assert g.half(hit_frame(actor, 32, 12320) + 56) == expected
            if level == 0:
                expected_base = expected
    else:
        for actor, mode in ((guest, 7), (second, 1)):
            receive(actor, 0, mode)
            for hand in (12320, 12504):
                hit = hit_frame(actor, 8, hand)
                base = g.half(hit + 56)
                # The fixture omits the HDP adjustment trampoline in 2B76CC.
                # Execute its built w11 detour for each emitted contact.
                row = g.alloc(56)
                g.run(g.hooks[0x11BAD38], actor, hit, row, 1)
                assert g.half(hit + 56) == int(base * (1.45 if mode == 7 else 1.35))
    if weapon == 0:
        # A peer can still be in the charge action slot after GU changes the pose.
        receive(guest, 19, 0)
        for frame in range(34, 104):
            number(guest + 1280, frame)
            g.run(0x282DA8, guest)
        part, channels = g.alloc(5200), g.alloc(8)
        g.put(part + 5076, 1)
        g.run(g.hooks[0x30A8B0], part, 0, guest, *(channels + n for n in range(6)))
        assert list(g.cpu.mem_read(channels, 6)) == [1, 0, 0, 0, 0, 1]
        half(guest + 1204, 0x0501)  # GU's packed idle motion 5001
        g.run(g.hooks[0x30A8B0], part, 0, guest, *(channels + n for n in range(6)))
        assert list(g.cpu.mem_read(channels, 6)) == [1, 0, 1, 0, 0, 0]

        # Two concurrent Radiance emitters must expand at their own world
        # origins even after both peers have submitted their first wave.
        for i, actor in enumerate((guest, second), 1):
            receive(actor, 59)
            number(actor + 64, 300 * i)
            number(actor + 1280, 82)
            g.run(0x282DA8, actor)
            assert g.half(actor + 1204) == 1465
            number(actor + 1280, 84)
            g.run(0x282DA8, actor)
        for i, actor in enumerate((guest, second), 1):
            g.put(collision + 10288, 0)
            assert g.run(0x1696FC, actor + 12320) == 1
            x, = struct.unpack("<f", g.cpu.mem_read(collision + 8248, 4))
            assert x == 300*i, x
    else:
        # The five strip render callbacks use distinct model paths per hunter.
        fx = nx / "effect/frontier_db"
        local_pel = (fx / "particles.pel").read_bytes()
        strip_layers = {}
        for layer in set(re.findall(rb"frontier_db\\(e\d+)\0", local_pel)):
            channels = set(re.findall(rb"frontier_db\\m50([1-5])\0", (fx / (layer.decode() + ".efl")).read_bytes()))
            if channels:
                strip_layers[layer.decode()] = channels
        assert set().union(*strip_layers.values()) == {b"1", b"2", b"3", b"4", b"5"}
        for slot, prefix in enumerate("abcd", 1):
            pel = (fx / f"peer{slot}.pel").read_bytes()
            for layer_name, channels in strip_layers.items():
                layer = prefix + layer_name[1:]
                assert (layer.encode() + b"\0") in pel
                peer_layer = (fx / (layer + ".efl")).read_bytes()
                for channel in channels:
                    model = f"m5{slot}{channel.decode()}"
                    assert (model.encode() + b"\0") in peer_layer
                    assert all((fx / (model + ext)).is_file() for ext in (".mod", ".mrl"))

    # Execute the sending NRO as a local player, then deliver its packet to
    # a receiver using w08. Neither the charge tier nor demon mode is inferred.
    g.put(manager + 28, sender)
    move = 57 if weapon == 0 else 65
    half(sender + 9478, 16)
    half(sender + 9482, 0x8000 + move)
    g.cpu.mem_write(sender + 5, b"\0")
    g.cpu.mem_write(sender + 10057, b"\1")
    g.put(sender + 1188, 1)
    g.run(g.style_update(desc), sender, g.alloc(40))
    outgoing = 29 if weapon == 0 else 0
    half(sender + 9482, 0x8000 + outgoing)
    g.run(g.hooks[0x1FED90], packet, sender, 0)
    expected = 3 if weapon == 0 else 1
    assert g.get(packet + 16) >> 16 & 15 == 8 + expected
    g.put(manager + 28, local)
    g.run(g.hooks[0x1FF308], packet, guest)
    g.run(0x282DA8, guest)
    if weapon == 11:
        assert g.cpu.mem_read(guest + 13168, 1)[0] & 3 == 1
    # Reusing a departed slot with the same actor address must start clean.
    g.put(manager + 32, 0)
    g.stub(g.originals[0x282DA8], zero)
    g.run(g.hooks[0x282DA8], local)
    g.cpu.hook_del(g.traps.pop(g.originals[0x282DA8]))
    g.put(manager + 32, guest)
    receive(guest, outgoing)
    if weapon == 0:
        assert g.half(hit_frame(guest, 32, 12320) + 56) == expected_base
    assert g.get(local + 12320 + 12) != guest
    print(name, "two peers in a mixed-weapon room, native packet, motion, hit ownership and monster HP passed")


def press_guard(g, local):
    # Resolve the configured shoulder through GU's common and w00 mappers.
    shoulder = g.run(0x65F93C)
    g.cpu.mem_write(local + 5108, struct.pack("<3H", shoulder, 0, shoulder))
    g.run(0x27CA28, local)
    g.run(0x1160058, local)
    assert g.run(0x285E2C, local, 70) == 1
    g.run(DISPATCH, local)
    g.cpu.mem_write(local + 5108, bytes(6))
    g.cpu.mem_write(local + 5140, bytes(32))


def guard_room(slot):
    # One independent GU instance per local hunter. The session owns the local
    # index, including when the first hunter in the collision loop is a peer.
    vtable = 0x1749A88
    g, _, _, manager, session, packet, local, *actors, target = network_scene(
        0, "great-sword-extreme", vtable, motion_headers=True
    )
    actors.insert(slot, local)
    g.put(session + 28, 5)
    g.put(session + 48, slot)
    g.put(0x188C670, g.alloc(28000))
    g.stub(0x55D2B4, lambda *_: 0)  # No UI panel intercepts the shoulder.
    g.cpu.mem_write(g.get(0x1897F78) + 17518, bytes([slot % 2]))
    for index, actor in enumerate(actors):
        g.put(manager + 28 + 4 * index, actor)
        g.cpu.mem_write(g.get(actor + 5060) + 1236, b"\0")
        g.cpu.mem_write(actor + 64, struct.pack("<3f", 60 * index - 90, 0, 0))
        g.cpu.mem_write(actor + 4177, bytes([index]))
        g.put(actor + 5068, int(index == slot))
        g.put(actor + 1188, 1)
        g.cpu.mem_write(actor + 10057, b"\1")
        g.cpu.mem_write(actor + 5088, struct.pack("<f", 900))
    assert g.run(0x276278, manager) == local

    # Ordinary 32:0 packets use stock animations until netPlData identifies
    # the sender's style. Keep the real 202894 -> 274400 room update.
    process, profile = g.alloc(128), g.alloc(1472)
    for pc in (0x26E580, 0x4D31E8, 0x4D399C, 0x26FC24, 0x561F44):
        g.stub(pc, lambda *_: 0)
    g.stub(0x26E600, lambda dst, src, *_: g.cpu.mem_write(dst, bytes(g.cpu.mem_read(src, 1376))))
    g.stub(0x26FDE8, lambda eq, ready, *_: g.put(eq + 1288, ready))
    g.stub(0x26FDDC, lambda eq, *_: g.get(eq + 1288))
    for pc in (0x13EFE3C, 0x13EFDD0, 0x13EFFC8):
        g.stub(pc, lambda dst, src, n, _: g.cpu.mem_write(dst, bytes(g.cpu.mem_read(src, n))))
    g.put(profile + 1400, 0x4D700000 | STYLE_IDS["great-sword-extreme"] << 4)
    for index in range(len(actors)):
        if index != slot:
            g.run(0x202894, process, profile, index)

    # Keep GU's encoder and motion setter for both 32:0 and the private clips.
    for pc in (0x280548, 0x53A06C, 0x2A2444, 0x2A2560, 0x2E9B7C):
        g.cpu.hook_del(g.traps.pop(pc))
    g.stub(0x285F68, lambda *_: 0)  # Let 2E9B7C bind the style's guard commands.
    for pc in (0x19998, g.get(vtable + 664)):
        g.stub(pc, lambda *_: 0)

    # Capture the packets GU actually sends from 2AB670 via 1FFBF8.
    channel, sent = g.alloc(128), []
    g.cpu.hook_del(g.traps.pop(0x227B3C))
    g.stub(0x227B3C, lambda _, kind, *_args: channel if kind == 0 else 0)

    def capture(_channel, _dest, data, _kind):
        sent.append(bytes(g.cpu.mem_read(data, 168)))
        return 1

    g.stub(g.originals[0x9FC3D8], capture)

    def receive(peer, event):
        g.cpu.mem_write(packet, event)
        g.run(0x1FF308, packet, peer)
        g.run(DISPATCH, peer)

    g.cpu.mem_write(local + 9478, struct.pack("<H2xH", 1, 0))
    g.cpu.mem_write(local + 1204, struct.pack("<H", g.run(ENCODE, local, 5001)))
    g.cpu.mem_write(local + 5, b"\1")
    press_guard(g, local)
    g.run(DISPATCH, local)
    assert len(sent) == 1 and struct.unpack_from("<HH", sent[0], 54) == (32, 0)
    assert g.run(0x53A058, local) == 5005 and g.get(local + 9488) & 16
    g.cpu.mem_write(local + 1280, struct.pack("<f", 8))
    return g, actors, receive, sent, target


def monster_guard_hit(g, actors, target, radius=100):
    # One attack sphere against four hunter capsules. GU tests eligibility,
    # assigns the hit serial, writes the incoming damage and resolves the guard.
    monster, status, collision, _ = target
    hit, resource, vtable, group, rows, getter = [g.alloc(n) for n in (184, 4, 72, 12, 4, 4)]
    g.put(collision + 8224, hit)
    g.put(hit + 132, resource)
    g.put(resource, vtable)
    g.put(vtable + 68, getter)
    g.stub(getter, lambda *_: group)
    g.put(group + 4, 1)
    g.put(group + 8, rows)
    g.put(rows, resource)
    for index, actor in enumerate(actors):
        g.put(actor + 12896, index)
        x, y, z = struct.unpack("<3f", g.cpu.mem_read(actor + 64, 12))
        assert x == 60 * index - 90
        capsule = struct.pack("<B3x7f", 2, 50, x, y + 50, z, x, y + 100, z)
        g.cpu.mem_write(collision + 28 + 32 * index, capsule)
    g.cpu.mem_write(collision + 8240, struct.pack("<B3x4f", 1, radius, 0, 50, 75))
    g.cpu.mem_write(hit + 5, bytes([1, 255, 0, 1]))
    g.put(hit + 12, monster)
    g.cpu.mem_write(hit + 16, b"\1")
    g.cpu.mem_write(hit + 52, struct.pack("<HHHB", 1234, 0, 35, 1))
    g.cpu.mem_write(hit + 109, b"\2")
    g.cpu.mem_write(status + 438, struct.pack("<H", 123))
    g.cpu.mem_write(status + 900, struct.pack("<f", 1))
    for pc in (0x13EFD7C, 0x13EFDAC):
        g.stub(pc, lambda dst, n, *_: g.cpu.mem_write(dst, bytes(n)))
    for pc in (g.get(g.get(actors[0]) + 152), 0x17FC78, 0x5CEB4, 0x258FFC):
        g.stub(pc, lambda *_: 0)
    # Let GU resolve the incoming direction from the monster's pose.
    descriptor, get_type = g.alloc(20), g.alloc(4)
    g.put(g.get(monster) + 20, get_type)
    g.put(descriptor + 4, g.get(0x1898674))
    g.stub(get_type, lambda *_: descriptor)
    g.put(monster + 4076, 0x8000)
    g.cpu.hook_del(g.traps.pop(g.originals.get(0x16DA88, 0x16DA88)))
    g.run(0x16B15C, collision)


def guard_sample(g, actor, frame):
    dt, = struct.unpack("<f", g.cpu.mem_read(actor + 28, 4))
    g.cpu.mem_write(actor + 1276, struct.pack("<2f", frame + dt, frame))
    g.run(DISPATCH, actor)


def replace_pose(g, actor, request, frame=0):
    # GU 281998 changes the model layer without issuing a new action.
    g.cpu.reg_write(arm.UC_ARM_REG_S0, 0)
    g.cpu.reg_write(arm.UC_ARM_REG_S1, struct.unpack("<I", struct.pack("<f", frame))[0])
    g.run(0x281998, actor, request)


def check_idle_correction(g, actor):
    before = bytes(g.cpu.mem_read(actor + 1280, 8))
    packed = g.half(actor + 1204)
    replace_pose(g, actor, 5001)
    assert g.run(0x53A058, actor) == 5001
    g.run(DISPATCH, actor)
    assert g.half(actor + 1204) == packed and g.cpu.mem_read(actor + 1280, 8) == before


def verify_guard_network():
    rooms = [guard_room(index) for index in range(4)]
    packets = [sent for _, _, _, sent, _ in rooms]
    for slot, (g, actors, receive, sent, target) in enumerate(rooms):
        local = actors[slot]
        g.cpu.mem_write(local + 28, struct.pack("<f", 1 + slot // 2))
        for index, peer in enumerate(actors):
            if index == slot:
                continue
            # Earlier senders have already guarded when this client sees the hit.
            for event in packets[index]:
                receive(peer, event)
            if index < slot:
                assert g.half(peer + 9482) == 0x8042 and g.run(0x53A058, peer) == 31474
            else:
                assert g.half(peer + 9478) == 32 and g.get(peer + 9488) & 16
                assert g.half(peer + 1204) >= 0x800 and g.run(0x53A058, peer) == 5005

        monster_guard_hit(g, actors, target)
        for index, actor in enumerate(actors):
            # A peer's own invulnerability must not suppress this hunter's hit.
            assert g.cpu.mem_read(actor + 12768, 1)[0] == int(index >= slot)
            if index >= slot:
                assert (g.half(actor + 12826), g.half(actor + 12828)) == (123, 35)
            assert g.run(0x2EE508, actor) == int(index >= slot)
        assert g.half(local + 5078) == 100
        for timer in (11072, 5292):  # Invulnerability and shared hunter push protection.
            assert struct.unpack("<f", g.cpu.mem_read(local + timer, 4))[0] == 8
        if slot:
            # Peer recovery between settlement and the local controller tick
            # must not consume the local block or its first counter input.
            peer = actors[slot - 1]
            g.cpu.mem_write(peer + 1206, b"\4")
            g.cpu.mem_write(peer + 1280, struct.pack("<f", 240))
            g.run(DISPATCH, peer)
        if slot >= 2:
            # Already accepted by GU, but the success has not been dispatched.
            replace_pose(g, local, 5001)
            assert g.run(0x53A058, local) == 5001 and g.half(local + 9478) == 32
        # Cover both an already resolved command and a fresh physical tap.
        key, button = (0x100, 2) if slot % 2 else (0x20, 12)
        if slot < 2:
            g.put(local + 5156, 1 << button)
        else:
            g.cpu.mem_write(local + 5108, struct.pack("<3H", key, 0, key))
            g.run(0x27CA28, local)
            g.run(0x1160058, local)
        g.run(DISPATCH, local)
        assert len(sent) == 2 and struct.unpack_from("<HH", sent[1], 54) == (16, 0x8042)
        assert struct.unpack_from("<I", sent[1], 16)[0] >> 16 & 15 == 8  # charge tier zero
        g.put(local + 5156, 0)
        if slot >= 2:
            for release in (key, 0, 0):
                g.cpu.mem_write(local + 5108, struct.pack("<3H", 0, release, 0))
                g.cpu.mem_write(local + 5140, bytes(32))
                g.run(0x27CA28, local)
                g.run(0x1160058, local)
                g.run(DISPATCH, local)

    # Deliver remaining successes and verify the counter on both ends.
    for slot, (g, actors, receive, sent, _) in enumerate(rooms):
        local = actors[slot]
        for index in range(slot + 1, len(actors)):
            receive(actors[index], packets[index][1])
            assert g.run(0x53A058, actors[index]) == 31474
        counter, clip = (0x8045, 31475) if slot % 2 else (0x8044, 31476)
        assert g.get(local + 1212) & 4
        assert struct.unpack("<f", g.cpu.mem_read(local + 1284, 4)) == (144.,)
        # Preserve the queued tap through both kinds of pose correction.
        if slot >= 2:
            guard_sample(g, local, 14)
            replace_pose(g, local, 0x10000 | 1474, 8)
            g.run(DISPATCH, local)
            assert struct.unpack("<f", g.cpu.mem_read(local + 1280, 4)) == (8.,)
            check_idle_correction(g, local)
        for frame, action, motion in ((19, 0x8042, 31474), (20, counter, clip)):
            guard_sample(g, local, frame)
            assert (g.half(local + 9482), g.run(0x53A058, local)) == (action, motion)
        assert len(sent) == 3 and struct.unpack_from("<HH", sent[2], 54) == (16, counter)
        for other, (client, roster, deliver, _, _) in enumerate(rooms):
            if other != slot:
                deliver(roster[slot], sent[2])
                assert client.run(0x53A058, roster[slot]) == clip

    # A backward sample must neither fire the hit early nor retire a peer
    # before it can register the hit. Crossing the cue twice emits only once.
    for slot, (g, actors, _, sent, _) in enumerate(rooms):
        for index, actor in enumerate(actors):
            counter, cue = (0x8045, 36) if index % 2 else (0x8044, 86)
            hit = actor + 12320
            guard_sample(g, actor, 12)
            check_idle_correction(g, actor)
            for frame in (8, cue - 1):
                guard_sample(g, actor, frame)
                assert (g.half(actor + 9478), g.half(actor + 9482)) == (16, counter)
                assert not g.get(hit + 12)
            guard_sample(g, actor, cue)
            serial = g.half(hit + 52)
            assert g.get(hit + 12) == actor and serial
            check_idle_correction(g, actor)
            guard_sample(g, actor, cue - 2)
            guard_sample(g, actor, cue)
            assert g.half(hit + 52) == serial
        assert len(sent) == 3, slot
        # Genuine ends and explicit interruptions still win over playback.
        local = actors[slot]
        if slot < 2:
            guard_sample(g, local, 152 if slot else 226)
            assert (g.half(local + 9478), g.half(local + 9482)) == (1, 0)
        else:
            group, action = (64, 1) if slot == 2 else (1, 2)
            g.run(0x2AB670, local, group, action, 0)
            replace_pose(g, local, 5001)
            # Stop at the native dispatcher, before the damage/sheath handler.
            g.stub(g.originals[DISPATCH], lambda *_: 0)
            g.run(DISPATCH, local)
            assert (g.half(local + 9478), g.half(local + 9482)) == (group, action)
            assert g.run(0x53A058, local) == 5001
    print("GU great sword: four local slots, shared monster hit, GP recovery, corrections and X/A hits passed")


def verify_guard_without_block():
    # A pose change alone cannot authorize 1474, even on an X tap.
    g, actors, _, sent, _ = guard_room(1)
    local = actors[1]
    replace_pose(g, local, 5001)
    g.put(local + 5156, 1 << 12)
    g.run(DISPATCH, local)
    assert len(sent) == 1 and g.run(0x53A058, local) == 5001
    assert g.run(0x2A680C, local) == 0


def verify_repeat_guard():
    # Only the two middle hunters are in range of the first hit. The other
    # two must still get their first GP after their teammates have succeeded.
    rooms = [guard_room(index) for index in range(4)]
    packets = [sent for _, _, _, sent, _ in rooms]
    repeat = (1, 2)
    for slot, (g, actors, receive, sent, target) in enumerate(rooms):
        local = actors[slot]
        g.cpu.mem_write(local + 28, struct.pack("<f", 1 + slot % 2))
        for index, peer in enumerate(actors):
            if index != slot:
                receive(peer, packets[index][0])
        monster_guard_hit(g, actors, target, radius=50)
        assert g.run(0x2EE508, local) == int(slot in repeat)
        g.run(DISPATCH, local)
        assert len(sent) == (2 if slot in repeat else 1)

    for slot, (g, actors, receive, sent, target) in enumerate(rooms):
        local = actors[slot]
        for index in repeat:
            if index != slot:
                receive(actors[index], packets[index][1])
        dt = 1 + slot % 2
        for frame in range(dt, 11, dt):
            for timer in (11072, 5292):
                g.cpu.reg_write(arm.UC_ARM_REG_S0, 0x3F800000)
                g.run(0x53AA84, local, local + timer)
            g.cpu.mem_write(local + 1280, struct.pack("<f", frame if slot in repeat else 8 + frame))
            if frame == 10 and slot in repeat:
                press_guard(g, local)
            else:
                g.run(DISPATCH, local)
        assert (g.half(local + 9478), g.half(local + 9482)) == (32, 0)
        if slot in repeat:
            assert g.run(0x2A680C, local) == 1
            peer = actors[3 - slot]
            protection = g.get(local + 5292), g.get(peer + 11072)
            assert all(protection)
            g.run(DISPATCH, local)
            assert (g.get(local + 5292), g.get(peer + 11072)) == protection
        assert g.run(0x53A058, local) == 5005 and g.get(local + 9488) & 16

        # GU 17260C resets incoming damage but keeps the serial history.
        # The first hit cannot count twice. A new hit must settle immediately.
        collision = target[2]
        hit = g.get(collision + 8224)
        g.run(0x16B15C, collision)
        assert not g.cpu.mem_read(local + 12768, 1)[0]
        # The second sphere reaches all four. Deliver all earlier senders'
        # re-guards and successes before settling this client's own hit.
        for index in range(slot):
            for event in packets[index][2 if index in repeat else 1:]:
                receive(actors[index], event)
            assert g.half(actors[index] + 9482) == 0x8042
        g.cpu.mem_write(hit + 52, struct.pack("<H", 1235))
        g.cpu.mem_write(collision + 8244, struct.pack("<f", 100))
        g.run(0x16B15C, collision)
        assert g.cpu.mem_read(local + 12768, 1)[0] == 1, (slot, dt, g.run(0x2A680C, local))
        assert g.run(0x2EE508, local) == 1
        g.run(DISPATCH, local)
        assert g.half(local + 5078) == 100 and g.half(local + 9482) == 0x8042
        expected = [(32, 0), (16, 0x8042)] * (2 if slot in repeat else 1)
        assert [struct.unpack_from("<HH", event, 54) for event in sent] == expected
    # A guard without X/A stays up to the real end and never invents a counter.
    for slot, (g, actors, _, sent, _) in enumerate(rooms):
        local = actors[slot]
        count = len(sent)
        for frame in (14, 8, 20, 80, 143):
            guard_sample(g, local, frame)
            assert g.half(local + 9482) == 0x8042 and len(sent) == count
        guard_sample(g, local, 144)
        assert (g.half(local + 9478), g.half(local + 9482)) == (1, 0)
    print("GU great sword: four clients, two re-guards and two first guards on the next hit passed")


if __name__ == "__main__":
    replay(0, "great-sword-extreme", 0x1749A88)
    verify_guard_network()
    verify_guard_without_block()
    verify_repeat_guard()
    replay(11, "dual-blades-extreme", 0x174F2B4)
