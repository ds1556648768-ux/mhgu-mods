"""Check Frontier weapon trees and replay their smithy upgrades."""

import json
import struct


def setup_smithy(g):
    """Provide a local hunter, wallet and full item table for the GU facilities."""
    from verify_trade import setup_items

    manager = g.alloc(40032)
    g.put(0x1885B58, manager)
    local = manager + 124
    g.put(local + 28, 7 | (1 << 16))
    g.stub(0x276278, lambda *_: 0)
    g.stub(0x275A30, lambda *_: local)
    g.put(0x188C670, g.alloc(27704))
    money = g.get(0x1897F78) + 36
    pouch, _, _ = setup_items(g)
    table = g.get(0x18583A8)
    entries, records = g.get(table + 28), g.alloc(2991 * 56)
    g.put(entries + 100, 2991)
    g.put(entries + 108, records)
    g.stub(0xB84114, lambda *_: 0)
    return local, money, pouch, records


def supply_recipe(g, pouch, records, recipe, price):
    g.put(g.get(0x1897F78) + 36, price)
    g.cpu.mem_write(pouch + 26, bytes(200))
    for i, (item, qty) in enumerate(recipe["materials"]):
        g.put(records + 56 * item + 8, item)
        g.cpu.mem_write(records + 56 * item + 14, b"\x63")
        g.put(pouch + 26 + 4 * i, item | (qty << 16))


def verify_fire_routes(data):
    weapons = {w["id"]: w for w in data["equipments"]}
    if data["weapon"] == 16:
        ids = (10001, 10010, 10002, 10004, 10006, 10011, 10012, 10013, 10005, 10008, 10014)
    else:
        ids = (10052, 10065, 10053, 10055, 10058, 10066, 10067, 10056, 10068, 10062, 10069)
    parents = [(), (0,), (0,), (1,), (2,), (3,), (4,), (3, 4), (5,), (6,), (7,)]
    for i, key in enumerate(ids):
        w = weapons[key]
        assert len(w["levels"]) == (3, 3, 3, 5, 5, 4, 4, 4, 15, 15, 15)[i]
        incoming = w.get("derived_from", [])
        edges = incoming if isinstance(incoming, list) else [incoming]
        assert {e["from"] for e in edges} == {ids[p] for p in parents[i]}
        assert ("forge_recipe" in w) == (i == 0)
        assert w["element"] == (1 if i in (0, 1, 3, 5, 8) else 6)
        if i in (7, 10):
            assert w["element2"] == 1 and all(z["element_value2"] > 0 for z in w["levels"])
        else:
            assert not w.get("element2")
        if i == 1:
            assert edges[0]["recipe"]["materials"] == [[682, 2], [323, 1]]
        if i == 7:
            assert edges[0]["recipe"] == edges[1]["recipe"]
        if i >= 8:
            assert edges[0]["target_level"] == 11
            recipes = [edges[0]["recipe"]] + [z["upgrade_recipe"] for z in w["levels"][10:-1]]
            for j, recipe in enumerate(recipes):
                expected = {base + 10 + j: 1 for base in ((1963,), (1888,), (1963, 1888))[i - 8]}
                actual = {k: n for k, n in recipe["materials"] if 1963 <= k <= 1977 or 1888 <= k <= 1902}
                assert actual == expected, (key, j)


