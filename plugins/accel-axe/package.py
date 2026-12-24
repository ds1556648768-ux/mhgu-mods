"""Build the MHXR Accel Axe plugin, private archive and equipment overlay."""

import argparse
import json
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parent
TOOLS = ROOT.parents[1] / "tools"
sys.path.insert(0, str(TOOLS))
from frontier_package import build_forge, resource_root, stage_overlay


def package(mhxr: Path, romfs: Path) -> Path:
    manifest = ROOT / "equipment.json"
    catalog = json.loads(manifest.read_text(encoding="utf-8"))
    if catalog["weapon"] != 18 or catalog["archive"] != r"arc\xr\accel_axe":
        raise ValueError("Expected the w18 Accel Axe manifest")
    with tempfile.TemporaryDirectory() as tmp:
        stage = Path(tmp)
        subprocess.run([
            "cargo", "run", "--release", "--manifest-path", ROOT / "assets/Cargo.toml",
            "--", mhxr, romfs, stage,
        ], cwd=TOOLS, check=True)
        assets = ROOT / "target/assets"
        assets.mkdir(parents=True, exist_ok=True)
        for name in ("routes.bin", "routes.rs", "sounds.rs"):
            shutil.copy2(stage / name, assets)
        build_forge(ROOT)

        def populate(nx):
            for source, relative in (
                (ROOT / "accel_axe.nro", "plugins/accel_axe.nro"),
                (stage / "accel_axe.arc", "arc/xr/accel_axe.arc"),
                (stage / "icon.tex", "GUI/xr_accel_axe/icon.tex"),
                (manifest, "table/equipment/weapon/w18/accel_axe.json"),
            ):
                target = nx / relative
                target.parent.mkdir(parents=True, exist_ok=True)
                shutil.copy2(source, target)

        return stage_overlay(ROOT / "dist/accel-axe", populate) / "romfs/nativeNX"


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("mhxr", type=Path, nargs="?", help="Android client resource root or extracted MHXR files")
    parser.add_argument("romfs", type=Path, nargs="?", help="MHGU 1.4 RomFS root")
    args = parser.parse_args()
    try:
        mhxr = resource_root(args.mhxr, "MHXR_DAT")
        romfs = resource_root(args.romfs, "MHGU_ROMFS")
    except ValueError as error:
        parser.error(str(error))
    print(package(mhxr, romfs))
