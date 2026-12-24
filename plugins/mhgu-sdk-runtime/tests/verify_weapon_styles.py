"""Replay shared registration, hunt preload and particle routing for every weapon."""

import struct
from unicorn import UC_HOOK_CODE, arm_const as arm
import sys
from pathlib import Path

REPO = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(REPO / "plugins/great-sword-extreme/tests"))
from verify_native_fx import binding_stack
from verify_style import (
    character_save,
    COLLISION_PASS, DECODE, DISPATCH, ENCODE, FX_RELEASE, GAME_STYLE, INIT_HUNTER, MANAGER, PROVIDER,
    ADVANCE_MODEL, BIRTH_MODEL, SUBMIT_MODEL, api_for, boot, hunters, load_registered_style, select_character, service,
    setup_controller, style_descriptor,
)
import hit_lifecycle as hits_api


def verify_effects(g, nx, tag):
    namespace = f"effect/frontier_{tag}"
    folder = nx / namespace
    emitters = set()
    for path in sorted(folder.glob("*.pel")):
        data = path.read_bytes()
        assert data[:8] == b"PEL\0\x0f\0\0\0", path
        (rows,) = struct.unpack_from("<I", data, 12)
        offset = 16
        for _ in range(rows):
            size = data[offset]
            name = data[offset + 1:offset + 1 + size].decode().replace("\\", "/")
            assert name.startswith(namespace + "/"), (path, name)
            emitters.add(name)
            offset += 1 + size
            offset += 1 + data[offset] + 160
        assert data[offset:] == bytes(4), path

    models = set()
    for name in sorted(emitters):
        efl = nx / f"{name}.efl"
        data = efl.read_bytes()
        assert data[:4] == b"EFL\0" and struct.unpack_from("<HH", data, 16) == (1, 1), efl
        (block,) = struct.unpack_from("<I", data, 52)
        assert block & 255 == 5, efl  # GU model generator.
        start = 48 + (block >> 8) + 80
        field = data[start:start + 48]
        name, terminator, _ = field.partition(b"\0")
        assert terminator, efl
        models.add(name)

    assert models, folder
    for name in sorted(models):
        relative = name.decode().replace("\\", "/")
        assert relative.startswith(namespace + "/"), relative
        assert (nx / f"{relative}.mod").is_file(), relative
        mrl = nx / f"{relative}.mrl"
        data = mrl.read_bytes()
        assert data[:8] == b"MRL\0\x22\0\0\0", mrl
        texture_count, _, table = struct.unpack_from("<3I", data, 12)
        assert table + 76 * texture_count <= len(data), mrl
        for offset in range(table, table + 76 * texture_count, 76):
            texture = data[offset + 12:offset + 76].split(b"\0", 1)[0].decode().replace("\\", "/")
            assert texture.startswith(namespace + "/"), (mrl, texture)
            assert (nx / f"{texture}.tex").is_file(), (mrl, texture)

    # Draw the packaged model paths through the registry. A missed namespace
    # falls back to the native renderer and leaves the test's bindings changed.
    binding_stack(g, [(4, name) for name in sorted(models)])
    print(f"GU {namespace}: {len(emitters)} emitters, {len(models)} model paths and draw state passed")


