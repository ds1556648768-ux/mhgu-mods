"""Expand the Speartip Crag manifest from the user's MH4U v005 quests."""

import struct

from frontier_quest import SupplyBox, members

# Prefer usable GU items. 133/136 share the ammo names but are program data.
# Power Coating and Strong Armor Sphere use their closest usable GU tiers.
ITEMS = {
    0: 0,
    37: 354,
    38: 355,
    88: 101,
    91: 104,
    125: 207,
    126: 208,
    161: 57,
    217: 332,
    228: 349,
    229: 350,
    271: 418,
    281: 442,
    758: 357,
    759: 358,
    769: 1716,
    770: 1717,
    771: 1718,
    773: 1720,
    779: 1728,
    784: 1732,
    888: 1776,
    889: 1777,
    958: 342,
    1608: 419,
    1642: 344,
    1643: 351,
    1648: 356,
    1720: 1782,
}
ACTORS = {96: (24, 83), 352: (110, 111)}
LANGUAGES = ("eng", "fre", "spa", "ger", "ita")


def word(blob, offset):
    return struct.unpack_from("<I", blob, offset)[0]


def messages(blob):
    result = {}
    for i, language in enumerate(LANGUAGES):
        table = word(blob, word(blob, 0xBC) + 4 * i)
        fields = []
        for index in (0, 1, 3, 6, 5):
            start = word(blob, table + 4 * index)
            end = start
            while end + 2 <= len(blob) and blob[end : end + 2] != b"\0\0":
                end += 2
            if end == start or end + 2 > len(blob):
                raise ValueError(f"invalid {language} message {index}")
            fields.append(blob[start:end].decode("utf-16le"))
        result[language] = fields
    return result


def rewards(blob, offset):
    header = word(blob, offset)
    flag, pos, end = struct.unpack_from("<IIH", blob, header)
    if not header or flag not in (0x8000, 0x8003) or end != 0xFFFF:
        raise ValueError(f"unsupported reward list at {offset:#x}")
    rows = []
    while struct.unpack_from("<H", blob, pos)[0] != 0xFFFF:
        weight, item, count = struct.unpack_from("<HHH", blob, pos)
        rows.append({"item": ITEMS.get(item, 40000 + item), "quantity": count, "weight": weight})
        pos += 6
    if not rows:
        raise ValueError(f"empty reward table at {offset:#x}")
    return (1 if flag == 0x8000 else 2), rows


def supplies(blob):
    """Keep all 40 positions, including empty spaces before the optional refill."""
    pos = word(blob, 8)
    result = bytearray(struct.pack("<fI", 1.0, 1))
    refill = bool(word(blob, 0xDC))
    if blob[12:28] != (b"\3\3" if refill else bytes(2)) + bytes(14):
        raise ValueError("unknown MH4U supply trigger")
    expected = (32, 0, 0, 8) if refill else (40,)
    for group, size in enumerate(expected):
        kind, count, start = struct.unpack_from("<BB2xI", blob, pos)
        if (kind, count) != (group, size):
            raise ValueError(f"unexpected supply group {group}")
        for slot in range(size):
            item, quantity = struct.unpack_from("<HH", blob, start + slot * 4)
            label = 4 if group == 3 and slot == 0 else 0
            result.extend(struct.pack("<HBB", ITEMS[item], quantity, label))
        pos += 8
    if blob[pos] != 255:
        raise ValueError("unexpected additional supply group")
    return SupplyBox(bytes(result), bytes(6) + (b"\4\4" if refill else bytes(2)) + bytes(4))


def from_source(number, blob, entry):
    kinds = ACTORS[entry["required_species"][0]]
    star = 7 if entry["star"] == 7 else 10
    if (
        blob[4:8] != b"v005"
        or struct.unpack_from("<HH", blob, 0xC0)[0] != number
        or blob[0xC2] != star
        or blob[0xC4] != 8
        or word(blob, 0xB4) != 50
        or struct.unpack_from("<IHH", blob, 0xCC) != (0x101, kinds[0], 1)
    ):
        raise ValueError(f"unexpected m{number} quest header or main objective")
    spawns = word(blob, word(blob, 0x28))
    for i, kind in enumerate(kinds):
        spawn = struct.unpack_from("<I5xB6x4f", blob, spawns + 40 * i)
        if spawn != (kind, 1, 0, 0, 0, 0):
            raise ValueError(f"unexpected m{number} spawn {i}")
    if (
        word(blob, spawns + 80) != 0xFFFFFFFF
        or blob[0x34:0x3C] != blob[0x3C:0x44]
        or blob[0x34:0x37] != b"\x64\0\0"
    ):
        raise ValueError(f"unexpected m{number} actors, sizes or rates")
    entry["titles"].update(messages(blob))
    objective, target, part = struct.unpack_from("<IHH", blob, 0xDC)
    if objective:
        if objective != 0x204 or target != kinds[0] or part not in (0, 2):
            raise ValueError(f"unexpected m{number} subquest")
        # The two break objectives use zero-based head and back groups.
        entry["break_slot"] = part + 1
    entry["hp_rank"] = blob[0x37]
    entry["stat_ranks"] = list(blob[0x38:0x3A])
    entry["payout"] = dict(
        fee=word(blob, 0xA4),
        main_z=word(blob, 0xA8),
        sub_z=word(blob, 0xB0),
        main_hrp=word(blob, 0x74),
        sub_hrp=word(blob, 0x7C),
    )
    entry["supplies"] = supplies(blob)
    first, entry["main_rewards"] = rewards(blob, 0x1C)
    entry["second_condition"], entry["second_rewards"] = rewards(blob, 0x20)
    # Both hall subquests reuse A. The other quest has no subquest table.
    if first != 1 or word(blob, 0x24) != (word(blob, 0x1C) if objective else 0):
        raise ValueError(f"unexpected m{number} reward layout")


def prepare_quests(config, dat):
    """Read only the three hall quests bundled with MH4U."""
    archive = (dat / "loc/data/quest01.arc").read_bytes()
    source = {
        int(name[-5:]): unpack()
        for name, _, _, _, unpack in members(archive, expected_version=19)
        if name in (r"loc\quest\m10709", r"loc\quest\m10721", r"loc\quest\m11030")
    }
    for entry in config["quests"]:
        number = entry.pop("source_quest")
        if number not in source:
            raise ValueError(f"missing m{number} in MH4U quest01.arc")
        from_source(number, source[number], entry)
    return config
