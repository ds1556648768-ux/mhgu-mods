"""Replay the HCM1 lifecycle through GU's actual change, pack, unpack and dispatch paths."""

import argparse
import struct
from pathlib import Path

from unicorn import UC_HOOK_CODE, arm_const as arm

from verify_gs_db_multiplayer import network_scene
from verify_stage import find_service
from verify_style import (
    CHANGE_ACTION, DISPATCH, INIT_HUNTER, MANAGER, PROVIDER, PROVIDER_BASE,
    REPO, WEAPON_DISPATCH, boot, character_save, hunters, service, setup_controller, style_descriptor,
)

PACK, UNPACK, DESTROY = 0x1FED90, 0x1FF308, 0x2B2928
SLOT, GROUP = 0x8101, 0x8001
FINISHED, REJECTED, INTERRUPTED, AREA_CHANGED, FAINTED, RETIRED, REPLACED, INELIGIBLE = range(8)
ENTER, SUSPEND, RESUME, EXIT = range(4)
PASS, FINISH, RETURN_TO_SLOT = 0xFFFFFFFF, 0xFFFFFFFD, 0xFFFFFFFC


def verify_load_order(example):
    """Check a real consumer NRO on both sides of the startup queue."""
    elf = (REPO / "research/mhgu/main.elf").read_bytes()
    sdk = boot(elf, None, ("registry",))
    register = sdk.get(find_service(sdk, b"mhgu::ControllerManagerV1", b"HCM1"))
    modules = ((PROVIDER, PROVIDER_BASE), (example, 0x9200000))
    for order in (modules, modules[::-1]):
        g = boot(elf, None, ())
        descriptors = []
        g.cpu.hook_add(
            UC_HOOK_CODE, lambda cpu, *_: descriptors.append(cpu.reg_read(arm.UC_ARM_REG_R0)),
            begin=register, end=register,
        )
        for path, address in order:
            exports = g.load(path, address)
            for name in ("forge_onLoad", "forge_onInit"):
                g.run(exports[name], MANAGER)
        descriptor, = descriptors
        assert g.half(descriptor + 16) == 0x8102
        assert not g.run(register, descriptor)
        actor, _, _ = hunters(g)
        set_action = setup_controller(g, actor)
        set_action(1, 0)
        g.put(actor + 240, g.alloc(128))
        g.cpu.mem_write(actor + 5078, struct.pack("<H", 100))
        g.stub(g.originals[CHANGE_ACTION], lambda _, group, slot, flags: set_action(group, slot))
        api = find_service(g, b"mhgu::ControllerManagerV1", b"HCM1")
        assert not g.run(g.get(api + 4), descriptor, actor, 9)
        assert g.half(actor + 9482) == 0
        assert g.run(g.get(api + 4), descriptor, actor, 1)
        assert g.half(actor + 1204) == 5003 and g.half(actor + 9482) == 0x8102
        g.cpu.mem_write(actor + 1206, b"\x04")
        g.run(WEAPON_DISPATCH, actor)
        assert g.half(actor + 9482) == 0
    print("Standalone controller registered once, started and exited with runtime first and last")


def verify_sdk_only():
    g = boot((REPO / "research/mhgu/main.elf").read_bytes(), None, ("registry",))
    actor, _, _ = hunters(g)
    for site in (DISPATCH, WEAPON_DISPATCH, CHANGE_ACTION):
        g.stub(g.originals[site], lambda *_: 37)
        assert g.run(site, actor, 16, SLOT, 0) == 37
    print("No registrations: GU dispatch, weapon dispatch and change entry passed")


