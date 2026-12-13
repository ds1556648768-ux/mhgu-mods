"""Build the optional MHGU utilities overlay."""

from pathlib import Path
import shutil
import sys

ROOT = Path(__file__).resolve().parent
sys.path.insert(0, str(ROOT.parents[1] / "tools"))
from frontier_package import build_forge, stage_overlay


def package():
    def populate(nx):
        plugins = nx / "plugins"
        plugins.mkdir()
        shutil.copy2(ROOT / "mhgu_utilities.nro", plugins / "mhgu-utilities.nro")

    build_forge(ROOT)
    return stage_overlay(ROOT / "dist/mhgu-utilities", populate)


if __name__ == "__main__":
    print(package())
