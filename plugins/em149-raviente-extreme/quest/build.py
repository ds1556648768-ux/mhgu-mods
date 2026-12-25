"""T164. Build a native GU Hub quest in this private overlay only."""
import json
import os
from pathlib import Path
import struct
import sys

HERE = Path(__file__).resolve().parent
ROOT = Path(os.environ["WORKSHOP_ROOT"])
GU = Path(os.environ["GU_ROOT"])
CLIENT = GU / "MHGU-1.4-Test/Windows-MHGURecomp"
NATIVE = CLIENT / "data/romfs/nativeNX"
OUT = HERE / "romfs/nativeNX"
sys.path[:0] = [str(ROOT / "equipment_workshop"), str(HERE.parents[2] / "tools"),
                str(GU / "GitHub/dongshu-Frontier/tools/shared"), str(GU / "equipment_workshop")]
import tool_activity
from quest_core import Quest
import frontier_monster as fm
import frontier_quest as fq
from quest_requester import apply_requester
import gu_quest_player_cap as party
import gu_quest_monster_stats as stats

QID, MAP, AREA, SPECIES, ICON = 11055596, 73, 1, 149, 10149
TAG = "em149_00"
BOSS = f"b_m{MAP:02d}{TAG}"
ARC = f"loc/arc/quest/q{QID}.arc"
MANIFEST = "table/quest/raviente_extreme.json"
MATERIALS = "table/item/raviente_extreme.json"
SHIFT = (10700, 0, 9300)
SPAWN = tuple(v-d for v,d in zip((10805, 0, 9062), SHIFT))
ITEMS = {
    12460: (32460, "Raviente Blackhide", "大巖龍的深黑皮", "大岩龙的深黑皮"),
    12461: (32461, "Raviente Blackscale", "大巖龍的深黑鱗", "大岩龙的深黑鳞"),
    12462: (32462, "Raviente Blackblood", "大巖龍的深黑血", "大岩龙的深黑血"),
    12463: (32463, "Raviente Crystal", "大巖龍的輝結晶", "大岩龙的辉结晶"),
    12304: (32304, "Heavy Strike Orb", "重擊玉", "重击玉"),
    12305: (32305, "True Strike Orb", "真擊玉", "真击玉"),
    12306: (32306, "Heavenly Strike Orb", "天擊玉", "天击玉"),
}
TITLES = {
    "chS": ["极震！黑之绝岛主", "讨伐大岩龙猛狂期【极】", "四人小队，直赴绝岛！\r\n登上龙背，击碎结晶，\r\n在第五阶段讨伐大岩龙。"],
    "chT": ["極震！黑之絕島主", "討伐大巖龍猛狂期【極】", "四人小隊，直赴絕島！\r\n登上龍背，擊碎結晶，\r\n在第五階段討伐大巖龍。"],
    "eng": ["Lord of Solitude Island", "Slay Extreme Berserk Raviente", "Take a party of four to the island.\r\nClimb its back and break the crystals.\r\nSlay Raviente in the fifth phase."],
    "fre": ["Le maître de l’île", "Tuer le Raviente extrême", "Partez à quatre. Brisez les cristaux\r\nsur son dos et tuez le Raviente\r\nlors de la cinquième phase."],
    "ger": ["Der Herr der Insel", "Erlege den Extrem-Raviente", "Zerstört zu viert die Kristalle\r\nauf seinem Rücken und erlegt\r\nRaviente in der fünften Phase."],
    "ita": ["Il signore dell’isola", "Uccidi il Raviente estremo", "Partite in quattro. Distruggete\r\ni cristalli sul dorso e uccidete\r\nRaviente nella quinta fase."],
    "spa": ["El señor de la isla", "Abate al Raviente extremo", "Id en un grupo de cuatro. Romped\r\nlos cristales del lomo y abatid\r\na Raviente en la quinta fase."],
}