def replay_style(repo, elf, name, weapon_id, style, hunter_vtable, clip, tag, audio, shapes, hud):
    config = character_save({weapon_id: style})
    g = boot(elf, config, ("registry",))
    plugin = name + "-extreme"
    nx = repo / "plugins" / plugin / "dist" / plugin / "romfs/nativeNX"
    endpoints = (BIRTH_MODEL, ADVANCE_MODEL, SUBMIT_MODEL)
    assert all(addr not in g.hooks for addr in endpoints)
    if name != "gunlance":
        # Gunlance registers the shared renderer without binding blade strips.
        # Draw the tested assets before their style starts tracking strip history.
        provider = repo / "plugins/gunlance-extreme/dist/gunlance-extreme/romfs/nativeNX/plugins/gunlance_extreme.nro"
        load_registered_style(g, provider, base=0x9300000)
        hooks = [g.hooks[a] for a in endpoints]
        verify_effects(g, nx, tag)
    desc = load_registered_style(g, nx / "plugins" / (plugin.replace("-", "_") + ".nro"))
    _, selected = service(g)
    assert (g.get(desc), g.get(desc + 4), g.run(selected, weapon_id)) == (style, weapon_id, style)
    if name == "gunlance":
        assert all(addr in g.hooks for addr in endpoints)
        verify_effects(g, nx, tag)
    else:
        assert [g.hooks[a] for a in endpoints] == hooks
    init = g.hooks[INIT_HUNTER]
    actor, equipped, remote = hunters(g)
    for hunter in (actor, remote):
        g.put(hunter, hunter_vtable)
    set_action = setup_controller(g, actor)
    g.stub(0x887648, lambda *_: 0)
    released = []
    g.stub(0x887660, lambda resource, *_: released.append(resource) or 0)

    manager, vtable, load_fn = (g.alloc(n) for n in (16, 52, 4))
    g.put(manager, vtable)
    g.put(vtable + 48, load_fn)
    g.put(0x2126A64, manager)
    paths = []
    resources = {}
    background = []
    native_calls = []
    extensions = {
        0x2125210: ".lmt", 0x2125BEC: ".srqr", 0x1889FDC: ".pel",
        0x1857810: ".hts", 0x21255D0: ".tex", 0x2125D8C: ".vib",
    }

    def load(_, kind, path, flags):
        critical = kind in (0x2125210, 0x1857810)
        assert flags == (1 if critical else 2)
        assert native_calls[-1] == actor
        relative = g.string(path).replace("\\", "/") + extensions[kind]
        data = (nx / relative).read_bytes()
        resource = g.alloc(228 if kind == 0x21255D0 else 176)
        if kind == 0x2125210:
            count, = struct.unpack_from("<H", data, 6)
            header = g.alloc(8 + 4 * count)
            g.cpu.mem_write(header, data[:8 + 4 * count])
            g.put(resource + 100, header)
        elif kind == 0x2125BEC:
            count, = struct.unpack_from("<I", data, 8)
            requests = data[52:52 + 132 * count]
            rows = g.alloc(len(requests))
            g.cpu.mem_write(rows, requests)
            g.put(resource + 104, count)
            g.put(resource + 108, rows)
        elif kind == 0x21255D0:
            dimensions, = struct.unpack_from("<I", data, 8)
            g.put(resource + 220, (dimensions >> 6) & 8191)
            g.put(resource + 224, dimensions >> 19)
        if critical:
            g.put(resource + 80, 1)
        else:
            background.append(relative)
        paths.append(relative)
        resources[relative] = resource
        return resource

    g.stub(load_fn, load)
    g.stub(g.originals[INIT_HUNTER], lambda hunter, *_: native_calls.append(hunter) or 7)
    g.put(actor + 240, g.alloc(128))
    g.put(0x1896F5C, g.alloc(128))
    queued = []
    g.stub(0x4EEAA4, lambda _, __, resource, cue: queued.append((resource, cue)))
    inputs = g.alloc(40)
    tick = g.style_update(desc)
    banks = actor + 3844 + 8 * 4
    g.put(banks + 7 * 4, 0x1234)  # An occupied slot stays owned by its original bank.
    before = bytes(g.cpu.mem_read(banks, 8 * 4))

    # The hook preserves native setup for stock and remote actors.
    g.cpu.mem_write(equipped + 1241, b"\x05")
    g.cpu.mem_write(equipped + 1236, bytes([weapon_id ^ 1]))
    assert g.run(GAME_STYLE, actor) == 5
    assert g.run(init, actor) == 7
    assert not paths
    g.cpu.mem_write(equipped + 1236, bytes([weapon_id]))
    assert g.run(GAME_STYLE, actor) == 0 and g.run(GAME_STYLE, remote) == 5
    assert g.run(init, remote) == 7
    assert not paths
    assert g.run(init, actor) == 7
    prefix = f"player/mot/frontier_{tag}"
    attack_bank = f"{prefix}/4.lmt"
    motion_files = {"0.lmt", "2.lmt", "4.lmt"}
    if tag == "gl":
        motion_files.add("reload.lmt")
    assert {file.name for file in (nx / prefix).glob("*.lmt")} == motion_files
    sounds = [f"sound/se/pl/frontier_{tag}/{bank}.srqr" for bank in audio]
    expected = {
        *(f"{prefix}/{name}" for name in motion_files), *sounds,
        f"sound/se/pl/frontier_{tag}/feedback.vib",
        f"effect/frontier_{tag}/particles.pel",
        *(f"player/hit/frontier_{tag}/{shape}.hts" for shape in shapes),
    }
    if hud:
        expected.add(f"GUI/frontier_{tag}/{hud}.tex")
    assert set(paths) == expected and not queued, (expected - set(paths), paths, queued)
    particles = f"effect/frontier_{tag}/particles.pel"
    assert set(background) == expected - {
        path for path in expected if path.endswith((".lmt", ".hts"))
    }
    assert paths[-len(background):] == background
    assert all(g.get(resources[path] + 80) == 0 for path in background)
    prepared = list(paths)
    assert g.run(init, actor) == 7 and paths == prepared

    # A failed request gives up its retained reference and can be queued again.
    failed = resources[particles]
    g.put(failed + 80, 0x10)
    assert g.run(init, actor) == 7 and paths == [*prepared, particles]
    assert released == [failed] and resources[particles] != failed
    prepared = list(paths)
    assert bytes(g.cpu.mem_read(banks, 8 * 4)) == before

    assert g.run(g.hooks[ENCODE], actor, 0x10000 | clip) == 0xE00 | (clip % 100)
    assert g.get(banks + 6 * 4) == resources[attack_bank]
    strikes = []
    g.stub(hits_api.submit(g), lambda _, data, *__: strikes.append(g.get(data + 16)) or 1)
    g.cpu.mem_write(actor + 5078, struct.pack("<h", 100))

    def frame(value, end=False):
        g.cpu.mem_write(actor + 1280, struct.pack("<f", value))
        g.cpu.mem_write(actor + 1206, bytes([4 if end else 0]))
        g.run(tick, actor, inputs)

    if weapon_id == 9:
        # A player can already use a private motion while presentation is pending.
        # No unfinished sound bank reaches the native queue and nothing reloads it.
        set_action(16, 0x8000 + 73)
        for sample in (0, 2, 6, 14, 24):
            frame(sample)
        assert g.half(actor + 1204) == 1478 and not queued and paths == prepared
        set_action(1, 0)
        frame(25)

    for path in background:
        g.put(resources[path] + 80, 1)

    if weapon_id == 1:
        set_action(16, 0x8002)
        for sample in (0, 4, 4, 14, 24):
            frame(sample)
        assert g.half(actor + 1204) == clip
        assert queued == [(resources[sounds[2]], 4102), (resources[sounds[2]], 4101)], queued
        assert strikes == [resources["player/hit/frontier_sns/blade_6.hts"]]
    elif weapon_id == 8:
        set_action(16, 0x8000 + 10)
        for sample in (0, 4, 6):
            frame(sample)
        assert g.half(actor + 1204) == clip
        assert queued == [(resources[sounds[0]], 4098), (resources[sounds[1]], 4100)]
        frame(37, end=True)
        frame(40)
        assert strikes == [resources["player/hit/frontier_sa/hit_106_0.hts"]]
    elif weapon_id == 9:
        set_action(16, 0x8000 + 73)
        for sample in (0, 2, 6, 14, 24):
            frame(sample)
        assert queued == [
            (resources[sounds[0]], 4097),
            (resources[sounds[2]], 4098),
            (resources[sounds[2]], 4099),
            (resources[sounds[1]], 4170),
        ], queued
    elif weapon_id == 11:
        set_action(16, 0x8000 + 16)
        for sample in (0, 2, 8):
            frame(sample)
        assert g.half(actor + 1204) == clip
        assert queued == [(resources[sounds[2]], 4102), (resources[sounds[2]], 4097)]
        frame(27, end=True)
        frame(28)
        frame(36)
        assert g.half(actor + 1204) == 1404
        assert strikes == [0, 0]  # Both hits use GU's equipped weapon collision.
    assert paths == prepared

    # Both models reuse the cached resources and the same hunter bank.
    assert g.run(init, actor) == 7 and paths == prepared
    g.cpu.mem_write(equipped + 1240, b"\x01")
    assert g.run(init, actor) == 7 and paths == prepared
    slot = clip % 100
    variant = slot + 128
    resource = resources[attack_bank]
    if g.run(0xB49E54, resource, variant):
        slot = variant
    assert g.run(g.hooks[ENCODE], actor, 0x10000 | clip) == 0xE00 | slot
    assert g.get(banks + 6 * 4) == resource and g.get(banks + 5 * 4) == 0
    assert paths == prepared


