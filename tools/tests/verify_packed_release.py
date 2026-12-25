"""Check packed ARC directory ordering, shared references and runtime mounting."""
from collections import Counter
from pathlib import Path
import argparse
import json
import struct
import sys
import zlib

TOOLS = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(TOOLS))
from monster_effect_routes import effect_routes
from package_release import (
    ACCEL_AXE, DALAMADUR, ER_WEAPONS_FOLDER, FRONTIER_EQUIPMENT, FRONTIER_MAPS, HOWLING_ZINOGRE, KINDS, MAGNET_SPIKE, MAPS_FOLDER,
    MH4U_MAPS, MH4U_MAPS_FOLDER, MH4U_MONSTERS_FOLDER, MONSTERS_FOLDER,
    PLUGINS, RELEASE_DIR, REPO, SDK_FOLDER, STYGIAN_ZINOGRE, SUPREMACY_DORAGYUROSU, TONFA, UTILITIES, UTILITIES_FOLDER,
    TARNISHED, VARUSABUROSU, VOLJANG, WEAPONS, WEAPONS_FOLDER, XR_WEAPONS_FOLDER,
)

sys.path.insert(0, str(PLUGINS / "great-sword-extreme/tests"))
sys.path.insert(0, str(PLUGINS / "mhgu-sdk-runtime/tests"))
from gu_replay import SDK_NRO
from verify_item_registry import verify_item_manifests
from verify_style import MANAGER, PROVIDER_BASE, boot, select_character


def verify_particle_material(name, data):
    assert data[:8] == b"MRL\0\x22\0\0\0", name
    count, textures, package = struct.unpack_from("<3I", data, 8)
    assert count == textures > 0 and package == 0xb2d34c60, name
    table, = struct.unpack_from("<I", data, 24)
    frontier = name.startswith(r"effect\frontier_")
    for index in range(count):
        row = table + 60 * index
        commands, = struct.unpack_from("<I", data, row + 24)
        block, = struct.unpack_from("<I", data, row + 52)
        params = struct.iter_unpack("<3I", data[block:block + 12 * (commands & 0xfff)])
        entries = {key: (kind & 15, value) for kind, value, key in params}
        assert entries[0x1c76e57d] == (0, 0xa826a57e), (name, index, "FAlbedoMap")
        assert entries[0x171dd572] == (0, 0x8e54a573), (name, index, "FTransparencyAlpha")
        assert entries[0xfdb6f5a7] == (0, 0xd41875c0), (name, index, "FDiffuseVertexColorMD")
        assert entries[0x870175e8] == (0, 0x5bbc25ea), (name, index, "FEmissionConstantEflEmu")
        assert entries[0xcd06f371] == (3, index + 1), (name, index, "tAlbedoMap")
        material = block + entries[0x6c801214][1]
        globals_at = block + entries[0x7b2c216d][1]
        assert struct.unpack_from("<3f", data, material) == (1., 1., 1.), (name, index)
        emission = struct.unpack_from("<3f", data, globals_at + 192)
        raster, = struct.unpack_from("<I", data, row + 20)
        if frontier:
            assert emission == (0.,) * 3 and raster == 0x923331d0, (name, index)
        elif name.startswith(r"effect\mh4u_"):
            # Original MRL +20 per row. Only the third material of
            # ef_em110 uses RSMesh (108cf0de), the first two are two-sided.
            cull_back = name.endswith(("_qe000_001", "_cm000_002")) or (
                name.endswith("_ef_em110") and index == 2
            )
            assert emission == (0. if name.endswith("_qe000_001") else 1.,) * 3, (name, index)
            assert raster == (0x108cf1c2 if cull_back else 0x923331d0), (name, index)
        else:
            assert emission in ((0.,) * 3, (1.,) * 3), (name, index)
            assert raster in (0x108cf1c2, 0x2ab011cf, 0x923331d0), (name, index)
            if count == 9:  # XR qe010_000 mixes wrap/clamp and emission within a single mesh.
                assert emission == (0. if index in (4, 5, 6) else 1.,) * 3
                sampler = 0x7100317e if index in (6, 8) else 0x11dae184
                assert entries[0xcaa79222] == (2, sampler), (name, index)
                assert raster == (0x108cf1c2 if index == 8 else 0x923331d0)
        name_crc, = struct.unpack_from("<I", data, row + 4)
        if frontier and name_crc == (zlib.crc32(b"blade") ^ 0xffffffff):
            # The three bank-4 strips use linear wrap, including the foot seam at V=1.
            assert entries[0xcaa79222] == (2, 0x7100317e), name
        if name == r"effect\frontier_ls\m501":
            assert data[globals_at + 4:globals_at + 16] == struct.pack("<3f", 0.982, 0.963, 1.)


def assets(path):
    b = path.read_bytes()
    assert b[:6] == b"ARC\0\x11\0"
    result = {}
    for i in range(struct.unpack_from("<H", b, 6)[0]):
        name, k, cs, ds, p = struct.unpack_from("<64s4I", b, 12 + 80 * i)
        key = name.rstrip(b"\0").decode(), k
        v = zlib.decompress(b[p : p + cs])
        assert len(v) == ds & 0x1FFFFFFF and key not in result
        if k == KINDS[".mrl"] and key[0].startswith(
            (r"effect\frontier_", "effect\\xr_ax\\", r"effect\mh4u_")
        ):
            verify_particle_material(key[0], v)
        if k == KINDS[".efl"] and key[0].startswith(r"effect\frontier_"):
            verify_frontier_shading(key[0], v, result)
        result[key] = v
    return result


LOAD = 0xBCAD18
PARSE = 0xB39F58


def material_refs(data):
    count, _, table = struct.unpack_from("<3I", data, 12)
    return [data[at + 12:at + 76].split(b"\0", 1)[0].decode()
            for at in range(table, table + count * 76, 76)]