def verify_groups():
    """Drive one equipped style and several independently registered modes."""
    g = boot((REPO / "research/mhgu/main.elf").read_bytes(), character_save({0: 40, 1: 41}), ("registry",))
    actor, equipment, _ = hunters(g)
    set_action = setup_controller(g, actor)
    set_action(1, 0)
    g.put(actor + 5078, 100)
    g.put(actor + 240, g.alloc(128))
    g.put(actor + 5068, 1)
    register_style, selected = service(g)
    api = find_service(g, b"mhgu::ControllerManagerV1", b"HCM1")
    register, start, release, sync = struct.unpack("<4I", g.cpu.mem_read(api, 16))
    events, frames, native, filters, requests = [], [], [], [], []
    decision, enabled, choice = {}, {}, {}
    rejected = set()
    blocked = set()

    def stub(fn):
        address = g.alloc(4)
        g.stub(address, fn)
        return address

    def change(_, group, slot, flags):
        requests.append((group, slot, flags))
        if slot not in blocked:
            set_action(group, slot)
        return 1

    g.stub(g.originals[CHANGE_ACTION], change)
    g.stub(g.originals[DISPATCH], lambda *_: native.append("GU") or 37)
    g.stub(g.originals[0x27EBBC], lambda *_: 7)
    g.stub(g.originals[0x2B2928], lambda *_: 0)

    def current():
        return g.half(actor + 9478), g.half(actor + 9482)

    def group(ident, priority, auto=False):
        enabled[ident] = False
        choice[ident] = 1

        def select(who, value, *_):
            assert who == actor
            g.cpu.mem_write(value, struct.pack("<H", 50 + ident))
            return choice[ident]

        return g.controller_group(
            ident, priority, matches=stub(lambda *_: enabled[ident]) if priority else 0,
            select=stub(select) if auto else 0,
            notify=stub(lambda who, event, *_: events.append(("group", ident, event))),
        )

    def member(label, definition, ident, slot, *, keep=False):
        def enter(who, peer, value, _):
            assert (who, peer) == (actor, 0)
            events.append(("enter", label, value))
            return label not in rejected

        def update(who, inputs, *_):
            assert who == actor
            frames.append((label, g.get(inputs + 16)))
            return decision.get(label, 0)

        def resume(who, peer, value, _):
            assert (who, peer) == (actor, 0)
            events.append(("resume", label, value))
            return label not in rejected

        def filter_input(who, pad, *_):
            assert who == actor
            filters.append(label)
            if label == "low":
                g.cpu.mem_write(pad, bytes(8))

        return g.hunter_controller(
            definition, ident, stub(update),
            stub(lambda _, reason, *_args: events.append(("exit", label, reason))),
            slot=slot, enter=stub(enter), resume=stub(resume),
            suspend=stub(lambda *_: events.append(("suspend", label))),
            keep_native=stub(lambda _, group, slot, __: group == 1 and slot in (5, 6)) if keep else 0,
            filter_input=stub(filter_input),
        )

    equipment_group = group(10, 0)
    for ident, kind in ((40, 0), (41, 1)):
        style = style_descriptor(g, ident, kind)
        owner = member(f"land{ident}", equipment_group, ident, 0)
        g.put(style + 20, owner)
        assert g.run(register_style, style, 0, 0) == 0
        assert g.run(register_style, style, 0, 0) == 0
        assert not g.run(register, owner)
    invalid = style_descriptor(g, 42, 2)
    g.put(invalid + 20, member("bad", equipment_group, 43, 0))
    assert g.run(register_style, invalid, 0, 0) == 1

    # Registration order intentionally opposes both priority and the ID tie-break.
    high_group = group(40, 30)
    high = member("high", high_group, 1, SLOT + 5)
    tie = member("tie", group(31, 20, True), 1, SLOT + 4)
    water_group = group(30, 20, True)
    water = member("water", water_group, 1, SLOT + 2, keep=True)
    dive = member("dive", water_group, 2, SLOT + 3, keep=True)
    low = member("low", group(20, 10), 1, SLOT + 1)
    for owner in (high, tie, water, dive, low):
        assert g.run(register, owner)
    assert not g.run(register, member("duplicate", water_group, 1, SLOT + 6))
    assert not g.run(register, member("mismatch", group(30, 31), 3, SLOT + 6))
    assert not g.run(register, member("zero", group(0, 42), 1, SLOT + 6))
    assert not g.run(start, low, actor, 1)
    assert not g.run(sync, water, actor, 8)
    g.put(actor + 5156, 42)
    g.run(DISPATCH, actor)
    g.run(0x27EBBC, actor)
    assert frames == [("land40", 42)] and filters == ["land40"]
    assert events == [("enter", "land40", 0), ("group", 10, ENTER)], events
    assert not native
    events.clear()
    enabled[20] = enabled[40] = True
    blocked.add(SLOT + 1)
    assert not g.run(start, low, actor, 2)
    blocked.clear()
    assert events == [("exit", "low", REJECTED)] and current() == (1, 0)
    events.clear()
    assert g.run(start, low, actor, 2)
    assert events == [("enter", "low", 2), ("suspend", "land40"), ("group", 10, SUSPEND),
                      ("group", 20, ENTER)], events
    assert not g.run(selected, 0)
    g.cpu.mem_write(actor + 10057, b"\x01")  # Drawn roll commands 1:6/7.
    g.put(actor + 5108, 0x80)
    g.run(0x27EBBC, actor)
    assert filters == ["land40", "low"] and not g.get(actor + 5108)
    # A queued roll cannot consume B again after the new owner claimed it.
    g.run(CHANGE_ACTION, actor, 1, 6, 0)
    assert current() == (16, SLOT + 1)
    g.run(0x27EBBC, actor)
    events.clear()
    enabled[30] = enabled[31] = True
    g.run(DISPATCH, actor)
    assert current() == (16, SLOT + 2) and ("enter", "water", 80) in events, events
    assert ("enter", "tie", 81) not in events and events.count(("suspend", "low")) == 1
    assert not g.run(start, low, actor, 2)
    assert not g.run(start, tie, actor, 2)
    g.run(WEAPON_DISPATCH, actor)
    assert frames == [("land40", 42), ("water", 42)], frames
    events.clear()
    choice[30] = 2
    rejected.add("dive")
    g.run(DISPATCH, actor)
    assert current() == (16, SLOT + 2)
    assert events == [("enter", "dive", 80), ("exit", "dive", REJECTED)], events
    events.clear()
    rejected.clear()
    g.run(DISPATCH, actor)
    assert current() == (16, SLOT + 3)
    assert events == [("enter", "dive", 80), ("exit", "water", REPLACED)], events
    g.run(release, water, actor)
    assert current() == (16, SLOT + 3)
    assert g.run(start, high, actor, 3)
    assert ("suspend", "dive") in events
    events.clear()
    enabled[20] = False
    g.run(DISPATCH, actor)
    assert events == [("exit", "low", INELIGIBLE), ("group", 20, EXIT)], events
    assert current() == (16, SLOT + 5)
    g.run(release, high, actor)
    assert current() == (16, SLOT + 3)
    assert events[-2:] == [("resume", "dive", 80), ("group", 30, RESUME)]
    events.clear()
    g.run(CHANGE_ACTION, actor, 1, 5, 0)
    assert current() == (1, 5) and not events
    assert not g.run(start, high, actor, 8)
    # GU has exclusive control of ledges, even if the group stays active.
    count = len(frames)
    assert g.run(DISPATCH, actor) == 37 and len(frames) == count
    g.run(CHANGE_ACTION, actor, 1, 6, 0)
    decision["dive"] = PASS
    native.clear()
    assert g.run(DISPATCH, actor) == 37 and native == ["GU"] and frames[-1][0] == "dive"
    decision["dive"] = RETURN_TO_SLOT
    g.run(DISPATCH, actor)
    assert current() == (16, SLOT + 3) and native == ["GU"]
    assert events == [("resume", "dive", 80)], events
    events.clear()
    decision["dive"] = FINISH
    g.run(WEAPON_DISPATCH, actor)
    assert current() == (1, 0) and g.run(selected, 0) == 40
    assert events == [("exit", "dive", FINISHED), ("group", 30, EXIT),
                      ("resume", "land40", 0), ("group", 10, RESUME)], events
    enabled[30] = enabled[31] = False
    decision.clear()
    g.run(DISPATCH, actor)
    assert frames[-1][0] == "land40"
    print("Group rank, shared selection, failed replacement, hidden expiry and native recovery passed")

    # Resume rejection must not leave a private action, or update the land
    # weapon twice. A removed non-top layer must never receive a resume.
    enabled[20] = True
    assert g.run(start, low, actor, 5) and g.run(start, high, actor, 6)
    events.clear()
    rejected.add("low")
    g.run(release, high, actor)
    assert events == [("exit", "high", FINISHED), ("group", 40, EXIT),
                      ("resume", "low", 5), ("exit", "low", REJECTED),
                      ("group", 20, EXIT), ("resume", "land40", 0), ("group", 10, RESUME)], events
    assert current() == (1, 0)
    rejected.clear()
    assert g.run(start, low, actor, 5) and g.run(start, high, actor, 6)
    events.clear()
    g.run(release, low, actor)
    g.run(release, low, actor)
    assert current() == (16, SLOT + 5)
    assert events == [("exit", "low", FINISHED), ("group", 20, EXIT)], events
    g.cpu.mem_write(equipment + 1236, b"\x01")
    g.run(DISPATCH, actor)
    assert events[-2:] == [("exit", "land40", REPLACED), ("group", 10, EXIT)]
    g.run(release, high, actor)
    g.run(DISPATCH, actor)
    assert frames[-1][0] == "land41" and not any(e[0] == "resume" for e in events)
    events.clear()
    g.cpu.mem_write(equipment + 1236, b"\x00")
    g.run(DISPATCH, actor)
    assert events == [("enter", "land40", 0), ("exit", "land41", REPLACED)]
    assert g.run(start, low, actor, 7) and g.run(start, high, actor, 8)
    g.cpu.mem_write(actor + 9493, b"\x04")
    count = len(filters)
    g.run(0x27EBBC, actor)
    assert len(filters) == count
    events.clear()
    g.run(DISPATCH, actor)
    assert current() == (1, 0)
    assert ("exit", "high", INTERRUPTED) in events and ("exit", "low", INTERRUPTED) in events
    assert not g.run(start, high, actor, 8)
    g.cpu.mem_write(actor + 9493, b"\0")
    g.put(actor + 10404, 1)
    assert not g.run(start, high, actor, 8)
    enabled[30] = True
    g.run(DISPATCH, actor)
    assert current() == (1, 0)
    enabled[30] = False
    g.put(actor + 10404, 0)
    assert g.run(start, low, actor, 9) and g.run(start, high, actor, 10)
    events.clear()
    for _ in range(2):
        g.run(g.hooks[DESTROY], actor)
    assert [e for e in events if e[0] == "exit"] == [
        ("exit", "high", RETIRED), ("exit", "low", RETIRED), ("exit", "land40", RETIRED)]
    # Recycle the same address and retire it synchronously inside enter.
    # The old pending transaction must not commit or clean up a second time.
    set_action(1, 0)
    g.run(DISPATCH, actor)
    interrupted = g.hunter_controller(
        g.controller_group(50, 40), 1, stub(lambda *_: 0),
        stub(lambda _, reason, *_args: events.append(("exit", "pending", reason))),
        slot=SLOT + 6, enter=g.hooks[DESTROY],
    )
    assert g.run(register, interrupted)
    events.clear()
    assert not g.run(start, interrupted, actor, 4)
    assert events == [("exit", "pending", RETIRED), ("exit", "land40", RETIRED),
                      ("group", 10, EXIT)], events
    set_action(1, 0)
    g.run(DISPATCH, actor)
    assert events[-2:] == [("enter", "land40", 0), ("group", 10, ENTER)]
    print("Rejected resume, explicit removal, equipment switch, forced action and reentrant retirement passed")


