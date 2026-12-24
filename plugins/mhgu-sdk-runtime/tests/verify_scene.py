"""Exercise SCN1 on GU ARM32, optionally with the standalone Rust example."""
import argparse
from pathlib import Path
import struct

from gu_replay import Game, MANAGER, QUEST, SDK_NRO
from verify_species_variants import alloc_keys, find_service, pack_reg

ROOT = Path(__file__).resolve().parents[3]
HEADER = struct.Struct("<IIBBBB")
MONSTER = struct.Struct("<HHBxBBII3fHBBBBBB")
PART = struct.Struct("<BBh")
STRIDE = MONSTER.size + 8 * PART.size
SIZE = HEADER.size + 10 * STRIDE
VARIANT = (5 << 8) | 57


def load(game, path, base):
    exports = game.load(path, base)
    for name in ("forge_onLoad", "forge_onInit"):
        game.run(exports[name], MANAGER)
    return exports


def actor(game, roster, slot, kind, area, hp, revision=1):
    unit, status = game.alloc(49152), game.alloc(24576)
    game.put(unit + 5160, status)
    game.put(unit + 46576, kind)
    game.put(unit + 46585, 1)
    game.put(unit + 30290, 1)
    game.put(unit + 4180, area)
    game.put(status + 416, 1)
    game.put(status + 438, 23)
    game.put(status + 23744, revision)
    game.put(status + 880, hp)
    game.put(status + 884, 5000)
    assert game.run(0x5D410, roster, slot, unit)
    assert game.run(0x5CEB4, roster, slot) == unit
    return unit, status


