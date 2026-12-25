"""Build the Tarnished weapon, action bank and equipment overlay."""

import argparse
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parent
TOOLS = ROOT.parents[1] / "tools"
sys.path.insert(0, str(TOOLS))
from frontier_package import build_forge, resource_root, stage_overlay


def package(dat: Path, romfs: Path) -> Path:
    with tempfile.TemporaryDirectory() as tmp:
        stage = Path(tmp)
        subprocess.run([
            "cargo", "run", "--release", "--locked", "--manifest-path", ROOT / "assets/Cargo.toml",
            "--", dat, romfs, stage,
        ], cwd=TOOLS, check=True)
        assets = ROOT / "target/assets"
        assets.mkdir(parents=True, exist_ok=True)
        for name in (
            "starscourge.rs",
            "starscourge_routes.bin",
            "ruins.rs",
            "ruins_routes.bin",
        ):
            shutil.copy2(stage / name, assets)
        build_forge(ROOT)

        def populate(nx):
            for src, relative in (
                (ROOT / "tarnished.nro", "plugins/tarnished.nro"),
                (stage / "tarnished.arc", "arc/er/tarnished.arc"),
                (stage / "icon.tex", "GUI/er_tarnished/icon.tex"),
                (ROOT / "equipment.json", "table/equipment/weapon/w100/tarnished.json"),
            ):
                destination = nx / relative
                destination.parent.mkdir(parents=True, exist_ok=True)
                shutil.copy2(src, destination)

        return stage_overlay(ROOT / "dist/tarnished", populate) / "romfs/nativeNX"


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("dat", type=Path, nargs="?", help="Elden Ring resource root (ELDENRING_DAT)")
    parser.add_argument("romfs", type=Path, nargs="?", help="MHGU 1.4 RomFS root (MHGU_ROMFS)")
    args = parser.parse_args()
    try:
        dat = resource_root(args.dat, "ELDENRING_DAT")
        romfs = resource_root(args.romfs, "MHGU_ROMFS")
    except ValueError as error:
        parser.error(str(error))
    print(package(dat, romfs))
