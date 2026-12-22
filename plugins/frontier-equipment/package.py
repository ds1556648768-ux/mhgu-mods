"""Build Frontier equipment for native GU weapon classes as a RomFS overlay."""

import argparse
import json
from pathlib import Path
import shutil
import subprocess
import sys

ROOT = Path(__file__).resolve().parent
sys.path.insert(0, str(ROOT.parents[1] / "tools"))
from frontier_package import CONVERTER, stage_overlay
from weapon_ids import check_weapons


def package(dat, romfs):
    manifests = [ROOT / f"weapon/w{kind:02}.json" for kind in (0, 1, 11)]
    check_weapons((ROOT.name, path) for path in manifests)

    def populate(nx):
        for path in manifests:
            table = json.loads(path.read_bytes())
            if path.stem != f'w{table["weapon"]:02}' or not table["equipments"]:
                raise ValueError(f"Invalid weapon class or empty equipment list in {path}")
            folder = nx / "table/equipment/weapon" / path.stem
            folder.mkdir(parents=True)
            shutil.copy2(path, folder / "frontier_relics.json")
        arc = nx / "arc/frontier/relics.arc"
        arc.parent.mkdir(parents=True)
        subprocess.run([
            "cargo", "run", "--release", "--manifest-path", CONVERTER / "Cargo.toml", "--",
            "relics", dat, "--material-template", romfs / "nativeNX/arc/enemy/em030_00.arc",
            "-o", arc,
        ], check=True)

    return stage_overlay(ROOT / "dist" / ROOT.name, populate) / "romfs/nativeNX"


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("dat", type=Path)
    parser.add_argument("romfs", type=Path)
    args = parser.parse_args()
    print(package(args.dat.resolve(), args.romfs.resolve()))
