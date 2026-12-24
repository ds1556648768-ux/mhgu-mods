"""Strict ARM32 replay for BGM, monster queries, destruction, replication and gather lifetimes."""

import struct
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(Path(__file__).resolve().parent))
from gu_replay import MANAGER, SDK_NRO, StrictGame as Game, build_probe


def find_service(g: Game, name: bytes, magic: bytes) -> int:
    s = g.alloc(len(name) + 1)
    g.cpu.mem_write(s, name + b"\0")
    h = g.run(0x7CBDB4, s, 0xFFFFFFFF) & 0x7FFFFFFF
    entry = g.run(0x7AEF68, h)
    assert entry != 0, f"service {name!r} not published"
    assert g.get(entry + 32) == int.from_bytes(magic, "little"), "service magic mismatch"
    return g.get(entry + 36)


GATHER_HOOKS = {0x31B6E0, 0x31AAF4, 0x3186D4, 0x319408}
GATHER_PROBE = r'''#![no_std]
use mhgu_sdk::{gather::{GatherDropRow, GatherKind, GatherNodeHandle, GatherNodeSpec}, sync::Shared};

#[forge::entry]
fn start() {}

static NODE: Shared<Option<GatherNodeHandle>> = Shared::new(None);
static DROPS: [GatherDropRow; 2] = [GatherDropRow::new(100, 1, 1), GatherDropRow::END];

#[unsafe(no_mangle)]
pub extern "C" fn spawn(area: u8) -> i32 {
    let node = GatherNodeHandle::spawn(&GatherNodeSpec {
        area, position: [1., 2., 3.], radius: 20., height: 30., count: 2,
        lifetime_frames: -1., kind: GatherKind::Mining, drops: &DROPS,
    });
    NODE.with(|saved| *saved = node);
    node.map_or(-1, |n| i32::from(n.raw()))
}

#[unsafe(no_mangle)]
pub extern "C" fn move_node() -> bool {
    NODE.with(|saved| saved.is_some_and(|n| n.set_position([4., 5., 6.])))
}

#[unsafe(no_mangle)]
pub extern "C" fn active() -> bool {
    NODE.with(|saved| saved.is_some_and(|n| n.is_active()))
}

#[unsafe(no_mangle)]
pub extern "C" fn remove() {
    NODE.with(|saved| {
        if let Some(n) = *saved { n.unregister(); }
    });
}
'''


