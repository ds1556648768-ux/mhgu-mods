"""Replay GU's hunter handoff and native w08 model preparation in the lobby."""

import struct
import sys

from verify_port import ROOT, REPO
from verify_style import (
    SAVE,
    character_save,
    DISPATCH,
    ENCODE,
    boot,
    hunters,
    load_registered_style,
    select_character,
    service,
)

sys.path.insert(0, str(REPO / "plugins/magnet-spike/tests"))
from verify_lobby_model import Lobby

PLUGIN = ROOT / "dist/switch-axe-extreme/romfs/nativeNX/plugins/switch_axe_extreme.nro"


def replay():
    g = boot((REPO / "research/mhgu/main.elf").read_bytes(), character_save({8: 13}), ("registry",))
    load_registered_style(g, PLUGIN)
    quest, equipment, _ = hunters(g)
    g.cpu.mem_write(equipment + 1236, b"\x08")
    g.put(quest, 0x174D838)  # uPlayerQuest08
    manager = g.get(0x1885B58)
    # GU 28ED58 allocates 10048 bytes for this vtable. Pad the fixture so
    # that an erroneous write to the quest-only sword pose is detectable.
    lobby = g.alloc(13100)
    g.put(lobby, 0x1748974)
    g.put(lobby + 5060, equipment)
    g.put(lobby + 13096, 0xA5A5A5A5)
    g.put(0x18866F8 + 16, 0x1886678)  # Lobby subclass and base DTI
    calls = []
    g.stub(g.originals[DISPATCH], lambda actor, *_: calls.append(actor) or 7)

    g.put(manager + 28, quest)
    g.put(quest + 13096, 1)
    assert g.run(g.hooks[DISPATCH], quest) == 7
    assert g.get(quest + 13096) == 0

    # GU 28CFC0 calls this same dispatcher on the lobby object during setup.
    g.put(manager + 28, lobby)
    assert g.run(g.hooks[DISPATCH], lobby) == 7
    assert calls == [quest, lobby]
    assert g.get(lobby + 13096) == 0xA5A5A5A5, "style wrote beyond the lobby hunter"
    assert g.run(g.hooks[ENCODE], lobby, 5001) == 0x501
    _, selected = service(g)
    assert g.run(selected, 8) == 13

    g.put(manager + 28, quest)
    g.put(quest + 13096, 1)
    g.run(g.hooks[DISPATCH], quest)
    assert g.get(quest + 13096) == 0
    print("GU quest -> lobby -> quest dispatch preserved the lobby actor and style selection.")


def model_case(mode):
    room = Lobby(content=False)
    g = room.g
    if mode != "sdk":
        load_registered_style(g, PLUGIN)
        g.files[SAVE] = character_save({} if mode == "stock" else {8: 13})
        select_character(g, 0)
    g.cpu.mem_write(room.equipment + 28, struct.pack("<HH", 15, 1))
    g.cpu.mem_write(room.equipment + 1236, b"\x08")
    quest, old = room.hunter(0)
    key = g.run(0x286AC0, quest, 8, 0, 1)
    assert key == 23415
    mesh = room.cache_key(key)
    room.native_models[mesh] = room.stock
    assert g.run(0x2899FC, quest, 7, 1)
    room.update(quest)
    assert room.mesh(old) == room.stock
    actor, part = room.hunter(1)
    room.native_models.clear()
    assert g.run(0x2899FC, actor, 7, 1)
    ticket = g.get(actor + 9796 + 4 * 23)
    if mode == "loading":
        g.put(ticket + 80, 0)
    if mode == "late":
        g.thread += 4  # Part updates can also run on a GU worker.
    room.update(actor, 8)
    assert not room.mesh(part)
    if mode in ("sdk", "stock"):
        assert g.get(part + 4984) == 1 and not room.releases
        return
    if mode == "loading":
        assert g.get(part + 4984) == 2 and not room.releases
        g.put(ticket + 80, 1)
    else:
        assert g.get(part + 4984) == 3 and room.releases == [(ticket, actor)]
    if mode in ("missing", "timeout-replace", "departed"):
        room.update(actor, 80)
        assert g.get(part + 4984) == 1 and not room.mesh(part)
        assert room.releases == [(ticket, actor)]
        room.update(actor, 90)
        assert g.get(part + 4984) == 1 and not room.mesh(part)
        if mode == "departed":
            g.put(room.equipment + 1292, quest)
        if mode == "timeout-replace":
            g.cpu.mem_write(room.equipment + 30, struct.pack("<H", 2))
            g.put(actor + 9344, 1)
            room.native_models[room.cache_key(key + 1)] = room.phantom
        room.native_models[mesh] = room.stock
        room.update(actor, 120)
        expected = {"departed": 0, "timeout-replace": room.phantom}.get(mode, room.stock)
        assert room.mesh(part) == expected and g.get(part + 4984) == 1
        assert [m for p, m in room.binds if p == part] == ([expected] if expected else [])
        assert room.ticket_opens.count((34, 8, 1)) == 3
        return
    if mode == "replace":
        g.cpu.mem_write(room.equipment + 30, struct.pack("<H", 2))
        g.put(actor + 9344, 1)
        room.native_models[room.cache_key(key + 1)] = room.phantom
    room.native_models[mesh] = room.stock
    room.update(actor, 24)
    expected = room.phantom if mode == "replace" else room.stock
    assert room.mesh(part) == expected and g.get(part + 4984) == 1
    assert [m for p, m in room.binds if p == part] == [expected]
    assert room.part_requests.count((actor, 7, 1)) == 1
    assert not room.requests
    if mode == "late":
        g.thread -= 4
        assert room.ticket_opens.count((34, 8, 1)) == 3  # quest, lobby, one retry
        assert g.run(0x2899FC, actor, 0, 9)
        body_ticket = g.get(actor + 9796 + 4 * 16)
        room.update(actor, 8)
        assert g.get(actor + 4984) == 3 and (body_ticket, actor) in room.releases
        body = g.run(0x286658, actor, 0, 0, 9)
        room.update(actor, 80)
        assert g.get(actor + 4984) == 1 and not room.mesh(actor)
        room.native_models[room.cache_key(body)] = room.phantom
        room.update(actor, 60)
        assert room.mesh(actor) == room.phantom and room.mesh(part) == room.stock
        assert room.ticket_opens.count((42, 0, 9)) == 2


if __name__ == "__main__":
    replay()
    for case in ("sdk", "stock", "loading", "late", "replace", "missing", "timeout-replace", "departed"):
        model_case(case)
    print("GU lobby: SDK alone, stock, pending ARC, late weapon/body, replacement and departure passed.")