CASES = (
    ("great-sword", 0, 10, 0x1749A88, 1410, "gs", ("iron", "blade", "common"),
     ("guard_counter", "radiance"), None),
    ("dual-blades", 11, 11, 0x174F2B4, 1413, "db", ("blade", "common", "weapon"), (), "gauge"),
    ("sword-shield", 1, 14, 0x174A354, 1405, "sns", ("blade", "common", "weapon"),
     ("blade_6", "blade_7", "blade_23", "blade_28", "blade_29", "round_force"), None),
    ("long-sword", 7, 12, 0x174CF64, 1415, "ls", ("weapon", "common", "blade"),
     ("blade_0", "blade_32", "blade_33", "discharge", "instant", "release"), "gauge"),
    ("gunlance", 9, 15, 0x174E110, 1405, "gl", ("blade", "common", "weapon", "voice_m", "voice_f"), ("shell", "ignition"), None),
    ("switch-axe", 8, 13, 0x174D838, 1412, "sa", ("weapon", "blade", "common"),
     tuple(f"hit_{family}_{group}" for family, count in ((106, 7), (107, 4)) for group in range(count)), "gauge"),
)


def check_case_coverage(repo):
    plugins = {path.parent.name for path in (repo / "plugins").glob("*-extreme/Cargo.toml")}
    covered = {f"{name}-extreme" for name, *_ in CASES}
    assert len(covered) == len(CASES), "Duplicate weapon acceptance cases"
    assert len({case[2] for case in CASES}) == len(CASES), "Duplicate style IDs"
    assert plugins == covered, (
        f"Missing weapon cases: {', '.join(sorted(plugins - covered)) or 'none'}. "
        f"Cases without a plugin: {', '.join(sorted(covered - plugins)) or 'none'}."
    )


