"""Convert Howling Zinogre, build its species plugin, and package the Hub encounter."""

import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent
sys.path.insert(0, str(ROOT.parents[1] / "tools"))
from frontier_monster import package_monster

TITLES = {
    "chS": ("极吼雷狼龙", "讨伐一头极吼雷狼龙"),
    "chT": ("極吼雷狼龍", "討伐一頭極吼雷狼龍"),
    "eng": ("Howling Zinogre", "Slay a Howling Zinogre"),
    "fre": ("Zinogre hurlant", "Terrasser un Zinogre hurlant"),
    "ger": ("Heulender Zinogre", "Erlege einen Heulenden Zinogre"),
    "ita": ("Zinogre ululante", "Uccidi uno Zinogre ululante"),
    "spa": ("Zinogre aullador", "Abate a un Zinogre aullador"),
}


if __name__ == "__main__":
    package_monster(ROOT, TITLES, map_id=70, spawn=(0.0, 0.0, -800.0))
