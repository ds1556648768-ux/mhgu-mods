"""Check optional content selection without game data."""

from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import package_release as release


class ReleaseSelection(unittest.TestCase):
    def setUp(self):
        root = Path(self.enterContext(tempfile.TemporaryDirectory()))
        self.enterContext(patch.multiple(release, PLUGINS=root / "plugins", RELEASE_DIR=root / "mods"))
        self.overlay(release.SDK)
        for name in release.WEAPONS:
            self.overlay(f"{name}-extreme")

    def overlay(self, name):
        crate = "mhgu-sdk-runtime" if name == release.SDK else name
        native = release.PLUGINS / crate / "dist" / name / "romfs/nativeNX"
        (native / "plugins").mkdir(parents=True)
        nro = name if name == release.SDK else name.replace("-", "_")
        (native / "plugins" / f"{nro}.nro").touch()
        return native

    def howling_overlay(self):
        monster = self.overlay(release.HOWLING_ZINOGRE)
        manifest = monster / "table/quest/howling_zinogre.json"
        manifest.parent.mkdir(parents=True)
        manifest.write_text('[{"quest_id":11000001,"required_map":70}]')
        return monster

    def test_native_equipment_and_magnet_spike_are_independent(self):
        sources = Path(__file__).resolve().parents[2] / "plugins"
        native = Path("romfs/nativeNX")
        data = release.FRONTIER_EQUIPMENT
        overlay = self.overlay(data)
        arc = overlay / "arc/frontier/relics.arc"
        arc.parent.mkdir(parents=True)
        arc.touch()
        for kind in ("w00", "w01", "w11"):
            manifest = overlay / "table/equipment/weapon" / kind / "frontier_relics.json"
            manifest.parent.mkdir(parents=True)
            manifest.write_bytes((sources / data / f"weapon/{kind}.json").read_bytes())

        # Native weapon effects must also work without any Magnet Spike build.
        release.package(include_frontier_equipment=True)
        spike = self.overlay(release.MAGNET_SPIKE)
        for path in ("arc/frontier/magnet_spike.arc", "GUI/frontier_magnet_spike/icon.tex"):
            (spike / path).parent.mkdir(parents=True)
            (spike / path).touch()
        weapon = spike / "table/equipment/weapon/w16/magnet_spike.json"
        weapon.parent.mkdir(parents=True)
        weapon.write_bytes((sources / release.MAGNET_SPIKE / "equipment.json").read_bytes())

        for equipment, magnet in ((True, True), (True, False), (False, True), (False, False)):
            with self.subTest(equipment=equipment, magnet=magnet):
                output = release.package(include_frontier_equipment=equipment, include_magnet_spike=magnet)
                nx = output / release.WEAPONS_FOLDER / native
                for root, selected in ((overlay, equipment), (spike, magnet)):
                    for file in root.rglob("*"):
                        if file.is_file():
                            self.assertEqual((nx / file.relative_to(root)).is_file(), selected, file)
        nro = overlay / "plugins/frontier_equipment.nro"
        nro.unlink()
        with self.assertRaisesRegex(ValueError, "frontier_equipment.nro"):
            release.package(include_frontier_equipment=True)
        nro.touch()

        (overlay / "table/equipment/weapon/w11/frontier_relics.json").unlink()
        with self.assertRaisesRegex(ValueError, "w11/frontier_relics.json"):
            release.package(include_frontier_equipment=True)

    def test_tarnished_uses_its_own_optional_folder(self):
        overlay = self.overlay(release.TARNISHED)
        for path in ("arc/er/tarnished.arc", "GUI/er_tarnished/icon.tex"):
            (overlay / path).parent.mkdir(parents=True)
            (overlay / path).touch()
        manifest = overlay / "table/equipment/weapon/w100/tarnished.json"
        manifest.parent.mkdir(parents=True)
        manifest.write_bytes((release.REPO / "plugins/tarnished/equipment.json").read_bytes())
        built = release.package(include_tarnished=True)
        target = built / release.ER_WEAPONS_FOLDER / "romfs/nativeNX"
        self.assertEqual((target / manifest.relative_to(overlay)).read_bytes(), manifest.read_bytes())
        self.assertEqual(len([p for p in target.rglob("*") if p.is_file()]), 4)
        self.assertFalse((built / release.XR_WEAPONS_FOLDER).exists())
        self.assertFalse((release.package() / release.ER_WEAPONS_FOLDER).exists())

    def test_howling_keeps_quest_dependency_without_a_map_build(self):
        monster = self.howling_overlay()
        output = release.package(include_howling_zinogre=True)
        manifest = Path("table/quest/howling_zinogre.json")
        packed = output / release.MONSTERS_FOLDER / "romfs/nativeNX" / manifest
        self.assertEqual(packed.read_bytes(), (monster / manifest).read_bytes())
        self.assertFalse((output / release.MAPS_FOLDER).exists())
        with self.assertRaisesRegex(ValueError, "Build frontier-maps"):
            release.package(include_howling_zinogre=True, include_frontier_maps=True)

    def test_rejects_legacy_bundled_map(self):
        stage = self.howling_overlay() / "loc/arc/stage/map_com/m70.arc"
        stage.parent.mkdir(parents=True)
        stage.touch()
        with self.assertRaisesRegex(ValueError, "bundled map"):
            release.package(include_howling_zinogre=True)

    def test_independent_monster_and_map_packages(self):
        self.howling_overlay()
        stage = self.overlay(release.FRONTIER_MAPS) / "loc/arc/stage/map_com/m70.arc"
        stage.parent.mkdir(parents=True)
        stage.touch()
        for howling, frontier_maps in ((True, True), (True, False), (False, True), (False, False)):
            with self.subTest(howling=howling, maps=frontier_maps):
                output = release.package(
                    include_howling_zinogre=howling, include_frontier_maps=frontier_maps,
                )
                self.assertEqual((output / release.MONSTERS_FOLDER).is_dir(), howling)
                self.assertEqual((output / release.MAPS_FOLDER).is_dir(), frontier_maps)

    def test_voljang_overlay_and_material_uniqueness(self):
        monster = self.overlay(release.VOLJANG)
        quest = monster / "table/quest/voljang.json"
        quest.parent.mkdir(parents=True)
        quest.write_text('[{"quest_id":11000010,"required_species":111}]')
        materials = '{"items":[{"id":33346},{"id":31714}]}\n'
        (release.PLUGINS / release.VOLJANG / "materials.json").write_text(materials)
        item = monster / "table/item/voljang.json"
        item.parent.mkdir(parents=True)
        item.write_text(materials)
        output = release.package(include_voljang=True)
        monsters = output / release.MONSTERS_FOLDER / "romfs/nativeNX"
        self.assertEqual((monsters / "table/quest/voljang.json").read_bytes(), quest.read_bytes())
        self.assertEqual((monsters / "table/item/voljang.json").read_bytes(), item.read_bytes())
        self.assertFalse((output / release.MAPS_FOLDER).exists())

        # Conflicting material IDs across co-packaged monsters must fail cleanly.
        dora = self.overlay(release.SUPREMACY_DORAGYUROSU)
        dora_quest = dora / "table/quest/supremacy_doragyurosu.json"
        dora_quest.parent.mkdir(parents=True)
        dora_quest.write_text('[{"quest_id":11000008,"required_species":2414}]')
        (release.PLUGINS / release.SUPREMACY_DORAGYUROSU / "materials.json").write_text(materials)
        dora_item = dora / "table/item/supremacy_doragyurosu.json"
        dora_item.parent.mkdir(parents=True)
        dora_item.write_text(materials)
        with self.assertRaisesRegex(ValueError, "Conflicting monster material ID"):
            release.package(include_supremacy_doragyurosu=True, include_voljang=True)

    def test_varusaburosu_is_optional_and_uses_the_native_arena(self):
        self.howling_overlay()
        monster = self.overlay(release.VARUSABUROSU)
        manifest = "table/quest/varusaburosu.json"
        (monster / manifest).parent.mkdir(parents=True)
        (monster / manifest).write_text('[{"quest_id":11000013,"required_species":2823}]')
        materials = (Path(__file__).resolve().parents[2] / "plugins" / release.VARUSABUROSU / "materials.json").read_bytes()
        (release.PLUGINS / release.VARUSABUROSU / "materials.json").write_bytes(materials)
        item = monster / "table/item/varusaburosu.json"
        item.parent.mkdir(parents=True)
        item.write_bytes(materials)
        for enabled, howling in ((True, False), (True, True), (False, True)):
            with self.subTest(enabled=enabled, howling=howling):
                output = release.package(include_varusaburosu=enabled, include_howling_zinogre=howling)
                packed = output / release.MONSTERS_FOLDER / "romfs/nativeNX"
                self.assertEqual((packed / "plugins/em007_11_varusaburosu.nro").exists(), enabled)
                self.assertEqual((packed / manifest).exists(), enabled)
                self.assertEqual((packed / item.relative_to(monster)).exists(), enabled)
                self.assertEqual((packed / "table/quest/howling_zinogre.json").exists(), howling)
                self.assertFalse((output / release.MAPS_FOLDER).exists())

    def test_stygian_uses_only_the_mh4u_monster_folder(self):
        self.howling_overlay()
        stygian = self.overlay(release.STYGIAN_ZINOGRE)
        quest = stygian / "table/quest/stygian_zinogre.json"
        quest.parent.mkdir(parents=True)
        quest.write_text('[{"quest_id":14000004,"required_species":313}]')
        output = release.package(include_howling_zinogre=True, include_stygian_zinogre=True)
        native = Path("romfs/nativeNX")
        four = output / release.MH4U_MONSTERS_FOLDER / native
        frontier = output / release.MONSTERS_FOLDER / native
        self.assertTrue((four / "plugins/em057_01_stygian_zinogre.nro").exists())
        self.assertTrue((frontier / "plugins/em057_11_howling_zinogre.nro").exists())
        self.assertEqual((four / quest.relative_to(stygian)).read_bytes(), quest.read_bytes())
        self.assertFalse((frontier / quest.relative_to(stygian)).exists())
        self.assertFalse((output / release.MH4U_MAPS_FOLDER).exists())

    def test_dalamadur_and_mh4u_maps_independent_folders(self):
        monster = self.overlay(release.DALAMADUR)
        quest = monster / "table/quest/dalamadur.json"
        quest.parent.mkdir(parents=True)
        quest.write_text('[{"quest_id":14000001,"required_species":[96,97],"required_map":60}]')
        materials = '{"items":[{"id":40677},{"id":41376}]}\n'
        (release.PLUGINS / release.DALAMADUR / "materials.json").write_text(materials)
        item = monster / "table/item/dalamadur.json"
        item.parent.mkdir(parents=True)
        item.write_text(materials)
        rewards = '{"rewards":[{"species":96,"rank":2,"groups":[]}]}\n'
        (release.PLUGINS / release.DALAMADUR / "rewards.json").write_text(rewards)
        rew = monster / "table/monster_reward/dalamadur.json"
        rew.parent.mkdir(parents=True)
        rew.write_text(rewards)

        stage = self.overlay(release.MH4U_MAPS) / "loc/arc/stage/map_com/m60.arc"
        stage.parent.mkdir(parents=True)
        stage.touch()

        for dala, maps in ((True, True), (True, False), (False, True), (False, False)):
            with self.subTest(dalamadur=dala, mh4u_maps=maps):
                output = release.package(include_dalamadur=dala, include_mh4u_maps=maps)
                self.assertEqual((output / release.MH4U_MONSTERS_FOLDER).is_dir(), dala)
                self.assertEqual((output / release.MH4U_MAPS_FOLDER).is_dir(), maps)
                self.assertFalse((output / release.MONSTERS_FOLDER).exists())
                self.assertFalse((output / release.MAPS_FOLDER).exists())


if __name__ == "__main__":
    unittest.main()
