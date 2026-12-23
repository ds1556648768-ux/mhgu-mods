"""Convert local 4U archives and verify the results against both games' native tables."""

import argparse
import os
from pathlib import Path
import struct
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[2]
sys.path[:0] = [str(ROOT / "tools"), str(ROOT / "plugins/mhgu-sdk-runtime/tests")]
from gu_replay import StrictGame
from mh4u_materials import compare_materials, compare_secondary_uv, load_materials
from monster_replay import _verify_initial_threat, member, verify_mh4u_emc
from verify_equipment_registry import install_fake_heap

TOOL = ROOT / "tools/mh4u-monster-port"
DAT = Path(os.getenv("MH4U_DAT", ROOT / "game_resources/mh4u"))
ROMFS = Path(os.getenv("MHGU_ROMFS", ROOT / "game_resources/mhgu"))


def word(blob, offset):
    return struct.unpack_from("<I", blob, offset)[0]


def parameter_owner(elf, source):
    # The first file of the resource descriptor used by MH4U 6894B8.
    def pointer(va):
        return word(elf, va - 0xFF000)

    path = pointer(pointer(0xEFC268 + 4 * source)) - 0xFF000
    return elf[path:elf.index(b"\0", path)].decode()


def native_loaders(elf):
    game = StrictGame(elf)
    install_fake_heap(game)
    actor, status = game.alloc(48000), game.alloc(4000)
    game.put(actor + 5160, status)
    for pc in (0x7AF37C, 0x7AF3A0):
        game.stub(pc, lambda size, *_: game.alloc(size))
    game.stub(0x8260D4, lambda buf, *_: game.put(buf + 12, 0) or buf)
    game.stub(0x826130, lambda *_: 0)
    current = b""
    consumed = 0

    def read(buf, dst, size, *_):
        nonlocal consumed
        offset = game.get(buf + 12)
        assert offset == consumed and offset + size <= len(current)
        game.cpu.mem_write(dst, current[offset:offset + size])
        consumed += size
        game.put(buf + 12, consumed)
        return size

    game.stub(0x82710C, read)

    def load(data, pc, size):
        nonlocal current, consumed
        current, consumed = data, 0
        resource, blob = game.alloc(size), game.alloc(len(data))
        if pc == 0x538BC:
            game.put(resource, 0x1732FEC)
        elif pc == 0x5575C:
            game.put(resource, 0x1733020)
        game.cpu.mem_write(blob, data)
        assert game.run(pc, resource, blob) == 1
        assert consumed == len(data), (hex(pc), consumed, len(data))
        return resource

    def check(base, tune, emd, etd, emc, expected_hp, dtp, mrl):
        from unicorn import arm_const as arm
        load_materials(game, actor, mrl)
        tracking = []
        p = word(emd, 0x8C)
        while p and word(emd, p) != 0xFFFFFFFF:
            if emd[p + 4] == 1:
                tracking.append(struct.unpack_from("<IB3xII", emd, p))
            p += 24
        parts = load(dtp, 0x5575C, 216)
        assert game.cpu.mem_read(parts + 141, 1)[0] == len(tracking)
        base_ptr = game.get(parts + 104)
        for i, row in enumerate(tracking):
            assert struct.unpack("<IB3xII", game.cpu.mem_read(base_ptr + 16 * i, 16)) == row
        # A zero default weight still occupies a slot for a mode-3 override.
        if any(row[3] == 0 for row in tracking):
            game.put(actor + 30192, parts)
            for off in (28, 30020):
                game.put(actor + off, 0x3F800000)
            for mode in (1, 3):
                game.put(actor + 30024, mode)
                game.cpu.mem_write(actor + 29984, bytes(12))
                game.cpu.mem_write(actor + 29996, struct.pack("<6H", *([128] * 6)))
                game.cpu.reg_write(arm.UC_ARM_REG_S0, 0x47000000)
                game.run(0xA7BAC, actor)
                assert [game.half(actor + 29984 + 2 * slot) for _, _, slot, _ in tracking] == [
                    limit if mode == 1 else 128 for _, _, _, limit in tracking
                ]
        verify_mh4u_emc(game, emc)
        game.put(actor + 30184, load(base, 0x538BC, 208))
        for pc, field, size in [(0x712E8, 0x54, 52), (0x71304, 0x58, 4)]:
            offset = word(emd, field)
            assert game.cpu.mem_read(game.run(pc, actor), size) == emd[offset:offset + size]
        dt = load(tune, 0x57740, 296)
        game.put(actor + 30188, dt)
        assert game.get(dt + 100) == expected_hp
        for ptr, field, size in [(104, 20, 80), (112, 28, 80), (124, 40, 16 * tune[10])]:
            offset = word(etd, field)
            assert game.cpu.mem_read(game.get(dt + ptr), size) == etd[offset:offset + size]
        _verify_initial_threat(game, actor, struct.unpack_from("<4f", etd, word(etd, 40)))

    return check