def verify_frontier_shading(name, efl, resources):
    model = 48 + (struct.unpack_from("<I", efl, 52)[0] >> 8)
    flags = efl[model + 119]
    count = (flags >> 2) & 3
    assert count in (0, 1, 3) and flags & 0xc0 == 0, name
    light_group, = struct.unpack_from("<I", efl, model + 8)
    assert light_group == (4 if count else 0), (name, "stage light group", light_group, count)
    if flags & 0x3c == 0:
        return
    assert efl[model + 136:model + 139] == b"FZF", name
    assert struct.unpack_from("<I", efl, 8)[0] == len(efl) - 48
    if flags & 0x10:
        # GU can skip fully transparent nodes before submitting their model.
        # Only the optional lead-in can be transparent on a fixed-tint layer.
        curve = model + struct.unpack_from("<H", efl, model + 66)[0]
        keys = [efl[at:at + 8] for at in range(curve + 8, curve + 8 + 12 * efl[curve], 12)]
        hidden = keys.count(bytes(8))
        assert hidden <= 2 and hidden < len(keys), name
        assert keys == [bytes(8)] * hidden + [b"\xff" * 8] * (len(keys) - hidden), name
    mesh = efl[model + 80:efl.index(0, model + 80)].decode()
    mod = resources[mesh, KINDS[".mod"]]
    rows, = struct.unpack_from("<H", mod, 8)
    table, vertices, indices = struct.unpack_from("<3I", mod, 48)
    if count:
        assert indices > vertices, name
        for i in range(rows):
            draw = table + 48 * i
            assert mod[draw + 10] == 24 and struct.unpack_from("<I", mod, draw + 20)[0] == 0x207d603b
            assert struct.unpack_from("<H", mod, draw + 2)[0] * 24 == indices - vertices
            assert struct.unpack_from("<I", mod, draw + 4)[0] & 0xffffff == i << 12
    if flags & 0x20:
        offset = model + struct.unpack_from("<H", efl, model + 112)[0]
        assert count and offset == 48 + struct.unpack_from("<I", efl, 64)[0] + 112
        assert struct.unpack_from("<I", efl, offset)[0] == rows
        assert offset + 4 + 24 * rows == len(efl)
        for weights in struct.iter_unpack("<6f", efl[offset + 4:]):
            assert all(0 <= x <= 1 for x in weights), (name, weights)


def sound_refs(data):
    assert data[:8] == b"SBKR\x04\0\0\0"
    programs, count, mixes = struct.unpack_from("<3I", data, 8)
    at = 20 + programs * 12
    for _ in range(count):
        end = data.index(0, at)
        yield data[at:end].decode(), data[end + 1:end + 81]
        at = end + 81
    assert at + mixes * 8 == len(data)


def sound_requests(data):
    assert data[:8] == b"SRQR\x05\0\0\0"
    count, = struct.unpack_from("<I", data, 8)
    table, = struct.unpack_from("<I", data, 32)
    assert table == 52 + count * 132
    rows = {}
    for at in range(52, table, 132):
        row = data[at:at + 132]
        cue = struct.unpack_from("<H", row)[0] - 4096
        assert 0 <= cue < 65535 - 4096 and cue not in rows and len(row) == 132
        rows[cue] = row
    return rows


def verify_private_sounds(resources):
    """Check native lookup and channel scope independently of sample sharing."""
    banks = {name for name, kind in resources if kind == KINDS[".sbkr"]}
    assert banks and banks == {name for name, kind in resources if kind == KINDS[".srqr"]}
    for name in banks:
        bank = resources[name, KINDS[".sbkr"]]
        requests = resources[name, KINDS[".srqr"]]
        voices = list(sound_refs(bank))
        rows = sound_requests(requests)
        table, = struct.unpack_from("<I", requests, 32)
        path, = struct.unpack_from("<I", requests, table)
        assert requests[path:requests.index(0, path)].decode() == name
        programs = {}
        for i in range(struct.unpack_from("<I", bank, 8)[0]):
            flags, first, _ = struct.unpack_from("<3I", bank, 20 + 12 * i)
            program, count = flags & 65535, (flags >> 17) & 1023
            assert program <= 0x7fff and program not in programs and first + count <= len(voices), name
            programs[program] = range(first, first + count)
        used = set()
        role = name.rsplit("\\", 1)[1]
        xr = name.startswith("sound\\se\\pl\\xr_ax\\")
        for cue, row in rows.items():
            command, mode, k1, k2, k3, priority, equal, cap = struct.unpack_from("<IBx3h2B2xB", row, 8)
            nxt, program = struct.unpack_from("<2H", row, 28)
            assert nxt == 65535 or nxt - 4096 in rows
            assert mode <= 3 and equal <= 1 and row[84:96] == bytes(12)
            if command == 1:
                note = row[2]
                matches = [i for i in programs[program] if voices[i][1][76] <= note <= voices[i][1][77]]
                assert len(matches) == 1, (name, cue, program, note)
                used.update(matches)
            else:
                assert command in (0, 2, 3) and row[2] == 255, (name, cue, command)
            if xr:
                assert role in ("common", "weapon")
                assert command == (1 if cue else 2 if role == "common" else 0), (name, cue, command)
                if role == "weapon":
                    assert (mode, k1, k2, k3, priority, equal, cap) == (
                        0, 0, 50 if cue in (4, 5) else 10, 0, 50, 1, 1 if cue in (4, 5) else 6
                    )
                elif cue >= 50:
                    assert (mode, k1, k2, k3, priority, equal, cap) == (1, 123, 123, 0, 100, 1, 3)
                else:
                    assert (mode, k1, k3, equal) == (0, 0, 0, 1)
                    if cue in (0, 11, 13):
                        assert (k2, priority, cap) == (101, 110 if cue == 0 else 90, 1)
                    elif cue in (14, 15, 16, 17, 18, 20, 21, 22, 23):
                        assert k2 == 102 and cap == {15: 0, 22: 8}.get(cue, 1)
                        assert priority == (120 if cue >= 21 else 110 if cue == 16 else 100)
                continue
            assert command in (1, 2) and cap > 0 and equal == 1
            if name.startswith("sound\\se\\pl\\tarnished\\"):
                assert command == 1 and (mode, k2, k3, cap) == (0, -1, -1, 2)
                assert 0 <= k1 <= program and row[44:48] == bytes(4)
            elif role in ("base", "plus"):
                local = cue % 256
                assert cue < (512 if role == "plus" else 256)
                if local < 100:
                    assert (priority, cap) == (50 if local < 67 else 55, 22 if local < 70 else 1)
                if role == "plus" and cue < 256:
                    assert (mode, k1, k2, k3) == (1, 0x4606, 0, 0)
                    alias = rows[cue + 256]
                    assert row[2:12] == alias[2:12] and row[20:] == alias[20:]
                else:
                    shared = name.rsplit("\\", 1)[0] + r"\plus" in banks
                    assert (mode, k1) == ((2, 0x4606) if shared else (0, 6))
                    assert k2 > 0 and k3 == (30 if 70 <= local <= 99 else 0)
                    if role == "plus":
                        assert local in rows and row[2] == rows[local][2]
            else:
                expected = {"common": (1, 0x4601), "blade": (3, 0x460B)}.get(role, (2, 0x4602))
                assert (mode, k1) == expected and k2 >= 0, (name, cue, mode, k1, k2, k3)
                # Only the switch axe selects common01's two-tag request 2.
                if name == r"sound\se\pl\frontier_sa\common" and cue == 2:
                    assert (k2, k3) == (5, 6)
                else:
                    assert k3 == -1, (name, cue)
        assert used == set(range(len(voices))), (name, "unreachable sound zones")


