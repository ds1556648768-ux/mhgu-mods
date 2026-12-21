"""Validate MH4U packager IDs, manifests, and optional local quest data."""

import json
import os
import runpy
import struct
from tempfile import TemporaryDirectory
from pathlib import Path
import sys
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import mh4u_monster as m4


class Mh4uMonsterValidation(unittest.TestCase):
    def test_shared_roster_uses_named_entities_and_preserves_packed_variants(self):
        from monster_port import actors

        text = """source='em024'
target=90
[entities.wing]
source='em002'
target=91
target_variant=2
[entities.core]
source='em083'
target=91
"""
        with TemporaryDirectory() as tmp:
            profile = Path(tmp) / "port.toml"
            profile.write_text(text)
            self.assertEqual([(a.role, a.species) for a in actors(profile)],
                             [("body", 90), ("core", 91), ("wing", 603)])
            for invalid in (
                "[entities.extra]\nsource='em003'\ntarget=91",
                "[entities.body]\nsource='em003'\ntarget=92",
                "[entities.X]\nsource='em003'\ntarget=93",
                "[entities.leg]\ntarget=94",
            ):
                profile.write_text(text + invalid)
                with self.subTest(invalid=invalid), self.assertRaises(ValueError):
                    actors(profile)

    def test_rejects_legacy_profiles_and_mixed_fields(self):
        from monster_port import actors

        with TemporaryDirectory() as tmp:
            profile = Path(tmp) / "port.toml"
            for text in (
                "target=90",
                "source=24\ntarget=90",
                "source='em024'\ntarget=90\n[companion]\nsource='em083'\ntarget=91",
                "target=111\npac='emmodel/em158.pac'\n[quest]\nrank=7",
                "source='em158'\ntarget=111\nroot_motion=true",
                "source='em024'\ntarget=90\n[entities.tail]\nsource='em083'\ntarget=91\nrelative_root=200",
            ):
                with self.subTest(text=text), self.assertRaises(ValueError):
                    profile.write_text(text)
                    actors(profile)

    def test_gu_subspecies_native_map_and_quest_overrides(self):
        row = {
            "quest_id": 14000005, "required_species": 313, "icons": [14049],
            "unlock": {"kind": "mirror", "quest_id": 10701},
        }

        def read(**fields):
            config = {"main_rewards": [], "quests": [dict(row, **fields)]}
            return m4.quest_data(config, 313, 14049, 16, set())

        quests, manifest = read(hp_rank=44, stat_ranks=[68, 56], objective="capture")
        self.assertEqual(json.loads(manifest), [row])
        self.assertEqual(quests[0].objective, "capture")
        self.assertEqual(quests[0].stat_ranks, (68, 56))
        self.assertEqual(quests[0].hp_rank, 44)
        self.assertEqual(read()[0][0].objective, "slay")
        for fields in (
            {"required_species": 57}, {"required_map": 16}, {"icons": [10146]},
            {"objective": "defeat"}, {"stat_ranks": [1]}, {"stat_ranks": [False, 2]},
            {"stat_ranks": [256, 1]}, {"stat_ranks": [2, 3], "stat_increase": 5}, {"hp_rank": -1},
        ):
            with self.subTest(fields=fields), self.assertRaises(ValueError):
                read(**fields)

    def test_arena_template_all_five_slots_and_overflow(self):
        from monster_port import Actor
        from frontier_quest import ArenaQuest, BOSS_SET, EXT, LINK, build_arena_quests, members, reward_table

        repo = Path(__file__).resolve().parents[2]
        native = Path(os.getenv("MHGU_ROMFS", repo / "game_resources/mhgu")) / "nativeNX"
        if not native.is_dir():
            self.skipTest("requires GU romfs")
        additional = [Actor(f"role{i}", i, f"em{i:03}_00", {}) for i in range(91, 96)]
        quests = [ArenaQuest(10701, 14000099, 5, 47, reward_table([], set()))]
        titles = {lang: ("Example", "Slay") for lang in ("eng", "fre", "ita", "ger", "spa", "chS", "chT")}
        with TemporaryDirectory() as tmp:
            out = Path(tmp)
            def build(count, **options):
                build_arena_quests(native, out, quests, 90, "em090_00", 60, (10, 20, 30),
                                  titles, additional=additional[:count], **options)

            build(4)
            rows = list(members((out / "loc/arc/quest/q14000099.arc").read_bytes()))
            sets = [name.split("\\")[-1] for name, k, _, _, _ in rows if k == BOSS_SET and not name.endswith("b_m00em000_00")]
            self.assertEqual(sets, [f"b_m60em{i:03}_00" for i in range(90, 95)])
            ext = next(f() for _, k, _, _, f in rows if k == EXT)
            qdl = next(f() for _, k, _, _, f in rows if k == LINK)
            for i, name in enumerate(sets):
                self.assertEqual(struct.unpack_from("<H", ext, 100 + 13*i)[0], 90 + i)
                self.assertEqual(qdl[12 + 20*i:28 + 20*i].strip(b"\0").decode(), name)
                self.assertEqual(struct.unpack_from("<HB", ext, 109 + 13*i), (100, 15))

            # A fixed encounter overrides only the size and its random table.
            build(4, fixed_size_percent=110)
            fixed = bytearray(ext)
            for i in range(5):
                struct.pack_into("<HB", fixed, 109 + 13*i, 110, 0)
            self.assertEqual((out / "loc/quest/questData/questData_14000099.ext").read_bytes(), fixed)
            for invalid in (0, -1, 65536, True, 1.5):
                with self.subTest(size=invalid), self.assertRaises(ValueError):
                    build(1, fixed_size_percent=invalid)
            with self.assertRaises(ValueError):
                build(5)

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

    def dalamadur_sources(self):
        root = Path(__file__).resolve().parents[2] / "plugins/em090-dalamadur"
        dat = Path(os.environ.get("MH4U_DAT", root.parents[1] / "game_resources/mh4u"))
        if not (dat / "loc/data/quest01.arc").is_file():
            self.skipTest("requires MH4U quest01.arc")
        return root, dat, runpy.run_path(str(root / "quests.py"))["prepare_quests"]

    def test_dalamadur_only_includes_cartridge_quests(self):
        root = Path(__file__).resolve().parents[2] / "plugins/em090-dalamadur"
        rows = json.loads((root / "quest.json").read_bytes())["quests"]
        self.assertEqual([(q["quest_id"], q["source_quest"]) for q in rows],
                         [(14000001, 10709), (14000002, 10721), (14000007, 11030)])
        items = m4.material_ids((root / "materials.json").read_bytes())
        self.assertTrue(items.isdisjoint({40881, 41724}))
        self.assertTrue({40951, 41700} <= items)

    def test_dalamadur_rejects_non_cartridge_sources(self):
        root, dat, prepare = self.dalamadur_sources()
        config = json.loads((root / "quest.json").read_bytes())
        config["quests"][0]["source_quest"] = 60209
        with self.assertRaisesRegex(ValueError, "missing m60209"):
            prepare(config, dat)

    def test_dalamadur_encounters_preserve_roles_and_quest_lanes(self):
        root, dat, prepare = self.dalamadur_sources()
        roster = m4.actors(root / "port.toml")
        ids = m4.material_ids((root / "materials.json").read_bytes())
        config = prepare(json.loads((root / "quest.json").read_bytes()), dat)
        parties = (("body", "tail"), ("shah", "shah_tail"))

        def read(cfg, roles=parties):
            return m4.encounters(roster, cfg, roles, 60, ids)

        config["quests"].reverse()
        groups, manifest = read(config)
        expected = [([96, 97], [14000002, 14000001]), ([352, 353], [14000007])]
        self.assertEqual([([a.species for a in actors], [q.target for q in quests])
                          for actors, quests in groups], expected)
        rewards = json.loads((root / "rewards.json").read_bytes())["rewards"]
        self.assertCountEqual(
            [(row["species"], row["rank"]) for row in rewards],
            [(96, 2), (96, 4), (97, 2), (97, 4), (352, 4), (353, 4)],
        )
        rows = json.loads(manifest)
        self.assertEqual([row["quest_id"] for row in rows], [q["quest_id"] for q in config["quests"]])
        for row in rows:
            self.assertEqual(set(row), {"quest_id", "category", "star", "group", "icons", "required_map",
                                        "required_species", "unlock", "prowler"})
        (quest,) = groups[1][1]
        self.assertEqual((quest.break_slot, quest.hp_rank, quest.stat_ranks), (3, 65, (109, 79)))
        self.assertEqual(quest.payout, (3600, 35400, 4200, 2880, 290))
        self.assertEqual(quest.main_rewards[8:10], bytes([1, 8]))
        self.assertEqual(quest.second_rewards[8:10], bytes([1, 8]))
        self.assertEqual(len(quest.titles), 7)
        for title, goal, description, sub, client in quest.titles.values():
            self.assertTrue(all((title, goal, description, sub, client)))
            self.assertNotIn(r"\n", description)
        eternity, menace = groups[0][1]
        self.assertEqual([q.break_slot for q in groups[0][1]], [None, 1])
        self.assertEqual([q.second_rewards[8] for q in groups[0][1]], [1, 1])
        self.assertEqual(eternity.supplies.triggers, bytes(12))
        self.assertEqual(menace.supplies.triggers[6:8], b"\4\4")

        for roles in (parties[:1], parties + parties[:1], (("body", "shah_tail"), ("shah", "tail"))):
            with self.subTest(roles=roles), self.assertRaises(ValueError):
                read(config, roles)
        for change in (
            {"required_species": [353, 352]}, {"required_species": [96, 97, 352, 353]},
            {"required_species": [346, 347]},
            {"icons": [14024]}, {"quest_id": 14000001}, {"break_slot": True},
            {"titles": {"chS": ["title", "target", "description"]}}, {"payout": {"fee": 1}},
            {"break_slot": 7}, {"second_condition": 3},
            {"second_rewards": [{"item": 1, "quantity": 1, "weight": 99}]},
        ):
            with self.subTest(change=change), self.assertRaises(ValueError):
                read(dict(config, quests=[dict(config["quests"][0], **change), *config["quests"][1:]]))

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
        import tempfile
        import zlib
        import frontier_quest as mq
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

            out = mq.archive(src, tx)
            out_entries = [(n, k) for n, k, *_ in members(bytes(out))]
            self.assertEqual([n for n, _ in out_entries], [
                r"quest\boss\setEmMain\b_m60em090_00",
                r"quest\boss\setEmMain\b_m60em091_00",
                r"quest\questData_10701",
            ])


if __name__ == "__main__":
    unittest.main()