def verify_gather(g, probe_path):
    service = find_service(g, b"mhgu::GatherNodeV1", b"GTN1")
    generation = g.get(service + 4)
    assert not GATHER_HOOKS.intersection(g.hooks)
    mgr, pool = g.alloc(256), g.alloc(128 * 128)
    g.put(0x1889EC0, mgr)
    g.put(mgr + 36, pool)
    assert g.run(0x31B6E0, mgr, 0) == pool
    g.run(0x31AAF4, mgr, pool)
    assert g.run(generation, mgr, pool) == 0
    assert not GATHER_HOOKS.intersection(g.hooks)

    # Use both saved ARM instructions, as in the Forge Switch trampoline.
    g.grid_hooks = g.grid_hooks | GATHER_HOOKS
    g.inline_hooks = g.inline_hooks | GATHER_HOOKS
    client = g.load(probe_path, 0x6800000)
    for entry in ("forge_onLoad", "forge_onInit"):
        g.run(client[entry], MANAGER)
    assert g.run(client["spawn"], 13) == 0xFFFFFFFF
    assert not GATHER_HOOKS.intersection(g.hooks)
    g.put(mgr + 96, 0x7FFF)
    handle = g.run(client["spawn"], 1)
    assert handle == 0x7FFF and GATHER_HOOKS <= g.trampolines.keys()
    assert g.run(client["active"]) == g.run(client["move_node"]) == 1
    assert g.cpu.mem_read(pool + 4, 12) == struct.pack("<3f", 4, 5, 6)
    old_generation = g.run(generation, mgr, pool)
    assert old_generation
    drops = g.get(pool + 56)
    count = g.half(pool + 80)
    assert drops and count == 2
    # The original field checks still guard unexpected mutations within a generation.
    g.put(pool + 56, g.alloc(8))
    assert not g.run(client["move_node"])
    g.run(client["remove"])
    assert g.run(0x31B16C, mgr, handle) == pool
    g.put(pool + 56, drops)
    assert g.run(client["active"]) == 1

    def register_identical(node):
        assert node == pool and g.half(node + 76) == handle
        g.run(0x3191A0, node, 1)
        g.run(0x319358, node, drops, 0)
        g.cpu.mem_write(node + 78, struct.pack("<HH", count, count))
        g.put(node + 100, 18)
        g.cpu.mem_write(node + 4, struct.pack("<3f", 999, 999, 999))
        g.run(0x31ABAC, mgr, node, 0)
        assert g.run(0x31B16C, mgr, handle) == pool
        before = bytes(g.cpu.mem_read(node, 128))
        assert g.run(client["active"]) == g.run(client["move_node"]) == 0
        g.run(client["remove"])
        assert g.run(0x31B16C, mgr, handle) == pool
        assert g.cpu.mem_read(node, 128) == before

    # GU itself frees and reuses this slot after one full native ID cycle.
    g.run(0x31AAF4, mgr, pool)
    assert g.run(generation, mgr, pool) == 0
    g.put(mgr + 96, handle + 0x8000)
    register_identical(g.run(0x31B6E0, mgr, 0))
    assert g.run(generation, mgr, pool) not in (0, old_generation)
    g.run(0x31AAF4, mgr, pool)

    # Repopulation and the inline allocator bypass both outer entry points.
    handle = g.run(client["spawn"], 1)
    assert handle == 0 and g.run(client["active"]) == 1
    g.stub(0x13EFD7C, lambda dst, size, *_: g.cpu.mem_write(dst, bytes(size)))  # __aeabi_memclr4
    g.run(0x31A4F4, mgr)
    assert g.run(generation, mgr, pool) == 0
    g.put(mgr + 96, handle + 0x8000)
    register_identical(g.run(0x31AA6C, mgr))
    assert g.run(generation, mgr, pool) != 0
    g.run(0x31AAF4, mgr, pool)
    assert g.run(client["spawn"], 1) == 1
    g.run(client["remove"])
    assert g.run(0x31B16C, mgr, 1) == 0
    assert g.run(generation, mgr, pool) == 0

    # A second independent SDK copy must observe the same lifetime table.
    other = g.load(probe_path, 0x6A00000)
    for entry in ("forge_onLoad", "forge_onInit"):
        g.run(other[entry], MANAGER)
    assert g.run(client["spawn"], 1) == 2
    g.run(0x319408, pool, 1)  # effect-only cleanup leaves the live slot valid
    assert g.run(client["active"]) == 1
    g.run(0x31AAF4, mgr, pool)
    g.put(mgr + 96, 0x8002)
    assert g.run(other["spawn"], 1) == 2
    g.put(pool + 56, drops)  # match the first client's table exactly
    assert g.run(client["move_node"]) == 0
    g.run(client["remove"])
    assert g.run(0x31B16C, mgr, 2) == pool

    # Both GU destructors clear the singleton before 31A198 frees the pool.
    g.put(0x1889EC0, 0)
    g.stub(0x3185CC, lambda *_: 0)  # no real heap allocation in this fixture
    g.run(0x31A198, mgr)
    assert g.get(mgr + 36) == 0
    g.put(0x1889EC0, mgr)
    g.put(mgr + 36, pool)
    assert not g.run(generation, mgr, pool)
    assert g.run(client["active"]) == g.run(other["active"]) == 0


