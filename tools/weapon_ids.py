"""Check the equipment manifests selected for a release before copying them."""
from graphlib import CycleError, TopologicalSorter
import json
from pathlib import Path

LEDGER = Path(__file__).with_suffix(".json")
# Protected GU 1.4 counts, in WeaponKind order (w05 is unused).
COUNTS = (137, 129, 132, 127, 109, 0, 110, 127, 110, 115, 108, 126, 112, 83, 81)
RANGES = {"frontier": (10000, 29999), "xr": (30000, 39999), "other": (40000, 49999)}


def number(value, where, minimum=1):
    if type(value) is not int or not minimum <= value <= 65535:
        raise ValueError(f"{where}: invalid number {value!r}")
    return value


def key(kind, ident):
    # GU indexes are class-local. SDK equipment IDs are globally unique.
    return (kind if ident < 256 else None, ident)


def check_weapons(manifests, *, active=(), ledger=LEDGER):
    """Validate (plugin, path) pairs and code registrations declared in the ledger."""
    reservations = {}
    definitions = {}
    edges = []
    seen = set()

    def define(kind, ident, levels, owner, where):
        number(kind, where, 0)
        number(ident, where)
        if kind in (5, 15) or ident < (COUNTS[kind] if kind < 15 else 256):
            raise ValueError(f"{where}: protected weapon w{kind:02}/{ident}")
        if not 1 <= levels <= 255:
            raise ValueError(f"{where}: invalid level count {levels}")
        k = key(kind, ident)
        if k in definitions:
            raise ValueError(f"Duplicate weapon ID {ident}: {definitions[k][3]} and {where}")
        definitions[k] = (owner, kind, levels, where)

    for i, row in enumerate(json.loads(ledger.read_text())):
        where = f"{ledger}[{i}]"
        ident = number(row["id"], where, 256)
        if ident in reservations:
            raise ValueError(f"Duplicate reserved ID {ident}: {reservations[ident][1]} and {where}")
        if ident >= 10000:
            low, high = RANGES[row["series"]]
            if not low <= ident <= high:
                raise ValueError(f"{where}: weapon {ident} outside {low}–{high}")
        reservations[ident] = (row, where)
        if "code_levels" in row and row["plugin"] in active and not row.get("retired"):
            define(row["weapon"], ident, row["code_levels"], row["plugin"], where)
            for d in row.get("derivations", []):
                edges.append((row["weapon"], ident, d["target"], d, where))

    for plugin, path in manifests:
        path = Path(path).resolve()
        if path in seen:
            continue
        seen.add(path)
        data = json.loads(path.read_text())
        if not isinstance(data, dict) or "weapon" not in data:
            if "weapon" in path.parts and "equipment" in path.parts and (
                not isinstance(data, dict) or data.get("equipments") or data.get("derivations")
            ):
                raise ValueError(f"{path}: missing weapon class")
            continue
        kind = number(data["weapon"], path, 0)
        for i, row in enumerate(data.get("equipments", [])):
            where = f"{path}:equipments[{i}]"
            ident = row.get("id")
            define(kind, ident, len(row.get("levels", [])), plugin, where)
            for d in row.get("derivations", []):
                edges.append((kind, ident, d["target"], d, where))
            parents = row.get("derived_from", [])
            for d in [parents] if isinstance(parents, dict) else parents:
                edges.append((kind, d["from"], ident, d, where))
            ids, levels = row.get("derive_id", []), row.get("derive_level", [])
            for j, target in enumerate(ids):
                if target:
                    edges.append((kind, ident, target, {"level": levels[j] if j < len(levels) else 0}, where))
        for d in data.get("derivations", []):
            edges.append((kind, d["from"], d["target"], d, path))

    for (_, ident), (owner, kind, _, where) in definitions.items():
        if ident < 256:
            continue
        if ident not in reservations:
            raise ValueError(f"{where}: ID {ident} not allocated in {ledger}")
        row, source = reservations[ident]
        if (row["plugin"], row["weapon"]) != (owner, kind) or row.get("retired"):
            raise ValueError(f"{where}: ID {ident} reserved for {row['plugin']} w{row['weapon']} in {source}")

    graph = TopologicalSorter()
    branches = {}
    for kind, parent, target, edge, where in edges:
        number(parent, where)
        number(target, where)
        a, b = key(kind, parent), key(kind, target)
        child_is_stock = kind < 15 and target < COUNTS[kind]
        if (parent < 256) != (target < 256):
            raise ValueError(f"{where}: cross-storage derivation {parent} -> {target}")
        if (a not in definitions or definitions[a][1] != kind or
                not child_is_stock and (b not in definitions or definitions[b][1] != kind)):
            raise ValueError(f"{where}: unresolved w{kind:02} derivation {parent} -> {target}")
        if ("steps" in edge or "target_level" in edge) and (kind < 16 or "target" in edge):
            raise ValueError(f"{where}: target levels require extended derived_from")
        stages = [(number(edge["level"], where), number(edge.get("target_level", 1), where))]
        stages.extend((number(s.get("level"), where), number(s.get("target_level"), where))
                      for s in edge.get("steps", []))
        previous = (0, 0)
        for level, dest in stages:
            if (not previous[0] < level <= definitions[a][2] or dest <= previous[1]
                    or not child_is_stock and dest > definitions[b][2]):
                raise ValueError(f"{where}: invalid branch {parent} Lv.{level} -> {target} Lv.{dest}")
            previous = level, dest
        children = branches.setdefault(a, {})
        # GU base rows have five byte-sized slots. SDK instances use the
        # eight-row upgrade menu, reserving one row for a same-weapon upgrade.
        if children.setdefault(b, stages) != stages or len(children) > (5 if parent < 256 else 7):
            raise ValueError(f"{where}: invalid branch {parent} -> {target}")
        graph.add(b, a)
    try:
        graph.prepare()
    except CycleError as err:
        raise ValueError("Weapon derivation cycle: " + " -> ".join(
            f"{k[1]} ({definitions[k][3]})" for k in err.args[1])) from err
    return len(definitions)
