"""Exercise the generated tune rows through GU's actual hit queue, clock and actions."""

import struct

from verify_identity import HOWLING, initialize_ailments
from verify_species_variants import find_service

AILMENT_HOOKS = {0x9D8B4, 0xBAAAC, 0xA2458, 0xA2664, 0xA398C, 0x755B4, 0x81B2C, 0x81BB0}


def verify_resistances(g, actor, tick, animation):
    status = g.get(actor + 5160)
    initial_hp = g.get(status + 880)
    tune = g.get(actor + 30188)
    def put16(p, value):
        g.cpu.mem_write(p, struct.pack("<H", value))

    def frames(offset):
        return struct.unpack("<f", g.cpu.mem_read(status + offset, 4))[0]

    def action():
        return tuple(g.cpu.mem_read(actor + 29664, 2))

    def queue(channel, dose, part=0):
        g.run(0x9D8B4, actor, part, channel, 0, dose, 0)

    def settle():
        g.run(0x97DDC, actor)
        g.run(0x9D67C, actor)

    def thresholds():
        return [g.half(status + x) for x in (23712, 23702, 23724, 23928, 23976, 23916)]

    # MHF-Z quests 55535/55919, 8169E5BC/8169E606: species 146, variant 11,
    # difficulty 7, 80-byte EMD row at 0x214100. Override times at 81B40C86.
    initialize_ailments(g, actor)
    assert thresholds() == [600, 500, 700, 300, 500, 100], thresholds()
    for offset, expected in (
        (152, (600, 300, 10, 4800, 600, 3000, 50, 300)),
        (156, (500, 600, 5, 1800, 500, 2500)),
        (160, (700, 600, 5, 600, 700, 3500)),
        (164, (300, 600, 5, 600, 300, 1500)),
        (184, (500, 0, 0, 0, 300, 4100, 800)),
    ):
        actual = struct.unpack("<" + "h" * len(expected), g.cpu.mem_read(g.get(tune + offset), 2 * len(expected)))
        assert actual == expected, (offset, actual)
    pitfall = g.get(g.get(tune + 188))
    assert struct.unpack("<3h", g.cpu.mem_read(pitfall, 6)) == (480,) * 3
    assert g.half(g.get(tune + 180) + 2) == 0x140A
    api = g.get(find_service(g, b"mhgu::MonsterCombatV2", b"MCB2") + 8)
    assert not g.run(g.get(api + 4), HOWLING) and g.run(g.get(api + 4), 1)
    # An unregistered actor still queues the original dose and sees the quest NAN.
    put16(actor + 46576, 1)
    queue(12, 101)
    assert g.half(status + 1226) == 101
    # Same native tune on an unregistered instance: no Howling reaction timer.
    for slot, base in ((29, 1800), (31, 600), (32, 600)):
        g.run(0x76AFC, actor, 10, slot)
        assert frames(24076) == base
        g.run(0x76AFC, actor, 0, 0)
    g.put(status + 880, 1)
    assert g.run(0x81B2C, actor) == 1
    initialize_ailments(g, actor)
    original_nan = g.run(0xBAAAC, actor, 2)
    put16(actor + 46576, HOWLING)
    assert not g.run(0x81B2C, actor)
    g.put(status + 880, initial_hp)
    assert g.run(0xBAAAC, actor, 2) != original_nan
    g.run(0x9D67C, actor)

    # Same-frame hits are rounded individually. The next one-point dose crosses
    # the first threshold exactly. 97DDC, not a simulated subtraction, applies HP.
    queue(12, 997)
    queue(12, 201)
    queue(12, 1)
    settle()
    assert g.half(status + 23700) == 599 and not g.cpu.mem_read(status + 24072, 1)[0] & 2
    queue(12, 1)
    settle()
    assert g.cpu.mem_read(status + 24072, 1)[0] & 2 and thresholds()[0] == 600
    queue(12, 2000)
    settle()
    assert g.half(status + 23700) == 599
    g.put(actor + 28, 0x3F800000)
    ticks = []
    for frame in range(1, 4801):
        g.run(0xA2664, actor)
        if g.half(status + 23910):
            hp = g.get(status + 880)
            settle()
            assert hp - g.get(status + 880) == 50
            ticks.append(frame)
        if frame == 300:
            g.put(status + 23716, 0)
            g.run(0xA398C, actor)
            assert g.half(status + 23700) == 599
    assert ticks == list(range(2, 4800, 300)), ticks
    assert not g.cpu.mem_read(status + 24072, 1)[0] & 2
    assert initial_hp - g.get(status + 880) == 800 and thresholds()[0] == 1200

    # Drive the remaining poison tiers at their last frame.
    for expected in (1800, 2400, 3000, 3000):
        queue(12, 2 * thresholds()[0])
        settle()
        g.cpu.mem_write(status + 23720, struct.pack("<f", 4799.0))
        g.run(0xA2664, actor)
        assert thresholds()[0] == expected

    def inflict_control(channel, which):
        if channel:
            queue(channel, 2 * thresholds()[which])
        else:
            # Head hitzone row zero carries the original stun percentage.
            row = g.run(0xBAB60, actor, 0, 0)
            rate = g.cpu.mem_read(row + 8, 1)[0]
            g.run(0x9DB54, actor, 0, 0, (100 * thresholds()[which] + rate - 1) // rate)
        settle()

    for channel, which, duration, slot, sequence in (
        (11, 1, 600, 29, [110, 121, 108, 112]),
        (13, 2, 300, 31, [109, 112]),
        (None, 3, 300, 32, [103, 118, 108]),
    ):
        start = len(animation)
        inflict_control(channel, which)
        assert action() == (10, slot) and frames(24076) == duration, (action(), slot, frames(24076))
        tick()
        tick(ended=True)
        tick()
        if channel == 11:
            assert action() == (10, 30)
            assert g.run(0x89079C, actor, 4) == 1  # sleeping eyelid
            assert g.run(0x81C6C, actor, 1) == 1
            g.cpu.mem_write(status + 1092, bytes([1]))
            g.run(0x9D6F8, actor, 0, 4, 0)
            settle()
            assert action() == (10, 69)
        else:
            g.put(status + 24076, 0)
        tick()
        if channel == 11:
            assert animation[-1][0] == 108 and g.run(0x89079C, actor, 4) == 1
            tick(ended=True)
        if channel in (11, 13):
            assert animation[-1][0] == 112
            contact = status + 2456
            serial = None
            for frame in (65., 66., 66.):
                g.cpu.mem_write(actor + 1280, struct.pack("<f", frame))
                tick()
                assert bool(g.cpu.mem_read(contact + 5, 1)[0]) == (frame == 66.), (channel, frame)
                if frame == 66.:
                    assert g.cpu.mem_read(contact + 58, 1)[0] == 43
                    if serial is not None:
                        assert g.half(contact + 52) == serial
                    serial = g.half(contact + 52)
        else:
            tick(ended=True)
        if channel == 11:
            assert animation[-1][0] == 112 and g.run(0x89079C, actor, 4) == 0
        tick(ended=True)
        if channel == 11:
            assert g.run(0x89079C, actor, 4) == 0  # wake clip 112
        assert action() == (0, 0) and [c for c, _ in animation[start:]] == sequence, (action(), animation[start:])
        assert thresholds()[which] == (1000, 1400, 600)[which - 1], (slot, thresholds(), bytes(g.cpu.mem_read(status + 24072, 2)).hex())

    # Capture tranq builds at full strength even at 1 HP, but cannot capture.
    g.put(status + 880, 1)
    queue(14, 100)
    settle()
    assert g.half(status + 23918) == 100 and not g.run(0x81BB0, actor)
    g.put(status + 880, initial_hp)

    # Raw blast part damage is deposited on the hit part by GU AAC54 before
    # 97DDC settles it. Repeat the actual row update through the final cap.
    for i in range(14):
        queue(15, 2 * thresholds()[4], 2)
        assert g.run(0xAAB9C, actor, g.half(status + 1232)) == 1
        g.run(0xAAC54, actor)
        assert g.half(status + 1160 + 2 * 2) == 800
        assert thresholds()[4] == min(4100, 800 + i * 300)
        g.run(0x9D67C, actor)

    # Native trap acceptance bits (81A14) and the table-backed C0654 clock.
    assert [g.run(0x99D14, actor, flag) for flag in (32, 64, 4)] == [1, 0, 0]
    # Ancient Ruins blocks placement. Inject contact here to exercise the
    # species response independently of that area rule.
    for use, duration in enumerate((240, 240, 120, 80, 60, 60)):
        g.cpu.mem_write(status + 1092, bytes([1]))
        assert not g.run(0x8208C, actor, 9)
        assert g.run(0x8208C, actor, 8)
        g.run(0x9A828, actor)
        assert action() == (10, 96) and frames(23996) == duration, (action(), frames(23996))
        tick()
        if use < 3:
            tick()
            channel, slot, hold = [(11, 99, 600), (13, 101, 300), (None, 102, 300)][use]
            inflict_control(channel, use + 1)
            assert action() == (10, slot)
            tick()
            assert animation[-1] == (115, 0)
            # Even a fully elapsed native clock cannot truncate 115. The
            # sticky end flag must not restart the hold on subsequent frames.
            for ending in (False, True):
                g.put(status + 23996, 0)
                g.put(status + 24076, 0)
                tick(ended=ending)
                assert frames(23996) == duration and frames(24076) == hold
            assert action() == (10, 100 if slot == 99 else slot)
            g.put(status + 24076, 0x3F800000)
            tick(ended=True)
            assert frames(24076) == 1 and frames(23996) == duration
            g.put(status + 24076, 0)
            tick(ended=True)
            assert action() == (10, 97)
            tick()
            assert animation[-1] == (114, 76)
        g.put(status + 23996, 0)
        tick()
        assert action() == (10, 98)
        tick()
        for _ in range(3):
            tick(ended=True)
        assert action()[0] == 0 and [clip for clip, _ in animation[-4:]] == [114, 116, 119, 120]
    g.run(0x76AFC, actor, 0, 0)
    g.cpu.mem_write(status + 23908, bytes(1))
    g.put(status + 23996, 0)
    initialize_ailments(g, actor)
    # The entry and sleep loop can arrive before the first local fall tick.
    g.cpu.mem_write(actor + 29728, bytes(1))
    g.run(0x76154, actor, 10, 29, 4, 0)
    g.put(status + 24076, 0)
    g.run(0x76154, actor, 10, 30, 4, 0)
    tick()
    assert action() == (10, 30) and frames(24076) == 600 and animation[-1][0] == 121
    # A later handoff must consume the single end pulse of 110 or 112.
    g.run(0x76154, actor, 10, 29, 4, 0)
    g.run(0x82524, actor, 0)
    tick()
    tick(ended=True)
    assert action() == (10, 29) and animation[-1][0] == 110
    g.cpu.mem_write(actor + 29728, bytes([1]))
    tick()
    assert action() == (10, 30) and frames(24076) == 600
    tick()
    g.put(status + 24076, 0)
    tick()
    assert action() == (10, 69)
    g.cpu.mem_write(actor + 29728, bytes(1))
    tick()
    tick(ended=True)
    tick(ended=True)
    assert action() == (10, 69) and animation[-1][0] == 112
    g.cpu.mem_write(actor + 29728, bytes([1]))
    tick()
    assert action()[0] == 0
    print("MHF-Z Howling resistances: poison 16 x 50 HP, waking hit, paralysis, head KO, blast 800, trap and immunity checks passed")
