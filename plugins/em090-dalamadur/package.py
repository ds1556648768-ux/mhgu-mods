"""Build Dalamadur and Shah Dalamadur from MH4U and MHGU data."""

import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent
sys.path.insert(0, str(ROOT.parents[1] / "tools"))
from mh4u_monster import package_monster
from quests import prepare_quests

TITLES = {
    "chS": ("蛇王龙", "讨伐一头蛇王龙"),
    "chT": ("蛇王龍", "討伐一頭蛇王龍"),
    "eng": ("Dalamadur", "Slay a Dalamadur"),
    "fre": ("Dalamadur", "Terrasser un Dalamadur"),
    "ger": ("Dalamadur", "Erlege einen Dalamadur"),
    "ita": ("Dalamadur", "Uccidi un Dalamadur"),
    "spa": ("Dalamadur", "Abate a un Dalamadur"),
}


if __name__ == "__main__":
    # MH4U m10709/m10721/m11030 fix both halves at 100% against the same stage coordinates.
    package_monster(
        ROOT, TITLES, map_id=60, spawn=(0.0, 0.0, 0.0), client="公会会长",
        prepare_quests=prepare_quests,
        fixed_size_percent=100, parties=(("body", "tail"), ("shah", "shah_tail")),
    )
