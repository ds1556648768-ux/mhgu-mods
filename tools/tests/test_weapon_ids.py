"""Exercise release ownership and cross-manifest weapon references."""
import json
from pathlib import Path
import sys
import tempfile
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from weapon_ids import PLUGINS, check_weapons, weapon_sources


class WeaponIds(unittest.TestCase):
    def setUp(self):
        self.root = Path(self.enterContext(tempfile.TemporaryDirectory()))

    def manifest(self, owner, kind, *ids, edges=()):
        path = self.root / f"{owner}.json"
        rows = [{"id": i, "levels": [{}]} for i in ids]
        path.write_text(json.dumps(dict(weapon=kind, equipments=rows, derivations=[
            dict(level=1, **{"from": a}, target=b) for a, b in edges])))
        return owner, path

    def test_published_routes_and_sdk_example(self):
        files = list(weapon_sources())
        self.assertEqual(check_weapons(files + files, sources=files), 27)
        by_kind = {}
        for owner, path in files:
            data = json.loads(path.read_text())
            by_kind[owner, data["weapon"]] = [r["id"] for r in data["equipments"]]
        self.assertEqual(by_kind, {
            ("magnet-spike", 16): [4097, 4098],
            ("tonfa", 17): [4353, 4354],
            ("accel-axe", 18): [4609, 4610, 4611, 4865, 4866, 4867],
            ("tarnished", 100): [40000],
            ("frontier-equipment", 0): list(range(10106, 10116)),
            ("frontier-equipment", 1): list(range(10116, 10119)),
            ("frontier-equipment", 11): list(range(10119, 10122)),
        })
        for plugin, expected in [("magnet-spike", [(4097, 8), (4098, 3)]),
                                 ("tonfa", [(4353, 8), (4354, 4)]),
                                 ("tarnished", [(40000, 8)])]:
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

    def test_non_weapon_sources_use_their_own_numbers(self):
        weapon = self.manifest("swords", 0, 40000)
        armor = self.root / "equipment.json"
        armor.write_text(json.dumps({"equipments": [{"id": 40000, "part": 0}]}))
        files = [weapon, ("armor", armor)]
        self.assertEqual(check_weapons(files, sources=files), 1)

    def test_sources_and_graph(self):
        first = self.manifest("a", 0, 40000, edges=[(40000, 40001)])
        last = self.manifest("b", 0, 40001)
        sources = [first, last]
        self.assertEqual(check_weapons(sources, sources=sources), 2)
        with self.assertRaisesRegex(ValueError, "unresolved"):
            check_weapons([first], sources=sources)
        with self.assertRaisesRegex(ValueError, "reserved"):
            check_weapons([self.manifest("c", 0, 40001)], sources=sources)
        with self.assertRaisesRegex(ValueError, "reserved"):
            check_weapons([("b", self.manifest("c", 1, 40001)[1])], sources=sources)
        with self.assertRaisesRegex(ValueError, "missing from plugin sources"):
            check_weapons([self.manifest("c", 0, 40002)], sources=sources)
        collision = self.manifest("c", 1, 40000)
        with self.assertRaisesRegex(ValueError, "Duplicate weapon ID"):
            check_weapons([last], sources=sources + [collision])
        for edge, message in [((40000, 49999), "unresolved"), ((40000, 255), "cross-storage"),
                              ((40001, 40000), "cycle")]:
            with self.assertRaisesRegex(ValueError, message):
                check_weapons([first, self.manifest("b", 0, 40001, edges=[edge])])

    def test_series_and_retired_ids(self):
        for ident in range(10000, 10106):
            with self.assertRaisesRegex(ValueError, "retired"):
                check_weapons([self.manifest("frontier-equipment", 0, ident)])
        for owner, low, high in [("frontier-equipment", 10106, 29999), ("accel-axe", 30000, 39999),
                                 ("other", 40000, 49999)]:
            self.assertEqual(check_weapons([self.manifest(owner, 1, low, high)]), 2)
            for ident in (low - 1, high + 1):
                with self.assertRaises(ValueError):
                    check_weapons([self.manifest(owner, 1, ident)])

    def test_branch_capacity(self):
        for kind, first, limit in [(0, 200, 5), (0, 40000, 7), (16, 40000, 7)]:
            ids = range(first, first + limit + 2)
            for n in (limit, limit + 1):
                manifest = self.manifest("a", kind, *ids, edges=[(first, i) for i in ids[1:n+1]])
                if n == limit:
                    self.assertEqual(check_weapons([manifest]), len(ids))
                else:
                    with self.assertRaisesRegex(ValueError, "invalid branch"):
                        check_weapons([manifest])

    def test_reverse_steps_across_manifests(self):
        files = [self.manifest("a", 16, 40000), self.manifest("b", 16, 40001)]
        for _, path in files:
            data = json.loads(path.read_text())
            data["equipments"][0]["levels"] *= 3
            path.write_text(json.dumps(data))
        edge = {"from": 40000, "level": 1, "target_level": 2}
        data["equipments"][0]["derived_from"] = edge
        for level, target in [(3, 3), (4, 3), (3, 4), (1, 3), (2, 2)]:
            edge["steps"] = [dict(level=level, target_level=target)]
            path.write_text(json.dumps(data))
            if (level, target) == (3, 3):
                self.assertEqual(check_weapons(files), 2)
            else:
                with self.assertRaisesRegex(ValueError, "invalid branch"):
                    check_weapons(files)


if __name__ == "__main__":
    unittest.main()