def verify(source, tag, nx, bindings, elf, check, *, base_hp=None):
    tables = DAT / "data/em_data.arc"
    owner = parameter_owner(elf, source)
    etd = member(tables, owner, 0x3D8BBBAC)
    emd = member(tables, owner, 0x0A0E48D4)
    arc = nx / f"arc/enemy/{tag}.arc"
    base = member(arc, rf"enemy\dt_base\{tag}_dtbase")
    tune = member(arc, rf"enemy\dt_tune\{tag}_dttune")
    assert base[21:25] == emd[12:16] and base[26] == emd[17]
    assert base[25] == (11 if emd[16] == 9 else emd[16])
    assert base[54:106] == emd[word(emd, 80):word(emd, 80) + 52]
    # Raw EMD condition IDs need a per-entity GU slot mapping from the plugin.
    dtp = member(arc, rf"enemy\dt_base\{tag}_dtbparts", 0x1BBC291E)
    assert dtp[:4] == b"DTP\0" and dtp[8] == 0
    hde = member(arc, rf"enemy\hit_data\{tag}_attackdata")
    hts = member(arc, rf"enemy\hit_data\{tag}_hitsize")
    assert word(hde, 8) == word(etd, 12)
    assert all(index < word(hts, 8) for index in hde[16 + 25::32])
    emc = member(arc, rf"enemy\cmd_tbl\{tag}_cmdtbl")
    assert emc == (nx / f"enemy/{tag}/main.emc").read_bytes()
    mrl = member(arc, rf"enemy\{tag}\mod\{tag}", 0x2749C8A8)
    if source == 45:
        assert "EMC_EVENT_21_0" in bindings
    original = DAT / f"data/em{source:03}.arc"
    raw = original.read_bytes()
    source_motions = {}
    materials = []
    for i in range(struct.unpack_from("<H", raw, 6)[0]):
        name, kind = struct.unpack_from("<64sI", raw, 12 + 80*i)
        name = name.rstrip(b"\0").decode()
        if kind == 0x2749C8A8 and name.startswith("enemy\\"):
            leaf = name.split("\\")[-1]
            if leaf.startswith("em") and len(leaf) == 5 and leaf[2:].isdigit():
                materials.append(name)
        if kind == 0x76820D81 and name.startswith("enemy\\"):
            source_motions[int(name.rsplit("_", 1)[1])] = name
    own = rf"enemy\em{source:03}\mod\em{source:03}"
    if own not in materials:
        (own,) = materials
    model = member(original, own, 0x58A15856)
    src_mrl = member(original, own, 0x2749C8A8)
    compare_materials(model, src_mrl, mrl)
    compare_secondary_uv(model, src_mrl, member(arc, rf"enemy\{tag}\mod\{tag}", 0x58A15856), mrl)
    check(base, tune, emd, etd, emc, word(etd, 16) if base_hp is None else base_hp, dtp, mrl)
    for bank, name in source_motions.items():
        assert member(arc, rf"enemy\{tag}\mot\{tag}_{bank}") == member(original, name)
    if not source_motions:
        assert "Motion0" not in bindings and "SoundCall" not in bindings


def convert(root, config, *, rejected=None):
    profile = root / "port.toml"
    profile.write_text(config)
    bindings = root / "bindings.rs"
    result = subprocess.run([TOOL / "target/release/mh4u-monster-port", "--dat", DAT, "--romfs", ROMFS,
                             "--profile", profile, "--output-native", root, "--bindings", bindings],
                            check=rejected is None, capture_output=rejected is not None, text=True)
    if rejected is not None:
        assert result.returncode and rejected in result.stderr, (config, result.stderr)
        assert not bindings.exists() and not (root / "arc").exists()
        return
    return bindings.read_text()


def verify_entity_hp(elf, gu):
    # Probe independent overrides without editing a plugin or publishing a quest.
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        bindings = convert(root, """
            source = "em024"
            target = 92
            [combat]
            base_hp = 12345
            [entities.tail]
            source = "em083"
            target = 93
            [entities.tail.combat]
            base_hp = 12346
        """)
        verify(24, "em092_00", root, bindings, elf, native_loaders(gu), base_hp=12345)
        verify(83, "em093_00", root, bindings, elf, native_loaders(gu), base_hp=12346)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--all", action="store_true", help="check every local emNNN.arc")
    args = parser.parse_args()
    subprocess.run(["cargo", "build", "--release", "--locked", "--manifest-path", TOOL / "Cargo.toml"], check=True)
    with tempfile.TemporaryDirectory() as tmp:
        # Reject the base species, its occupied deviant and an out-of-range
        # family before the converter writes any output.
        for base, variant in [(57, 0), (57, 4), (110, 1)]:
            convert(Path(tmp), f"source = 'em049'\ntarget = {base}\ntarget_variant = {variant}\n",
                    rejected=f"em{base:03}_{variant:02}")
    sources = [1, 2, 24, 26, 45, 46, 49, 66, 81, 109]
    if args.all:
        sources = sorted(int(p.stem[2:]) for p in (DAT / "data").glob("em[0-9][0-9][0-9].arc"))
    assert sources
    elf = (ROOT / "research/mh4u/main.elf").read_bytes()
    gu = (ROOT / "research/mhgu/main.elf").read_bytes()
    for source in sources:
        check = native_loaders(gu)
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            target, variant = (57, 1) if source == 49 else (92, 0)
            config = f"source = 'em{source:03}'\ntarget = {target}\ntarget_variant = {variant}\n"
            bindings = convert(root, config)
            try:
                verify(source, f"em{target:03}_{variant:02}", root, bindings, elf, check)
            except Exception as e:
                e.add_note(f"MH4U source em{source:03}")
                raise
    verify_entity_hp(elf, gu)
    print(f"Verified per-entity HP overrides, {len(sources)} 4U enemy ARCs, material tracks, autoplay, GU EMC references, DTB/DTT/DTP loaders and initial threat updates")


if __name__ == "__main__":
    main()
