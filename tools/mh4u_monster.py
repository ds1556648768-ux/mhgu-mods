"""Build an MH4U monster overlay from its plugin, MH4U romfs assets, and GU loot manifests."""

import argparse
import json
import os
from pathlib import Path
import shutil
import subprocess
import tomllib

from frontier_package import REPO, build_forge, stage_overlay
from frontier_quest import emit, members, reward_table
from mh4u_quest import build_slay_quests

# Compact MH4U ID reservations (see docs/content-ids.md).
MH4U_SPECIES_BASE_MIN = 90
MH4U_SPECIES_BASE_MAX = 99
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


def reward_manifest(raw, valid_species, ids):
    allowed = {valid_species} if isinstance(valid_species, int) else set(valid_species)
    doc = json.loads(raw)
    rows = doc["rewards"] if isinstance(doc, dict) else doc
    if not isinstance(rows, list) or not rows:
        raise ValueError("rewards.json must contain a non-empty rewards list")
    seen = set()
    for row in rows:
        sp = row["species"]
        packed = (sp["sub"] << 8) | sp["base"] if isinstance(sp, dict) else sp
        if packed not in allowed:
            raise ValueError(f"rewards.json species {packed} not in {sorted(allowed)}")
        rank = row["rank"]
        if type(rank) is not int or not 0 <= rank <= 4 or (packed, rank) in seen:
            raise ValueError(f"invalid or duplicate reward (species={packed}, rank={rank})")
        seen.add((packed, rank))
        groups = row["groups"]
        if not groups or len(groups) > 18:
            raise ValueError(f"invalid reward group count for rank {rank}")
        for group in groups:
            entries = group["entries"]
            if not entries or sum(e["weight"] for e in entries) != 100:
                raise ValueError(
                    f"reward group {group['condition']} weights must sum to 100"
                )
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
            or entry.get("required_map", map_id) != map_id
        ):
            raise ValueError(f"quest {target} does not match the packaged encounter")
        source = entry["unlock"]["quest_id"]
        if source not in DIFFICULTY:
            raise ValueError(f"unsupported quest template {source} for {target}")
        default_inc, default_hp = DIFFICULTY[source]
        hp_rank = entry.pop("hp_rank", default_hp)
        increase = entry.pop("stat_increase", default_inc)
        q_titles = entry.pop("titles", None)
        main = (
            reward_table(entry.pop("main_rewards"), ids)
            if "main_rewards" in entry
            else shared
        )
        quests.append((source, target, increase, hp_rank, main, q_titles))
        manifest.append(entry)
    return quests, (json.dumps(manifest, ensure_ascii=False, indent=2) + "\n").encode()


def package_monster(root, titles, *, map_id=60, spawn=(0.0, 0.0, 0.0), client="MH4U"):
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

    if not MH4U_MAP_MIN <= map_id <= MH4U_MAP_MAX:
        raise ValueError(f"map_id {map_id} outside MH4U range {MH4U_MAP_MIN}..={MH4U_MAP_MAX}")

    profile = root / "port.toml"
    port = tomllib.loads(profile.read_text())
    target = port["target"]
    variant = port.get("target_variant", 0)
    if not (MH4U_SPECIES_BASE_MIN <= target <= MH4U_SPECIES_BASE_MAX and 0 <= variant <= 15):
        raise ValueError(
            f"species em{target:03}_{variant:02} outside MH4U range "
            f"{MH4U_SPECIES_BASE_MIN}..={MH4U_SPECIES_BASE_MAX}"
        )
    source = port["source"]
    icon_code = MH4U_ICON_BASE + source
    if not MH4U_ICON_BASE <= icon_code <= MH4U_ICON_MAX:
        raise ValueError(f"icon code {icon_code} outside MH4U range")

    tag = f"em{target:03}_{variant:02}"
    species = (variant << 8) | target
    comp = port.get("companion")
    comp_species = None
    comp_tag = None
    if comp is not None:
        c_target = comp["target"]
        c_variant = comp.get("target_variant", 0)
        if not (
            MH4U_SPECIES_BASE_MIN <= c_target <= MH4U_SPECIES_BASE_MAX
            and 0 <= c_variant <= 15
        ):
            raise ValueError(
                f"companion species em{c_target:03}_{c_variant:02} outside MH4U range"
            )
        c_icon = MH4U_ICON_BASE + comp["source"]
        if not MH4U_ICON_BASE <= c_icon <= MH4U_ICON_MAX:
            raise ValueError(f"companion icon code {c_icon} outside MH4U range")
        comp_species = (c_variant << 8) | c_target
        comp_tag = f"em{c_target:03}_{c_variant:02}"

    required_species = [species, comp_species] if comp_species is not None else species
    valid_reward_species = (
        {species, comp_species} if comp_species is not None else {species}
    )

    plugin = root.name.replace("-", "_")
    name = plugin.split("_", 1)[1]
    romfs, dat = args.romfs.resolve(), args.dat.resolve()
    env = dict(os.environ)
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
            reward_manifest(raw, valid_reward_species, ids)
            emit(native, f"table/monster_reward/{name}.json", raw)
        quests, manifest = quest_data(
            json.loads((root / "quest.json").read_bytes()),
            required_species,
            icon_code,
            map_id,
            ids,
        )
        build_slay_quests(
            romfs / "nativeNX",
            native,
            quests,
            species,
            tag,
            map_id,
            spawn,
            titles,
            client=client,
            companion_species=comp_species,
            companion_tag=comp_tag,
            companion_spawn=spawn,
        )
        emit(native, f"table/quest/{name}.json", manifest)

        enemy = native / f"arc/enemy/{tag}.arc"
        enemy.parent.mkdir(parents=True, exist_ok=True)
        bindings = root / "target/assets/bindings.rs"
        bindings.parent.mkdir(parents=True, exist_ok=True)
        subprocess.run(
            [
                *run,
                REPO / "tools/mh4u-monster-port/Cargo.toml",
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
        for cur_tag in [tag] + ([comp_tag] if comp_tag else []):
            cur_arc = native / f"arc/enemy/{cur_tag}.arc"
            [commands] = [
                unpack()
                for path, kind, _, _, unpack in members(cur_arc.read_bytes())
                if path == rf"enemy\cmd_tbl\{cur_tag}_cmdtbl" and kind == 0x3AABBA02
            ]
            emit(native, f"enemy/{cur_tag}/main.emc", commands)
        build_forge(root)
        emit(native, f"plugins/{plugin}.nro", (root / f"{plugin}.nro").read_bytes())

    print(stage_overlay(args.output.resolve(), build))