def verify_model_effects(resources, ordered, namespace, expected, *, bank="particles", first=0):
    key = (rf"effect\{namespace}\{bank}", KINDS[".pel"])
    pel = resources[key]
    assert pel[:8] == b"PEL\0\x0f\0\0\0"
    group, count = struct.unpack_from("<2I", pel, 8)
    assert group == 0 and count == expected
    positions = {key: i for i, key in enumerate(ordered)}
    at = 16
    for i in range(count):
        name = pel[at + 1:at + 1 + pel[at]].decode()
        assert name == rf"effect\{namespace}\e{first + i}"
        at += 1 + pel[at]
        assert pel[at] == 0
        assert struct.unpack_from("<H", pel, at + 1 + 48)[0] == i
        at += 1 + 160
        effect_key = name, KINDS[".efl"]
        assert positions[effect_key] < positions[key]
        efl = resources[effect_key]
        assert efl.startswith(b"EFL\0") and struct.unpack_from("<HH", efl, 16) == (1, 1)
        model_offset = 48 + (struct.unpack_from("<I", efl, 52)[0] >> 8)
        mesh = efl[model_offset + 80:efl.index(0, model_offset + 80)].decode()
        material_key = mesh, KINDS[".mrl"]
        assert positions[material_key] < positions[mesh, KINDS[".mod"]] < positions[effect_key]
        assert all(positions[ref, KINDS[".tex"]] < positions[material_key]
                   for ref in material_refs(resources[material_key]))
    assert pel[at:] == bytes(4)


def verify_monster_effects(native, plugin, species, banks):
    routes = effect_routes((PLUGINS / plugin / "target/assets/bindings.rs").read_text())
    totals = Counter(int(name.split("_")[0]) for name in routes if not name.startswith("COMMON_"))
    assert totals == banks, (species, totals)
    resources = assets(native / f"arc/enemy/{species}.arc")
    verify_private_sounds(resources)
    verify_model_effects(resources, list(resources), f"frontier_{species}", sum(map(len, routes.values())))


def verify_relics(nx):
    source = PLUGINS / FRONTIER_EQUIPMENT / "dist" / FRONTIER_EQUIPMENT / "romfs/nativeNX"
    plugin = "plugins/frontier_equipment.nro"
    assert (nx / plugin).read_bytes() == (source / plugin).read_bytes()
    arc = "arc/frontier/relics.arc"
    assert (nx / arc).read_bytes() == (source / arc).read_bytes()
    bank = assets(nx / arc)
    groups = {302: 4, 904: 5, 906: 6, 907: 10, 908: 11, 1117: 1, 1203: 5, 1311: 11, 1312: 2}
    first_layer = 0
    for group, count in groups.items():
        verify_model_effects(bank, list(bank), "frontier_relics", count, bank=f"g{group}", first=first_layer)
        first_layer += count
    seen = set()
    selectors = set()
    for kind, first, count, final, attack, element, value, affinity, white in (
        (0, 10106, 10, "wk321", 340, 8, 45, 25, 380),
        (1, 10116, 3, "wk478", 330, 7, 32, 20, 370),
        (11, 10119, 3, "wk477", 320, 4, 38, 15, 360),
    ):
        path = f"table/equipment/weapon/w{kind:02}/frontier_relics.json"
        assert (nx / path).read_bytes() == (source / path).read_bytes()
        assert (nx / path).read_bytes() == (PLUGINS / FRONTIER_EQUIPMENT / f"weapon/w{kind:02}.json").read_bytes()
        table = json.loads((nx / path).read_bytes())
        assert table["weapon"] == kind
        rows = table["equipments"]
        assert [r["id"] for r in rows] == list(range(first, first + count))
        assert rows[1]["forge_recipe"]["keys"] == [2, 0, 0, 0]
        assert rows[0]["shop"] and rows[0]["price"] * 3 == 90000
        for parent, child in zip(rows[1:], rows[2:] + rows[:1]):
            edge = child["derived_from"]
            assert (edge["from"], edge["level"]) == (parent["id"], len(parent["levels"]))
            assert edge["recipe"]["materials"]
        assert len(rows) == count and rows[0]["model"].endswith("\\" + final)
        end = rows[0]["levels"][-1]
        assert (end["attack"], end["affinity"], end["slots"]) == (attack, affinity, 3)
        assert (rows[0]["element"], end["element_value"]) == (element, value)
        assert end["sharpness"][-2:] == [white, 450]
        if kind == 11:
            assert (rows[0]["element2"], end["element_value2"]) == (6, 25)
        for row in rows:
            assert row.get("archive", table["archive"]) == r"arc\frontier\relics"
            for effect in row.get("effects", []):
                params = effect["params"]
                assert all(1 <= n <= len(row["levels"]) for n in params.get("weapon_levels", ()))
                if effect["template"] == "mhgu:particle":
                    assert params["part_slot"] == params.get("joint", 0) == 0 and params["joint_pose"]
                    selectors.update((params["pel"], i) for i in params["selectors"])
                else:
                    assert effect["template"] in {"mhgu:material_anim", "mhgu:draw_group"}
            for field in (("model", "offhand_model") if kind in (1, 11) else ("model",)):
                model = row[field]
                seen.add(model)
                mesh = bank[model, KINDS[".mod"]]
                assert mesh.startswith(b"MOD\0") and struct.unpack_from("<I", mesh, 12)[0]
                refs = material_refs(bank[model, KINDS[".mrl"]])
                assert refs and all(bank[ref, KINDS[".tex"]].startswith(b"TEX\0") for ref in refs)
    particles = {rf"effect\frontier_relics\m{i}" for i in (30, 101, 102, 139, 181, 223, 249, 269, 271, 272)}
    assert len(seen) == 16 and seen | particles == {name for name, kind in bank if kind == KINDS[".mod"]}
    assert selectors == {(rf"effect\frontier_relics\g{k}", i) for k, n in groups.items() for i in range(n)}
    print("Frontier equipment: three native trees, recipes, stats, 16 meshes and 55 particle layers passed")