def replay(elf, example=None, consumer_first=False):
    game = Game(elf)
    game.stub(0x13EFD7C, lambda addr, size, *_: game.cpu.mem_write(addr, bytes(size)))
    client = None
    if consumer_first:
        client = load(game, example, 0x9200000)["scene_monster_hp"]
        assert game.run(client, 57, 23, 1) == 0
    load(game, SDK_NRO, 0x6000000)
    if example and not consumer_first:
        client = load(game, example, 0x9200000)["scene_monster_hp"]
    if example:
        assert sum("Scene example ready" in msg for _, msg in game.logs) == 1, game.logs
    service = find_service(game, b"mhgu::SceneV1", b"SCN1")
    read = game.get(service)
    assert SIZE == 692
    output = game.alloc(SIZE + 4)
    game.put(output + SIZE, 0xDEADBEEF)
    assert game.run(read, 0) == 0
    assert game.run(read, output) == 0
    scene, desc, roster = game.alloc(256), game.alloc(300), game.alloc(12000)
    game.put(0x188CA48, scene)
    game.put(0x1851FE0, roster)
    game.cpu.mem_write(scene + 73, b"\x03")
    game.put(scene + 76, 0x100)
    game.put(desc + 8, 12345)
    game.put(desc + 16, 109)
    game.put(desc + 44, 4)
    game.put(QUEST + 164, desc)

    def sample(category):
        assert game.run(read, output) == category
        assert game.get(output + SIZE) == 0xDEADBEEF
        data = bytes(game.cpu.mem_read(output, SIZE))
        mode, number, location, area, count, rank = HEADER.unpack_from(data)
        assert count <= 10
        assert not any(data[HEADER.size + STRIDE * count:])
        return (mode, number, location, area, count, rank), data

    for mode in range(12):
        game.put(scene + 28, mode)
        if game.run(0x3F8634, scene):
            assert game.run(0x4DF890, 0, 3) == 1
            assert sample(1)[0] == (mode, 12345, 109, 3, 0, 4)
        elif game.run(0x3F8678, scene):
            for location in range(8):
                game.put(scene + 76, 0x100 + location)
                assert game.run(0x4DF890, 0, 1) == 1
                category = 3 if location in (0, 7) else 2
                assert sample(category)[0] == (mode, 0, location, 1, 0, 0)
        else:
            assert sample(4)[0][0] == mode

    game.put(scene + 28, 5)
    game.put(QUEST + 164, 0)
    assert game.run(read, output) == 0
    game.put(QUEST + 164, desc)
    game.put(desc + 8, 0)
    assert game.run(read, output) == 0
    game.put(desc + 8, 12345)
    for rank in (0, 1, 2, 3, 4, 5, 255):
        game.put(desc + 44, rank)
        assert sample(1)[0][-1] == game.run(0x3A8BDC, QUEST)
    game.put(desc + 44, 4)
    game.run(0x5CE64, roster)
    unit, status = actor(game, roster, 2, 57, 3, 4321)
    game.put(unit + 29728, 1)
    game.put(unit + 29664, 0x5903)
    game.cpu.mem_write(status + 64, struct.pack("<3f", 1.5, -2., 30.))
    game.put(status + 84, 0x4000)
    game.put(status + 1285, 2)
    game.put(status + 24051, 1)
    game.put(status + 589, 0x85)
    game.cpu.mem_write(status + 956 + 7 * 12, PART.pack(3, 2, 731))
    assert sample(1)[0][4] == 1
    assert 0x50B64 not in game.hooks
    game.put(0x1839618, 0x1732A68)
    template = game.get(0x1731E2C + 4 * 44)
    game.put(template, game.alloc(16))
    game.put(template + 24, 0x3000)
    species = game.get(find_service(game, b"mhgu::MonsterRegistryV1", b"MGR1"))
    clone = pack_reg(game, species_id=VARIANT, base_kind=1, base_template=57,
                     resource_kind=1, resource_template=57, keys=alloc_keys(game, []))
    assert game.run(game.get(species), clone) == 0
    assert game.run(game.get(species + 8), VARIANT)
    remote, other = actor(game, roster, 9, VARIANT, 6, 990)
    game.put(other + 1304, 1)
    game.put(other + 424, 8)
    game.put(remote + 29732, 2)
    _, dead_status = actor(game, roster, 4, 57, 3, 0)
    game.put(dead_status + 880, 0xffffffff)
    _, pending_status = actor(game, roster, 5, 57, 3, 100)
    game.put(pending_status + 416, 0)
    loading, _ = actor(game, roster, 6, 57, 3, 100)
    game.put(loading + 30290, 0)
    missing, _ = actor(game, roster, 7, 57, 3, 100)
    game.put(missing + 5160, 0)
    header, first = sample(1)
    assert header == (5, 12345, 109, 3, 2, 4)
    assert MONSTER.unpack_from(first, 12) == (
        57, 23, 1, 2, 3, 4321, 5000, 1.5, -2., 30., 0x4000, 3, 89, 11, 255, 5, 0)
    assert PART.unpack_from(first, 12 + STRIDE - 4) == (3, 2, 731)
    second = MONSTER.unpack_from(first, 12 + STRIDE)
    assert second[:6] == (VARIANT, 23, 1, 9, 6, 990)
    assert second[-4:-2] == (4, 2)
    if client:
        assert game.run(client, VARIANT, 23, 1) == 990
        assert game.run(client, 57, 23, 1) == 4321
        assert game.run(client, VARIANT, 24, 1) == 0
    game.put(remote + 4180, 3)
    game.put(other + 23744, 2)
    game.put(other + 880, 810)
    if client:
        assert game.run(client, VARIANT, 23, 1) == 0
        assert game.run(client, VARIANT, 23, 2) == 810
    game.put(status + 880, 0)
    header, updated = sample(1)
    assert header[4] == 1
    assert MONSTER.unpack_from(updated, 12)[:6] == (VARIANT, 23, 2, 9, 3, 810)
    game.thread += 4
    assert game.run(read, output) == 0
    if client:
        assert game.run(client, VARIANT, 23, 2) == 0
    game.thread -= 4
    game.put(scene + 28, 2)
    assert sample(3)[0][4] == 0
    if client:
        assert game.run(client, VARIANT, 23, 2) == 0
    game.put(scene + 28, 5)
    game.run(0x5CE8C, roster)
    assert sample(1)[0][4] == 0
    game.put(roster + 28, 0xDEADBEEF)
    assert sample(1)[0][4] == 0
    game.run(0x5CE64, roster)
    for slot in range(10):
        actor(game, roster, slot, 57, slot, 100 + slot, revision=slot + 2)
    header, full = sample(1)
    assert header[4] == 10
    for slot in range(10):
        row = MONSTER.unpack_from(full, HEADER.size + STRIDE * slot)
        assert row[2:6] == (slot + 2, slot, slot, 100 + slot)
    if client:
        assert game.run(client, 57, 23, 1) == 0
        assert game.run(client, 57, 23, 11) == 109
    print("SCN1 passed", "consumer first" if consumer_first else "SDK first" if client else "SDK alone")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--example", type=Path)
    args = parser.parse_args()
    image = (ROOT / "research/mhgu/main.elf").read_bytes()
    replay(image)
    if args.example:
        replay(image, args.example, True)
        replay(image, args.example, False)
