"""Build MH4U slay quest overlays from verified GU single-arena quest templates."""

import struct
import zlib
from pathlib import Path

from frontier_quest import (
    EX_QUEST,
    EXT,
    LINK,
    MESSAGE,
    emit,
    members,
    quest_messages,
    reward_table,
)

BOSS_SET = 0x2553701D


def _repack_archive(source, transform):
    """Repack a GU quest ARC, replacing matched entries (and optionally expanding 1->N in-place)."""
    raw = source.read_bytes()
    records = []
    for name, kind, flags, packed, unpack in members(raw):
        replacement = transform(name, kind, unpack)
        if replacement is not None:
            if isinstance(replacement, list):
                for rec_name, rec_kind, rec_data in replacement:
                    rec_packed = zlib.compress(rec_data)
                    rec_flags = (flags & 0xE0000000) | len(rec_data)
                    records.append((rec_name, rec_kind, rec_flags, rec_packed))
                continue
            name, data = replacement
            packed = zlib.compress(data)
            flags = (flags & 0xE0000000) | len(data)
        records.append((name, kind, flags, packed))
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


def build_slay_quests(
    native,
    dest,
    quests,
    species,
    tag,
    map_id,
    spawn,
    titles,
    *,
    client="MH4U",
    companion_species=None,
    companion_tag=None,
    companion_spawn=None,
):
    """Generate GU quest ARCs and loose EXT/QDL/GMD files for an MH4U monster."""
    quest_dir = Path("loc/arc/quest")
    if (native / f"arc/enemy/{tag}.arc").exists():
        raise ValueError(f"species {tag} is already present")
    if companion_tag and (native / f"arc/enemy/{companion_tag}.arc").exists():
        raise ValueError(f"companion species {companion_tag} is already present")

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

    for qrow in quests:
        if len(qrow) == 6:
            source, target, increase, hp_rank, main_rewards, q_titles = qrow
        else:
            source, target, increase, hp_rank, main_rewards = qrow
            q_titles = None
        active_titles = q_titles or titles
        old, new = f"{source:07d}", f"{target:07d}"
        if (native / quest_file(target)).exists():
            raise ValueError(f"quest ID {target} already occupied")
        original = native / quest_file(source)
        links = next(
            unpack()
            for _, k, _, _, unpack in members(original.read_bytes())
            if k == LINK
        )
        # First two reward lines and the side-objective reward; keep template supplies.
        reward_names = [
            links[8 + 20 * i + 4 : 8 + 20 * i + 20].split(b"\0")[0].decode()
            for i in (8, 9, 10)
        ]
        rewards = {
            name: f"rem_{7 + lane}{target % 100000:05d}"
            for lane, name in enumerate(reward_names)
        }
        primary_set_leaf = f"b_m{map_id:02d}{tag}"
        comp_set_leaf = f"b_m{map_id:02d}{companion_tag}" if companion_tag else None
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
                    data = main_rewards if leaf == reward_names[0] else empty
                else:
                    raw_set = bytearray(unpack())
                    if spawn is not None:
                        struct.pack_into("<3f", raw_set, 0x14, *spawn)
                    data = bytes(raw_set)
                    if comp_set_leaf is not None:
                        comp_set = bytearray(raw_set)
                        c_pos = companion_spawn if companion_spawn is not None else spawn
                        if c_pos is not None:
                            struct.pack_into("<3f", comp_set, 0x14, *c_pos)
                        # Keep companion BossSet directly after the primary BossSet and before QDL,
                        # matching retail multi-boss GU quest ARC dependency order.
                        return [
                            (name.replace(leaf, overrides[leaf]), kind, data),
                            (name.replace(leaf, comp_set_leaf), BOSS_SET, bytes(comp_set)),
                        ]
                return name.replace(leaf, overrides[leaf]), data
            if old not in name:
                return None
            name = name.replace(old, new)
            data = bytearray(unpack())
            if kind == EXT:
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
                for field in (32, 100):
                    struct.pack_into("<H", data, field, species)
                if data[214:219] != bytes((61, 0, 0, 0, 0)):
                    raise ValueError(f"unexpected Shagaru quest icons {source}")
                data[214] = 0  # Extended icon code is declared in the quest manifest.
                data[40:46] = ex[40:46]  # no optional Shagaru break or mount objective
                data[105:108] = (
                    ex[105:108]
                    if increase is None
                    else bytes(value + increase for value in data[105:108])
                )
                data[105] = hp_rank
                if companion_species is not None:
                    # Clone 13-byte boss0 entry into boss1 (+113..+126) for simultaneous dual spawn.
                    data[113:126] = data[100:113]
                    struct.pack_into("<H", data, 113, companion_species)
                # Patch the 7 fixed 16-byte `<quest_id>_<lang>` slots in-place to preserve EXT length.
                for lang in active_titles:
                    needle = f"{old}_{lang}".encode("ascii")
                    pos = data.find(needle)
                    if pos < 0:
                        raise ValueError(f"missing EXT message link {old}_{lang}")
                    patch_fixed_slot(data, pos, f"{new}_{lang}")
            elif kind == LINK:
                link_map = {f"supp_{old}": f"supp_{new}", **overrides}
                matched = set()
                for idx, off in enumerate(range(8, len(data), 20)):
                    slot = data[off + 4 : off + 20].split(b"\0", 1)[0].decode("ascii")
                    if idx == 1 and comp_set_leaf is not None:
                        if slot != "b_m00em000_00":
                            raise ValueError(f"unexpected QDL[1] slot {slot!r} in {source}")
                        patch_fixed_slot(data, off + 4, comp_set_leaf)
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
                fields[1] = client
                fields[2] = description
                fields[4] = target_text
                fields[6] = no_sub[lang]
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

        emit(dest, quest_file(target), _repack_archive(original, encounter))
        if seen != set(overrides):
            raise ValueError(f"incomplete quest template {source}")