def verify_payloads(
    release, *, include_frontier_equipment=False, include_magnet_spike=False, include_tonfa=False,
    include_accel_axe=False, include_tarnished=False,
    include_howling_zinogre=False, include_supremacy_doragyurosu=False,
    include_voljang=False, include_varusaburosu=False, include_frontier_maps=False, include_utilities=False,
    include_stygian_zinogre=False, include_dalamadur=False, include_mh4u_maps=False,
):
    path = "romfs/nativeNX/arc/frontier"
    folders = [SDK_FOLDER, WEAPONS_FOLDER]
    if include_howling_zinogre or include_supremacy_doragyurosu or include_voljang or include_varusaburosu:
        folders.append(MONSTERS_FOLDER)
    if include_frontier_maps:
        folders.append(MAPS_FOLDER)
    if include_accel_axe:
        folders.append(XR_WEAPONS_FOLDER)
    if include_tarnished:
        folders.append(ER_WEAPONS_FOLDER)
    if include_utilities:
        folders.append(UTILITIES_FOLDER)
    if include_dalamadur or include_stygian_zinogre:
        folders.append(MH4U_MONSTERS_FOLDER)
    if include_mh4u_maps:
        folders.append(MH4U_MAPS_FOLDER)
    assert sorted(path.name for path in release.iterdir()) == sorted(folders)
    sdk = release / SDK_FOLDER
    assert (sdk / "romfs/nativeNX/plugins/mhgu-sdk.nro").read_bytes() == SDK_NRO.read_bytes()
    assert not (sdk / path / "common.arc").exists()
    common = assets(release / WEAPONS_FOLDER / path / "common.arc")
    used = Counter()
    expected_files = 14 + 5 * include_frontier_equipment + 4 * sum((include_magnet_spike, include_tonfa))
    native = Path("romfs/nativeNX")
    if include_utilities:
        nro = native / "plugins/mhgu-utilities.nro"
        source = PLUGINS / UTILITIES / "dist" / UTILITIES / nro
        assert (release / UTILITIES_FOLDER / nro).read_bytes() == source.read_bytes()
        expected_files += 1
    destination = release / MONSTERS_FOLDER / native
    monster_files = set()
    if include_howling_zinogre:
        source = PLUGINS / HOWLING_ZINOGRE / "dist" / HOWLING_ZINOGRE / native
        files = {"plugins/em057_11_howling_zinogre.nro", "arc/enemy/em057_11.arc",
                 "GUI/frontier/species/em057_11.tex",
                 "enemy/em057_11/main.emc",
                 "table/quest/howling_zinogre.json",
                 "table/monster_reward/howling_zinogre.json"}
        verify_monster_effects(destination, HOWLING_ZINOGRE, "em057_11", {1230: 31, 1231: 43, 1232: 14, 1233: 16})
        for quest in ("11000001", "11000002", "11000003"):
            files.update((f"loc/arc/quest/q{quest}.arc", f"loc/quest/questData/questData_{quest}.ext",
                          f"loc/quest/questLink/questLink_{quest}.qdl"))
            files.update(f"{lang}/quest/questData/questData_{quest}_{lang}.gmd"
                         for lang in ("chS", "chT", "eng", "fre", "ger", "ita", "spa"))
        for relative in files:
            assert (destination / relative).read_bytes() == (source / relative).read_bytes(), relative
        monster_files.update(files)
    if include_supremacy_doragyurosu:
        source = PLUGINS / SUPREMACY_DORAGYUROSU / "dist" / SUPREMACY_DORAGYUROSU / native
        files = {
            "plugins/em110_supremacy_doragyurosu.nro", "arc/enemy/em110_09.arc",
            "GUI/frontier/species/em110_09.tex", "enemy/em110_09/main.emc",
            "table/quest/supremacy_doragyurosu.json",
            "table/item/supremacy_doragyurosu.json",
            "table/monster_reward/supremacy_doragyurosu.json",
        }
        verify_monster_effects(destination, SUPREMACY_DORAGYUROSU, "em110_09",
                               {142: 28, 164: 27, 360: 19, 510: 35, 511: 20, 512: 14, 3504: 26, 3505: 24})
        for quest in (11000008, 11000009, 11000007):
            files.update((f"loc/arc/quest/q{quest}.arc", f"loc/quest/questData/questData_{quest}.ext",
                          f"loc/quest/questLink/questLink_{quest}.qdl"))
            files.update(f"{lang}/quest/questData/questData_{quest}_{lang}.gmd"
                         for lang in ("chS", "chT", "eng", "fre", "ger", "ita", "spa"))
        for relative in files:
            assert (destination / relative).read_bytes() == (source / relative).read_bytes(), relative
        monster_files.update(files)
    for enabled, plugin, tag, name, banks, first in (
        (include_voljang, VOLJANG, "em111_00", "voljang", {1310: 84}, 11000010),
        (include_varusaburosu, VARUSABUROSU, "em007_11", "varusaburosu",
         {1140: 21, 1141: 19, 1142: 41}, 11000013),
    ):
        if not enabled:
            continue
        source = PLUGINS / plugin / "dist" / plugin / native
        files = {
            f"plugins/{plugin.replace('-', '_')}.nro", f"arc/enemy/{tag}.arc",
            f"GUI/frontier/species/{tag}.tex", f"enemy/{tag}/main.emc",
            f"table/quest/{name}.json", f"table/item/{name}.json",
        }
        if (PLUGINS / plugin / "rewards.json").exists():
            files.add(f"table/monster_reward/{name}.json")
        verify_monster_effects(destination, plugin, tag, banks)
        for quest in range(first, first + 3):
            files.update((f"loc/arc/quest/q{quest}.arc", f"loc/quest/questData/questData_{quest}.ext",
                          f"loc/quest/questLink/questLink_{quest}.qdl"))
            files.update(f"{lang}/quest/questData/questData_{quest}_{lang}.gmd"
                         for lang in ("chS", "chT", "eng", "fre", "ger", "ita", "spa"))
        for relative in files:
            assert (destination / relative).read_bytes() == (source / relative).read_bytes(), relative
        monster_files.update(files)
    assert {p.relative_to(destination).as_posix() for p in destination.rglob("*") if p.is_file()} == monster_files
    if (destination / "table/item").is_dir():
        verify_item_manifests((REPO / "research/mhgu/main.elf").read_bytes(), destination / "table/item")
    expected_files += len(monster_files)
    if include_frontier_maps:
        source = PLUGINS / FRONTIER_MAPS / "dist" / FRONTIER_MAPS / native
        maps = release / MAPS_FOLDER / native
        files = {"plugins/frontier_maps.nro", "arc/stage/m70d/a00.arc",
                 "arc/stage/m70d/a01.arc", "arc/stage/m70d/m70d.arc", "loc/arc/stage/map_com/m70.arc",
                 "sound/bgm/map/m70d/wav/m70a00d.opus", "sound/bgm/map/m70d/wav/m70a01d.opus"}
        for lang in ("chS", "chT", "eng", "fre", "ger", "ita", "spa"):
            files.update((f"{lang}/arc/stage/map_com/m70_{lang}.arc",
                          f"{lang}/arc/stage/mapUI/m70d/a00_ui_{lang}.arc",
                          f"{lang}/arc/stage/mapUI/m70d/a01_ui_{lang}.arc"))
        assert {p.relative_to(maps).as_posix() for p in maps.rglob("*") if p.is_file()} == files
        for relative in files:
            assert (maps / relative).read_bytes() == (source / relative).read_bytes(), relative
        expected_files += len(files)
    mh4u_mon = release / MH4U_MONSTERS_FOLDER / native
    mh4u_files = set()
    for enabled, plugin, manifest, actors, quests in (
        (include_stygian_zinogre, STYGIAN_ZINOGRE, "stygian_zinogre", ("em057_01",), (14000004, 14000005, 14000006)),
        (include_dalamadur, DALAMADUR, "dalamadur", ("em096_00", "em097_00", "em096_01", "em097_01"),
         (14000001, 14000002, 14000007)),
    ):
        if not enabled:
            continue
        source = PLUGINS / plugin / "dist" / plugin / native
        files = {f"plugins/{plugin.replace('-', '_')}.nro"}
        files.update(f"table/{kind}/{manifest}.json" for kind in ("quest", "item", "monster_reward"))
        for species in actors:
            files.update((f"arc/enemy/{species}.arc", f"GUI/mh4u/species/{species}.tex",
                          f"enemy/{species}/main.emc"))
            resources = assets(mh4u_mon / f"arc/enemy/{species}.arc")
            assert any(kind == KINDS[".mrl"] and name.startswith(rf"effect\mh4u_{species}")
                       for name, kind in resources), species
        rows = json.loads((mh4u_mon / f"table/quest/{manifest}.json").read_bytes())
        assert tuple(row["quest_id"] for row in rows) == quests, manifest
        primary = actors[0]
        files.update((f"sound/bgm/em/bgm_{primary}.stqr", f"sound/bgm/em/wav/bgm_{primary}_p1.opus"))
        if plugin == DALAMADUR:
            files.add("sound/bgm/em/wav/bgm_em096_00_p2.opus")
            for scene in ("d0801", "d0802"):
                files.update((f"arc/ev/{scene}.arc", f"sound/bgm/event/quest/{scene}.stqr",
                              f"sound/bgm/event/quest/wav/{scene}.opus"))
                files.update(f"sound/bgm/event/quest/wav/{scene}_{n}.opus" for n in (2, 3, 4))
        for quest in quests:
            files.update((f"loc/arc/quest/q{quest}.arc", f"loc/quest/questData/questData_{quest}.ext",
                          f"loc/quest/questLink/questLink_{quest}.qdl"))
            files.update(f"{lang}/quest/questData/questData_{quest}_{lang}.gmd"
                         for lang in ("chS", "chT", "eng", "fre", "ger", "ita", "spa"))
        assert mh4u_files.isdisjoint(files)
        for relative in files:
            assert (mh4u_mon / relative).read_bytes() == (source / relative).read_bytes(), relative
        mh4u_files.update(files)
    if mh4u_files:
        assert {p.relative_to(mh4u_mon).as_posix() for p in mh4u_mon.rglob("*") if p.is_file()} == mh4u_files
        verify_item_manifests((REPO / "research/mhgu/main.elf").read_bytes(), mh4u_mon / "table/item")
        expected_files += len(mh4u_files)
    if include_mh4u_maps:
        source = PLUGINS / MH4U_MAPS / "dist" / MH4U_MAPS / native
        mh4u_maps = release / MH4U_MAPS_FOLDER / native
        files = {
            "plugins/mh4u_maps.nro",
            "arc/stage/m60d/a00.arc",
            "arc/stage/m60d/a01.arc",
            "arc/stage/m60d/m60d.arc",
            "loc/arc/stage/map_com/m60.arc",
            "sound/bgm/map/m60d/wav/m60a00d.opus",
            "sound/bgm/map/m60d/wav/m60a01d.opus",
        }
        for lang in ("chS", "chT", "eng", "fre", "ger", "ita", "spa"):
            files.update((
                f"{lang}/arc/stage/map_com/m60_{lang}.arc",
                f"{lang}/arc/stage/mapUI/m60d/a00_ui_{lang}.arc",
                f"{lang}/arc/stage/mapUI/m60d/a01_ui_{lang}.arc",
            ))
        assert {p.relative_to(mh4u_maps).as_posix() for p in mh4u_maps.rglob("*") if p.is_file()} == files
        for relative in files:
            assert (mh4u_maps / relative).read_bytes() == (source / relative).read_bytes(), relative
        expected_files += len(files)
    if include_accel_axe:
        source = PLUGINS / ACCEL_AXE / "dist" / ACCEL_AXE / native
        xr = release / XR_WEAPONS_FOLDER / native
        files = {"plugins/accel_axe.nro", "arc/xr/accel_axe.arc", "GUI/xr_accel_axe/icon.tex",
                 "table/equipment/weapon/w18/accel_axe.json"}
        for relative in files:
            assert (xr / relative).read_bytes() == (source / relative).read_bytes(), relative
        resources = assets(xr / "arc/xr/accel_axe.arc")
        verify_private_sounds(resources)
        assert any(kind == KINDS[".mrl"] and name.startswith("effect\\xr_ax\\")
                   for name, kind in resources)
        expected_files += len(files)
    if include_tarnished:
        source = PLUGINS / TARNISHED / "dist" / TARNISHED / native
        er = release / ER_WEAPONS_FOLDER / native
        files = {"plugins/tarnished.nro", "arc/er/tarnished.arc", "GUI/er_tarnished/icon.tex",
                 "table/equipment/weapon/w100/tarnished.json"}
        for relative in files:
            assert (er / relative).read_bytes() == (source / relative).read_bytes(), relative
        resources = assets(er / "arc/er/tarnished.arc")
        assert all(any(seg.startswith("tarnished") for seg in path.split("\\")) for path, _ in resources)
        verify_private_sounds(resources)
        table = json.loads((er / "table/equipment/weapon/w100/tarnished.json").read_bytes())
        assert table["weapon"] == 100
        for row in table["equipments"]:
            for key in ("model", "offhand_model"):
                if key in row:
                    assert (row[key], KINDS[".mod"]) in resources
                    assert (row[key], KINDS[".mrl"]) in resources
        expected_files += len(files)
    assert len([f for f in release.rglob("*") if f.is_file()]) == expected_files
    if include_tonfa:
        destination = release / WEAPONS_FOLDER / "romfs/nativeNX"
        source = PLUGINS / TONFA / "dist" / TONFA / "romfs/nativeNX"
        for relative in ("plugins/tonfa.nro", "arc/frontier/tonfa.arc", "GUI/frontier_tonfa/icon.tex",
                         "table/equipment/weapon/w17/tonfa.json"):
            assert (destination / relative).read_bytes() == (source / relative).read_bytes()
        resources = assets(destination / "arc/frontier/tonfa.arc")
        verify_private_sounds(resources)
        table = json.loads((destination / "table/equipment/weapon/w17/tonfa.json").read_bytes())
        assert [r["id"] for r in table["equipments"]] == [4353, 4354]
        assert {name for name, kind in resources if kind == KINDS[".mod"] and name.startswith("weapon")} == {
            row[key] for row in table["equipments"] for key in ("model", "offhand_model")
        }
        routes = (PLUGINS / TONFA / "target/assets/routes.bin").read_bytes()
        # Each route is one contiguous range in the package's PEL.
        last_start, last_count = struct.unpack_from("<HH", routes, len(routes) - 4)
        verify_model_effects(resources, list(resources), "frontier_tf", last_start + last_count)
    if include_frontier_equipment:
        verify_relics(release / WEAPONS_FOLDER / native)
    if include_magnet_spike:
        magnet = release / WEAPONS_FOLDER
        source = PLUGINS / MAGNET_SPIKE / "dist" / MAGNET_SPIKE
        arc = Path(path) / "magnet_spike.arc"
        for relative in ("romfs/nativeNX/plugins/magnet_spike.nro", arc,
                         "romfs/nativeNX/GUI/frontier_magnet_spike/icon.tex",
                         "romfs/nativeNX/table/equipment/weapon/w16/magnet_spike.json"):
            assert (magnet / relative).read_bytes() == (source / relative).read_bytes()
        resources = assets(magnet / arc)
        verify_private_sounds(resources)
        ordered = list(resources)
        table = json.loads((magnet / native / "table/equipment/weapon/w16/magnet_spike.json").read_bytes())
        assert [r["id"] for r in table["equipments"]] == [4097, 4098]
        assert {name for name, kind in resources if kind == KINDS[".mod"] and name.startswith("weapon")} == {
            r"weapon\frontier\magnet_spike\wk400", r"weapon\frontier\magnet_spike\wk451",
        }
        assert not any(name.startswith("weapon\\frontier\\relics\\") for name, _ in resources)
        for name in ("wk400", "wk451"):
            model = rf"weapon\frontier\magnet_spike\{name}"
            mesh = resources[model, KINDS[".mod"]]
            assert mesh[:5] == b"MOD\0\xd4" and all(struct.unpack_from("<3H", mesh, 6))
            assert struct.unpack_from("<H", mesh, 6)[0] == 11
            refs = material_refs(resources[model, KINDS[".mrl"]])
            assert len(refs) >= 2 and all((ref, KINDS[".tex"]) in resources for ref in refs)
            assert ordered.index((model, KINDS[".mrl"])) < ordered.index((model, KINDS[".mod"]))
        for bank, required in (("blade", {8, 9, 12, 13, 15, 18, 19}), ("common", {74, 241}),
                               ("weapon", {2, 3, 4, 8, 11}), ("trial", {2, 3, 4, 8, 11}),
                               ("voice_m", {35, 36}), ("voice_f", {35, 36})):
            name = rf"sound\se\pl\frontier_ms\{bank}"
            bank_key, request_key = (name, KINDS[".sbkr"]), (name, KINDS[".srqr"])
            bank_index = ordered.index(bank_key)
            assert bank_index < ordered.index(request_key)
            voices = list(sound_refs(resources[bank_key]))
            requests = resources[request_key]
            assert requests[:5] == b"SRQR\x05" and struct.unpack_from("<I", requests, 8)[0] == len(voices)
            cues = set()
            for i, (wave, _) in enumerate(voices):
                key = wave, KINDS[".adpcm"]
                assert ordered.index(key) < bank_index
                assert len(resources[key]) > 120 and any(resources[key][120:]), wave
                cues.add(struct.unpack_from("<H", requests, 52 + 132 * i)[0] - 4096)
            assert required <= cues
        motion_keys = [key for key in resources if key[1] == KINDS[".lmt"]]
        routes = (PLUGINS / MAGNET_SPIKE / "target/assets/frontier_ms_routes.bin").read_bytes()
        last_start, last_count = struct.unpack_from("<HH", routes, len(routes) - 4)
        verify_model_effects(resources, ordered, "frontier_ms", last_start + last_count)
        anchors = [(0x4005, 0x4007), (0x4004,), (0x4005, 0x4007), (0x4004,)] + [(255,)] * 4
        for selector, joints in enumerate(anchors, 1):
            hts = resources[rf"player\hit\frontier_ms\melee_{selector}", KINDS[".hts"]]
            assert hts[:4] == b"HTS\0"
            assert struct.unpack_from("<3I", hts, 8) == (1, 0, len(joints))
            assert struct.unpack_from("<I", hts, 20) == (24,)
            assert len(hts) == 24 + 48 * len(joints)
            for i, joint in enumerate(joints):
                assert struct.unpack_from("<3H", hts, 24 + 48 * i) == (joint, 0, 1)
        expected = {rf"player\mot\frontier_ms\{g}": (128 + n, None)
                    for g, n in ((0, 85), (2, 25), (4, 100))}
        expected.update({rf"weapon\frontier\magnet_spike\mot\{g}": (n, live)
                         for g, n, live in ((0, 85, 81), (1, 70, 3), (2, 25, 4), (4, 100, 75))})
        assert {name for name, _ in motion_keys} == expected.keys()
        for name, kind in motion_keys:
            lmt = resources[name, kind]
            slot_count, live = expected[name]
            assert lmt[:6] == b"LMT\0C\0" and struct.unpack_from("<H", lmt, 6)[0] == slot_count
            offsets = struct.unpack_from(f"<{slot_count}I", lmt, 8)
            assert all(8 + 4 * slot_count <= at < len(lmt) - 56 for at in offsets if at)
            if live is not None:
                assert sum(bool(at) for at in offsets) == live, name
        for name, frames in ((r"player\mot\frontier_ms\4", 91),
                             (r"weapon\frontier\magnet_spike\mot\4", 93)):
            lmt = resources[name, KINDS[".lmt"]]
            clip = struct.unpack_from("<I", lmt, 8 + 4 * 35)[0]
            assert clip and struct.unpack_from("<II", lmt, clip + 8) == (frames, 52)
            assert all(struct.unpack_from("<2I", lmt, 8 + 4 * 51)), (name, "boost motions")
    for name, tag in WEAPONS.items():
        package = f"{name}-extreme"
        nx = PLUGINS / package / "dist" / package / "romfs/nativeNX"
        plugin = f"plugins/{package.replace('-', '_')}.nro"
        assert (release / WEAPONS_FOLDER / "romfs/nativeNX" / plugin).read_bytes() == (nx / plugin).read_bytes()
        private = assets(release / WEAPONS_FOLDER / path / f"{tag}.arc")
        verify_private_sounds(private)
        if name == "gunlance":
            hit = private[r"player\hit\frontier_gl\shell", KINDS[".hts"]]
            assert struct.unpack_from("<4s5I4H", hit) == (
                b"HTS\0", 0x20131015, 1, 0, 1, 24, 255, 0, 1, 0,
            )
            assert len(hit) == 72
            ignition = private[r"player\hit\frontier_gl\ignition", KINDS[".hts"]]
            assert ignition == (nx / "player/hit/frontier_gl/ignition.hts").read_bytes()
        available = dict(common)
        source = {}
        for file in nx.rglob("*"):
            if file.is_file() and file.suffix in KINDS:
                key = (str(file.relative_to(nx).with_suffix("")).replace("/", "\\"),
                       KINDS[file.suffix])
                source[key] = file.read_bytes()
        resolved = set()
        for (name, kind), data in private.items():
            assert (name, kind) not in available
            original = source[name, kind]
            if kind == KINDS[".mrl"]:
                old_refs, new_refs = material_refs(original), material_refs(data)
                assert len(old_refs) == len(new_refs)
                targets = zip(old_refs, new_refs, [KINDS[".tex"]] * len(old_refs))
            elif kind == KINDS[".sbkr"]:
                old_rows, new_rows = list(sound_refs(original)), list(sound_refs(data))
                assert original[:32] == data[:32] and len(old_rows) == len(new_rows)
                assert [row for _, row in old_rows] == [row for _, row in new_rows]
                targets = zip((n for n, _ in old_rows), (n for n, _ in new_rows),
                              [KINDS[".adpcm"]] * len(old_rows))
            else:
                assert data == original
                targets = ()
            for old, new, target_kind in targets:
                old_key, new_key = (old, target_kind), (new, target_kind)
                assert source[old_key] == available[new_key], (old_key, new_key)
                if new_key in common:
                    used[new_key] += 1
                    resolved.add(old_key)
            available[name, kind] = data
        assert private.keys() | resolved == source.keys(), (tag, source.keys() - (private.keys() | resolved))
    assert used.keys() == common.keys()
    print(f"{expected_files} installed files, {len(common)} common resources, all original payloads accounted for")


