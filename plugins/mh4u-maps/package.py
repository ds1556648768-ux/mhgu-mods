"""Convert MH4U maps and package them with their shared Forge NRO."""

import argparse
import os
import shutil
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent
REPO = ROOT.parents[1]
sys.path.insert(0, str(REPO / "tools"))
from frontier_package import build_forge, stage_overlay


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("romfs", type=Path)
    parser.add_argument("--dat", type=Path, default=os.environ.get("MH4U_DAT"))
    args = parser.parse_args()
    if not args.dat:
        parser.error("supply --dat or MH4U_DAT")

    def build(native):
        subprocess.run(
            [
                "cargo",
                "run",
                "--quiet",
                "--release",
                "--manifest-path",
                str(REPO / "tools/mh4u-stage-port/Cargo.toml"),
                "--",
                "--dat",
                str(args.dat.resolve()),
                "--romfs",
                str(args.romfs.resolve()),
                "--output",
                str(native),
                "--map-id",
                "60",
            ],
            cwd=REPO,
            check=True,
        )
        build_forge(ROOT)
        plugins = native / "plugins"
        plugins.mkdir()
        shutil.copy2(ROOT / f"{ROOT.name.replace('-', '_')}.nro", plugins)

    print(stage_overlay(ROOT / "dist" / ROOT.name, build))


if __name__ == "__main__":
    main()
