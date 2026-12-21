"""Read the actual QDL, SUPP, REM and seven GMDs for each Speartip Crag encounter."""

import struct

from frontier_quest import MESSAGE, SUPPLY, quest_messages
from gu_replay import QUEST

# EXT attack/HP tables, subquest actor/flag, fee/main/sub Z and main/sub HRP.
QUESTS = {
    14000001: ((37, 72, 76), (96, 1), (2200, 21000, 2100, 1800, 120)),
    14000002: ((43, 102, 77), (0, 0), (2600, 25200, 0, 2250, 0)),
    14000007: ((65, 109, 79), (352, 3), (3600, 35400, 4200, 2880, 290)),
}
A_HR = [(40677, 1, 27), (40678, 1, 21), (40681, 1, 12), (40685, 1, 30), (442, 1, 8), (40686, 1, 2)]
A_SHAH = [
    (41377, 1, 27),
    (41383, 1, 22),
    (41378, 1, 14),
    (40685, 1, 15),
    (40685, 2, 8),
    (442, 2, 8),
    (40686, 1, 4),
    (41376, 1, 2),
]
B_ROM = {
    1: [
        (1776, 1, 1),
        (418, 1, 12),
        (442, 1, 10),
        (349, 1, 15),
        (350, 1, 10),
        (354, 2, 6),
        (355, 1, 18),
        (342, 1, 10),
        (357, 1, 10),
        (358, 1, 8),
    ],
    2: [
        (1777, 1, 1),
        (418, 2, 8),
        (442, 2, 6),
        (332, 1, 9),
        (349, 2, 10),
        (350, 1, 15),
        (355, 1, 15),
        (355, 2, 4),
        (342, 1, 14),
        (357, 1, 10),
        (358, 1, 8),
    ],
    7: [
        (1782, 1, 3),
        (419, 1, 20),
        (442, 1, 15),
        (350, 2, 12),
        (351, 1, 15),
        (355, 1, 10),
        (356, 1, 15),
        (344, 1, 10),
    ],
}


def verify_draw(g, lane, raw):
    """GU chooses the slot count. Enumerate every weighted remainder at minimum count."""

    def buffered(stream, src, *_):
        g.cpu.mem_write(stream, struct.pack("<5I", 0x1787AD8, 0, src, 0, len(raw)))
        return stream

    saved = g.get(QUEST + 172)
    stubs = {
        0x8260D4: buffered,
        0x826130: lambda *_: 0,
        0x37C384: g.alloc,
        0x275A30: lambda *_: owner,  # no food or reward skills
        0x26FE10: lambda *_: 0,
        0xE0DA0: lambda *_: 0,
        0x3F8344: lambda *_: next(random),
    }
    for addr, fn in stubs.items():
        assert addr not in g.traps, hex(addr)
        g.stub(addr, fn)
    try:
        src, res, table = g.alloc(len(raw)), g.alloc(112), g.alloc(64)
        g.cpu.mem_write(src, raw)
        assert g.run(0x39C8F4, res, src) == 1
        g.put(QUEST + 172, table)
        g.put(table + 36 + 4 * lane, res)
        owner, output, entries = g.alloc(32), g.alloc(4), g.alloc(32)
        g.put(output, entries)
        rows = list(struct.iter_unpack("<HBB", raw[24 : 24 + 4 * raw[9]]))
        outcomes = [(item, qty) for item, qty, weight in rows for _ in range(weight)]
        minimum, maximum = {0: (4, 8), 1: (2, 8), 4: (1, 4)}[lane]
        fixed = lane != 4 and raw[8] == 1
        for roll, row in enumerate(outcomes):
            for count in range(minimum, maximum + 1) if roll == len(outcomes) - 1 else (minimum,):
                # Like 4U AAD870, 382C18 always draws the first subquest
                # slot, even when it points at a guaranteed main table.
                random = iter(
                    [21] * (count - minimum) + [22] * (count < maximum) + [roll] * (count - int(fixed))
                )
                if lane == 4:
                    g.run(0x382C18, owner, output, maximum)
                else:
                    g.run(0x381D30, owner, lane, output, maximum)
                assert next(random, None) is None
                actual = list(struct.iter_unpack("<HH", g.cpu.mem_read(entries, 4 * maximum)))
                expected = [outcomes[0] if fixed else row] + [row] * (count - 1)
                assert actual == expected + [(0, 0)] * (maximum - count), (lane, count, roll, actual)
        return rows
    finally:
        g.put(QUEST + 172, saved)
        for addr in stubs:
            g.cpu.hook_del(g.traps.pop(addr))