def verify_equipped_members():
    """Run the real update, suspend and exit of each packaged controller."""
    from verify_climbing import WEAPONS, load_hunter

    elf = (REPO / "research/mhgu/main.elf").read_bytes()
    for plugin, weapon, vtable in WEAPONS:
        if not plugin:
            continue
        g, actor, _, desc, _ = load_hunter(elf, plugin, weapon, vtable)
        controls = g.get(desc + 20)
        calls = []
        g.observe_controller(controls, lambda label, _: calls.append(label))
        set_action = setup_controller(g, actor)
        set_action(1, 0)
        g.put(actor + 5088, 0x44610000)
        g.put(actor + 1284, 0x43700000)
        g.stub(g.originals[CHANGE_ACTION], lambda _, group, slot, flags: set_action(group, slot))
        g.stub(g.originals[DISPATCH], lambda *_: 0)
        g.stub(g.originals[DESTROY], lambda *_: 0)
        for addr in (0x887648, 0x887660, 0x27BCD0, 0x950BCC):
            g.stub(addr, lambda *_: 0)
        api = find_service(g, b"mhgu::ControllerManagerV1", b"HCM1")
        register, start, release = struct.unpack("<3I", g.cpu.mem_read(api, 12))
        update, stop = g.alloc(4), g.alloc(4)
        g.stub(update, lambda *_: calls.append("mode"))
        g.stub(stop, lambda *_: calls.append("stop"))
        group = g.controller_group(20, 1)
        mode = g.hunter_controller(group, 1, update, stop, slot=SLOT)
        assert g.run(register, mode)
        g.run(DISPATCH, actor)
        assert calls == ["update"], (plugin, calls)
        assert g.run(start, mode, actor, 0), plugin
        g.run(WEAPON_DISPATCH, actor)
        g.run(release, mode, actor)
        assert (g.half(actor + 9478), g.half(actor + 9482)) == (1, 0)
        g.run(DISPATCH, actor)
        g.run(g.hooks[DESTROY], actor)
        assert calls == ["update", "suspend", "mode", "stop", "update", "exit"], (plugin, calls)
        print(f"{plugin}: equipped controller paused, resumed and retired once", flush=True)


