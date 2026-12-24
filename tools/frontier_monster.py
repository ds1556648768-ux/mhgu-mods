"""Build a monster overlay from its plugin, resources and GU loot manifests."""

import argparse
import json
import re
import os
from pathlib import Path
import shutil
import subprocess

from frontier_package import REPO, build_forge, stage_overlay
from frontier_quest import ArenaQuest, build_arena_quests, emit, members, reward_table
from monster_port import actors, reward_manifest

# GU Sanctuary templates and their difficulty adjustments (increase, HP index).
DIFFICULTY = {10334: (4, 24), 10701: (5, 47), 11408: (None, 80)}


def material_ids(raw):
    ids = set()
    for row in json.loads(raw)["items"]:
        item = row["id"]
        if type(item) is not int or not 20000 <= item <= 39999 or item in ids:
            raise ValueError(f"invalid or duplicate Frontier material ID {item}")
        ids.add(item)
    return ids


def quest_data(config, species, icon, map_id, ids):
    if "combat" in config:
        raise ValueError("move combat to [combat] or [entities.<role>.combat] in port.toml")
    if set(config) != {"quests", "main_rewards"} or not config["quests"]:
        raise ValueError("quest.json requires quests and main_rewards")
    shared = reward_table(config["main_rewards"], ids)
    manifest, quests = [], []
    targets = set()
    for entry in config["quests"]:
        entry = entry.copy()
        target = entry["quest_id"]
        if type(target) is not int or not 11_000_000 <= target <= 11_999_999 or target in targets:
            raise ValueError(f"invalid or duplicate Frontier quest ID {target}")
        targets.add(target)
        if (entry["unlock"]["kind"] != "mirror" or entry["required_species"] != species
                or entry["icons"] != [icon] or entry.get("required_map") != (map_id if map_id >= 28 else None)):
            raise ValueError(f"quest {target} does not match the packaged encounter")
        source = entry["unlock"]["quest_id"]
        if source not in DIFFICULTY:
            raise ValueError(f"unsupported quest template {source} for {target}")
        main = reward_table(entry.pop("main_rewards"), ids) if "main_rewards" in entry else shared
        quests.append(ArenaQuest(source, target, *DIFFICULTY[source], main))
        manifest.append(entry)
    return quests, (json.dumps(manifest, ensure_ascii=False, indent=2) + "\n").encode()


def source_species(stem):
    match = re.fullmatch(r"em([0-9]{3})(?:_[a-z0-9]+)*", stem)
    if not match or int(match[1]) > 255:
        raise ValueError(f"invalid Frontier PAC stem {stem!r}")
    return int(match[1])


def package_monster(root, titles, *, map_id=16, spawn=None):
    parser = argparse.ArgumentParser(description=f"Build the {root.name} overlay")
    parser.add_argument("romfs", type=Path)
    parser.add_argument("--dat", type=Path, default=os.environ.get("MHFZ_DAT"))
    parser.add_argument("--python", default=os.environ.get("MHFZ_PYTHON", "python3"))
    parser.add_argument("--vita", type=Path, default=REPO / "research/mhfz/eboot.bin.elf")
    parser.add_argument("--output", type=Path, default=root / "dist" / root.name)
    args = parser.parse_args()
    if not args.dat:
        parser.error("supply --dat or MHFZ_DAT")

    profile = root / "port.toml"
    roster = actors(profile)
    primary = roster[0]
    tag, species = primary.tag, primary.species
    targets = [actor.species for actor in roster]
    required_species = targets if len(targets) > 1 else species
    source = source_species(primary.profile["source"])
    plugin = root.name.replace("-", "_")
    name = root.name.split("-", 1)[1].replace("-", "_")
    romfs, dat, vita = (path.resolve() for path in (args.romfs, args.dat, args.vita))
    env = dict(os.environ, MHFZ_PYTHON=args.python)
    env.pop("RUSTUP_TOOLCHAIN", None)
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
            json.loads((root / "quest.json").read_bytes()), required_species, 10000 + source, map_id, ids
        )
        build_arena_quests(romfs / "nativeNX", native, quests, species, tag, map_id, spawn, titles, additional=roster[1:])
        emit(native, f"table/quest/{name}.json", manifest)

        for actor in roster:
            source_id = source_species(actor.profile["source"])
            icon = native / f"GUI/frontier/species/{actor.tag}.tex"
            icon.parent.mkdir(parents=True, exist_ok=True)
            subprocess.run(
                [*run, REPO / "tools/mhfz-monster-port/Cargo.toml", "--bin", "quest-icon", "--",
                 "--dat", dat, "--species", str(source_id), "--output", icon],
                cwd=REPO, env=env, check=True,
            )
        enemy = native / f"arc/enemy/{tag}.arc"
        enemy.parent.mkdir(parents=True)
        subprocess.run(
            [*run, root / "assets/Cargo.toml", "--", "--profile", profile, "--dat", dat,
             "--romfs", romfs, "--vita", vita, "--output", enemy],
            cwd=REPO, env=env, check=True,
        )
        for actor in roster:
            arc = enemy.with_name(f"{actor.tag}.arc")
            [commands] = [
                unpack() for path, kind, _, _, unpack in members(arc.read_bytes())
                if path == rf"enemy\cmd_tbl\{actor.tag}_cmdtbl" and kind == 0x3AABBA02
            ]
            emit(native, f"enemy/{actor.tag}/main.emc", commands)
            filename = "bindings.rs" if actor.role == "body" else f"bindings.{actor.role}.rs"
            bindings = root / "target/assets" / filename
            bindings.parent.mkdir(parents=True, exist_ok=True)
            shutil.move(arc.with_suffix(".bindings.rs"), bindings)
        build_forge(root)
        emit(native, f"plugins/{plugin}.nro", (root / f"{plugin}.nro").read_bytes())

    print(stage_overlay(args.output.resolve(), build))
