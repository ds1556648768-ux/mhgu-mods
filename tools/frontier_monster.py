"""Build a monster overlay from its plugin, resources and GU loot manifests."""

import argparse
import json
import os
from pathlib import Path
import shutil
import subprocess
import tomllib

from frontier_package import REPO, build_forge, stage_overlay
from frontier_quest import build_slay_quests, emit, members, reward_table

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


def reward_manifest(raw, species, ids):
    doc = json.loads(raw)
    rows = doc["rewards"] if isinstance(doc, dict) else doc
    if not isinstance(rows, list) or not rows:
        raise ValueError("rewards.json must contain a non-empty rewards list")
    seen_ranks = set()
    for row in rows:
        sp = row["species"]
        packed = (sp["sub"] << 8) | sp["base"] if isinstance(sp, dict) else sp
        if packed != species:
            raise ValueError(f"rewards.json species {packed} does not match {species}")
        rank = row["rank"]
        if type(rank) is not int or not 0 <= rank <= 4 or rank in seen_ranks:
            raise ValueError(f"invalid or duplicate reward rank {rank}")
        seen_ranks.add(rank)
        groups = row["groups"]
        if not groups or len(groups) > 18:
            raise ValueError(f"invalid reward group count for rank {rank}")
        for group in groups:
            entries = group["entries"]
            if not entries or sum(e["weight"] for e in entries) != 100:
                raise ValueError(f"reward group {group['condition']} weights must sum to 100")
            for entry in entries:
                item = entry["item"]
                if not (1 <= item <= 2990 or item in ids):
                    raise ValueError(f"unknown reward item ID {item}")
                if entry["quantity"] <= 0:
                    raise ValueError(f"invalid reward quantity {entry['quantity']}")


def quest_data(config, species, icon, map_id, ids):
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
                or entry["icons"] != [icon] or entry.get("required_map", 16) != map_id):
            raise ValueError(f"quest {target} does not match the packaged encounter")
        source = entry["unlock"]["quest_id"]
        if source not in DIFFICULTY:
            raise ValueError(f"unsupported quest template {source} for {target}")
        main = reward_table(entry.pop("main_rewards"), ids) if "main_rewards" in entry else shared
        quests.append((source, target, *DIFFICULTY[source], main))
        manifest.append(entry)
    return quests, (json.dumps(manifest, ensure_ascii=False, indent=2) + "\n").encode()


def package_monster(root, titles, *, map_id=16, spawn=None):
    parser = argparse.ArgumentParser(description=f"Build the {root.name} overlay")
    parser.add_argument("romfs", type=Path)
    parser.add_argument("--dat", type=Path, default=os.environ.get("MHFZ_DAT"))
    parser.add_argument("--python", default=os.environ.get("MHFZ_PYTHON", "python3"))
    parser.add_argument("--vita", type=Path, default=REPO / "mhfz/eboot.bin.elf")
    parser.add_argument("--output", type=Path, default=root / "dist" / root.name)
    args = parser.parse_args()
    if not args.dat:
        parser.error("supply --dat or MHFZ_DAT")

    profile = root / "port.toml"
    port = tomllib.loads(profile.read_text())
    target, variant = port["target"], port.get("target_variant", 0)
    tag = f"em{target:03}_{variant:02}"
    species = (variant << 8) | target
    source = int(Path(port["pac"]).stem[2:5])
    plugin = root.name.replace("-", "_")
    name = plugin.split("_", 1)[1]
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
            reward_manifest(raw, species, ids)
            emit(native, f"table/monster_reward/{name}.json", raw)
        quests, manifest = quest_data(
            json.loads((root / "quest.json").read_bytes()), species, 10000 + source, map_id, ids
        )
        build_slay_quests(romfs / "nativeNX", native, quests, species, tag, map_id, spawn, titles)
        emit(native, f"table/quest/{name}.json", manifest)

        icon = native / f"GUI/frontier/species/{tag}.tex"
        icon.parent.mkdir(parents=True)
        subprocess.run(
            [*run, REPO / "tools/mhfz-monster-port/Cargo.toml", "--bin", "quest-icon", "--",
             "--dat", dat, "--species", str(source), "--output", icon],
            cwd=REPO, env=env, check=True,
        )
        enemy = native / f"arc/enemy/{tag}.arc"
        enemy.parent.mkdir(parents=True)
        subprocess.run(
            [*run, root / "assets/Cargo.toml", "--", "--profile", profile, "--dat", dat,
             "--romfs", romfs, "--vita", vita, "--output", enemy],
            cwd=REPO, env=env, check=True,
        )
        [commands] = [
            unpack() for path, kind, _, _, unpack in members(enemy.read_bytes())
            if path == rf"enemy\cmd_tbl\{tag}_cmdtbl" and kind == 0x3AABBA02
        ]
        emit(native, f"enemy/{tag}/main.emc", commands)
        bindings = root / "target/assets/bindings.rs"
        bindings.parent.mkdir(parents=True, exist_ok=True)
        shutil.move(enemy.with_suffix(".bindings.rs"), bindings)
        build_forge(root)
        emit(native, f"plugins/{plugin}.nro", (root / f"{plugin}.nro").read_bytes())

    print(stage_overlay(args.output.resolve(), build))