def sources():
    ref = None
    for ident in (55596, 55597, 55598, 55599, 55601):
        for period in "dn":
            for season in range(3):
                src = ROOT / f"text_inspection/quest_decoded/{ident}{period}{season}.bin"
                q = Quest(src.read_bytes())
                if ref is None:
                    ref = q
                assert q.fields == dict(ref.fields, id=ident)
                assert q.rewards == ref.rewards and q.general == ref.general
    assert len(ref.rewards) == 1 and ref.rewards[0]["table"] == 1
    return ref


def check_ids(ids):
    for folder in (CLIENT / "mods").glob("*/romfs/nativeNX"):
        own = folder == CLIENT/"mods/16-raviente-extreme/romfs/nativeNX"
        for file in (folder / "table/item").rglob("*.json"):
            if own and file == folder/MATERIALS:
                continue
            records = json.loads(file.read_bytes())
            if isinstance(records, dict):
                assert ids.isdisjoint(r["id"] for r in records.get("items", [])), file
        for file in (folder / "table/quest").rglob("*.json"):
            if own and file == folder/MANIFEST:
                continue
            assert str(QID) not in file.read_text("utf-8-sig"), file
        assert own or not (folder / ARC).exists(), folder


def link(data, slot):
    off = 12 + 20 * slot
    return data[off:off+16].split(b"\0", 1)[0].decode("ascii")


def patch(name, kind, unpack):
    if kind == fq.EXT:
        data = bytearray(unpack())
        assert party.selector(data)[0] == 4 and data[22:24] == bytes((50, 3))
    elif kind == fq.BOSS_SET and name.endswith(BOSS):
        data = bytearray(unpack())
        assert struct.unpack_from("<fII", data) == (1., 1, 0)
        struct.pack_into("<If", data, 12, AREA, 0.)
    elif kind == fq.LINK:
        # Sanctuary's fourth REM contains extra template tickets. Both that roll
        # and the inactive subquest must point at an empty lane.
        data = bytearray(unpack())
        assert link(data, 11) == "rem_530034" and link(data, 12) == link(data, 8)
        for slot in (11, 12):
            struct.pack_into("<16s", data, 12+20*slot, link(data, 10).encode("ascii"))
    else:
        return None
    return name, data


def verify(src):
    data = {(n,k):u() for n,k,_,_,u in fq.members((OUT / ARC).read_bytes())}
    (reg,) = json.loads((OUT / MANIFEST).read_bytes())
    assert reg["quest_id"] == QID and reg["required_map"] == MAP and reg["player_start_area"] == AREA
    assert reg["required_species"] == SPECIES and reg["icons"] == [ICON]
    ext, = [b for (_,k),b in data.items() if k == fq.EXT]
    qdl, = [b for (_,k),b in data.items() if k == fq.LINK]
    assert struct.unpack_from("<I", ext, 12)[0] == QID and (ext[16],ext[31]) == fq.OBJECTIVES["slay"]
    assert struct.unpack_from("<HH", ext, 32) == (SPECIES,1)
    assert struct.unpack_from("<H", ext, 100)[0] == SPECIES and not any(ext[113:165])
    assert ext[20] == MAP and ext[22:24] == bytes((50,3)) and party.selector(ext)[0] == 4
    assert struct.unpack_from("<3BxHB",ext,105) == (30,122,118,100,0)
    assert [struct.unpack_from("<I",ext,i)[0] for i in (49,57,61,77,81)] == [100,15000,0,1500,0]
    assert link(qdl,0) == BOSS and all(link(qdl,i) == "b_m00em000_00" for i in range(1,5))
    b = data[(rf"quest\boss\setEmMain\{BOSS}",fq.BOSS_SET)]
    assert struct.unpack_from("<I4f",b,12) == (1,0.,105.,0.,-238.)
    localized = set()
    for (n,k),raw in data.items():
        if k in (fq.EXT, fq.LINK, fq.MESSAGE):
            suffix = {fq.EXT:".ext",fq.LINK:".qdl",fq.MESSAGE:".gmd"}[k]
            assert (OUT / Path(*n.split("\\")).with_suffix(suffix)).read_bytes() == raw
        if k == fq.MESSAGE:
            lang = n.split("\\")[0]
            fields = fq.quest_messages(raw)[1]
            assert [fields[0],fields[4],fields[2]] == TITLES[lang]
            if lang in ("chS","chT"):
                assert fields[1] == "冻树"
            localized.add(lang)
    assert localized == set(TITLES)
    rem = {n.split("\\")[-1]:raw for (n,k),raw in data.items() if k == 0x5B3C302D}
    main = rem[link(qdl,8)]
    assert main[8:10] == bytes([1,13]) and len(rem) == 3
    assert all(rem[link(qdl,i)][9] == 0 for i in range(9,13))
    rewards = [struct.unpack_from("<HBB",main,24+4*i) for i in range(13)]
    assert rewards == [(ITEMS[item][0],qty,weight) for weight,item,qty in src.rewards[0]["items"]]
    assert sum(r[2] for r in rewards) == 100 and main[76:80] == b"\0\0\0\xff"
    assert fm.material_ids((OUT / MATERIALS).read_bytes()) == {r[0] for r in rewards}
    print(f"{QID}: {len(data)} ARC members, 7 GMD, 4 slots, 1 target, 13 REM rows, 7 items")


