"""Build Stygian Zinogre from the local MH4U and MHGU resources."""

import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent
sys.path.insert(0, str(ROOT.parents[1] / "tools"))
from mh4u_monster import package_monster

if __name__ == "__main__":
    # The three encounters supply their own hunt/capture text and use GU's m16 spawn.
    package_monster(ROOT, {}, map_id=16, spawn=None, client="Guild")
