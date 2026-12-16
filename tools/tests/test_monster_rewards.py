"""Check plugin loot configuration without installing game data."""

import json
from pathlib import Path
import struct
import sys
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from frontier_monster import material_ids, quest_data
from frontier_quest import reward_table


def drop(item, quantity=1, weight=100):
    return {"item": item, "quantity": quantity, "weight": weight}


class Rewards(unittest.TestCase):
    def test_shared_and_per_quest_rewards(self):
        def entry(number, template):
            return {"quest_id": number, "required_species": 10, "icons": [10010],
                    "unlock": {"kind": "mirror", "quest_id": template}}

        quests = [entry(11000001, 10334), entry(11000002, 10701), entry(11000003, 11408)]
        config = {"main_rewards": [drop(1, 3)], "quests": [
            quests[0], dict(quests[1], main_rewards=[drop(21001, 2)]),
            dict(quests[2], main_rewards=[]),
        ]}
        records, manifest = quest_data(config, 10, 10010, 16, {21001})
        self.assertEqual(json.loads(manifest), quests)
        for record, item, count in zip(records[:2], (1, 21001), (3, 2), strict=True):
            data = record.main_rewards
            self.assertEqual(len(data), 184)
            self.assertEqual(data[8:10], bytes([1, 1]))
            self.assertEqual(struct.unpack_from("<HBBI", data, 24), (item, count, 100, 0xFF000000))
        self.assertEqual(records[2].main_rewards, struct.pack("<fI", 1, 1) + bytes(176))

    def test_quest_rejects_entity_combat_config(self):
        config = {"quests": [], "main_rewards": [], "combat": {"body": {"rank": 7}}}
        with self.assertRaisesRegex(ValueError, "port.toml"):
            quest_data(config, 111, 10158, 16, set())

    def test_invalid_rows_and_limits(self):
        for rows in ([drop(0)], [drop(2991)], [drop(1, 0)], [drop(1, 100)], [drop(1, weight=99)],
                     [drop(1), drop(2, weight=0)], [drop(True)], [dict(drop(1), extra=0)]):
            with self.subTest(rows=rows), self.assertRaises(ValueError):
                reward_table(rows, set())
        full = reward_table([drop(1, weight=1)] * 38 + [drop(2990, weight=62)], set())
        self.assertEqual(full[180:], bytes([0, 0, 0, 255]))
        with self.assertRaises(ValueError):
            reward_table([drop(1, weight=1)] * 39 + [drop(2, weight=61)], set())

    def test_reserved_and_duplicate_ids(self):
        for ids in ([2990], [40000], [21001, 21001]):
            with self.subTest(ids=ids), self.assertRaises(ValueError):
                material_ids(json.dumps({"items": [{"id": i} for i in ids]}))


if __name__ == "__main__":
    unittest.main()
