"""Assemble the built SDK, weapons, monsters, maps and utilities as a packed release."""

import argparse
from collections import defaultdict
from datetime import datetime
from hashlib import sha256
import json
from pathlib import Path
import shutil
import struct
import subprocess
import sys
import tempfile
import zlib

if __package__:
    from .weapon_ids import check_weapons, weapon_sources
else:
    from weapon_ids import check_weapons, weapon_sources

REPO = Path(__file__).resolve().parents[1]
PLUGINS = REPO / "plugins"
RELEASE_DIR = REPO / "dist/mods"
SDK = "mhgu-sdk"
SDK_FOLDER = "0-mhgu-sdk"
WEAPONS_FOLDER = "1-frontier-weapons"
MONSTERS_FOLDER = "2-frontier-monsters"
MAPS_FOLDER = "3-frontier-maps"
FRONTIER_EQUIPMENT = "frontier-equipment"
MAGNET_SPIKE = "magnet-spike"
TONFA = "tonfa"
ACCEL_AXE = "accel-axe"
XR_WEAPONS_FOLDER = "4-xr-weapons"
UTILITIES = "mhgu-utilities"
UTILITIES_FOLDER = "5-mhgu-utilities"
HOWLING_ZINOGRE = "em057_11-howling-zinogre"
SUPREMACY_DORAGYUROSU = "em110-supremacy-doragyurosu"
VARUSABUROSU = "em007_11-varusaburosu"
VOLJANG = "em111-voljang"
FRONTIER_MAPS = "frontier-maps"
MH4U_MONSTERS_FOLDER = "6-mh4u-monsters"
MH4U_MAPS_FOLDER = "7-mh4u-maps"
TARNISHED = "tarnished"
ER_WEAPONS_FOLDER = "8-er-weapons"
STYGIAN_ZINOGRE = "em057_01-stygian-zinogre"
DALAMADUR = "em090-dalamadur"
MH4U_MAPS = "mh4u-maps"
WEAPONS = {
    "great-sword": "gs",
    "dual-blades": "db",
    "long-sword": "ls",
    "switch-axe": "sa",
    "sword-shield": "sns",
    "gunlance": "gl",
}
# Native rArchive loads in directory order. Put dependencies before users.
KINDS = {
    ".tex": 0x241F5DEB,
    ".adpcm": 0x79C47B59,
    ".mrl": 0x2749C8A8,
    ".mod": 0x58A15856,
    ".efl": 0x6D5AE854,
    ".pel": 0x5A525C16,
    ".sbkr": 0x15D782FB,
    ".srqr": 0x1BCC4966,
    ".hts": 0x5653C1B0,
    ".lmt": 0x76820D81,
    ".vib": 0x358012E8,
}


def read_overlay(name):
    crate = PLUGINS / ("mhgu-sdk-runtime" if name == SDK else name)
    root = crate / "dist" / name / "romfs/nativeNX"
    nro = name if name in (SDK, UTILITIES) else name.replace("-", "_")
    plugin = root / "plugins" / f"{nro}.nro"
    if not plugin.is_file():
        raise ValueError(f"Build {name} before assembling the release")
    resources = {}
    for file in sorted(root.rglob("*")):
        if file.is_file() and file.suffix != ".nro" and file.name != ".DS_Store":
            if file.suffix not in KINDS:
                raise ValueError(f"Unknown resource type: {file}")
            path = str(file.relative_to(root).with_suffix("")).replace("/", "\\").encode()
            resources[path, file.suffix] = file.read_bytes()
    return plugin, resources