def verify_quest(g, qid, arc, ext, qdl):
    i = qid % 100
    ranks, sub, pay = QUESTS[qid]
    for offset in (100, 113):
        assert tuple(ext[offset + 5 : offset + 8]) == ranks
    assert ext[22] == 50 and ext[41] == (8 if sub[0] else 0)
    assert struct.unpack_from("<HH", ext, 42) == sub
    assert tuple(struct.unpack_from("<I", ext, o)[0] for o in (49, 57, 61, 77, 81)) == pay
    assert struct.unpack_from("<I", ext, 73)[0] == pay[2] // 10
    links = [qdl[12 + 20 * j : 28 + 20 * j].split(b"\0")[0].decode() for j in range(14)]
    assert links[8:11] == [f"rem_{n}{i:05}" for n in (7, 8, 9)]
    assert links[11] == links[10] and links[12] == links[8]
    rewards, messages = {}, {}
    for name, kind, *_, unpack in arc:
        leaf = name.split("\\")[-1]
        if leaf in links[8:13]:
            raw = unpack()
            idx = links.index(leaf)
            assert raw[8] == (0 if idx == 10 else 1)
            if idx in (8, 9):
                rewards[idx] = verify_draw(g, idx - 8, raw)
                if idx == 8 and sub[0]:
                    assert verify_draw(g, 4, raw) == rewards[8]
            else:
                rewards[idx] = list(struct.iter_unpack("<HBB", raw[24 : 24 + 4 * raw[9]]))
        if kind == MESSAGE:
            lang = name.split("\\")[0]
            fields = quest_messages(unpack())[1]
            assert all(fields[j] for j in (0, 1, 2, 4, 6)) and r"\n" not in fields[2]
            messages[lang] = fields
    assert not rewards[10] and set(messages) == {"chS", "chT", "eng", "fre", "ger", "ita", "spa"}
    assert (
        messages["chS"][6]
        == {
            1: "破坏蛇王龙的头部",
            2: "无",
            7: "破坏蛇帝龙的背部",
        }[i]
    )
    assert rewards[9] == B_ROM[i]
    if i == 1:
        assert rewards[8] == A_HR
    elif i == 2:
        assert rewards[8] == [
            (40677, 1, 20),
            (40678, 1, 18),
            (40681, 1, 14),
            (40685, 1, 16),
            (40685, 2, 8),
            (40683, 1, 8),
            (40682, 1, 8),
            (40679, 1, 4),
            (40686, 1, 4),
        ]
    elif i == 7:
        assert rewards[8] == A_SHAH and messages["eng"][0] == "Advanced: Eternal Emperor"
    (box,) = [unpack() for name, kind, *_, unpack in arc if kind == SUPPLY and name.endswith(links[13])]
    assert box[:8] == struct.pack("<fI", 1.0, 1)
    initial = [(1716, 3, 0) if i in (1, 2) else (1717, 2, 0)] * 4
    initial += [(1718, 2, 0)] * 4 + [(1720, 2, 0)] * 2
    initial += [(101, 40, 0), (104, 30, 0), (208, 20, 0), (207, 10, 0)]
    initial += [(1732, 1, 0)] * 4 + [(1728, 2, 0)] * 4 + [(57, 2, 0)] * 4 + [(0, 0, 0)] * 6
    refill = [(1717, 2, 4), (1718, 3, 0), (1720, 2, 0)] + [(1732, 1, 0)] * 2
    refill += [(1728, 2, 0)] * 2 + [(57, 2, 0)]
    assert list(struct.iter_unpack("<HBB", box[8:])) == initial + (refill if sub[0] else [(0, 0, 0)] * 8)
    assert ext[88:100] == bytes(6) + (b"\4\4" if sub[0] else bytes(2)) + bytes(4)
    print(
        f"q{qid}: GU spawns, objectives, payout, localized text, 40 supplies, A/B and applicable subquest rolls OK"
    )