def replay_load_order(repo, elf, *, include_accel_axe=False, extra=()):
    config = character_save({weapon: style for _, weapon, style, *_ in CASES})
    modules = [PROVIDER]
    names = [name + "-extreme" for name, *_ in CASES] + ["magnet-spike", "tonfa"]
    if include_accel_axe:
        names.append("accel-axe")
    groups = {i: b"MHFZ" for i in range(10, 18)}
    if include_accel_axe:
        groups[18] = b"MHXR"
    for plugin, style_id, group in extra:
        assert style_id not in groups
        names.append(plugin)
        groups[style_id] = group
    for mod in names:
        modules.append(repo / "plugins" / mod / "dist" / mod / "romfs/nativeNX/plugins" / (mod.replace("-", "_") + ".nro"))
    ordered = sorted(modules, key=lambda p: p.name)
    content = [p for p in ordered if p != PROVIDER]
    probe = boot(elf, None, ("registry",))
    style_register, _ = service(probe)
    weapon_register = probe.get(api_for(probe, b"mhgu::WeaponRegistryV9", b"WPN9"))
    bind_hits = probe.get(hits_api.service(probe))
    for paths in ([PROVIDER] + content, ordered, list(reversed(content)) + [PROVIDER]):
        g = boot(elf, config, ())
        registrations = []
        bindings = []
        g.cpu.hook_add(UC_HOOK_CODE, lambda cpu, *_: bindings.append(cpu.reg_read(arm.UC_ARM_REG_R0)),
                       begin=bind_hits, end=bind_hits)
        for register, arg in ((style_register, arm.UC_ARM_REG_R0), (weapon_register, arm.UC_ARM_REG_R1)):
            g.cpu.hook_add(UC_HOOK_CODE,
                           lambda cpu, *_, arg=arg: registrations.append(cpu.reg_read(arg)),
                           begin=register, end=register)
        for i, path in enumerate(paths):
            exports = g.load(path, 0x9000000 if path == PROVIDER else 0x9400000 + i * 0x400000)
            for callback in ("forge_onLoad", "forge_onInit"):
                g.run(exports[callback], MANAGER)
        _, selected = service(g)
        select_character(g, 0)
        found = [name for name, weapon, style, *_ in CASES if g.run(selected, weapon) == style]
        assert len(found) == len(CASES), found
        ids = sorted(g.get(style) for style in registrations)
        assert ids == sorted(groups), (ids, groups)
        assert sorted(bindings) == ids, (bindings, ids)
        for style in registrations:
            owner = g.get(style + 20)
            group = g.get(owner + 8)
            expected_group = groups[g.get(style)]
            assert bytes(g.cpu.mem_read(group, 4)) == expected_group and g.get(group + 4) == 0
            assert g.get(owner + 12) == g.get(style) and not g.get(owner + 16)
            assert all(g.get(owner + offset) for offset in (0, 4, 24))
        assert not [msg for _, msg in g.logs if "registration failed" in msg.lower()], g.logs
    print(f"{len(names)} equipment controllers registered once in their equipment groups with the SDK first, middle and last.")