def common_resources(weapons):
    groups = defaultdict(list)
    for tag, (_, resources) in weapons.items():
        references = set()
        for (_, ext), data in resources.items():
            if ext == ".mrl":
                for at in texture_fields(data):
                    references.add((data[at:at + 64].split(b"\0", 1)[0], ".tex"))
            elif ext == ".sbkr":
                for start, end in wave_fields(data):
                    references.add((data[start:end], ".adpcm"))
        for path, ext in sorted(references):
            data = resources[path, ext]
            groups[ext, sha256(data).digest()].append((tag, path))
    common = {}
    aliases = {}
    for (ext, digest), uses in sorted(groups.items()):
        if len({tag for tag, _ in uses}) < 2:
            continue
        prefix = (b"effect\\frontier_common\\t" if ext == ".tex"
                  else b"sound\\se\\pl\\frontier_common\\w")
        name = prefix + digest.hex()[:16].encode()
        tag, path = uses[0]
        data = weapons[tag][1][path, ext]
        for tag, path in uses:
            original = weapons[tag][1].pop((path, ext))
            if original != data:
                raise ValueError(f"Hash collision for {path!r}")
            aliases[path, ext] = name
        common[name, ext] = data
    return common, aliases


def texture_fields(data):
    count, _, start = struct.unpack_from("<3I", data, 12)
    return range(start + 12, start + 12 + count * 76, 76)


def redirect_material(data, aliases):
    out = bytearray(data)
    for at in texture_fields(data):
        path = data[at:at + 64].split(b"\0", 1)[0]
        if shared := aliases.get((path, ".tex")):
            out[at:at + 64] = shared.ljust(64, b"\0")
    return bytes(out)


def wave_fields(data):
    # The converter writes one note group. Its NUL-terminated sample paths
    # are each followed by an 80-byte voice record.
    groups, count = struct.unpack_from("<2I", data, 8)
    if groups != 1:
        raise ValueError("Expected one note group in a generated weapon SBKR")
    at = 32
    for _ in range(count):
        end = data.index(0, at)
        yield at, end
        at = end + 81


def redirect_sound_bank(data, aliases):
    at = 32
    out = bytearray(data[:at])
    for start, end in wave_fields(data):
        path = data[start:end]
        out.extend(aliases.get((path, ".adpcm"), path))
        at = end + 81
        out.extend(data[end:at])
    return bytes(out) + data[at:]


def write_arc(path, resources):
    row_count = len(resources)
    out = bytearray((12 + 80 * row_count + 0x7FFF) & ~0x7FFF)
    struct.pack_into("<4sHHI", out, 0, b"ARC\0", 17, row_count, 0)
    rank = {ext: i for i, ext in enumerate(KINDS)}
    ordered = sorted(resources, key=lambda key: (rank[key[1]], key[0]))
    for i, (name, ext) in enumerate(ordered):
        if len(name) >= 64:
            raise ValueError(f"ARC resource path too long: {name!r}")
        data = resources[name, ext]
        packed = zlib.compress(data)
        struct.pack_into(
            "<64s4I", out, 12 + i * 80, name, KINDS[ext],
            len(packed), 0x40000000 | len(data), len(out),
        )
        out.extend(packed)
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(out)


