"""Build the shared MHGU 1.4 SDK runtime overlay."""

from pathlib import Path
import shutil
import sys

ROOT = Path(__file__).resolve().parent
sys.path.insert(0, str(ROOT.parents[1] / "tools"))
from frontier_package import build_forge, stage_overlay


def package():
    build_forge(ROOT)
    overlay = ROOT / "dist/mhgu-sdk"

    def populate(nx):
        shutil.copytree(ROOT / "config", nx / "config")
        plugins = nx / "plugins"
        plugins.mkdir(parents=True, exist_ok=True)
        shutil.copy2(ROOT / "mhgu_sdk_runtime.nro", plugins / "mhgu-sdk.nro")

    return stage_overlay(overlay, populate) / "romfs/nativeNX/plugins/mhgu-sdk.nro"


if __name__ == "__main__":
    print(package())
