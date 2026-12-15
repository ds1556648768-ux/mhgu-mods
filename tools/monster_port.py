"""Shared GU monster identities and encounter manifest validation."""

from dataclasses import dataclass
import json
import re
import tomllib


@dataclass(frozen=True)
class Actor:
    role: str
    species: int
    tag: str
    profile: dict


def actors(profile):
    """Match monster-port's primary-first, then lexicographic order."""
    root = tomllib.loads(profile.read_text())
    extra = root.pop("entities", {})
    if not isinstance(extra, dict):
        raise ValueError("entities must be a table")
    result = []
    seen = set()
    for role, row in [("body", root), *sorted(extra.items())]:
        if not re.fullmatch("[a-z][a-z0-9_]*", role) or (result and role == "body"):
            raise ValueError(f"invalid or reserved role {role}")
        if not isinstance(row, dict):
            raise ValueError(f"expected an entity table for {role}")
        unknown = row.keys() - {"source", "target", "target_variant", "combat"}
        if unknown:
            raise ValueError(
                f"unknown fields in {profile} for {role}: {', '.join(sorted(unknown))}. "
                "See docs/porting/resource-migration.md"
            )
        source = row.get("source")
        if not isinstance(source, str) or not source.strip():
            raise ValueError(
                f"expected a non-empty source string in {profile} for {role}. "
                "See docs/porting/resource-migration.md"
            )
        base, variant = row.get("target"), row.get("target_variant", 0)
        if type(base) is not int or not 1 <= base <= 255 or type(variant) is not int or not 0 <= variant <= 15:
            raise ValueError(f"invalid GU species for {role}")
        species = variant << 8 | base
        if species in seen:
            raise ValueError(f"duplicate GU species {species}")
        seen.add(species)
        result.append(Actor(role, species, f"em{base:03}_{variant:02}", row))
    return result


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
