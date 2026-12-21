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
        self.assertEqual(check_weapons(files + files), 10)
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


if __name__ == "__main__":
    unittest.main()
