"""Validate MH4U monster packager ID range and manifest checks without game data."""

import json
from pathlib import Path
import sys
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import mh4u_monster as m4


class Mh4uMonsterValidation(unittest.TestCase):
    def test_material_id_range(self):
        good = json.dumps({"items": [{"id": 40677}, {"id": 41376}]})
        self.assertEqual(m4.material_ids(good), {40677, 41376})
        for bad in (
            {"items": [{"id": 39999}]},
            {"items": [{"id": 43000}]},
            {"items": [{"id": 40677}, {"id": 40677}]},
        ):
            with self.assertRaises(ValueError):
                m4.material_ids(json.dumps(bad))

    def test_quest_data_enforces_mh4u_ranges(self):
        ids = {40677, 40678}
        config = {
            "main_rewards": [
                {"item": 40677, "quantity": 1, "weight": 60},
                {"item": 442, "quantity": 1, "weight": 40},
            ],
            "quests": [
                {
                    "quest_id": 14000001,
                    "category": "hub",
                    "star": 7,
                    "prowler": False,
                    "group": [0, 0, 0],
                    "unlock": {"kind": "mirror", "quest_id": 10701},
                    "required_species": 90,
                    "required_map": 60,
                    "icons": [14024],
                }
            ],
        }
        quests, manifest = m4.quest_data(config, 90, 14024, 60, ids)
        self.assertEqual(len(quests), 1)
        self.assertEqual(quests[0][0], 10701)
        self.assertEqual(quests[0][1], 14000001)
        parsed = json.loads(manifest)
        self.assertEqual(parsed[0]["required_map"], 60)

        bad_id = json.loads(json.dumps(config))
        bad_id["quests"][0]["quest_id"] = 11000001
        with self.assertRaises(ValueError):
            m4.quest_data(bad_id, 90, 14024, 60, ids)

    def test_reward_manifest_accepts_mh4u_and_gu_items(self):
        ids = {40677, 40678}
        raw = json.dumps(
            {
                "rewards": [
                    {
                        "species": 90,
                        "rank": 2,
                        "groups": [
                            {
                                "condition": "part_break_1",
                                "entries": [
                                    {"item": 40677, "quantity": 1, "weight": 70},
                                    {"item": 442, "quantity": 1, "weight": 30},
                                ],
                            }
                        ],
                    }
                ]
            }
        )
        m4.reward_manifest(raw, 90, ids)

    def test_dual_entity_quest_and_rewards(self):
        ids = {40677, 40678}
        config = {
            "main_rewards": [
                {"item": 40677, "quantity": 1, "weight": 60},
                {"item": 442, "quantity": 1, "weight": 40},
            ],
            "quests": [
                {
                    "quest_id": 14000001,
                    "category": "hub",
                    "star": 7,
                    "prowler": False,
                    "group": [0, 0, 0],
                    "unlock": {"kind": "mirror", "quest_id": 10701},
                    "required_species": [90, 91],
                    "required_map": 60,
                    "icons": [14024],
                }
            ],
        }
        quests, manifest = m4.quest_data(config, [90, 91], 14024, 60, ids)
        self.assertEqual(len(quests), 1)
        parsed = json.loads(manifest)
        self.assertEqual(parsed[0]["required_species"], [90, 91])

        dual_rewards = json.dumps(
            {
                "rewards": [
                    {
                        "species": 90,
                        "rank": 2,
                        "groups": [
                            {
                                "condition": "part_break_1",
                                "entries": [{"item": 40677, "quantity": 1, "weight": 100}],
                            }
                        ],
                    },
                    {
                        "species": 91,
                        "rank": 2,
                        "groups": [
                            {
                                "condition": "part_break_1",
                                "entries": [{"item": 40678, "quantity": 1, "weight": 100}],
                            }
                        ],
                    },
                ]
            }
        )
        m4.reward_manifest(dual_rewards, {90, 91}, ids)
        with self.assertRaises(ValueError):
            m4.reward_manifest(dual_rewards, {90}, ids)

    def test_repack_archive_inserts_companion_before_qdl(self):
        import struct
        import tempfile
        import zlib
        import mh4u_quest as mq
        from frontier_quest import LINK, members

        # Build a synthetic minimal GU ARC with BossSet at 0 and QDL at 1.
        recs = [
            (r"quest\boss\setEmMain\b_m16em072_00", mq.BOSS_SET, b"\x00" * 32),
            (r"quest\questData_10701", LINK, b"QDL\x00" + b"\x00" * 16),
        ]
        arc = bytearray(b"ARC\x00" + struct.pack("<HH4x", 17, len(recs)))
        arc.extend(bytes(80 * len(recs)))
        arc.extend(bytes(-len(arc) % 0x8000))
        for i, (name, kind, raw) in enumerate(recs):
            comp = zlib.compress(raw)
            struct.pack_into(
                "<64s4I", arc, 12 + 80 * i, name.encode("ascii"), kind, len(comp), 0x40000000 | len(raw), len(arc)
            )
            arc.extend(comp)

        with tempfile.TemporaryDirectory() as tmp:
            src = Path(tmp) / "src.arc"
            src.write_bytes(arc)

            def tx(name, kind, unpack):
                if kind == mq.BOSS_SET:
                    raw = unpack()
                    return [
                        (r"quest\boss\setEmMain\b_m60em090_00", kind, raw),
                        (r"quest\boss\setEmMain\b_m60em091_00", mq.BOSS_SET, raw),
                    ]
                return None

            out = mq._repack_archive(src, tx)
            out_entries = [(n, k) for n, k, *_ in members(bytes(out))]
            self.assertEqual([n for n, _ in out_entries], [
                r"quest\boss\setEmMain\b_m60em090_00",
                r"quest\boss\setEmMain\b_m60em091_00",
                r"quest\questData_10701",
            ])


if __name__ == "__main__":
    unittest.main()