def package(
    *, include_frontier_equipment=False, include_magnet_spike=False, include_tonfa=False, include_accel_axe=False,
    include_tarnished=False,
    include_howling_zinogre=False, include_supremacy_doragyurosu=False,
    include_voljang=False, include_varusaburosu=False, include_frontier_maps=False, include_utilities=False,
    include_stygian_zinogre=False, include_dalamadur=False, include_mh4u_maps=False,
):
    weapons = {tag: read_overlay(f"{name}-extreme") for name, tag in WEAPONS.items()}
    standalone = {SDK_FOLDER: SDK}
    if include_utilities:
        standalone[UTILITIES_FOLDER] = UTILITIES
    equipment_files = []
    manifests_by_path = {}
    for name, enabled, folder, namespace in (
        (FRONTIER_EQUIPMENT, include_frontier_equipment, WEAPONS_FOLDER, "frontier"),
        (MAGNET_SPIKE, include_magnet_spike, WEAPONS_FOLDER, "frontier"),
        (TONFA, include_tonfa, WEAPONS_FOLDER, "frontier"),
        (ACCEL_AXE, include_accel_axe, XR_WEAPONS_FOLDER, "xr"),
        (TARNISHED, include_tarnished, ER_WEAPONS_FOLDER, "er"),
    ):
        if enabled:
            tag = name.replace("-", "_")
            root = PLUGINS / name / "dist" / name / "romfs/nativeNX"
            equip_dir = root / "table/equipment"
            manifests = sorted(
                p.relative_to(root).as_posix()
                for p in equip_dir.rglob("*.json")
                if p.is_file()
            ) if equip_dir.is_dir() else []
            if not manifests:
                raise ValueError(f"Build {name} before assembling the release (missing table/equipment/*.json)")
            for relative in manifests:
                if relative in manifests_by_path:
                    other = manifests_by_path[relative][1]
                    raise ValueError(f"Shadowed equipment manifest: {other} and {root / relative}")
                manifests_by_path[relative] = (name, root / relative)
            if name == FRONTIER_EQUIPMENT:
                for kind in (0, 1, 11):
                    path = f"table/equipment/weapon/w{kind:02}/frontier_relics.json"
                    if path not in manifests:
                        raise ValueError(f"Build {name} before assembling the release (missing {path})")
                resources = (f"plugins/{tag}.nro", "arc/frontier/relics.arc")
            else:
                resources = (f"plugins/{tag}.nro", f"arc/{namespace}/{tag}.arc",
                             f"GUI/{namespace}_{tag}/icon.tex")
            for relative in (*resources, *manifests):
                src = root / relative
                if not src.is_file():
                    raise ValueError(f"Build {name} before assembling the release (missing {relative})")
                equipment_files.append((src, Path(folder) / "romfs/nativeNX" / relative))
    check_weapons(manifests_by_path.values(), sources=weapon_sources())
    common, aliases = common_resources(weapons)
    for _, resources in weapons.values():
        for key, data in resources.items():
            if key[1] == ".mrl":
                resources[key] = redirect_material(data, aliases)
            elif key[1] == ".sbkr":
                resources[key] = redirect_sound_bank(data, aliases)

    destination = RELEASE_DIR
    destination.parent.mkdir(parents=True, exist_ok=True)
    # Stage the entire release before replacing a previous generated package.
    with tempfile.TemporaryDirectory(dir=destination.parent) as staging:
        release = Path(staging) / destination.name
        for folder, name in standalone.items():
            plugin, other = read_overlay(name)
            if other:
                raise ValueError(f"Unexpected resources in the {name} development overlay")
            target = release / folder / "romfs/nativeNX/plugins"
            target.mkdir(parents=True)
            shutil.copy2(plugin, target)
        weapons_nx = release / WEAPONS_FOLDER / "romfs/nativeNX"
        (weapons_nx / "plugins").mkdir(parents=True)
        write_arc(weapons_nx / "arc/frontier/common.arc", common)
        for tag, (plugin, resources) in weapons.items():
            shutil.copy2(plugin, weapons_nx / "plugins")
            write_arc(weapons_nx / "arc/frontier" / f"{tag}.arc", resources)
        for source, relative in equipment_files:
            dst = release / relative
            dst.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(source, dst)
        native = Path("romfs/nativeNX")
        monsters_nx = release / MONSTERS_FOLDER / native
        mh4u_monsters_nx = release / MH4U_MONSTERS_FOLDER / native
        registered_items = set()
        for enabled, plugin, manifest, target_nx in (
            (include_howling_zinogre, HOWLING_ZINOGRE, "howling_zinogre", monsters_nx),
            (include_supremacy_doragyurosu, SUPREMACY_DORAGYUROSU, "supremacy_doragyurosu", monsters_nx),
            (include_varusaburosu, VARUSABUROSU, "varusaburosu", monsters_nx),
            (include_voljang, VOLJANG, "voljang", monsters_nx),
            (include_stygian_zinogre, STYGIAN_ZINOGRE, "stygian_zinogre", mh4u_monsters_nx),
            (include_dalamadur, DALAMADUR, "dalamadur", mh4u_monsters_nx),
        ):
            if not enabled:
                continue
            source = PLUGINS / plugin / "dist" / plugin / native
            nro = f"plugins/{plugin.replace('-', '_')}.nro"
            for required in (nro, f"table/quest/{manifest}.json"):
                if not (source / required).is_file():
                    raise ValueError(f"Build {plugin} before assembling the release (missing {required})")
            materials = PLUGINS / plugin / "materials.json"
            table = source / f"table/item/{manifest}.json"
            published = table.read_bytes() if table.is_file() else None
            expected = materials.read_bytes() if materials.is_file() else None
            if published != expected:
                raise ValueError(f"Rebuild {plugin} to update its material manifest")
            if published is not None:
                for item in json.loads(published)["items"]:
                    if item["id"] in registered_items:
                        raise ValueError(f"Conflicting monster material ID {item['id']} in {plugin}")
                    registered_items.add(item["id"])
            rewards = PLUGINS / plugin / "rewards.json"
            reward_table_path = source / f"table/monster_reward/{manifest}.json"
            pub_rewards = reward_table_path.read_bytes() if reward_table_path.is_file() else None
            exp_rewards = rewards.read_bytes() if rewards.is_file() else None
            if pub_rewards != exp_rewards:
                raise ValueError(f"Rebuild {plugin} to update its monster reward manifest")
            if any((source / "loc/arc/stage/map_com").glob("*.arc")):
                raise ValueError(f"Rebuild {plugin} to remove bundled map resources")
            for file in source.rglob("*"):
                if not file.is_file() or file.name == ".DS_Store" or file.name.startswith("._"):
                    continue
                relative = file.relative_to(source)
                dst = target_nx / relative
                if dst.exists():
                    if dst.read_bytes() != file.read_bytes():
                        raise ValueError(f"Conflicting monster resources at {relative}")
                    continue
                dst.parent.mkdir(parents=True, exist_ok=True)
                shutil.copy2(file, dst)
        if include_frontier_maps:
            source = PLUGINS / FRONTIER_MAPS / "dist" / FRONTIER_MAPS / native
            for required in ("plugins/frontier_maps.nro", "loc/arc/stage/map_com/m70.arc"):
                if not (source / required).is_file():
                    raise ValueError(f"Build {FRONTIER_MAPS} before assembling the release (missing {required})")
            shutil.copytree(source, release / MAPS_FOLDER / native,
                            ignore=shutil.ignore_patterns(".DS_Store", "._*"))
        if include_mh4u_maps:
            source = PLUGINS / MH4U_MAPS / "dist" / MH4U_MAPS / native
            for required in ("plugins/mh4u_maps.nro", "loc/arc/stage/map_com/m60.arc"):
                if not (source / required).is_file():
                    raise ValueError(f"Build {MH4U_MAPS} before assembling the release (missing {required})")
            shutil.copytree(source, release / MH4U_MAPS_FOLDER / native,
                            ignore=shutil.ignore_patterns(".DS_Store", "._*"))
        previous = Path(staging) / "previous"
        if destination.exists():
            destination.rename(previous)
        try:
            release.rename(destination)
        except OSError:
            if previous.exists():
                previous.rename(destination)
            raise
    return destination


