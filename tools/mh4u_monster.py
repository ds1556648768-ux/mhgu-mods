"""Build an MH4U monster overlay from its plugin, MH4U romfs assets, and GU loot manifests."""

import argparse
import json
import os
import re
import subprocess
from pathlib import Path

from frontier_package import REPO, build_forge, stage_overlay
from frontier_quest import (
    OBJECTIVES,
    ArenaQuest,
    build_arena_quests,
    emit,
    members,
    reward_table,
)
from monster_port import actors, reward_manifest

# Compact MH4U ID reservations (see docs/content-ids.md).
MH4U_MAP_MIN = 60
MH4U_MAP_MAX = 69
MH4U_ICON_BASE = 14000
MH4U_ICON_MAX = 14199
MH4U_QUEST_MIN = 14_000_000
MH4U_QUEST_MAX = 14_099_999
MH4U_ITEM_MIN = 40000
MH4U_ITEM_MAX = 42999

# GU single-arena templates and default difficulty adjustments (stat_increase, hp_rank_index).
DIFFICULTY = {
    10334: (4, 24),
    10701: (5, 47),
    11408: (None, 80),
}


def material_ids(raw):
    ids = set()
    for row in json.loads(raw)["items"]:
        item = row["id"]
        if (
            type(item) is not int
            or not MH4U_ITEM_MIN <= item <= MH4U_ITEM_MAX
            or item in ids
        ):
            raise ValueError(f"invalid or duplicate MH4U material ID {item}")
        ids.add(item)
    return ids


def quest_data(config, species, icon, map_id, ids):
    if set(config) != {"quests", "main_rewards"} or not config["quests"]:
        raise ValueError("quest.json requires quests and main_rewards")
    shared = reward_table(config["main_rewards"], ids)
    manifest, quests = [], []
    targets = set()
    for entry in config["quests"]:
        entry = entry.copy()
        target = entry["quest_id"]
        if (
            type(target) is not int
            or not MH4U_QUEST_MIN <= target <= MH4U_QUEST_MAX
            or target in targets
        ):
            raise ValueError(f"invalid or duplicate MH4U quest ID {target}")
        targets.add(target)
        if (
            entry["unlock"]["kind"] != "mirror"
            or entry["required_species"] != species
            or entry["icons"] != [icon]
            or entry.get("required_map") != (map_id if map_id >= MH4U_MAP_MIN else None)
        ):
            raise ValueError(f"quest {target} does not match the packaged encounter")
        source = entry["unlock"]["quest_id"]
        if source not in DIFFICULTY:
            raise ValueError(f"unsupported quest template {source} for {target}")
        default_inc, default_hp = DIFFICULTY[source]
        hp_rank = entry.pop("hp_rank", default_hp)
        if type(hp_rank) is not int or not 0 <= hp_rank <= 255:
            raise ValueError(f"invalid hp_rank for {target}")
        if "stat_ranks" in entry and "stat_increase" in entry:
            raise ValueError(f"conflicting stat_ranks and stat_increase for {target}")
        increase = entry.pop("stat_increase", default_inc)
        objective = entry.pop("objective", "slay")
        if not isinstance(objective, str) or objective not in OBJECTIVES:
            raise ValueError(f"invalid quest objective {objective!r}")
        ranks = None
        if "stat_ranks" in entry:
            ranks = entry.pop("stat_ranks")
            if not isinstance(ranks, list) or len(ranks) != 2 or any(
                type(v) is not int or not 0 <= v <= 255 for v in ranks
            ):
                raise ValueError(f"invalid attack and defense ranks for {target}")
            ranks = tuple(ranks)
            increase = None
        q_titles = entry.pop("titles", None)
        main = (
            reward_table(entry.pop("main_rewards"), ids)
            if "main_rewards" in entry
            else shared
        )
        quests.append(ArenaQuest(source, target, increase, hp_rank, main, q_titles, objective, ranks))
        manifest.append(entry)
    return quests, (json.dumps(manifest, ensure_ascii=False, indent=2) + "\n").encode()


def source_icon(stem):
    match = re.fullmatch(r"em([0-9]{3})", stem)
    if not match or int(match[1]) + MH4U_ICON_BASE > MH4U_ICON_MAX:
        raise ValueError(f"invalid 4U icon source {stem!r}")
    return MH4U_ICON_BASE + int(match[1])