def verify_catalog(g, api, manifest):
    data = json.loads(manifest.read_text(encoding="utf-8"))
    verify_fire_routes(data)
    by_id = {w["id"]: w for w in data["equipments"]}
    iron, fast, wind = (10051, 10057, 10064) if data["weapon"] == 17 else (10000, 10016, 10018)
    assert by_id[fast]["derived_from"]["from"] == iron
    assert by_id[wind]["derived_from"]["from"] == fast
    final = by_id[wind]["levels"][-1]
    assert (final["attack"], final["affinity"], final["slots"]) == (335, 40, 1)
    assert (final["sharpness_type"], final["sharpness_level"]) == (131, 12)
    assert not any(by_id[k].get("element") for k in (fast, wind))
    gates = {}
    for child in by_id.values():
        incoming = child.get("derived_from", [])
        for edge in incoming if isinstance(incoming, list) else [incoming]:
            branch = gates.setdefault(edge["from"], {})
            assert edge["level"] not in branch
            branch[edge["level"]] = child["id"]
    trial, wolf = (4353, 10086) if data["weapon"] == 17 else (4097, 10033)
    assert sorted(gates[trial]) == [1, 2, 3, 4, 5, 6, 8]
    children = (10087, 10095, 10088) if data["weapon"] == 17 else (10034, 10042, 10035)
    assert gates[wolf] == dict(zip((3, 5, 8), children))
    assert len(by_id[fast]["levels"]) == 4 and gates[fast] == {4: wind}
    for key, w in by_id.items():
        if w["rarity"] == 11 and len(w["levels"]) == 15:
            continue
        run = 0
        for level in range(2, len(w["levels"]) + 1):
            run = 0 if level in gates.get(key, {}) else run + 1
            assert run <= 3, (key, level)
    if data["weapon"] == 17:
        assert by_id[10059]["levels"][-1]["attack"] == 310
        last = by_id[10103]["levels"][-1]
        assert (last["sharpness_type"], last["sharpness_level"]) == (144, 10)
        assert last["sharpness"] == [30, 30, 30, 30, 30, 390, 450]
    else:
        assert by_id[fast]["model"].endswith("wk419_night")
        assert by_id[wind]["model"].endswith("wk419_wind")
    # Read the actual WPN9 registry. A valid JSON file can still fail registration.
    for weapon in data["equipments"]:
        key = weapon["id"]
        # GU prints details verbatim. Keep the chS text inside the three-line panel.
        lines = weapon["details"].split("\r\n")
        assert 1 <= len(lines) <= 3 and all(
            0 < len(line) <= 18 and not any(c in line for c in "\r\n") for line in lines
        ), (key, lines)
        levels = weapon["levels"]
        assert "upgrade_recipe" not in levels[-1], key
        reverse = weapon.get("derived_from", {})
        start = (reverse[0] if isinstance(reverse, list) else reverse).get("target_level", 1) - 1
        assert all("upgrade_recipe" not in l for l in levels[:start])
        for previous, current in zip(levels[start:], levels[start+1:]):
            assert all(previous.get(field, 0) <= current.get(field, 0)
                       for field in ("attack", "slots", "sharpness_level")), key
            if "upgrade_points" in previous:
                category, score = previous["upgrade_points"]
                assert 1 <= category <= 337 and 1 <= score <= 255
                assert len(previous["upgrade_recipe"]["materials"]) <= 3
            assert "upgrade_recipe" in previous, key
        incoming = weapon.get("derived_from", [])
        edges = incoming if isinstance(incoming, list) else [incoming]
        assert len({edge["from"] for edge in edges}) == len(edges), key
        for edge in edges:
            parent = next(w for w in data["equipments"] if w["id"] == edge["from"])
            assert 1 <= edge["level"] <= len(parent["levels"]), key
            assert 1 <= len(edge["recipe"]["materials"]) <= 4, key
            prev = edge["level"], edge.get("target_level", 1)
            for step in edge.get("steps", []):
                assert prev[0] < step["level"] <= len(parent["levels"])
                assert prev[1] < step["target_level"] <= len(levels)
                assert 1 <= len(step["recipe"]["materials"]) <= 4
                prev = step["level"], step["target_level"]
            for rank, level in enumerate(parent["levels"], 1):
                if rank >= edge["level"]:
                    target = next((x for x in reversed(edge.get("steps", [])) if x["level"] <= rank), edge)
                    assert levels[target.get("target_level", 1) - 1]["attack"] >= level["attack"], (key, rank)
        info = g.run(g.get(api + 24), key)
        assert info and g.half(info) == key, key
        assert g.cpu.mem_read(info + 5, 2) == bytes(
            [weapon.get("element", 0), weapon.get("element2", 0)]
        ), key
        assert g.get(info + 12) == weapon["price"], key
        for index, row in enumerate(weapon["levels"]):
            ptr = g.run(g.get(api + 28), key, index)
            expected = (
                row["attack"], row.get("element_value", 0), row.get("element_value2", 0),
                row.get("defense", 0), row.get("affinity", 0), row.get("slots", 0),
                row["sharpness_type"], row["sharpness_level"],
            )
            assert ptr and struct.unpack("<hhhBbBBB", g.cpu.mem_read(ptr, 11)) == expected, (key, index)
        assert not g.run(g.get(api + 28), key, len(weapon["levels"])), key
    return data


def verify_grimclaw(g, smith, api, records, wallet, pouch, out, manifest):
    """Start at the trial weapon and follow Iron, Tigrex and Grimclaw to Lv.15."""
    from verify_trade import A, B, DOWN, LEFT

    data = verify_catalog(g, api, manifest)
    catalog = {w["id"]: w for w in data["equipments"]}
    route = (10000, 10015, 10017) if data["weapon"] == 16 else (10051, 10070, 10071)
    instance = g.get(api + 16)
    # At Lv.1 only the iron branch and normal upgrade are unlocked.
    for target in route:
        item = catalog[target]
        edge = item["derived_from"]
        name, cost = item["name"], item["price"]
        materials = edge["recipe"]["materials"]
        start = edge.get("target_level", 1) - 1
        for i, (kind, count) in enumerate(materials):
            g.cpu.mem_write(records + 56 * kind + 14, bytes([99]))
            g.put(pouch + 26 + 4 * i, kind | count << 16)
        g.put(wallet + 36, cost)
        if g.cpu.mem_read(smith.owner + 5, 1) == bytes([25]):
            smith.press(B)  # Reopen after replenishing materials for the next branch.
        smith.press(A)
        if target == route[0]:
            assert smith.rows[1] == name, smith.rows
            assert [smith.rows[i] for i in range(2, 8)] == [f"Lv.{n}" for n in (2, 3, 4, 5, 6, 8)], smith.rows
        for _ in range(next(i for i, label in smith.rows.items() if label == name)):
            smith.press(DOWN)
        assert [g.half(smith.owner + 11820 + 20 * i) for i in range(len(materials))] == [n for _, n in materials]
        smith.press(A)
        smith.press(A)
        smith.press()
        assert g.run(instance, 1, out)
        assert struct.unpack("<IHH", g.cpu.mem_read(out, 8)) == (1, target, start)
        assert g.get(wallet + 36) == 0
        assert all(g.half(pouch + 28 + i * 4) == 0 for i in range(len(materials)))
        if g.cpu.mem_read(smith.owner + 6, 1) == bytes([10]):
            smith.press(LEFT)
            smith.press(A)
        assert g.run(instance, 0, out) and g.get(out) == 1
        smith.press()
        verify_steps(g, smith, api, records, wallet, pouch, out, item)

    target = route[-1]
    assert len(catalog[target]["levels"]) == 15
    lookup = g.get(api + 28)
    last = g.run(lookup, target, 14)
    assert g.half(last) == 380 and g.cpu.mem_read(last + 7, 1) == bytes([226])
    assert g.cpu.mem_read(last + 8, 3) == bytes([3, 35, 10])
    assert not g.run(lookup, target, 15)