def default_archive_name():
    return f"mhgu边境-{datetime.now().strftime('%Y%m%d%H%M')}.7z"


def archive_7z(release_dir, destination):
    release_dir = Path(release_dir)
    destination = Path(destination)
    entries = sorted(p.name for p in release_dir.iterdir() if p.is_dir())
    if not entries:
        raise ValueError(f"No mod folders found in {release_dir}")
    changelog = REPO / "CHANGELOG.md"
    if not changelog.is_file():
        raise ValueError(f"Missing release changelog: {changelog}")
    destination.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=destination.parent) as staging:
        staged = Path(staging) / destination.name
        if tool := (shutil.which("7zz") or shutil.which("7z")):
            subprocess.run(
                [tool, "a", "-t7z", "-mx=9", str(staged), *entries],
                cwd=release_dir,
                check=True,
            )
            subprocess.run(
                [tool, "a", "-t7z", "-mx=9", str(staged), changelog.name],
                cwd=changelog.parent,
                check=True,
            )
        elif tool := shutil.which("bsdtar"):
            cmd = [
                tool, "-cf", str(staged), "--format", "7zip",
                "--options", "7zip:compression=lzma2",
                "-C", str(release_dir), *entries,
                "-C", str(changelog.parent), changelog.name,
            ]
            subprocess.run(cmd, check=True)
        else:
            raise RuntimeError("Need 7zz, 7z, or bsdtar in PATH to create a .7z archive")
        staged.replace(destination)
    return destination


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--include-frontier-equipment", action="store_true",
                        help="include Frontier equipment for native GU weapon classes")
    parser.add_argument("--include-magnet-spike", action="store_true",
                        help="include Magnet Spike and its equipment")
    parser.add_argument("--include-tonfa", action="store_true")
    parser.add_argument("--include-accel-axe", action="store_true")
    parser.add_argument("--include-tarnished", action="store_true")
    parser.add_argument("--include-utilities", action="store_true",
                        help="include the optional MHGU utilities plugin with damage numbers")
    parser.add_argument("--include-howling-zinogre", action="store_true",
                        help="include Howling Zinogre and its three Hub quests "
                             "(add --include-frontier-maps to bundle the map)")
    parser.add_argument("--include-supremacy-doragyurosu", action="store_true",
                        help="include Supremacy Doragyurosu and its three Hub quests")
    parser.add_argument("--include-varusaburosu", action="store_true",
                        help="include Varusaburosu and its three Hub quests")
    parser.add_argument("--include-voljang", action="store_true",
                        help="include Voljang and its three Hub quests")
    parser.add_argument("--include-frontier-maps", "--include-ancient-ruins", action="store_true",
                        help="include the independent Frontier map pack")
    parser.add_argument("--include-stygian-zinogre", action="store_true",
                        help="include MH4U Stygian Zinogre (em057_01) and three GU Sanctuary quests")
    parser.add_argument("--include-dalamadur", action="store_true",
                        help="include MH4U Dalamadur and Shah Dalamadur with their three regular Hub quests "
                             "(add --include-mh4u-maps to bundle Speartip Crag m60)")
    parser.add_argument("--include-mh4u-maps", "--include-speartip-crag", action="store_true",
                        help="include the independent MH4U map pack (Speartip Crag m60)")
    parser.add_argument(
        "--7z", nargs="?", const="", default=None, dest="archive", metavar="PATH",
        help="also compress the release into a .7z archive (defaults to dist/mhgu边境-YYYYMMDDHHMM.7z)",
    )
    args = parser.parse_args()
    release = package(
        include_frontier_equipment=args.include_frontier_equipment,
        include_magnet_spike=args.include_magnet_spike,
        include_tonfa=args.include_tonfa,
        include_accel_axe=args.include_accel_axe,
        include_tarnished=args.include_tarnished,
        include_utilities=args.include_utilities,
        include_howling_zinogre=args.include_howling_zinogre,
        include_supremacy_doragyurosu=args.include_supremacy_doragyurosu,
        include_voljang=args.include_voljang,
        include_varusaburosu=args.include_varusaburosu,
        include_frontier_maps=args.include_frontier_maps,
        include_stygian_zinogre=args.include_stygian_zinogre,
        include_dalamadur=args.include_dalamadur,
        include_mh4u_maps=args.include_mh4u_maps,
    )
    print(release)
    if args.archive is not None:
        default_name = default_archive_name()
        if not args.archive:
            target = RELEASE_DIR.parent / default_name
        else:
            target = Path(args.archive)
            if target.is_dir():
                target = target / default_name
        print(archive_7z(release, target))