def package_monster(root, titles, *, map_id, spawn, client="MH4U", fixed_size_percent=None):
    parser = argparse.ArgumentParser(description=f"Build the {root.name} overlay")
    parser.add_argument("romfs", type=Path, help="MHGU romfs directory (containing nativeNX/)")
    parser.add_argument(
        "--dat",
        type=Path,
        default=os.environ.get("MH4U_DAT"),
        help="MH4U extracted romfs directory (or set MH4U_DAT)",
    )
    parser.add_argument("--output", type=Path, default=root / "dist" / root.name)
    args = parser.parse_args()
    if not args.dat:
        parser.error("supply --dat or MH4U_DAT")

    if not (1 <= map_id <= 27 or MH4U_MAP_MIN <= map_id <= MH4U_MAP_MAX):
        raise ValueError(f"expected a native GU or MH4U map, got {map_id}")

    profile = root / "port.toml"
    roster = actors(profile)
    primary = roster[0]
    tag, species = primary.tag, primary.species
    targets = [actor.species for actor in roster]
    required_species = targets if len(targets) > 1 else species
    # mh4u-monster-port checks the compact ID range and GU subspecies against RomFS.
    icon_code = source_icon(primary.profile["source"])
    plugin = root.name.replace("-", "_")
    name = root.name.split("-", 1)[1].replace("-", "_")
    romfs, dat = args.romfs.resolve(), args.dat.resolve()
    env = dict(os.environ)
    env.pop("RUSTUP_TOOLCHAIN", None)
    builder = root / "assets/Cargo.toml"
    if not builder.is_file():
        builder = REPO / "tools/mh4u-monster-port/Cargo.toml"
    run = ["cargo", "run", "--quiet", "--release", "--manifest-path"]

    def build(native):
        materials = root / "materials.json"
        ids = set()
        if materials.exists():
            raw = materials.read_bytes()
            ids = material_ids(raw)
            emit(native, f"table/item/{name}.json", raw)
        rewards = root / "rewards.json"
        if rewards.exists():
            raw = rewards.read_bytes()
            reward_manifest(raw, targets, ids)
            emit(native, f"table/monster_reward/{name}.json", raw)
        quests, manifest = quest_data(
            json.loads((root / "quest.json").read_bytes()),
            required_species,
            icon_code,
            map_id,
            ids,
        )
        build_arena_quests(
            romfs / "nativeNX",
            native,
            quests,
            species,
            tag,
            map_id,
            spawn,
            titles,
            client=client,
            additional=roster[1:],
            fixed_size_percent=fixed_size_percent,
        )
        emit(native, f"table/quest/{name}.json", manifest)

        enemy = native / f"arc/enemy/{tag}.arc"
        enemy.parent.mkdir(parents=True, exist_ok=True)
        bindings = root / "target/assets/bindings.rs"
        bindings.parent.mkdir(parents=True, exist_ok=True)
        subprocess.run(
            [
                *run,
                builder,
                "--",
                "--profile",
                profile,
                "--dat",
                dat,
                "--romfs",
                romfs,
                "--output-native",
                native,
                "--bindings",
                bindings,
            ],
            cwd=REPO,
            env=env,
            check=True,
        )
        if not (native / f"GUI/mh4u/species/{tag}.tex").is_file():
            raise ValueError(f"{tag} quest icon missing, supply its atlas tile in the plugin builder")
        for actor in roster:
            cur_tag = actor.tag
            cur_arc = native / f"arc/enemy/{cur_tag}.arc"
            [commands] = [
                unpack()
                for path, kind, _, _, unpack in members(cur_arc.read_bytes())
                if path == rf"enemy\cmd_tbl\{cur_tag}_cmdtbl" and kind == 0x3AABBA02
            ]
            if (native / f"enemy/{cur_tag}/main.emc").read_bytes() != commands:
                raise ValueError(f"{cur_tag} command table differs from the ARC")
        build_forge(root)
        emit(native, f"plugins/{plugin}.nro", (root / f"{plugin}.nro").read_bytes())

    print(stage_overlay(args.output.resolve(), build))
