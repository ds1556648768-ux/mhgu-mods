"""Build the Voljang overlay from local Vita and GU data."""

import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent
sys.path.insert(0, str(ROOT.parents[1] / "tools"))
from frontier_monster import package_monster

TITLES = {
    "chS": ("红莲狮子", "讨伐一头红莲狮子"),
    "chT": ("紅蓮獅子", "討伐一頭紅蓮獅子"),
    "eng": ("Voljang", "Slay a Voljang"),
    "fre": ("Voljang", "Terrasser un Voljang"),
    "ger": ("Voljang", "Erlege einen Voljang"),
    "ita": ("Voljang", "Uccidi un Voljang"),
    "spa": ("Voljang", "Abate a un Voljang"),
}


if __name__ == "__main__":
    package_monster(ROOT, TITLES)