def verify_native_status_without_meter(elf):
    g = boot(elf, character_save({}), ("registry",))
    hunters(g)
    widget, layout, table, sharpness, root = [g.alloc(n) for n in (244, 688, 80, 228, 228)]
    g.put(widget + 36, layout)
    g.put(layout + 248, table)
    g.put(layout + 664, 20)
    g.put(table + 5 * 4, sharpness)
    g.put(table + 10 * 4, root)
    status = 0x64571C
    g.stub(g.originals[status], lambda *_: g.put(root + 84, 3) or 31)

    def unexpected(*_):
        raise AssertionError("native-only HUD attempted to create an extended meter")

    for address in (0x54501C, 0x666380):
        g.stub(address, unexpected)
    assert g.run(g.hooks[status], widget) == 31
    assert g.get(root + 84) == 3
    assert g.get(layout + 648) == 0


def verify_native_paralysis_without_hold(elf):
    g = boot(elf, None, ("registry",))
    monster, status, tune, paralysis = (g.alloc(size) for size in (30400, 24100, 164, 12))
    g.put(monster + 5160, status)
    g.put(monster + 30188, tune)
    g.put(tune + 160, paralysis)
    g.cpu.mem_write(monster + 29664, b"\x0a\x1f")
    g.cpu.mem_write(paralysis + 6, struct.pack("<h", 200))
    g.cpu.mem_write(status + 24072, b"\x02\x04")
    g.cpu.mem_write(status + 23726, struct.pack("<H", 400))
    assert g.run(0xA2C04, monster) == status
    assert g.cpu.mem_read(status + 24072, 8) == b"\x06\0\0\0" + struct.pack("<f", 200.)
    assert g.half(status + 23726) == 0


