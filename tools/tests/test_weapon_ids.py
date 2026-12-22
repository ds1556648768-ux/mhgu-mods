"""Exercise release ownership and cross-manifest weapon references."""
import json
from pathlib import Path
import sys
import tempfile
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from weapon_ids import LEDGER, check_weapons

PLUGINS = LEDGER.parents[1] / "plugins"


class WeaponIds(unittest.TestCase):
    def setUp(self):
        self.root = Path(self.enterContext(tempfile.TemporaryDirectory()))
        self.ledger = self.root / "ids.json"

    def manifest(self, owner, kind, *ids, edges=()):
        path = self.root / f"{owner}.json"
        rows = [{"id": i, "levels": [{}]} for i in ids]
        path.write_text(json.dumps(dict(weapon=kind, equipments=rows, derivations=[
            dict(level=1, **{"from": a}, target=b) for a, b in edges])))
        return owner, path

    def test_published_routes_and_sdk_example(self):
        files = [(p.parent.name, p) for p in PLUGINS.glob("*/equipment.json")]
        files.extend((p.parents[1].name, p) for p in PLUGINS.glob("*/weapon/w*.json"))
        self.assertEqual(check_weapons(files + files), 26)
        ledger = json.loads(LEDGER.read_text())
        retired = {row["id"] for row in ledger if row.get("retired")}
        self.assertEqual(retired, set(range(10000, 10106)))
        ids = {row["id"]: row["weapon"] for row in ledger}
        names = {row["id"]: row["route"] for row in ledger}
        for _, path in files:
            for item in json.loads(path.read_text())["equipments"]:
                self.assertEqual(names[item["id"]], item["name"])
        for kind, fixed, allocated in [
            (16, [4097, 4098], range(10000, 10051)),
            (17, [4353, 4354], range(10051, 10106)),
            (18, [4609, 4610, 4611, 4865, 4866, 4867], ()),
            (0, [], range(10106, 10116)),
            (1, [], range(10116, 10119)),
            (11, [], range(10119, 10122)),
        ]:
            self.assertTrue(all(ids[i] == kind for i in [*fixed, *allocated]))
        for plugin, expected in [("magnet-spike", [(4097, 8), (4098, 3)]),
                                 ("tonfa", [(4353, 8), (4354, 4)])]:
            data = json.loads((PLUGINS / plugin / "equipment.json").read_text())
            rows = data["equipments"]
            self.assertEqual([(row["id"], len(row["levels"])) for row in rows], expected)
            self.assertFalse(data.get("derivations"))
            for row in rows:
                self.assertFalse(any(row.get(k) for k in ("derived_from", "derivations", "derive_id")))
        example = PLUGINS / "mhgu-sdk-runtime/examples/equipment/weapon/extended_weapon.json"
        for choices in (files + [("example", example)], [("example", example)] + files):
            with self.assertRaisesRegex(ValueError, r"Duplicate weapon ID 4609") as error:
                check_weapons(choices)
            for source in ("accel-axe", "extended_weapon.json"):
                self.assertIn(source, str(error.exception))

    def test_classes_and_bounds(self):
        self.assertEqual(check_weapons([self.manifest("a", 0, 200, 255),
                                        self.manifest("b", 7, 200, 255)]), 4)
        for kind, ident in [(0, 136), (5, 256), (15, 256), (16, 255), (19, 4865),
                            (17, 65535), (0, 65536), (0, -1), (18, 256)]:
            with self.subTest(kind=kind, ident=ident), self.assertRaises(ValueError):
                check_weapons([self.manifest("bad", kind, ident)])
        for k in (7, 16):
            with self.assertRaisesRegex(ValueError, "Duplicate weapon ID"):
                check_weapons([self.manifest("a", 0, 10000), self.manifest("b", k, 10000)])

    def test_ledger_and_graph(self):
        rows = [dict(id=10000, weapon=0, plugin="a", series="frontier", route="a"),
                dict(id=10001, weapon=0, plugin="b", series="frontier", route="b", code_levels=1)]
        self.ledger.write_text(json.dumps(rows))

        def check(edges):
            return check_weapons([self.manifest("a", 0, 10000, edges=edges)],
                                 active=["a", "b"], ledger=self.ledger)

        self.assertEqual(check([(10000, 10001)]), 2)
        for edge, message in [((10000, 9999), "unresolved"), ((10000, 255), "cross-storage"),
                              ((10001, 10000), "cycle")]:
            with self.assertRaisesRegex(ValueError, message):
                check([(10000, 10001), edge])
        rows[0]["retired"] = True
        self.ledger.write_text(json.dumps(rows))
        with self.assertRaisesRegex(ValueError, "reserved"):
            check([])

    def test_branch_capacity(self):
        for kind, first, limit in [(0, 200, 5), (0, 10000, 7), (16, 10000, 7)]:
            ids = range(first, first + limit + 2)
            self.ledger.write_text(json.dumps([
                dict(id=i, weapon=kind, plugin="a", series="frontier") for i in ids if i >= 256]))
            for n in (limit, limit + 1):
                manifest = self.manifest("a", kind, *ids, edges=[(first, i) for i in ids[1:n+1]])
                if n == limit:
                    self.assertEqual(check_weapons([manifest], ledger=self.ledger), len(ids))
                else:
                    with self.assertRaisesRegex(ValueError, "invalid branch"):
                        check_weapons([manifest], ledger=self.ledger)

    def test_reverse_steps_across_manifests(self):
        self.ledger.write_text(json.dumps([
            dict(id=i, weapon=16, plugin=p, series="frontier") for i, p in [(10000, "a"), (10001, "b")]]))
        files = [self.manifest("a", 16, 10000), self.manifest("b", 16, 10001)]
        for _, path in files:
            data = json.loads(path.read_text())
            data["equipments"][0]["levels"] *= 3
            path.write_text(json.dumps(data))
        edge = {"from": 10000, "level": 1, "target_level": 2}
        data["equipments"][0]["derived_from"] = edge
        for level, target in [(3, 3), (4, 3), (3, 4), (1, 3), (2, 2)]:
            edge["steps"] = [dict(level=level, target_level=target)]
            path.write_text(json.dumps(data))
            if (level, target) == (3, 3):
                self.assertEqual(check_weapons(files, ledger=self.ledger), 2)
            else:
                with self.assertRaisesRegex(ValueError, "invalid branch"):
                    check_weapons(files, ledger=self.ledger)


if __name__ == "__main__":
    unittest.main()