def supply_points(g, records, pouch, level, *, overlap=False):
    """One synthetic contribution worth the required total. GU drives selection and debit."""
    if not level.get("upgrade_points"):
        return
    category, score = level["upgrade_points"]
    table = g.get(0x18583A8)
    kind, reserved = level["upgrade_recipe"]["materials"][0] if overlap else (102, 0)
    ids = g.alloc(4)
    g.put(ids, kind)
    g.put(table + 1044 + 8 * category, ids)
    g.put(table + 1048 + 8 * category, 1)
    g.put(table + 156 + 4 * (kind >> 5), 1 << (kind & 31))
    g.cpu.mem_write(records + 56 * kind + 14, bytes([99]))
    g.put(records + 56 * kind + 36, score | category << 16)
    g.put(pouch + (26 if overlap else 42), kind | (reserved + 1) << 16)


def select_upgrade(g, smith, level):
    from verify_trade import A

    smith.press(A)
    if level.get("upgrade_points"):
        category, score = level["upgrade_points"]
        assert g.half(smith.owner + 10458) == category
        assert g.half(smith.owner + 10462) == score
        smith.press(A)
        smith.press(A)
        assert g.get(smith.owner + 140) == score
        smith.press(A)


def confirm_upgrade(g, smith, pouch, level):
    from verify_trade import A

    select_upgrade(g, smith, level)
    smith.press(A)
    smith.press()
    if level.get("upgrade_points"):
        assert not g.half(pouch + 44)


def verify_steps(g, smith, api, records, wallet, pouch, out, item):
    from verify_trade import A, B, LEFT

    target = item["id"]
    incoming = item.get("derived_from", {})
    start = (incoming[0] if isinstance(incoming, list) else incoming).get("target_level", 1)
    for rank, level in enumerate(item["levels"][start - 1:-1], start):
        materials = level["upgrade_recipe"]["materials"]
        if target in (10017, 10071):
            assert materials[0] == [1993 + rank, 1]
        for i, (kind, count) in enumerate(materials):
            g.cpu.mem_write(records + 56 * kind + 14, bytes([99]))
            g.put(pouch + 26 + 4 * i, kind | count << 16)
        overlap = target in (10000, 10051) and rank == 1
        supply_points(g, records, pouch, level, overlap=overlap)
        g.put(wallet + 36, item["price"] * (rank + 1))
        if g.cpu.mem_read(smith.owner + 5, 1) == bytes([25]):
            smith.press(B)
        smith.press(A)
        assert [g.half(smith.owner + 11820 + 20 * i) for i in range(len(materials))] == [
            n for _, n in materials
        ]
        if overlap:
            # Iron Lv.1 reserves four ore. The fifth is also the point contribution.
            # Lose it after selection: neither the fixed costs nor the fee may be spent.
            kind, fixed = materials[0]
            select_upgrade(g, smith, level)
            g.put(pouch + 26, kind | fixed << 16)
            before = bytes(g.cpu.mem_read(pouch + 26, 4 * len(materials)))
            smith.press(A)
            smith.press()
            assert g.get(wallet + 36) == item["price"] * (rank + 1)
            assert g.cpu.mem_read(pouch + 26, len(before)) == before
            assert g.run(g.get(api + 16), 1, out)
            assert struct.unpack("<IHH", g.cpu.mem_read(out, 8)) == (1, target, rank - 1)
            assert g.cpu.mem_read(smith.owner + 6, 1) == bytes([2])
            smith.press(B)
            smith.press(B)
            g.put(pouch + 26, kind | (fixed + 1) << 16)
            smith.press(A)
        confirm_upgrade(g, smith, pouch, level)
        assert g.run(g.get(api + 16), 1, out)
        assert struct.unpack("<IHH", g.cpu.mem_read(out, 8)) == (1, target, rank), rank
        assert g.get(wallet + 36) == 0
        assert all(g.half(pouch + 28 + i * 4) == 0 for i in range(len(materials)))
        if g.cpu.mem_read(smith.owner + 6, 1) == bytes([10]):
            smith.press(LEFT)
            smith.press(A)
        smith.press()