def verify_callback_dispatch(elf):
    from unicorn import UC_HOOK_CODE

    g = boot(elf, character_save({}), ("registry",))
    actor, _, guest = hunters(g)
    guest_slot = g.get(0x1885B58) + 32
    assert g.get(guest_slot) == 0
    g.put(guest_slot, guest)
    for group, slot, request in ((2, 30, 5034), (32, 1, 5006), (32, 3, 5211)):
        g.cpu.mem_write(guest + 9478, struct.pack("<H2xH", group, slot))
        packed = g.run(ENCODE, guest, request)
        assert packed == g.run(g.originals[ENCODE], guest, request)
        assert g.run(DECODE, guest, packed) == g.run(g.originals[DECODE], guest, packed)
    g.put(guest_slot, 0)
    manager = g.alloc(32)
    unit = g.alloc(32)
    calls = []
    native = ((COLLISION_PASS, manager, "collision"), (DISPATCH, actor, "dispatch"),
              (FX_RELEASE, unit, "release"))
    for hook, _, label in native:
        g.stub(g.originals[hook], lambda *_, label=label: calls.append(label) or 3)

    def frame():
        counts = []
        hook = g.cpu.hook_add(UC_HOOK_CODE, lambda *_: counts.append(1),
                              begin=0x9000000, end=0x90fffff)
        try:
            sizes = []
            for address, arg, _ in native:
                counts.clear()
                assert g.run(g.hooks[address], arg) == 3
                sizes.append(len(counts))
        finally:
            g.cpu.hook_del(hook)
        return sizes

    frame()
    assert calls == ["collision", "dispatch", "release"]
    register, _ = service(g)
    for ident in (60, 61):
        assert g.run(register, style_descriptor(g, ident, 0), 0, 0) == 0

    def callback(label, expected):
        addr = g.alloc(4)
        def record(arg, *_):
            if expected is not None:
                assert arg == expected, (label, arg)
            calls.append(label)
        g.stub(addr, record)
        return addr

    passes = g.get(api_for(g, b"mhgu::StyleCollisionPassV1", b"SCP1"))
    hurt = g.get(api_for(g, b"mhgu::StyleHurtObserverV1", b"SHO1"))
    playback = g.get(api_for(g, b"mhgu::StylePlaybackV1", b"SPB1"))
    release = g.get(api_for(g, b"mhgu::ParticleReleaseV1", b"PRL1"))
    tick = callback("private", actor)

    def observe(ident, poll):
        desc = g.alloc(12)
        g.cpu.mem_write(desc, struct.pack("<3I", tick, poll, 0))
        assert g.run(playback, ident, desc) == 1

    # Bind in reverse order and replace a callback after the first pass.
    for ident in (61, 60):
        g.run(passes, ident, callback(f"pass {ident}", manager))
        assert g.run(hurt, ident, callback(f"hurt {ident}", None)) == 1
        observe(ident, callback(f"peer {ident}", actor))
        assert g.run(release, ident, callback(f"release {ident}", unit)) == 1
    expected = ["pass 61", "pass 60", "collision", "hurt 61", "hurt 60",
                "peer 61", "peer 60", "dispatch", "release 61", "release 60", "release"]
    calls.clear()
    before = frame()
    assert calls == expected

    for ident in range(62, 94):
        assert g.run(register, style_descriptor(g, ident, 0), 0, 0) == 0
    calls.clear()
    after = frame()
    assert calls == expected
    assert before == after, (before, after)

    observe(61, 0)
    observe(60, callback("peer replaced", actor))
    g.run(passes, 60, callback("pass replaced", manager))
    calls.clear()
    frame()
    assert calls == ["pass 61", "pass replaced", "collision", "hurt 61", "hurt 60",
                     "peer replaced", "dispatch", "release 61", "release 60", "release"]
    print(f"GU callback dispatch: stable instruction counts {after} with 32 unrelated styles; order and replacement passed")


def replay(repo=REPO):
    check_case_coverage(repo)
    elf = (repo / "research/mhgu/main.elf").read_bytes()
    replay_load_order(repo, elf)
    verify_native_status_without_meter(elf)
    verify_native_paralysis_without_hold(elf)
    verify_callback_dispatch(elf)
    from verify_manual import replay as verify_manual
    verify_manual(repo, elf, CASES)
    for case in CASES:
        print(f"Checking {case[0]}-extreme", flush=True)
        replay_style(repo, elf, *case)
    print("GU registration and hunt preload: motions, sound, particles, hit shapes and HUD passed")


if __name__ == "__main__":
    replay()
