"""Build GU single-arena encounters from the verified Sanctuary templates."""

import struct
import zlib
from pathlib import Path
from typing import NamedTuple

BOSS_SET = 0x2553701D
SUPPLY = 0x54539AEE
EX_QUEST = 41016
OBJECTIVES = {"hunt": (0, 1), "slay": (1, 1), "capture": (2, 2)}
EXT, LINK, MESSAGE = 0x1BBFD18E, 0x00E0BB1C, 0x242BB29A


def members(raw, *, expected_version=17):
    magic, version, entries = struct.unpack_from("<4sHH", raw)
    if (magic, version) != (b"ARC\0", expected_version) or 12 + 80 * entries > len(raw):
        raise ValueError("unexpected ARC directory")
    for i in range(entries):
        row = 12 + 80 * i
        name, kind, length, flags, start = struct.unpack_from("<64s4I", raw, row)
        name = name.split(b"\0", 1)[0].decode("ascii")
        if start + length > len(raw):
            raise ValueError(f"invalid ARC entry {name}")

        def unpack(start=start, length=length, flags=flags, name=name):
            packed = bytes(raw[start : start + length])
            size = flags & 0x1FFFFFFF
            data = (
                zlib.decompress(packed)
                if len(packed) != size or packed.startswith(b"\x78")
                else packed
            )
            if len(data) != size:
                raise ValueError(f"invalid unpacked size for {name}")
            return data

        yield name, kind, flags, memoryview(raw)[start : start + length], unpack


def archive(source, transform, *, omit=()):
    """Keep untouched ARC records and compressed payloads byte-for-byte."""
    raw = source.read_bytes()
    records = []
    for name, kind, flags, packed, unpack in members(raw):
        if name in omit:
            continue
        replacement = transform(name, kind, unpack)
        if replacement is not None:
            if isinstance(replacement, list):
                for item_name, item_kind, data in replacement:
                    item_flags = flags & 0xE0000000 | len(data)
                    records.append((item_name, item_kind, item_flags, zlib.compress(data)))
                continue
            name, data = replacement
            packed = zlib.compress(data)
            flags = flags & 0xE0000000 | len(data)
        records.append((name, kind, flags, packed))
    # Rebuild the directory so superseded monster data is absent from the package.
    out = bytearray(raw[:12])
    struct.pack_into("<H", out, 6, len(records))
    out.extend(bytes(80 * len(records)))
    out.extend(bytes(-len(out) % 0x8000))
    for i, (name, kind, flags, packed) in enumerate(records):
        struct.pack_into(
            "<64s4I",
            out,
            12 + 80 * i,
            name.encode("ascii"),
            kind,
            len(packed),
            flags,
            len(out),
        )
        out.extend(packed)
    return out


def emit(root, relative, contents):
    path = root / relative
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(contents)


def quest_messages(data):
    count, length, label = struct.unpack_from("<I4xII", data, 24)
    start = 41 + label
    fields = data[start:].decode().split("\0")
    if count != 7 or len(data) != start + length or len(fields) != 8 or fields[-1]:
        raise ValueError("unexpected quest GMD layout")
    return start, fields


def reward_table(rows, material_ids, *, lane=1):
    """Encode a GU REM lane, reserving the last of the 40 rows for its terminator."""
    data = bytearray(struct.pack("<fI", 1., 1) + bytes(176))
    if not isinstance(rows, list) or len(rows) > 39:
        raise ValueError("a reward lane must be a list of at most 39 rows")
    if not rows:
        return data
    data[8:10] = bytes((lane, len(rows)))
    total = 0
    for index, row in enumerate(rows):
        if (not isinstance(row, dict) or set(row) != {"item", "quantity", "weight"}
                or any(type(v) is not int for v in row.values())):
            raise ValueError(f"invalid reward row {row}")
        item, quantity, weight = row["item"], row["quantity"], row["weight"]
        if not (1 <= item <= 2990 or item in material_ids):
            raise ValueError(f"unregistered reward item {item}")
        if not (1 <= quantity <= 99 and 1 <= weight <= 100):
            raise ValueError(f"invalid quantity or weight for reward item {item}")
        total += weight
        struct.pack_into("<HBB", data, 24 + 4 * index, item, quantity, weight)
    if total != 100:
        raise ValueError(f"reward weights sum to {total}, expected 100")
    struct.pack_into("<I", data, 24 + 4 * len(rows), 0xFF000000)
    return data


