"""Build the Varusaburosu overlay from local Vita and GU data."""

import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent
sys.path.insert(0, str(ROOT.parents[1] / "tools"))
from frontier_monster import package_monster

# GU 11422, Ingle Isle area 1.
MAP_ID = 19
SPAWN = (-1989.0, 193.0, 2579.0)

# The quest is available before its Hunter's Notes entry is unlocked.
TITLES = {
    "chS": (
        "炎角龙",
        "讨伐一头炎角龙",
        "炎角龙盯上了仙人掌的果实！\r\n"
        "收刀后靠近，按Ａ抱起果实。\r\n"
        "它会追着抱果实的人跑。\r\n"
        "再按Ａ滚出，或站定按Ｂ放下。\r\n"
        "当心尖刺，抱得越久越疼。\r\n"
        "拖到它失温，就能削弱它！",
    ),
    "chT": (
        "炎角龍",
        "討伐一頭炎角龍",
        "炎角龍盯上了仙人掌的果實！\r\n"
        "收刀後靠近，按Ａ抱起果實。\r\n"
        "牠會追著抱果實的人跑。\r\n"
        "再按Ａ滾出，或站定按Ｂ放下。\r\n"
        "當心尖刺，抱得越久越痛。\r\n"
        "拖到牠失溫，就能削弱牠！",
    ),
    "eng": (
        "Varusaburosu",
        "Slay a Varusaburosu",
        "Keep it from the cactus\r\n"
        "fruit! Sheathe and press A\r\n"
        "to pick it up. It'll chase\r\n"
        "whoever holds it. Press A\r\n"
        "to roll it or stand still\r\n"
        "and press B to set it down.\r\n"
        "Mind the thorns!",
    ),
    "fre": (
        "Varusaburosu",
        "Terrasser un Varusaburosu",
        "Il poursuit le porteur du\r\n"
        "fruit du cactus ! Rangez\r\n"
        "votre arme et appuyez sur A\r\n"
        "pour le prendre. Appuyez\r\n"
        "sur A pour le faire rouler\r\n"
        "ou sur B à l'arrêt pour le\r\n"
        "poser. Gare aux épines !",
    ),
    "ger": (
        "Varusaburosu",
        "Erlege einen Varusaburosu",
        "Er jagt den Träger der\r\n"
        "Kaktusfrucht! Steck die\r\n"
        "Waffe weg und drücke A,\r\n"
        "um die Frucht zu nehmen.\r\n"
        "Mit A rollst du sie weg,\r\n"
        "mit B legst du sie im Stand\r\n"
        "ab. Vorsicht, Stacheln!",
    ),
    "ita": (
        "Varusaburosu",
        "Uccidi un Varusaburosu",
        "Insegue chi ha il frutto\r\n"
        "del cactus! Riponi l'arma\r\n"
        "e premi A per raccoglierlo.\r\n"
        "Premi A per farlo rotolare\r\n"
        "o fermati e premi B per\r\n"
        "posarlo. Occhio alle spine!",
    ),
    "spa": (
        "Varusaburosu",
        "Abate a un Varusaburosu",
        "¡Persigue a quien lleva el\r\n"
        "fruto del cactus! Envaina\r\n"
        "y pulsa A para recogerlo.\r\n"
        "Pulsa A para hacerlo rodar\r\n"
        "o párate y pulsa B para\r\n"
        "dejarlo. ¡Ojo con las púas!",
    ),
}


if __name__ == "__main__":
    package_monster(ROOT, TITLES, map_id=MAP_ID, spawn=SPAWN)
