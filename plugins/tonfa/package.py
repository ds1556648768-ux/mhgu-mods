"""Build the Tonfa standalone weapon plugin and asset package."""

import argparse
import json
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parent
sys.path.insert(0, str(ROOT.parents[1] / "tools"))
from frontier_package import CONVERTER, build_forge, stage_overlay


def package(dat, romfs, wh989=None):
    source = wh989 if wh989 is not None else ROOT / "models/wh989.bin"
    if not source.is_file():
        raise FileNotFoundError(f"Missing Tonfa 10059 model: {source}. Pass --wh989 PATH.")
    assets = ROOT / "target/assets"
    assets.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as temp:
        stage = Path(temp)
        subprocess.run(
            [
                "cargo",
                "run",
                "--release",
                "--manifest-path",
                CONVERTER / "Cargo.toml",
                "--",
                "tonfa",
                dat,
                "--wh989",
                source,
                "--material-template",
                romfs / "nativeNX/arc/enemy/em030_00.arc",
                "--gu-weapon",
                romfs / "nativeNX/arc/player/quest/w00.arc",
                "-o",
                stage,
            ],
            check=True,
        )
        for table in ("tonfa.ftfa", "frontier_tf_sound.flse", "dragon.bin"):
            shutil.copy2(stage / table, assets)
        for table in ("routes.bin", "motion_fx.bin", "trail_spans.bin", "pierce_offsets.bin",
                      "4011.bank", "4012.bank"):
            shutil.copy2(stage / "effects" / table, assets)
        build_forge(ROOT)

        def populate(nx):
            for source, dest in [
                (stage / "tonfa.arc", "arc/frontier"),
                (stage / "icon.tex", "GUI/frontier_tonfa"),
                (ROOT / "tonfa.nro", "plugins"),
            ]:
                (nx / dest).mkdir(parents=True, exist_ok=True)
                shutil.copy2(source, nx / dest)
            equip = nx / "table/equipment/weapon/w17"
            equip.mkdir(parents=True, exist_ok=True)
            manifest_path = ROOT / "equipment.json"
            json.loads(manifest_path.read_text(encoding="utf-8"))
            shutil.copy2(manifest_path, equip / "tonfa.json")

        return stage_overlay(ROOT / "dist/tonfa", populate) / "romfs/nativeNX"


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("dat", type=Path)
    parser.add_argument("romfs", type=Path)
    parser.add_argument("--wh989", type=Path, help="Tonfa 10059 model (default: bundled models/wh989.bin)")
    args = parser.parse_args()
    print(package(args.dat.resolve(), args.romfs.resolve(), args.wh989))