class Payout(NamedTuple):
    fee: int
    main_z: int
    sub_z: int
    main_hrp: int
    sub_hrp: int


class SupplyBox(NamedTuple):
    slots: bytes
    triggers: bytes


class ArenaQuest(NamedTuple):
    source: int
    target: int
    stat_increase: int | None
    hp_rank: int
    main_rewards: bytes
    titles: dict | None = None
    objective: str = "slay"
    stat_ranks: tuple[int, int] | None = None
    second_rewards: bytes | None = None
    break_slot: int | None = None
    payout: Payout | None = None
    supplies: SupplyBox | None = None


def build_arena_quests(
    native,
    dest,
    quests,
    species,
    tag,
    map_id,
    spawn,
    titles,
    *,
    client="MHF-Z",
    additional=(),
    fixed_size_percent=None,
):
    """Keep the template's size distribution unless all actors need a fixed size."""
    quest_dir = Path("loc/arc/quest")
    if len(additional) > 4:
        raise ValueError("GU arena templates have five EXT/QDL boss slots")
    if fixed_size_percent is not None and (
        type(fixed_size_percent) is not int or not 1 <= fixed_size_percent <= 0xFFFF
    ):
        raise ValueError("fixed_size_percent must be a positive u16")
    for actor_tag in [tag, *(a.tag for a in additional)]:
        if (native / f"arc/enemy/{actor_tag}.arc").exists():
            raise ValueError(f"species {actor_tag} is already present")

    def quest_file(number):
        return quest_dir / f"q{number:07d}.arc"

    reference = list(members((native / quest_file(EX_QUEST)).read_bytes()))
    ex = next(unpack() for _, kind, _, _, unpack in reference if kind == EXT)
    no_sub = {
        name.split("\\")[0]: quest_messages(unpack())[1][6]
        for name, kind, _, _, unpack in reference
        if kind == MESSAGE
    }
    extensions = {EXT: ".ext", LINK: ".qdl", MESSAGE: ".gmd"}
    empty = reward_table([], set())
    kit = None
    capture_failure = {}
    if any(quest.objective == "capture" for quest in quests):
        # The HR Sanctuary quest has no capture supplies. Copy GU 10706's
        # three capture slots and localized failure text, keeping m16 supplies.
        for name, kind, _, _, unpack in members((native / quest_file(10706)).read_bytes()):
            if kind == MESSAGE:
                capture_failure[name.split("\\")[0]] = quest_messages(unpack())[1][5]
            elif kind == SUPPLY:
                kit = unpack()[8 + 27 * 4:8 + 30 * 4]
                if kit != struct.pack("<6H", 1721, 1, 73, 3, 131, 4):
                    raise ValueError("unexpected capture supplies in GU 10706")

    def build(quest: ArenaQuest):
        source, target = quest.source, quest.target
        active_titles = quest.titles or titles
        old, new = f"{source:07d}", f"{target:07d}"
        if (native / quest_file(target)).exists():
            raise ValueError(f"quest ID {target} already occupied")
        original = native / quest_file(source)
        links = next(
            unpack()
            for _, k, _, _, unpack in members(original.read_bytes())
            if k == LINK
        )
        # QDL 8/9 are the main lanes, 10/11 are additional rolls. Slot 12
        # aliases lane 8 in the Sanctuary templates for the subquest.
        reward_names = [
            links[8 + 20 * i + 4 : 8 + 20 * i + 20].split(b"\0")[0].decode()
            for i in (8, 9, 10)
        ]
        rewards = {
            name: f"rem_{7 + lane}{target % 100000:05d}"
            for lane, name in enumerate(reward_names)
        }
        if quest.break_slot is not None:
            if links[252:268].split(b"\0")[0].decode("ascii") != reward_names[0]:
                raise ValueError(f"unexpected subquest reward link in GU {source}")
        if quest.supplies and (len(quest.supplies.slots) != 168 or len(quest.supplies.triggers) != 12):
            raise ValueError(f"invalid supply box in {target}")
        primary_set_leaf = f"b_m{map_id:02d}{tag}"
        extra_sets = [f"b_m{map_id:02d}{a.tag}" for a in additional]
        overrides = {"b_m16em072_00": primary_set_leaf, **rewards}
        seen = set()

        def patch_fixed_slot(buf, offset, new_text):
            raw = new_text.encode("ascii")
            if len(raw) >= 16:
                raise ValueError(f"slot string too long: {new_text}")
            buf[offset : offset + 16] = raw.ljust(16, b"\0")

        def encounter(name, kind, unpack):
            leaf = name.rsplit("\\", 1)[-1]
            if leaf in overrides:
                seen.add(leaf)
                if leaf in rewards:
                    data = (quest.main_rewards, quest.second_rewards or empty, empty)[reward_names.index(leaf)]
                else:
                    raw_set = bytearray(unpack())
                    if spawn is not None:
                        struct.pack_into("<3f", raw_set, 0x14, *spawn)
                    data = bytes(raw_set)
                    if additional:
                        if kind != BOSS_SET:
                            raise ValueError(f"unexpected boss resource in {source}")
                        return [
                            (name.replace(leaf, part), kind, data)
                            for part in [primary_set_leaf, *extra_sets]
                        ]
                return name.replace(leaf, overrides[leaf]), data
            if old not in name:
                return None
            name = name.replace(old, new)
            data = bytearray(unpack())
            if kind == SUPPLY and quest.supplies:
                data = quest.supplies.slots
            elif kind == SUPPLY and quest.objective == "capture":
                # Only the first 32 slots are the initial supply box.
                if kit is None or len(data) != 168 or any(data[8 + 16 * 4:8 + 19 * 4]):
                    raise ValueError(f"unexpected supply layout in GU {source}")
                data[8 + 16 * 4:8 + 19 * 4] = kit
            elif kind == EXT:
                if (
                    struct.unpack_from("<fI", data) != (203.0, 1)
                    or data[20] != 16
                    or struct.unpack_from("<I", data, 12)[0] != source
                    or data[32] != 72
                    or data[100] != 72
                ):
                    raise ValueError(f"unexpected Shagaru template {source}")
                struct.pack_into("<I", data, 12, target)
                data[20] = map_id
                data[16], data[31] = OBJECTIVES[quest.objective]
                for field in (32, 100):
                    struct.pack_into("<H", data, field, species)
                if data[214:219] != bytes((61, 0, 0, 0, 0)):
                    raise ValueError(f"unexpected Shagaru quest icons {source}")
                data[214] = 0  # Extended icon code is declared in the quest manifest.
                if quest.break_slot is None:
                    data[40:46] = ex[40:46]
                else:
                    # 3ABF44 decodes EXT type 8 through 162A760 into
                    # 0x20C before 3A6F54 checks the part-break bit.
                    struct.pack_into("<BBHH", data, 40, 0, 8, species, quest.break_slot)
                if quest.supplies:
                    data[88:100] = quest.supplies.triggers
                if quest.payout is not None:
                    pay = quest.payout
                    struct.pack_into("<I", data, 49, pay.fee)
                    # Academy points are GU-specific. Keep the template's ratio,
                    # and never award subquest points to a quest without one.
                    base_z, _, points = struct.unpack_from("<III", data, 57)
                    struct.pack_into("<III", data, 57, pay.main_z, pay.sub_z, int(round(points * pay.main_z / base_z, -1)))
                    struct.pack_into("<I", data, 73, pay.sub_z // 10)
                    struct.pack_into("<II", data, 77, pay.main_hrp, pay.sub_hrp)
                data[105] = quest.hp_rank
                if quest.stat_ranks is not None:
                    data[106:108] = bytes(quest.stat_ranks)
                elif quest.stat_increase is None:
                    data[106:108] = ex[106:108]
                else:
                    data[106:108] = bytes(value + quest.stat_increase for value in data[106:108])
                if fixed_size_percent is not None:
                    # GU 684B4 replaces the base percentage whenever a size table
                    # is selected. Clear that selector before copying the boss row.
                    struct.pack_into("<HB", data, 109, fixed_size_percent, 0)
                for index, actor in enumerate(additional, 1):
                    start = 100 + 13 * index
                    if any(data[start:start + 13]):
                        raise ValueError(f"occupied EXT boss slot {index} in {source}")
                    data[start:start + 13] = data[100:113]
                    struct.pack_into("<H", data, start, actor.species)
                # Patch the 7 fixed 16-byte `<quest_id>_<lang>` slots in-place to preserve EXT length.
                for lang in active_titles:
                    needle = f"{old}_{lang}".encode("ascii")
                    pos = data.find(needle)
                    if pos < 0:
                        raise ValueError(f"missing EXT message link {old}_{lang}")
                    patch_fixed_slot(data, pos, f"{new}_{lang}")
            elif kind == LINK:
                link_map = {f"supp_{old}": f"supp_{new}", **overrides}
                if len(data) < 8 + 20 * (len(extra_sets) + 1):
                    raise ValueError("incomplete QDL boss slots")
                matched = set()
                for idx, off in enumerate(range(8, len(data), 20)):
                    slot = data[off + 4 : off + 20].split(b"\0", 1)[0].decode("ascii")
                    if 1 <= idx <= len(extra_sets):
                        if slot != "b_m00em000_00":
                            raise ValueError(f"unexpected QDL[{idx}] slot {slot!r} in {source}")
                        patch_fixed_slot(data, off + 4, extra_sets[idx - 1])
                    elif idx == 11 and quest.supplies:
                        # An imported quest provides its own payouts. Omit any
                        # template-specific additional roll (e.g. Shagaru's).
                        patch_fixed_slot(data, off + 4, rewards[reward_names[2]])
                    elif slot in link_map:
                        patch_fixed_slot(data, off + 4, link_map[slot])
                        matched.add(slot)
                missing = set(overrides) - matched
                if missing:
                    raise ValueError(f"missing link(s) {sorted(missing)}")
            elif kind == MESSAGE:
                lang = name.split("\\", 1)[0]
                _, fields = quest_messages(data)
                entry = active_titles[lang]
                title, target_text = entry[0], entry[1]
                description = entry[2] if len(entry) >= 3 else target_text
                fields[0] = title
                fields[1] = entry[4] if len(entry) >= 5 else client
                fields[2] = description
                fields[4] = target_text
                if quest.objective == "capture":
                    fields[5] = capture_failure[lang]
                fields[6] = no_sub[lang] if quest.break_slot is None else entry[3]
                new_label = f"questData_{new}".encode("ascii")
                payload = "\0".join(fields).encode()
                data = bytearray(data[:40]) + new_label + b"\0" + payload
                struct.pack_into("<I", data, 32, len(payload))
                struct.pack_into("<I", data, 36, len(new_label))
            else:
                data = data.replace(old.encode(), new.encode())
            if kind in extensions:
                emit(dest, Path(*name.split("\\")).with_suffix(extensions[kind]), data)
            return name, data

        emit(dest, quest_file(target), archive(original, encounter))
        if seen != set(overrides):
            raise ValueError(f"incomplete quest template {source}")

    for quest in quests:
        build(quest)