def load_weapon(g, release, name, base, folder=WEAPONS_FOLDER):
    nro = release / folder / "romfs/nativeNX/plugins" / (name.replace("-", "_") + ".nro")
    plugin = g.load(nro, base)
    for callback in ("forge_onLoad", "forge_onInit"):
        g.run(plugin[callback], MANAGER)


def verify_hooks(release):
    elf = (REPO / "research/mhgu/main.elf").read_bytes()
    g = boot(elf, None, ("registry",))
    manager = g.alloc(32)
    archive_class = 0x2124DF0
    calls = []
    mounted = {}
    resource = g.alloc(128)

    def locate(mgr, kind, path, flags):
        assert mgr == manager
        name = g.string(path)
        calls.append((name, flags))
        if kind == archive_class:
            assert flags in (1, 2) and name not in mounted
            obj = g.alloc(128)
            g.put(obj + 80, 1 if flags == 1 else 0)
            mounted[name] = obj
            return obj
        return resource

    g.stub(g.originals[LOAD], locate)

    def call(path, flags, expected=resource):
        addr = g.alloc(len(path) + 1)
        g.cpu.mem_write(addr, path.encode() + b"\0")
        assert g.run(g.hooks[LOAD], manager, 0x2125210, addr, flags) == expected

    call(r"player\mot\frontier_gs\0", 1)
    assert calls == [(r"player\mot\frontier_gs\0", 1)]  # SDK alone leaves GU's request alone.
    calls.clear()
    load_weapon(g, release, "great-sword-extreme", 0x9200000)
    load_weapon(g, release, "switch-axe-extreme", 0x9300000)
    load_weapon(g, release, "gunlance-extreme", 0x9400000)
    assert not calls  # Registration defers mounting to the resource request.
    call(r"player\mot\frontier_gs\0", 1)
    call(r"effect\frontier_gs\particles", 2)
    # Async preload mounts the archive asynchronously and defers the inner lookup until ready.
    call(r"effect\frontier_sa\particles", 2, expected=0)
    g.put(mounted[r"arc\frontier\sa"] + 80, 1)
    call(r"effect\frontier_sa\particles", 2)
    call(r"player\hit\frontier_gl\shell", 1)
    call(r"effect\frontier_gl\particles", 2)
    call(r"effect\retail\particles", 2)
    assert calls == [
        (r"arc\frontier\common", 1),
        (r"arc\frontier\gs", 1),
        (r"player\mot\frontier_gs\0", 1),
        (r"effect\frontier_gs\particles", 2),
        (r"arc\frontier\sa", 2),
        (r"effect\frontier_sa\particles", 2),
        (r"arc\frontier\gl", 1),
        (r"player\hit\frontier_gl\shell", 1),
        (r"effect\frontier_gl\particles", 2),
        (r"effect\retail\particles", 2),
    ]

    # Verify the real native parser hook selects the ordered load branch
    # on private ARC streams and preserves the flag for retail archives.
    def parse(obj, *_):
        name = g.string(obj + 8)
        assert bool(g.get(obj + 76) & 0x200) == name.startswith("arc\\frontier\\")
        return 1

    g.stub(g.originals[PARSE], parse)
    for name in (r"arc\frontier\common", r"arc\frontier\sa", r"arc\retail"):
        obj = g.alloc(128)
        g.cpu.mem_write(obj + 8, name.encode() + b"\0")
        g.put(obj + 76, 0x10)
        assert g.run(g.hooks[PARSE], obj, 0) == 1
        assert g.get(obj + 76) == 0x10
    print("GU registry NRO mounts common before the requested weapon, once per archive")