def build():
    src = sources()
    items = [dict(id=i,rarity=8,max_carry=99,icon_type=12,icon_color=2,
                  name=dict(eng=en,chT=cht,chS=chs),
                  description=dict(eng="A reward for slaying Raviente.",chT="討伐大巖龍的報酬。",chS="讨伐大岩龙的报酬。"))
             for i,en,cht,chs in ITEMS.values()]
    mt = json.dumps({"items":items}, ensure_ascii=False, indent=2).encode()
    ids = fm.material_ids(mt)
    check_ids(ids)
    rows = [dict(item=ITEMS[item][0],quantity=qty,weight=weight) for weight,item,qty in src.rewards[0]["items"]]
    cfg = dict(main_rewards=rows,quests=[dict(quest_id=QID,category="hub",star=14,prowler=False,
                group=[0,0,1],unlock=dict(kind="always"),required_species=SPECIES,
                required_map=MAP,player_start_area=AREA,icons=[ICON])])
    (q,),manifest = fm.quest_data(cfg,SPECIES,ICON,MAP,ids)
    nan, = [u() for n,k,_,_,u in fq.members((NATIVE/stats.NAN_PATH).read_bytes())
            if (n,k)==(stats.NAN_NAME,stats.NAN_TYPE)]
    base = struct.unpack_from("<i",(HERE.parent/"parts/em149_00_dttune.dtt").read_bytes(),56)[0]
    hp, = [i for i,r in enumerate(struct.iter_unpack("<8f",nan[16:])) if r[0] == 1.]
    assert stats.initial_hp(base,1.) == 20000 and src.fields["time_frames"] == 30*60*30
    pay = fq.Payout(src.fields["fee"],src.fields["reward"],0,src.general["rank_points"],0)
    tool_activity.progress(1)
    fq.build_arena_quests(NATIVE, OUT, [q._replace(hp_rank=hp,payout=pay)], SPECIES, TAG, MAP,
                          SPAWN, TITLES, fixed_size_percent=src.general["size"])
    raw = fq.archive(OUT / ARC,patch,omit=(r"quest\rem\rem_530034",))
    fq.emit(OUT, ARC, raw)
    for n,k,_,_,u in fq.members(raw):
        if k in (fq.EXT, fq.LINK):
            fq.emit(OUT, Path(*n.split("\\")).with_suffix(".ext" if k==fq.EXT else ".qdl"),u())
    apply_requester(OUT,QID)
    fq.emit(OUT, MANIFEST, manifest)
    fq.emit(OUT, MATERIALS, mt)
    tool_activity.progress(2)
    verify(src)
    tool_activity.progress(3)


if __name__ == "__main__":
    os.environ.setdefault("WORKSHOP_CALLER","Codex")
    with tool_activity.job("T164/quest/build.py","极蛇四人任务、结算与素材回读",total=3):
        build()
