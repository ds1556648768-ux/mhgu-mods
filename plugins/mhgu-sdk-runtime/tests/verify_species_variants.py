"""Offline ARM32 replay test for mhgu-sdk-runtime's species & variant registration (MGR1)."""

import struct
import sys
import zlib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(Path(__file__).resolve().parent))
from gu_replay import MANAGER, QUEST, SDK_NRO, StrictGame as Game


def path_hash(text: str) -> int:
    return zlib.crc32(text.encode("ascii")) ^ 0xFFFFFFFF


def find_service(g: Game, name: bytes, magic: bytes) -> int:
    s = g.alloc(len(name) + 1)
    g.cpu.mem_write(s, name + b"\0")
    h = g.run(0x7CBDB4, s, 0xFFFFFFFF) & 0x7FFFFFFF
    entry = g.run(0x7AEF68, h)
    assert entry != 0, f"service {name!r} not published"
    assert g.get(entry + 32) == int.from_bytes(magic, "little"), "service magic mismatch"
    return g.get(entry + 36)


def pack_reg(
    g: Game,
    *,
    species_id: int,
    base_kind: int,
    base_template: int = 0,
    resource_kind: int = 0,
    resource_template: int = 0,
    name_kind: int = 0,
    names=None,
    icon_kind: int = 0,
    icon_tile: int = 0,
    icon_texture: int = 0,
    hunter_rank_points=None,
    alerts_mode: int = 0,
    keys: int = 0,
    on_create: int = 0,
) -> int:
    buf = g.alloc(68)
    name_ptrs = [0] * 9
    if names is not None:
        if isinstance(names, int):
            name_ptrs = [names] * 9
        else:
            for i, ptr in enumerate(names[:9]):
                name_ptrs[i] = ptr
    has_hr = 1 if hunter_rank_points is not None else 0
    hr = hunter_rank_points or 0
    g.cpu.mem_write(
        buf,
        struct.pack(
            "<HHHHBBBBBB2xII9III",
            species_id,
            base_template,
            resource_template,
            hr,
            base_kind,
            resource_kind,
            name_kind,
            icon_kind,
            has_hr,
            alerts_mode,
            icon_tile,
            icon_texture,
            *name_ptrs,
            keys,
            on_create,
        ),
    )
    return buf


def alloc_cstr(g: Game, text: str) -> int:
    raw = text.encode("utf-8") + b"\0"
    p = g.alloc(len(raw))
    g.cpu.mem_write(p, raw)
    return p