def verify_native_directory(
    release, *, include_frontier_equipment=False, include_magnet_spike=False,
    include_tonfa=False, include_accel_axe=False, include_tarnished=False,
):
    # Run GU's actual rArchive parser for both the common bundle and the
    # largest private bundle. The child-loading callback substitutes resource
    # creation and GPU/audio services, retaining the native directory order.
    elf = (REPO / "research/mhgu/main.elf").read_bytes()
    # RomFS is already visible when the SDK starts, even with no custom weapon types.
    g = boot(elf, None, order=())
    g.mount_equipment(release / WEAPONS_FOLDER / "romfs/nativeNX")
    sdk = g.load(release / SDK_FOLDER / "romfs/nativeNX/plugins/mhgu-sdk.nro", PROVIDER_BASE)
    for callback in ("forge_onLoad", "forge_onInit"):
        g.run(sdk[callback], MANAGER)
    select_character(g, 0)
    bundles = ["common", "sa", "gl"]
    load_weapon(g, release, "switch-axe-extreme", 0x9200000)
    load_weapon(g, release, "gunlance-extreme", 0x9500000)
    if include_frontier_equipment:
        bundles.append("relics")
        load_weapon(g, release, FRONTIER_EQUIPMENT, 0x9700000)
    if include_magnet_spike:
        bundles.append("magnet_spike")
        # Register the actual equipment archive so the runtime selects sequential loading.
        load_weapon(g, release, MAGNET_SPIKE, 0x9300000)
    if include_tonfa:
        bundles.append(TONFA)
        load_weapon(g, release, TONFA, 0x9400000)
    if include_accel_axe:
        bundles.append("accel_axe")
        load_weapon(g, release, ACCEL_AXE, 0x9600000, XR_WEAPONS_FOLDER)
    if include_tarnished:
        bundles.append(TARNISHED)
        load_weapon(g, release, TARNISHED, 0x9800000, ER_WEAPONS_FOLDER)
    heap, heap_vt = g.alloc(4), g.alloc(56)
    g.put(heap, heap_vt)
    g.put(0x18A6308, heap)
    g.stub(0x7AA47C, lambda *_: heap)
    g.stub(0x13EFD7C, lambda dst, n, *_: g.cpu.mem_write(dst, bytes(n)))
    # rArchive releases its child buffers after each archive. Model this heap
    # separately from the fixture's permanent services and callbacks.
    heap_start, heap_size = 0xB000000, 0x800000
    g.cpu.mem_map(heap_start, heap_size)
    cursor = heap_start
    def allocate(_, size, *__):
        nonlocal cursor
        result = cursor
        cursor += (size + 15) & ~15
        assert cursor <= heap_start + heap_size
        return result

    for off, fn in ((28, allocate), (32, allocate),
                    (52, lambda *_: 0)):
        fnptr = g.alloc(4)
        g.put(heap_vt + off, fnptr)
        g.stub(fnptr, fn)

    manager, manager_vt = g.alloc(4), g.alloc(56)
    g.put(manager, manager_vt)
    g.put(0x2126A64, manager)
    g.stub(0x7AEF68, lambda kind, *_: kind)
    g.stub(0x121DC7C, lambda *_: 0)  # zlib member init, simulated by child loading.
    for off in (4, 44):
        g.stub(g.get(0x1792740 + off), lambda *_: 0)

    observed = []
    def child(_, stream, kind, row):
        observed.append((g.string(row), kind))
        assert g.get(stream + 28) == g.get(row + 72) & 0x1FFFFFFF
        return 0x1234

    child_fn = g.alloc(4)
    g.put(manager_vt + 52, child_fn)
    g.stub(child_fn, child)

    for tag in bundles:
        cursor = heap_start
        folder, namespace = {
            "accel_axe": (XR_WEAPONS_FOLDER, "xr"), TARNISHED: (ER_WEAPONS_FOLDER, "er"),
        }.get(tag, (WEAPONS_FOLDER, "frontier"))
        path = release / folder / "romfs/nativeNX/arc" / namespace / f"{tag}.arc"
        blob = path.read_bytes()
        expected = list(assets(path))
        consumed = 0
        observed.clear()
        archive, stream, vt = g.alloc(128), g.alloc(4), g.alloc(84)
        g.cpu.mem_write(archive + 8, f"arc\\{namespace}\\{tag}\0".encode())
        g.put(archive + 76, 0x10)
        g.put(archive + 80, 0x200)
        g.put(stream, vt)

        def read(_, dst, size, *__):
            nonlocal consumed
            g.cpu.mem_write(dst, blob[consumed:consumed + size])
            consumed += size
            return size

        for off, fn in ((36, lambda *_: 1), (52, read), (76, lambda *_: len(blob))):
            fnptr = g.alloc(4)
            g.put(vt + off, fnptr)
            g.stub(fnptr, fn)
        assert g.run(g.hooks[PARSE], archive, stream) == 1
        assert observed == expected and g.get(archive + 104) == len(expected)
    print("Native rArchive parser consumed in dependency order:", ", ".join(bundles))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--include-frontier-equipment", action="store_true")
    parser.add_argument("--include-magnet-spike", action="store_true")
    parser.add_argument("--include-tonfa", action="store_true")
    parser.add_argument("--include-accel-axe", action="store_true")
    parser.add_argument("--include-tarnished", action="store_true")
    parser.add_argument("--include-utilities", action="store_true")
    parser.add_argument("--include-howling-zinogre", action="store_true")
    parser.add_argument("--include-supremacy-doragyurosu", action="store_true")
    parser.add_argument("--include-varusaburosu", action="store_true")
    parser.add_argument("--include-voljang", action="store_true")
    parser.add_argument("--include-frontier-maps", "--include-ancient-ruins", action="store_true")
    parser.add_argument("--include-stygian-zinogre", action="store_true")
    parser.add_argument("--include-dalamadur", action="store_true")
    parser.add_argument("--include-mh4u-maps", "--include-speartip-crag", action="store_true")
    args = parser.parse_args()
    verify_payloads(RELEASE_DIR, **vars(args))
    verify_hooks(RELEASE_DIR)
    verify_native_directory(RELEASE_DIR, include_frontier_equipment=args.include_frontier_equipment,
                            include_magnet_spike=args.include_magnet_spike,
                            include_tonfa=args.include_tonfa, include_accel_axe=args.include_accel_axe,
                            include_tarnished=args.include_tarnished)