def replay():
    g, _, _, manager, _, packet, local, guest, other, actor, _ = network_scene(
        0, "great-sword-extreme", 0x1749A88
    )
    api = find_service(g, b"mhgu::ControllerManagerV1", b"HCM1")
    register, start, release, sync = struct.unpack("<4I", g.cpu.mem_read(api, 16))
    _, selected = service(g)
    g.put(manager + 28, actor)
    g.put(actor + 5068, 1)
    sent, entries, ticks, exits = [], [], [], []

    def write(address, fmt, *values):
        g.cpu.mem_write(address, struct.pack("<" + fmt, *values))

    def current(hunter):
        return g.half(hunter + 9478), g.half(hunter + 9482)

    def stub(callback):
        addr = g.alloc(4)
        g.stub(addr, callback)
        return addr

    def enter(hunter, peer, value, _):
        entries.append((hunter, peer, value))
        assert current(hunter) in ((16, SLOT), (16, SLOT + 1))
        write(hunter + 5, "B", 1)
        return value != 99

    def tick(hunter, inputs, *_):
        assert inputs
        if hunter != actor:
            assert bytes(g.cpu.mem_read(inputs, 40)) == bytes(40)
        ticks.append((hunter, int(hunter != actor)))
        if return_to_slot and hunter == actor:
            return RETURN_TO_SLOT
        return 0 if playing else FINISH

    def descriptor(slot, group, select=0, **hooks):
        controls = g.controller_group(slot, 10, select=select)
        return g.hunter_controller(controls, 1, on_tick, on_exit, slot=slot, packet=group,
                                   enter=on_enter, physical=factor, **hooks)

    playing = True
    return_to_slot = False
    on_enter, on_tick = stub(enter), stub(tick)
    on_exit = stub(lambda hunter, reason, *_: exits.append((hunter, reason)))
    factor = stub(lambda *_: 0)  # ARM soft-float +0.0 must be returned in s0.
    action = descriptor(SLOT, GROUP)
    assert g.run(start, action, actor, 7) == 0
    assert g.run(register, descriptor(0x80FF, GROUP)) == 0
    assert g.run(register, action) == 1
    assert g.run(register, descriptor(SLOT, 0)) == 0
    assert g.run(register, descriptor(SLOT + 1, GROUP)) == 0
    assert g.run(start, action, guest, 7) == 0

    # Supply GU's running action channel. Capture the real 1FFBF8 stack packet.
    process = g.alloc(128)
    g.put(process + 16, 1)
    g.put(process + 36, 1)
    g.put(0x18843F0, g.alloc(64))
    g.cpu.hook_del(g.traps.pop(0x227B3C))
    g.stub(0x227B3C, lambda _, kind, *_rest: process if kind == 0 else 0)
    g.stub(g.originals[0x9FC3D8], lambda _, target, p, priority: sent.append(bytes(g.cpu.mem_read(p, 160))) or 1)
    for offset in (432, 628, 1012, 1356, 1780, 1792, 1796, 1732, 1744,
                   1748, 1736, 1740, 1724, 1120, 1812):
        fn = g.get(0x1749A88 + offset)
        if fn not in g.traps:
            g.stub(fn, lambda *_: 0)
    g.stub(0x2C7E28, lambda *_: 0)
    write(actor + 9478, "4H", 1, 16, 2, 0x8000 + 200)
    g.run(CHANGE_ACTION, actor, 16, SLOT, 0)
    assert current(actor) == (1, 2) and not sent
    g.run(PACK, packet, actor, 0)
    assert g.get(packet + 16) & 0x300000 == 0x300000
    assert g.run(start, action, actor, 99) == 0
    assert current(actor) == (1, 2) and not sent and exits == [(actor, REJECTED)]
    g.run(PACK, packet, actor, 0)
    assert g.get(packet + 16) & 0x300000 == 0x300000
    assert g.run(selected, 0) == 10
    assert g.run(start, action, actor, 7) == 1
    assert g.run(start, action, actor, 8) == 0
    assert g.run(selected, 0) == 0
    assert len(sent) == 1 and struct.unpack_from("<HH", sent[0], 54) == (GROUP, 7)
    g.run(DISPATCH, actor)
    assert ticks == [(actor, 0)], ticks
    hit = g.alloc(184)
    g.put(hit + 12, actor)
    g.cpu.reg_write(arm.UC_ARM_REG_S0, 0x3F800000)
    g.run(0x169548, hit)
    assert g.cpu.reg_read(arm.UC_ARM_REG_S0) == 0
    g.put(hit + 12, other)
    g.run(0x169548, hit)
    assert g.cpu.reg_read(arm.UC_ARM_REG_S0) == 0x3F800000
    print("Local entry, rollback, ordinary sheathe, private first packet and zero factor passed")

    def receive(hunter, data):
        g.cpu.mem_write(packet, bytes(data))
        g.run(UNPACK, packet, hunter)
        assert bytes(g.cpu.mem_read(packet, 160)) == data

    first = sent[0]
    receive(guest, first)
    receive(other, first)
    assert entries[-2:] == [(guest, 1, 7), (other, 1, 7)]
    count = len(entries)
    receive(guest, first)
    stale = bytearray(first)
    flags = struct.unpack_from("<I", first, 16)[0]
    struct.pack_into("<I", stale, 16, (flags - (1 << 20)) & 0xFFFFFFFF)
    receive(guest, stale)
    assert len(entries) == count
    g.run(release, descriptor(SLOT, GROUP), guest)
    assert current(guest) == (16, SLOT)
    g.run(release, action, guest)
    assert current(guest) == (1, 0) and exits[-1] == (guest, FINISHED)
    receive(guest, first)
    assert len(entries) == count
    g.run(DISPATCH, other)
    assert ticks[-1] == (other, 1)
    playing = False
    g.run(DISPATCH, actor)
    assert current(actor) == (1, 0) and exits[-1] == (actor, FINISHED)
    assert g.run(selected, 0) == 10 and len(sent) == 2
    receive(other, sent[-1])
    assert exits[-1] == (other, INTERRUPTED) and current(other) == (1, 0)
    g.run(release, action, actor)
    assert exits.count((actor, FINISHED)) == 1
    print("Independent peers, replay filtering, manual release, tick exit and GU return passed")

    playing = True
    assert g.run(start, action, actor, 8)
    receive(guest, sent[-1])
    # If a replacement cannot play, its rollback must not resurrect an old private slot.
    failed = bytearray(sent[-1])
    struct.pack_into("<H", failed, 56, 99)
    struct.pack_into("<I", failed, 16, (2 << 20) | (flags & 0xFFFFF))
    receive(guest, failed)
    assert current(guest) == (1, 0) and exits[-1] == (guest, REJECTED)
    retry = bytearray(sent[-1])
    struct.pack_into("<I", retry, 16, (3 << 20) | (flags & 0xFFFFF))
    receive(guest, retry)
    assert current(guest) == (16, SLOT)
    g.stub(g.originals[0x2776D4], lambda *_: 0)
    g.run(0x2776D4, manager, 1)
    assert exits[-1] == (guest, RETIRED)
    receive(guest, first)
    assert entries[-1] == (guest, 1, 7)
    g.stub(g.originals[DESTROY], lambda *_: 0)
    g.run(g.hooks[DESTROY], guest)
    assert exits.count((guest, RETIRED)) == 2
    write(actor + 4180, "B", 2)
    g.run(WEAPON_DISPATCH, actor)
    assert exits[-1] == (actor, AREA_CHANGED)
    assert g.run(start, action, actor, 9)
    write(actor + 5078, "H", 0)
    g.run(WEAPON_DISPATCH, actor)
    assert exits[-1] == (actor, FAINTED) and not g.run(start, action, actor, 9)
    write(actor + 5078, "H", 100)
    assert g.run(start, action, actor, 10)
    g.run(CHANGE_ACTION, actor, 1, 2, 0)
    assert exits[-1] == (actor, INTERRUPTED) and current(actor) == (1, 2)
    assert g.run(start, action, actor, 11)
    g.stub(g.originals[INIT_HUNTER], lambda *_: 0)
    g.put(manager + 28, local)
    g.run(g.hooks[INIT_HUNTER], actor)
    assert exits[-1] == (actor, RETIRED)
    print("Player removal, slot reuse, destroy, area, faint, interruption and reinit passed")

    # Both consoles keep an independent stack. The newer value is one
    # netPlAction update, not a replay of the entry animation.
    g.put(manager + 28, actor)
    write(actor + 9478, "4H", 1, 16, 0, 0x8000 + 200)
    sync_events = []

    def network_member(name, ident, priority):
        def enter(who, peer, value, _):
            sync_events.append((name, "enter", who, value))
            write(who + 5, "B", 1)
            return 1

        def resume(who, peer, value, _):
            sync_events.append((name, "resume", who, value))
            write(who + 5, "B", 1)
            return 1

        definition = g.controller_group(100 + ident, priority)
        controls = g.hunter_controller(
            definition, 1, on_tick,
            stub(lambda who, reason, *_: sync_events.append((name, "exit", who, reason))),
            slot=SLOT + ident, packet=GROUP + ident, enter=stub(enter),
            suspend=stub(lambda who, *_: sync_events.append((name, "suspend", who))),
            resume=stub(resume),
            keep_native=stub(lambda _, group, slot, __: (group, slot) == (1, 6)),
            receive=stub(lambda who, value, *_: sync_events.append((name, "value", who, value))),
        )
        assert g.run(register, controls)
        return controls

    water = network_member("water", 2, 20)
    high = network_member("high", 3, 30)
    assert g.run(start, water, actor, 0xEEEE)
    first_water = sent[-1]
    # The local hunter changed areas in the preceding case. A peer in the
    # old area ignores the packet without consuming its sequence number.
    receive(guest, first_water)
    assert sync_events == [("water", "enter", actor, 0xEEEE)], sync_events
    write(guest + 4180, "B", first_water[8])
    receive(guest, first_water)
    assert sync_events == [("water", "enter", actor, 0xEEEE), ("water", "enter", guest, 0xEEEE)], sync_events
    count = len(sent)
    assert not g.run(sync, water, actor, 0xEEEE)
    assert not g.run(sync, water, guest, 12)
    assert g.run(sync, water, actor, 0xFFFF)
    assert len(sent) == count + 1
    new_water = sent[-1]
    receive(guest, new_water)
    receive(guest, new_water)
    receive(guest, first_water)
    assert sync_events[2:] == [("water", "value", guest, 0xFFFF)], sync_events
    assert g.run(start, high, actor, 18)
    receive(guest, sent[-1])
    assert current(guest) == (16, SLOT + 3)
    assert not g.run(sync, water, actor, 4)
    assert sync_events[-4:] == [("high", "enter", actor, 18), ("water", "suspend", actor),
                               ("high", "enter", guest, 18), ("water", "suspend", guest)]
    g.run(release, high, actor)
    assert current(actor) == (16, SLOT + 2)
    assert struct.unpack_from("<HH", sent[-1], 54) == (GROUP + 2, 0xFFFF)
    receive(guest, sent[-1])
    assert current(guest) == (16, SLOT + 2)
    assert sync_events[-4:] == [("high", "exit", actor, FINISHED), ("water", "resume", actor, 0xFFFF),
                               ("high", "exit", guest, INTERRUPTED), ("water", "resume", guest, 0xFFFF)]
    g.run(CHANGE_ACTION, actor, 1, 6, 0)
    assert current(actor) == (1, 6)
    receive(guest, sent[-1])
    assert current(guest) == (1, 6)
    return_to_slot = True
    g.run(DISPATCH, actor)
    return_to_slot = False
    assert current(actor) == (16, SLOT + 2)
    receive(guest, sent[-1])
    assert current(guest) == current(actor)
    assert sync_events[-2:] == [("water", "resume", actor, 0xFFFF), ("water", "resume", guest, 0xFFFF)]
    g.run(release, water, actor)
    receive(guest, sent[-1])
    assert current(actor) == current(guest) == (1, 0)
    assert sync_events[-1] == ("water", "exit", guest, INTERRUPTED)
    print("Network state updates, duplicate filtering and nested peer suspend/resume passed")

    # A local-only overlay must not cause a peer to restart the networked
    # member. If that hidden member expires, announce its exit immediately.
    solo = g.hunter_controller(g.controller_group(104, 40), 1, on_tick, on_exit, slot=SLOT + 4)
    assert g.run(register, solo)
    assert g.run(start, water, actor, 23)
    receive(guest, sent[-1])
    count = len(sent)
    assert g.run(start, solo, actor, 0)
    g.run(PACK, packet, actor, 0)
    assert (g.half(packet + 54), g.half(packet + 56)) == (GROUP + 2, 23)
    g.run(release, solo, actor)
    assert len(sent) == count, "local-only overlay restarted network playback"
    assert g.run(start, solo, actor, 0)
    g.run(release, water, actor)
    assert len(sent) == count + 1 and struct.unpack_from("<HH", sent[-1], 54) == (1, 0)
    receive(guest, sent[-1])
    assert current(guest) == (1, 0) and current(actor) == (16, SLOT + 4)
    g.run(PACK, packet, actor, 0)
    assert (g.half(packet + 54), g.half(packet + 56)) == (1, 0)
    g.run(release, solo, actor)
    assert len(sent) == count + 1 and current(actor) == (1, 0)
    print("Local-only overlay preserves peer playback and hides expired private slots")

    def poll(hunter, value, *_):
        assert hunter == actor
        write(value, "H", 42)
        return 1

    g.put(manager + 28, actor)
    write(actor + 9478, "4H", 1, 16, 2, 0x8000 + 200)
    row = g.alloc(56)
    callbacks = []
    local_only = descriptor(SLOT + 1, 0, stub(poll), row=stub(lambda *_: row),
                            hitstop=stub(lambda *_: callbacks.append("stop")),
                            effect=stub(lambda *_: callbacks.append("fx")))
    assert g.run(register, local_only)
    count = len(sent)
    g.run(DISPATCH, actor)
    assert current(actor) == (16, SLOT + 1) and entries[-1] == (actor, 0, 42)
    g.run(PACK, packet, actor, 0)
    assert (g.half(packet + 54), g.half(packet + 56)) == (1, 2)
    assert g.get(packet + 16) & 0x300000 == 0x300000
    assert g.run(0x2A8A88, actor, 3) == row
    g.put(hit + 112, actor)
    assert g.run(g.hooks[0x16DB68], 0, hit) == 0
    assert g.run(0x282624, actor, 7, 0, 0) == 0
    assert callbacks == ["stop", "fx"]
    g.run(release, local_only, actor)
    assert current(actor) == (1, 0) and len(sent) == count
    assert g.run(start, local_only, actor, 3)
    g.stub(g.originals[0x273BE0], lambda *_: 0)
    g.run(0x273BE0, manager)
    assert exits[-1] == (actor, RETIRED) and g.run(selected, 0) == 10
    print("Local-only selector, typed hit and effect callbacks and room reset passed")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--example", type=Path, help="Forge NRO built from examples/plugins/controller.rs")
    args = parser.parse_args()
    verify_sdk_only()
    if args.example:
        verify_load_order(args.example)
    verify_groups()
    replay()
    verify_equipped_members()