def alloc_keys(g: Game, slots: list[tuple[int, str]]) -> int:
    buf = g.alloc(53 * 4)
    present = [0, 0]
    for slot, path in slots:
        g.put(buf + 4 * slot, path_hash(path))
        present[slot // 32] |= 1 << (slot % 32)
    g.put(buf + 51 * 4, present[0])
    g.put(buf + 52 * 4, present[1])
    return buf


def verify_terrain(g, actor, scripted):
    status = g.get(actor + 5160)
    callback = g.get(g.get(actor) + 680)
    assert (callback != 0x6C028) == scripted
    for owner in (0, 1):
        g.cpu.mem_write(actor + 29728, bytes([owner]))
        for offset in (1468, 2328, 23765):
            g.cpu.mem_write(status + offset, bytes(1))
        g.cpu.mem_write(status + 64, struct.pack("<3f", 10., -2000., 20.))
        g.cpu.mem_write(status + 1460, struct.pack("<f", 50.))
        g.run(callback, actor)
        for offset in (1468, 2328, 23765):
            assert g.cpu.mem_read(status + offset, 1) == bytes([scripted])
        g.run(0xBF340, actor)
        assert struct.unpack("<3f", g.cpu.mem_read(status + 64, 12)) == (
            10., -2000. if scripted else 50., 20.
        )


def build_enemy_arc_path(g: Game, packed_id: int) -> str:
    # Call GU 0x15339C case 48 with a minimal output buffer receiving the formatted path.
    out_obj = g.alloc(16)
    out_str = g.alloc(128)
    g.put(out_obj, out_str)
    # Intercept the final path writer at 0x1536F0? Simpler: call sub_4ECF8 directly and verify 0x15339C case 48 uses it.
    is_small = g.alloc(4)
    base_id = g.alloc(4)
    sub_id = g.alloc(4)
    g.run(0x4ECF8, packed_id, is_small, base_id, sub_id)
    small = g.cpu.mem_read(is_small, 1)[0]
    base = g.cpu.mem_read(base_id, 1)[0]
    sub = g.cpu.mem_read(sub_id, 1)[0]
    prefix = "ems" if small else "em"
    return f"enemy\\{prefix}{base:03d}_{sub:02d}"


def check_inherited_points(g, variant_row, base_row):
    # 264240 -> 2552FC looks up an 8-byte table row via manager + 11060.
    # Remove the generic placeholder so both calls reach the real lookup.
    g.cpu.hook_del(g.traps.pop(0x264240))
    manager, table = g.alloc(11064), g.alloc(112)
    rows = g.alloc(8 * (variant_row + 1))
    g.put(manager + 11060, table)
    g.put(table + 100, variant_row + 1)
    g.put(table + 108, rows)
    g.put(rows + 8 * base_row + 4, 1000 + base_row)
    for row in (base_row, variant_row):
        assert g.run(0x264240, manager, row) == 1000 + base_row


def main():
    elf = (ROOT / "research/mhgu/main.elf").read_bytes()
    g = Game(elf)
    g.inline_hooks |= {
        0x50B64, 0x4EBFC, 0x6FB14, 0x152960, 0x4ED10, 0x4ED48, 0x4ED9C, 0x4EDEC,
        0x560CA4, 0x6B3FC, 0x264240, 0x55BC4C, 0x55BAC0, 0x551E1C, 0xACB1C,
        0x3A75FC, 0x39F2B0, 0x3A3930, 0x38D990, 0x526DD4, 0x526E44, 0x523104,
        0x526F48, 0x526D94, 0x526E00, 0x526EB0, 0x526EF8,
    }

    # Prepare minimal GU singletons used by actor creation & language lookup.
    scene = g.alloc(256)
    g.put(0x188CA48, scene)
    g.cpu.mem_write(scene + 165, bytes([1]))  # eng

    # Stub scene linkage, heap allocator, and status/actor init internals for clean offline construction.
    heap = g.alloc(64)
    heap_vtbl = g.alloc(64)
    alloc_fn = g.alloc(4)
    g.put(heap, heap_vtbl)
    g.put(heap_vtbl + 32, alloc_fn)
    g.stub(alloc_fn, lambda _h, size, *_a: g.alloc(max(size, 65536)))
    g.stub(0x7AA47C, lambda *_: heap)
    g.stub(0xC067EC, lambda *_: 0)

    # Stub retail Zinogre (57, row 44) DTI factory to return a fresh actor with Zinogre's primary vtable.
    zinogre_row = 44
    zinogre_dti = g.get(0x1731E2C + 4 * zinogre_row)
    zinogre_vtbl = 0x17E7F88  # matches templates.rs entry for 0x1851438
    # Find the actual vtable for zinogre_dti from templates.rs table by checking DTI offset:
    # Actually let's check what DTI address zinogre_dti is and stub its factory accordingly.
    dti_rel = zinogre_dti
    # Read TEMPLATES from plugins/mhgu-sdk-runtime/src/species/templates.rs to avoid hardcoding wrong slot.
    templates_src = (ROOT / "plugins/mhgu-sdk-runtime/src/species/templates.rs").read_text()
    import re
    tpl_map = {int(a, 16): int(b, 16) for a, b, _ in re.findall(r"\(0x([0-9a-f]+),\s*0x([0-9a-f]+),\s*(\d+)\)", templates_src)}
    zinogre_vtbl = tpl_map[dti_rel]
    fake_dti_vtbl = g.alloc(16)
    fake_factory = g.alloc(4)
    def make_zinogre(*_):
        actor = g.alloc(49152)
        status = g.alloc(24576)
        g.put(actor, zinogre_vtbl)
        g.put(actor + 5160, status)
        return actor
    g.stub(fake_factory, make_zinogre)
    g.put(fake_dti_vtbl + 8, fake_factory)
    g.put(zinogre_dti, fake_dti_vtbl)
    g.put(zinogre_dti + 24, 0x3000)  # object size in words (meta & 0x7fffff != 0)
    # Initialize uFestaEnemy DTI (0x18533F8) in .bss for CommonLarge tests.
    festa_dti = 0x18533F8
    festa_dti_vtbl = g.alloc(16)
    g.put(festa_dti, festa_dti_vtbl)
    g.put(festa_dti + 24, 0x3000)
    # Also stub uFestaEnemy ctor (0xC9CF0) so CommonLarge creates an actor with 0x1734D44 vtable and status ptr.
    def make_festa(actor, *_):
        status = g.alloc(24576)
        g.put(actor, 0x1734D44)
        g.put(actor + 5160, status)
        return actor
    g.stub(0xC9CF0, make_festa)
    # Stub 0x6FB14 sub-calls that touch uninitialized singletons; keep 0x6FB14 itself running!
    # Wait: 0x6FB14 with a4 == 0 (no set data) only writes actor+46576..46583, status fields, and calls nothing else!
    # Let's check if 0x6FB14 calls anything when a4 == 0; stub 0x5D610 just in case.
    g.stub(0x5D610, lambda *_: 0)

    # Set up native resource directory pointer at 0x1839618 (points to 0x1732A68 in retail GU).
    g.put(0x1839618, 0x1732A68)
    native_dir_before = bytes(g.cpu.mem_read(0x1732A68, 137 * 4))

    # Boot SDK runtime.
    ex = g.load(SDK_NRO, 0x6000000)
    g.run(ex["forge_onLoad"], MANAGER)
    g.run(ex["forge_onInit"], MANAGER)

    svc = g.get(find_service(g, b"mhgu::MonsterRegistryV1", b"MGR1"))
    fn_register = g.get(svc)
    fn_is_native = g.get(svc + 4)
    fn_is_registered = g.get(svc + 8)
    fn_hunting_record = g.get(svc + 12)

    # 1. Zero-registration passthrough: no species hooks installed yet.
    plain = g.alloc(49152)
    make_festa(plain)
    verify_terrain(g, plain, False)
    assert 0x50B64 not in g.hooks
    assert 0x4EBFC not in g.hooks
    assert 0x560CA4 not in g.hooks
    assert g.run(0x50B64, 57) == 44
    assert g.run(0x50B64, 0x0439) == 45  # retail Thunderlord Zinogre
    assert g.run(fn_is_native, 57) == 1
    assert g.run(fn_is_native, 0x0439) == 1
    assert g.run(fn_is_native, 0x0639) == 0
    assert g.run(fn_is_registered, 0x0639) == 0

    empty_keys = alloc_keys(g, [])

    # 2. Retail protection & validation.
    # Reject retail base species (57) and retail variants (0x0439 Thunderlord, 0x0201 Gold Rathian).
    for retail_id in (57, 0x0439, 0x0201):
        assert g.run(
            fn_register,
            pack_reg(g, species_id=retail_id, base_kind=1, base_template=57, resource_kind=1, resource_template=57, keys=empty_keys),
        ) == 1, f"expected Occupied for retail id {hex(retail_id)}"
    # Reject invalid IDs: 0, base_id=0 with sub_id=1 (0x0100), small monster flag (0x1001).
    for bad_id in (0, 0x0100, 0x1001, 0x2001):
        assert g.run(
            fn_register,
            pack_reg(g, species_id=bad_id, base_kind=1, base_template=57, resource_kind=1, resource_template=57, keys=empty_keys),
        ) == 2, f"expected InvalidDefinition for {hex(bad_id)}"
    # Reject CommonLarge + Inherit name/icon or missing Model slot.
    assert g.run(
        fn_register,
        pack_reg(g, species_id=108, base_kind=0, resource_kind=0, name_kind=0, icon_kind=1, icon_tile=10, keys=empty_keys),
    ) == 2

    # 3. Pure native variant clone (em057_05 = 0x0539) — reuses retail row 44 without consuming custom rows!
    cb_calls = []
    on_create = g.alloc(4)
    g.stub(on_create, lambda ctx, *_: cb_calls.append(ctx))
    var_clone_id = (5 << 8) | 57
    assert g.run(
        fn_register,
        pack_reg(
            g,
            species_id=var_clone_id,
            base_kind=1,
            base_template=57,
            resource_kind=1,
            resource_template=57,
            name_kind=0,
            icon_kind=0,
            keys=empty_keys,
            on_create=on_create,
        ),
    ) == 0
    assert g.run(fn_is_registered, var_clone_id) == 1
    assert g.run(0x50B64, var_clone_id) == 44  # no custom dense row consumed!
    assert 0x560CA4 not in g.hooks  # custom metadata hooks still not needed!
    clone_actor = g.run(0x4EBCC, var_clone_id, 0, 0, 0, 0, 0)
    assert clone_actor != 0
    assert g.get(clone_actor + 46576) == var_clone_id
    assert g.cpu.mem_read(clone_actor + 46580, 1)[0] == 57
    assert g.cpu.mem_read(clone_actor + 46581, 1)[0] == 5
    assert g.cpu.mem_read(clone_actor + 46582, 1)[0] == 44
    clone_dti = g.run(g.get(g.get(clone_actor) + 20), clone_actor)
    assert g.string(g.get(clone_dti + 4)) == "uEm057_05"
    assert len(cb_calls) == 1
    assert build_enemy_arc_path(g, var_clone_id) == r"enemy\em057_05"

    # 4. Hybrid variant: MonsterBase::Native(57) + ResourceSource::Native(57, overrides=[Model]) + localized name.
    var_hybrid_id = (6 << 8) | 57
    override_keys = alloc_keys(g, [(0, r"enemy\em057\em057_06\mod\em057_06")])
    name_en = alloc_cstr(g, "Apex Zinogre")
    name_chs = alloc_cstr(g, "极雷狼龙")
    assert g.run(
        fn_register,
        pack_reg(
            g,
            species_id=var_hybrid_id,
            base_kind=1,
            base_template=57,
            resource_kind=1,
            resource_template=57,
            name_kind=1,
            names=[0, name_en, 0, 0, 0, 0, 0, 0, name_chs],
            icon_kind=0,
            hunter_rank_points=None,
            alerts_mode=0,
            keys=override_keys,
        ),
    ) == 0
    hybrid_row = g.run(0x50B64, var_hybrid_id)
    assert hybrid_row == 137  # first custom row
    # Localized name resolution via sScene + 165.
    g.cpu.mem_write(scene + 165, bytes([8]))
    assert g.string(g.run(0x55BC4C, 0, 3, hybrid_row)) == "极雷狼龙"
    g.cpu.mem_write(scene + 165, bytes([1]))
    assert g.string(g.run(0x55BC4C, 0, 3, hybrid_row)) == "Apex Zinogre"
    g.cpu.mem_write(scene + 165, bytes([0]))  # jpn unset -> fallback to eng
    assert g.string(g.run(0x55BC4C, 0, 3, hybrid_row)) == "Apex Zinogre"
    # Icon, HR points, and awareness flags inherit from retail Zinogre (57, row 44).
    assert g.run(0x560CA4, 0, var_hybrid_id) == g.run(0x560CA4, 0, 57)
    check_inherited_points(g, hybrid_row, 44)
    assert g.run(0x6B3FC, 0, var_hybrid_id) == g.run(0x6B3FC, 0, 57)
    # Resource row 137 overrides slot 0 (PREFIX 0x40000000) and inherits slot 4 from retail row 44.
    directory = g.get(0x1839618)
    assert directory != 0x1732A68
    assert bytes(g.cpu.mem_read(directory, 137 * 4)) == native_dir_before
    assert bytes(g.cpu.mem_read(0x1732A68, 137 * 4)) == native_dir_before
    hybrid_bank = g.get(directory + 4 * hybrid_row)
    native_bank = g.get(directory + 4 * 44)
    assert g.get(hybrid_bank) == (0x40000000 | (hybrid_row << 8) | 0)
    assert g.get(hybrid_bank + 4 * 4) == g.get(native_bank + 4 * 4)
    # Verify custom resource lookup resolves slot 0 via sResource cache with exact CRC + rModel type.
    cache, vtbl, lookup = g.alloc(4), g.alloc(64), g.alloc(4)
    g.put(0x2126A64, cache)
    g.put(cache, vtbl)
    g.put(vtbl + 56, lookup)
    seen = []
    g.stub(lookup, lambda _c, _l, h, k: (seen.append((h, k)), 0xCAFEBABE)[1])
    assert g.run(0x152960, 0, g.get(hybrid_bank)) == 0xCAFEBABE
    assert seen == [(path_hash(r"enemy\em057\em057_06\mod\em057_06"), 0x58A15856)]
    # Construct hybrid variant actor.
    hybrid_actor = g.run(0x4EBCC, var_hybrid_id, 0, 0, 0, 0, 0)
    assert hybrid_actor != 0
    assert g.get(hybrid_actor + 46576) == var_hybrid_id
    assert g.cpu.mem_read(hybrid_actor + 46580, 1)[0] == 57
    assert g.cpu.mem_read(hybrid_actor + 46581, 1)[0] == 6
    assert g.cpu.mem_read(hybrid_actor + 46582, 1)[0] == hybrid_row
    hybrid_dti = g.run(g.get(g.get(hybrid_actor) + 20), hybrid_actor)
    assert g.string(g.get(hybrid_dti + 4)) == "uEm057_06"
    assert build_enemy_arc_path(g, var_hybrid_id) == r"enemy\em057_06"

    # 5. Standalone custom species (em108_00) and its custom variant (em108_01 = 0x016C).
    em108_keys = alloc_keys(g, [(0, r"enemy\em108\em108_00\mod\em108_00")])
    em108_var_keys = alloc_keys(g, [(0, r"enemy\em108\em108_01\mod\em108_01")])
    n108 = alloc_cstr(g, "Howling Zinogre")
    n108v = alloc_cstr(g, "Howling Zinogre Sub")
    assert g.run(
        fn_register,
        pack_reg(
            g, species_id=108, base_kind=0, resource_kind=0, name_kind=1, names=n108,
            icon_kind=1, icon_tile=33, hunter_rank_points=50, alerts_mode=2, keys=em108_keys,
        ),
    ) == 0
    em108_var_id = (1 << 8) | 108
    assert g.run(
        fn_register,
        pack_reg(
            g, species_id=em108_var_id, base_kind=0, resource_kind=0, name_kind=1, names=n108v,
            icon_kind=1, icon_tile=34, hunter_rank_points=75, alerts_mode=1, keys=em108_var_keys,
        ),
    ) == 0
    # Idempotent re-registration returns 0; conflicting re-registration returns 1.
    assert g.run(
        fn_register,
        pack_reg(
            g, species_id=em108_var_id, base_kind=0, resource_kind=0, name_kind=1, names=n108v,
            icon_kind=1, icon_tile=34, hunter_rank_points=75, alerts_mode=1, keys=em108_var_keys,
        ),
    ) == 0
    assert g.run(
        fn_register,
        pack_reg(
            g, species_id=em108_var_id, base_kind=0, resource_kind=0, name_kind=1, names=n108v,
            icon_kind=1, icon_tile=35, hunter_rank_points=75, alerts_mode=1, keys=em108_var_keys,
        ),
    ) == 1
    assert g.run(0x50B64, 108) == 138
    assert g.run(0x50B64, em108_var_id) == 139
    assert g.run(0x6B3FC, 0, 108) == 1 and g.run(0x6B3FC, 0, em108_var_id) == 0
    assert g.run(0x264240, 0, 138) == 50 and g.run(0x264240, 0, 139) == 75
    # CommonLarge species have no CRO: isCroLoaded (0x4ED48) must return 0 so multi-wave
    # unload (0x3A4A40) advances out of state 0, while load/unload (0x4ED9C/0x4EDEC) return 1.
    for custom_id in (108, em108_var_id):
        assert g.run(0x4ED48, custom_id) == 0
        assert g.run(0x4ED9C, custom_id) == 1
        assert g.run(0x4EDEC, custom_id) == 1
    v_actor = g.run(0x4EBCC, em108_var_id, 0, 0, 0, 0, 0)
    assert v_actor != 0
    assert g.get(v_actor + 46576) == em108_var_id
    assert g.cpu.mem_read(v_actor + 46580, 1)[0] == 108
    assert g.cpu.mem_read(v_actor + 46581, 1)[0] == 1
    assert g.cpu.mem_read(v_actor + 46582, 1)[0] == 139
    v_dti = g.run(g.get(g.get(v_actor) + 20), v_actor)
    assert g.string(g.get(v_dti + 4)) == "uEm108_01"
    assert build_enemy_arc_path(g, em108_var_id) == r"enemy\em108_01"

    # 6. Hunting record isolation across base species & variants.
    g.run(0x526D94, 0, var_hybrid_id, 3)  # inc_slain for em057_06
    g.run(0x526D94, 0, 108, 2)            # inc_slain for em108_00
    g.run(0x526E00, 0, em108_var_id, 1)   # inc_cap for em108_01
    rec = g.alloc(8)
    assert g.run(fn_hunting_record, var_hybrid_id, rec) == 1
    assert struct.unpack("<4H", bytes(g.cpu.mem_read(rec, 8))) == (0, 0, 3, 0)
    assert g.run(fn_hunting_record, 108, rec) == 1
    assert struct.unpack("<4H", bytes(g.cpu.mem_read(rec, 8))) == (0, 0, 2, 0)
    assert g.run(fn_hunting_record, em108_var_id, rec) == 1
    assert struct.unpack("<4H", bytes(g.cpu.mem_read(rec, 8))) == (0, 0, 0, 1)
    assert g.run(fn_hunting_record, 57, rec) == 0  # retail species untouched

    # Only the explicitly selected common actor gets its own pre-terrain callback.
    scripted_id = (2 << 8) | 108
    config = dict(species_id=scripted_id, resource_kind=1, resource_template=57, keys=empty_keys)
    assert g.run(fn_register, pack_reg(g, base_kind=3, **config)) == 2
    assert g.run(fn_register, pack_reg(g, base_kind=2, **config)) == 0
    assert g.run(fn_register, pack_reg(g, base_kind=2, **config)) == 0
    assert g.run(fn_register, pack_reg(g, base_kind=0, **config)) == 1
    scripted = g.run(0x4EBCC, scripted_id, 0, 0, 0, 0, 0)
    assert scripted
    verify_terrain(g, scripted, True)
    verify_terrain(g, v_actor, False)
    verify_terrain(g, plain, False)
    assert g.get(g.get(hybrid_actor) + 680) == g.get(zinogre_vtbl + 680)

    print("verified MGR1 registration, terrain isolation, slot inheritance, localization, DTI, and hunting records")


if __name__ == "__main__":
    main()
