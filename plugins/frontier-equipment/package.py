"""Build Frontier equipment for native GU weapon classes as a RomFS overlay."""

import argparse
import json
from pathlib import Path
import shutil
import subprocess
import sys

ROOT = Path(__file__).resolve().parent
sys.path.insert(0, str(ROOT.parents[1] / "tools"))
from frontier_package import CONVERTER, build_forge, stage_overlay
from weapon_ids import check_weapons, weapon_sources


# Vita melee table rows and grip-relative reach scales. Repeated models and
# effect groups are shared. The three game manifests own all runtime triggers.
SOURCES = (
    "3530:0.94", "3531:0.94", "3532:0.94", "3533:0.94", "6694:0.94", "7896:0.94",
    "8220:0.94", "11670:0.94", "13485:0.94", "16362:0.71",
    "13366:0.61:0.78", "13367:0.61:0.78", "17214:0.61:0.78",
    "15081:0.61", "15082:0.61", "16890:0.61",
)


def package(dat, romfs):
    manifests = [ROOT / f"weapon/w{kind:02}.json" for kind in (0, 1, 11)]
    check_weapons([(ROOT.name, path) for path in manifests], sources=weapon_sources())
    build_forge(ROOT)

    def populate(nx):
        for path in manifests:
            table = json.loads(path.read_bytes())
            if path.stem != f'w{table["weapon"]:02}' or not table["equipments"]:
                raise ValueError(f"Invalid weapon class or empty equipment list in {path}")
            folder = nx / "table/equipment/weapon" / path.stem
            folder.mkdir(parents=True)
            shutil.copy2(path, folder / "frontier_relics.json")
        (nx / "plugins").mkdir()
        shutil.copy2(ROOT / "frontier_equipment.nro", nx / "plugins")
        arc = nx / "arc/frontier/relics.arc"
        arc.parent.mkdir(parents=True)
        subprocess.run([
            "cargo", "run", "--release", "--manifest-path", CONVERTER / "Cargo.toml", "--",
            "equipment", dat, "--romfs", romfs, "--bank", "relics", "-o", arc, *SOURCES,
        ], cwd=ROOT.parents[1], check=True)

    return stage_overlay(ROOT / "dist" / ROOT.name, populate) / "romfs/nativeNX"


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("dat", type=Path)
    parser.add_argument("romfs", type=Path)
    args = parser.parse_args()
    print(package(args.dat.resolve(), args.romfs.resolve()))