def main():
    elf = (ROOT / "research/mhgu/main.elf").read_bytes()
    g = Game(elf)
    g.inline_hooks |= {
        0x4E60D4, 0x50B64, 0x4EBFC, 0x6FB14, 0xACB1C, 0xC9D98,
        0x4ED10, 0x4ED48, 0x4ED9C, 0x4EDEC, 0x560CA4, 0x6B3FC,
        0x264240, 0x55BC4C, 0x55BAC0, 0x551E1C, 0x152960,
        0x3A75FC, 0x39F2B0, 0x3A3930, 0x38D990, 0x526DD4, 0x526E44,
        0x523104, 0x526F48, 0x526D94, 0x526E00, 0x526EB0, 0x526EF8,
    }
    # Initialize uFestaEnemy DTI (0x18533F8) in .bss for CommonLarge species registration.
    festa_dti_vtbl = g.alloc(16)
    g.put(0x18533F8, festa_dti_vtbl)
    g.put(0x18533F8 + 24, 0x3000)

    ex = g.load(SDK_NRO, 0x6000000)
    g.run(ex["forge_onLoad"], MANAGER)
    g.run(ex["forge_onInit"], MANAGER)

    # 1. SDK-alone check: BattleBgmV1 published, 0x4E60D4 NOT hooked yet (pure native path).
    bgm_svc = find_service(g, b"mhgu::BattleBgmV1", b"BBG1")
    fn_reg_bgm = g.get(bgm_svc)
    behavior_grp = find_service(g, b"mhgu::MonsterBehaviorV3", b"MHB3")
    query_svc = g.get(behavior_grp + 4)
    fn_reg_query = g.get(query_svc)
    assert 0x4E60D4 not in g.hooks, "BGM hook must remain uninstalled before registration"

    # Native 0x4E60D4 resolves retail species 58 (Amatsu) phase 0 -> (bank=1, track=58).
    # Populate sQuest/scene singleton (0x188CA48) so StrictGame never reads low address 0x48.
    scene_desc = g.alloc(128)
    g.put(0x188CA48, scene_desc)
    g.cpu.mem_write(scene_desc + 72, bytes([16, 1]))
    sound = g.alloc(7232)
    g.cpu.mem_write(sound + 6805, bytes([1]))  # quest mode
    g.put(sound + 7052, 0)
    cand = g.alloc(16)
    bank_out = g.alloc(4)
    track_out = g.alloc(4)
    g.cpu.mem_write(cand, struct.pack("<HHHH", 58, 0, 0, 7))
    g.run(0x4E60D4, sound, cand, bank_out, track_out)
    assert g.cpu.mem_read(bank_out, 1)[0] == 1
    assert g.get(track_out) == 58

    # 2. Stub sResource loader + rSoundStreamRequest::find (0xB6D72C) + AddRef (0x887648).
    res_mgr, res_vtbl, load_fn = g.alloc(4), g.alloc(64), g.alloc(4)
    g.put(0x2126A64, res_mgr)
    g.put(res_mgr, res_vtbl)
    g.put(res_vtbl + 48, load_fn)

    fake_stqr = g.alloc(0xC0)
    g.put(fake_stqr + 80, 1)  # READY flag
    loaded_paths = []
    add_refs = []
    valid_tracks = {10, 20}

    def fake_load(_mgr, dti, path_ptr, mode):
        assert dti == 0x2125D40 and mode == 1
        raw = bytes(g.cpu.mem_read(path_ptr, 64)).split(b"\0", 1)[0].decode()
        loaded_paths.append(raw)
        return fake_stqr

    g.stub(load_fn, fake_load)
    g.stub(0xB6D72C, lambda res, track, *_: 1 if (res == fake_stqr and track in valid_tracks) else 0)
    g.stub(0x887648, lambda res, *_: (add_refs.append(res), 0)[1])

    # Custom selector stub: tracks phase stored in test variable.
    phase = [10]
    select_stub = g.alloc(4)
    seen_sets = []

    def select_cb(set_id, *_):
        seen_sets.append(set_id)
        return phase[0]

    g.stub(select_stub, select_cb)

    stqr_path = g.alloc(64)
    g.cpu.mem_write(stqr_path, b"sound\\bgm\\em\\bgm_test\0")
    bad_path = g.alloc(64)
    g.cpu.mem_write(bad_path, b"sound/bad/slash\0")

    # Reject invalid species (0) and invalid slash path.
    assert g.run(fn_reg_bgm, 0, stqr_path, select_stub) == 0
    assert g.run(fn_reg_bgm, 93, bad_path, select_stub) == 0
    assert 0x4E60D4 not in g.hooks

    # Register species 93 -> installs 0x4E60D4 hook lazily; idempotent re-register succeeds.
    assert g.run(fn_reg_bgm, 93, stqr_path, select_stub) == 1
    assert g.run(fn_reg_bgm, 93, stqr_path, select_stub) == 1
    assert 0x4E60D4 in g.hooks

    # Unregistered species (58) still falls through to native (bank=1, track=58).
    g.cpu.mem_write(cand, struct.pack("<HHHH", 58, 0, 0, 3))
    g.run(0x4E60D4, sound, cand, bank_out, track_out)
    assert g.cpu.mem_read(bank_out, 1)[0] == 1
    assert g.get(track_out) == 58
    assert g.get(sound + 6800) == 0

    # Registered species 93 in quest mode -> populates bank 4 (+6800) with AddRef and returns (4, 10).
    g.cpu.mem_write(cand, struct.pack("<HHHH", 93, 0, 0, 42))
    assert g.run(0x4E60D4, sound, cand, bank_out, track_out) == 1
    assert g.cpu.mem_read(bank_out, 1)[0] == 4
    assert g.get(track_out) == 10
    assert g.get(sound + 6800) == fake_stqr
    assert add_refs == [fake_stqr]
    assert seen_sets == [42]
    assert loaded_paths == [r"sound\bgm\em\bgm_test"]

    # Phase switch to track 20 reuses bank 4 without extra AddRef or resource reload.
    phase[0] = 20
    assert g.run(0x4E60D4, sound, cand, bank_out, track_out) == 1
    assert g.cpu.mem_read(bank_out, 1)[0] == 4
    assert g.get(track_out) == 20
    assert len(add_refs) == 1

    # NO_OVERRIDE (0xFFFFFFFF) falls back to native path.
    phase[0] = 0xFFFFFFFF
    g.put(0x188CA48, g.alloc(128))
    g.cpu.mem_write(g.get(0x188CA48) + 72, bytes([16, 1]))
    g.run(0x4E60D4, sound, cand, bank_out, track_out)
    assert g.cpu.mem_read(bank_out, 1)[0] == 1
    assert g.get(track_out) == 17  # native map 16 fallback

    # Occupied bank 4 by a different resource must NOT be clobbered.
    phase[0] = 10
    other_stqr = g.alloc(0xC0)
    g.put(sound + 6800, other_stqr)
    g.run(0x4E60D4, sound, cand, bank_out, track_out)
    assert g.get(sound + 6800) == other_stqr
    assert g.cpu.mem_read(bank_out, 1)[0] == 1

    # Non-quest mode (sound+6805 != 1) falls back to native path.
    g.put(sound + 6800, 0)
    g.cpu.mem_write(sound + 6805, bytes([2]))
    g.run(0x4E60D4, sound, cand, bank_out, track_out)
    assert g.get(sound + 6800) == 0
    assert g.cpu.mem_read(bank_out, 1)[0] == 1

    # 3. Verify MHB3 EMC query registration & vtable[133] dispatch on a custom species.
    spc_svc = g.get(find_service(g, b"mhgu::MonsterRegistryV1", b"MGR1"))
    fn_reg_species = g.get(spc_svc)

    # Register a minimal CommonLarge custom species 93 with 1 model key.
    keys = g.alloc(51 * 4 + 8)
    g.put(keys, 0x12345678)
    g.put(keys + 51 * 4, 1)  # Model slot present
    name_ptr = g.alloc(16)
    g.cpu.mem_write(name_ptr, b"TestBoss\0")
    reg = g.alloc(128)
    g.cpu.mem_write(
        reg,
        struct.pack(
            "<HHHHBBBBBB2xII9III",
            93, 0, 0, 0,
            0, 0, 1, 1, 1, 2,  # CommonLarge, Custom, Localized, Atlas, has_hrp, alerts=true
            0, 0,  # icon_tile=0, icon_texture=null
            name_ptr, name_ptr, 0, 0, 0, 0, 0, 0, 0,
            keys, 0,
        ),
    )
    assert g.run(fn_reg_species, reg) == 0

    # Resolve species 93's custom DTI -> actor_table via 0x7AEF68("uEm093_00").
    dti_name = g.alloc(16)
    g.cpu.mem_write(dti_name, b"uEm093_00\0")
    dti_hash = g.run(0x7CBDB4, dti_name, 0xFFFFFFFF) & 0x7FFFFFFF
    desc = g.run(0x7AEF68, dti_hash)
    assert desc != 0
    actor_vtbl = g.get(desc + 32)
    emc_query_fn = g.get(actor_vtbl + 133 * 4)
    assert emc_query_fn != 0

    # Fake actor with vtable = actor_vtbl, status ptr, species kind = 93.
    actor = g.alloc(47000)
    status = g.alloc(24200)
    g.put(actor, actor_vtbl)
    g.put(actor + 5160, status)
    g.cpu.mem_write(actor + 46576, struct.pack("<H", 93))

    # Before registering MonsterQueryV1, vtable[133] delegates to parent (uFestaEnemy returns 0).
    assert g.run(emc_query_fn, actor, 2) == 0

    # Register query handler for species 93 -> returns 100 + selector.
    q_stub = g.alloc(4)
    g.stub(q_stub, lambda _ctx, sel, *_: 100 + sel)
    assert g.run(fn_reg_query, 0, q_stub) == 0  # invalid species rejected
    assert g.run(fn_reg_query, 93, q_stub) == 1
    assert g.run(fn_reg_query, 93, q_stub) == 1  # idempotent
    assert g.run(emc_query_fn, actor, 0) == 100
    assert g.run(emc_query_fn, actor, 5) == 105

    # Only a matching, explicitly checked codec may discard the GU action.
    net_grp = find_service(g, b"mhgu::MonsterNetworkV1", b"MNW1")
    legacy = g.get(net_grp)
    checked = g.get(net_grp + 4)
    codec, unpack, packet = g.alloc(12), g.alloc(4), g.alloc(192)
    g.put(codec, q_stub)
    g.put(codec + 4, unpack)
    accept = [False]
    calls = []
    g.stub(unpack, lambda *_: (calls.append("codec"), int(accept[0]))[1])
    g.stub(0xCC154, lambda *_: (calls.append("GU"), 1)[1])
    g.cpu.mem_write(status + 424, b"\x08")
    g.cpu.mem_write(packet + 3, b"\x01")
    g.cpu.mem_write(packet + 134, b"R1")

    def receive(expected):
        calls.clear()
        g.run(g.hooks[0xCC154], actor, packet, 0)
        assert calls == expected, calls

    receive(["GU"])
    assert g.run(g.get(checked), 93, codec) == 1
    assert g.run(g.get(checked), 93, codec) == 1
    assert g.run(g.get(legacy), 93, codec) == 0
    receive(["codec"])
    accept[0] = True
    receive(["codec", "GU"])
    g.cpu.mem_write(packet + 134, bytes(2))
    receive(["GU"])
    g.cpu.mem_write(packet + 134, b"R1")
    g.cpu.mem_write(actor + 46576, struct.pack("<H", 58))
    receive(["GU"])
    g.cpu.mem_write(actor + 46576, struct.pack("<H", 93))

    # 4. Verify MHB3 destroy observer registration, deduplication, and 0xC9D98 dispatch.
    dtor_svc = g.get(behavior_grp + 8)
    fn_reg_dtor = g.get(dtor_svc)
    assert 0xC9D98 in g.trampolines
    g.stub(g.trampolines[0xC9D98], lambda _a, *_: 0)
    destroyed = []
    dtor_cb = g.alloc(4)
    g.stub(dtor_cb, lambda a, *_: (destroyed.append(a), 0)[1])
    assert g.run(fn_reg_dtor, dtor_cb) == 1
    assert g.run(fn_reg_dtor, dtor_cb) == 1  # idempotent: must fire only once per actor
    g.run(0xC9D98, actor)
    assert destroyed == [actor], f"expected single destroy callback for {actor:#x}, got {destroyed}"

    with tempfile.TemporaryDirectory(prefix="mhgu-gather-") as directory:
        probe = build_probe(Path(directory), "gather-probe", GATHER_PROBE)
        verify_gather(g, probe)

        # Consumer-first startup: no runtime, no unsafe generation fallback.
        reverse = Game(elf)
        mgr = reverse.alloc(256)
        reverse.put(0x1889EC0, mgr)
        reverse.put(mgr + 36, reverse.alloc(128 * 128))
        reverse.grid_hooks = reverse.grid_hooks | GATHER_HOOKS
        reverse.inline_hooks = reverse.inline_hooks | GATHER_HOOKS
        client = reverse.load(probe, 0x6800000)
        for entry in ("forge_onLoad", "forge_onInit"):
            reverse.run(client[entry], MANAGER)
        assert reverse.run(client["spawn"], 1) == 0xFFFFFFFF
        assert reverse.get(mgr + 96) == 0
        sdk = reverse.load(SDK_NRO, 0x6000000)
        for entry in ("forge_onLoad", "forge_onInit"):
            reverse.run(sdk[entry], MANAGER)
        assert not GATHER_HOOKS.intersection(reverse.hooks)
        assert reverse.run(client["spawn"], 1) == 0
        assert reverse.run(client["active"]) == 1
        reverse.run(client["remove"])
        assert not reverse.get(mgr + 92)

    print("verify_bgm_and_query: OK")


if __name__ == "__main__":
    main()
