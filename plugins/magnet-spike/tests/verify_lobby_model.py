"""Replay GU hunter positions and part updates on return to the lobby."""

import json
import struct

from unicorn import UC_HOOK_CODE, arm_const as arm

from verify_magnet_spike import PLUGIN, REPO
from verify_style import MANAGER, SAVE, boot, character_save, select_character


class Lobby:
    def __init__(self, content=True):
        g = self.g = boot((REPO / "mhgu/main.elf").read_bytes(), None, ("registry",))
        if content:
            exports = g.load(PLUGIN, 0x9200000)
            for hook in ("forge_onLoad", "forge_onInit"):
                g.run(exports[hook], MANAGER)

        self.manager = g.alloc(40100)
        self.equipment = self.manager + 124
        g.put(0x1885B58, self.manager)
        g.cpu.mem_write(self.equipment + 28, struct.pack("<HH", 7, 1))
        self.select(0x1001 if content else None)

        self.archive, self.trial, self.phantom, self.stock = (g.alloc(560) for _ in range(4))
        for resource in (self.archive, self.trial, self.phantom, self.stock):
            g.put(resource + 80, 1)
        manager, vtable, loader, lookup = (g.alloc(n) for n in (4, 64, 4, 4))
        g.put(0x2126A64, manager)
        g.put(manager, vtable)
        g.put(vtable + 48, loader)
        g.put(vtable + 56, lookup)
        self.requests = []
        self.unavailable = None
        g.stub(loader, self.load)
        self.native_mesh = 0
        self.native_models = {}
        weapon_key = self.cache_key(20415)
        g.stub(lookup, lambda mgr, method, crc, kind: self.native_models.get(
            (crc, kind), self.native_mesh if (crc, kind) == weapon_key else 0
        ))
        self.binds = []
        self.part_requests = []
        self.tickets = {}
        self.ticket_opens = []
        self.stat_owners = []
        g.cpu.hook_add(UC_HOOK_CODE, lambda cpu, *_: self.part_requests.append(
            tuple(cpu.reg_read(reg) for reg in (arm.UC_ARM_REG_R0, arm.UC_ARM_REG_R1, arm.UC_ARM_REG_R2))
        ), begin=0x2899FC, end=0x2899FC)
        self.stub(0x1529A8, self.open_ticket)
        self.releases = []
        self.stub(0x152F6C, lambda mgr, ticket, actor, *_: self.releases.append((ticket, actor)))
        self.stub(0x3F8634, lambda *_: 0)
        self.stub(0x13EFF80, lambda guard, *_: int(not g.get(guard)))
        self.stub(0x13EFF8C, lambda guard, *_: g.put(guard, 1))
        for entry in (0x303754, 0x53A058):
            self.stub(entry, lambda *_: 0)
        # GU's actual table lookup and live part dispatch read these equipment rows.
        methods, number = g.alloc(256), g.alloc(4)
        g.put(methods + 48, number)
        g.stub(number, lambda row, *_: g.get(row + 4))
        rows = {}

        def equipment_row(manager, record, *_):
            number = g.half(record + 6)
            if number not in rows:
                row = rows[number] = g.alloc(8)
                g.put(row, methods)
                g.put(row + 4, number)
            return rows[number]

        for entry in (0x13F03C, 0x13F060):
            self.stub(entry, equipment_row)

        # Supply resource results and skip unrelated visual and sound work.
        # Keep GU's part state machine, resource fields and bind entry live.
        for address in (0x3F8398, 0x287128, 0x13F554, 0x13F594, 0x13F5D4, 0x286C2C, 0x286E28,
                        0x287024, 0x28799C, 0x53A7F4, 0x53A8A4, 0x53A958, 0x957480, 0x957400, 0x887648, 0x887660):
            self.stub(address, lambda *_: 0)
        self.stub(0x13EFF20, lambda dst, n, byte, *_:
                  g.cpu.mem_write(dst, bytes([byte & 255]) * n))

    def cache_key(self, resource_id):
        table = 0x15A0CE0 + 8 * resource_id
        return self.g.get(table), self.g.get(table + 4)

    def open_ticket(self, manager, archive_case, group, number):
        self.ticket_opens.append((archive_case, group, number))
        return self.ticket(archive_case, group, number)

    def ticket(self, archive_case, group, number):
        key = (archive_case, group, number)
        if key not in self.tickets:
            self.tickets[key] = self.g.alloc(128)
            self.g.put(self.tickets[key] + 80, 1)
        return self.tickets[key]

    def stub(self, address, callback):
        g = self.g
        if address in g.traps:
            g.cpu.hook_del(g.traps.pop(address))
        g.stub(address, callback)

    def select(self, equipment):
        saved = json.loads(character_save({}))
        saved["data"]["inventory"] = {
            "instances": {} if equipment is None else {"1": {"equipment": equipment, "upgrade": 0}},
            "equipped": None if equipment is None else 1,
            "sets": {},
        }
        self.g.files[SAVE] = json.dumps(saved).encode()
        select_character(self.g, 0)

    def load(self, manager, kind, name, flags):
        path = self.g.string(name)
        self.requests.append(path)
        if path == self.unavailable:
            return 0
        return {
            r"arc\frontier\magnet_spike": self.archive,
            r"weapon\frontier\magnet_spike\wk400": self.trial,
            r"weapon\frontier\magnet_spike\wk451": self.phantom,
        }[path]

    def hunter(self, role, member=0):
        g = self.g
        actor, part, hunter_vt, part_vt, dti, dti_entry, bind, noop = (
            g.alloc(n) for n in (14000, 5152, 1008, 96, 32, 4, 4, 4)
        )
        native_vt = 0x1748974 if role else 0x1749A88
        g.cpu.mem_write(hunter_vt, bytes(g.cpu.mem_read(native_vt, 1008)))
        g.stub(noop, lambda *_: 0)
        for offset in (136, 200, 320, 700, 704):
            g.put(hunter_vt + offset, noop)
        g.put(actor, hunter_vt)
        equipment = self.manager + 7004 + 1376 * member if member else self.equipment
        g.cpu.mem_write(actor + 4177, bytes([member]))
        g.put(actor + 5060, equipment)
        g.put(actor + 5064, role)
        g.put(actor + 5072, 3)  # Native hunter tick now updates its parts.
        g.put(self.manager + 28 + 4 * member, actor)
        if member:
            g.run(0x26FDE8, equipment, 1)
        g.run(0x26FD90, equipment, actor)
        # 288248 uses the hunter itself as the body (slot 0).
        g.put(actor + 9092, actor)
        g.put(actor + 4984, 1)
        g.put(actor + 4992, 0xffffffff)
        g.put(hunter_vt + 88, bind)
        g.put(actor + 9120, part)
        g.put(part, part_vt)
        g.put(part_vt + 20, dti_entry)
        g.put(part_vt + 88, bind)
        g.put(dti + 28, g.get(0x1887CE4))
        g.stub(dti_entry, lambda *_: dti)
        g.stub(bind, self.bind)
        g.put(part + 48, actor)
        g.put(part + 4984, 1)
        g.put(part + 4992, 0xffffffff)
        return actor, part

    def bind(self, part, mesh, *_):
        if mesh:
            self.binds.append((part, mesh))
        self.g.put(part + 240, mesh)

    def update(self, actor, frames=8):
        for _ in range(frames):
            self.g.run(0x27B9C8, actor)

    def mesh(self, part):
        return self.g.get(part + 240)

    def receive_peer_equipment(self, equipment=0x1001):
        g = self.g
        packet = g.alloc(1472)
        g.put(0x18843F0, g.alloc(0x16280))
        # netPlData::201DE8/201498 serialize the seven gear records and
        # appearance bytes, while the 26E354-initialized +1292 stays local.
        self.stub(0xE1404, lambda stats, *_: stats)
        self.stub(g.originals[0xE15F4], lambda *_: 0)
        g.run(0x26E354, packet + 8)
        g.cpu.mem_write(packet + 8 + 24, bytes(g.cpu.mem_read(self.equipment + 24, 7 * 44)))
        g.cpu.mem_write(packet + 8 + 1236, bytes(g.cpu.mem_read(self.equipment + 1236, 12)))
        assert g.get(packet + 8 + 1292) == 0
        if equipment:
            g.put(packet + 1400, 0x98000000 | (equipment << 1))
        for address in (0x26E580, 0x4D31E8, 0x4D399C, 0x26FC24, 0xE174C, 0x561F44):
            self.stub(address, lambda *_: 0)
        self.stub(0x26FC24, lambda eq, *_: self.stat_owners.append(g.get(eq + 1292)))
        self.stub(0x22D8B4, lambda manager, member, *_: int(member == 1))
        # Only isolate stat copying. Let 26E600 copy the appearance and actor fields.
        self.stub(g.originals[0xE175C],
                  lambda dst, src, *_: g.cpu.mem_write(dst, bytes(g.cpu.mem_read(src, 1232))))
        self.stub(0x13EFE3C, lambda dst, src, n, *_: g.cpu.mem_write(dst, bytes(g.cpu.mem_read(src, n))))
        g.run(0x202894, 0, packet, 1)


def verify_room_position():
    start = struct.pack("<3f", 10., -100., 30.)
    first = struct.pack("<3f", 120., 350., -40.)
    last = struct.pack("<3f", 130., 375., -45.)
    cases = {
        "sdk": start, "stock": start, "late": last, "newer": last, "retire": start,
        "replace": start, "ready": first, "corrected": last, "invalid": start,
        "rebind": first, "unequip": start,
    }
    for case, expected in cases.items():
        game = Lobby(content=case != "sdk")
        g = game.g
        if case == "stock":
            game.select(None)
        game.hunter(0)
        game.hunter(1)
        peer, _ = game.hunter(1, member=1)
        game.receive_peer_equipment(None)  # Retail great sword, no extension.
        vt = g.get(peer)
        g.put(vt + 136, 0x27C664)
        for offset in (164, 760):
            g.put(vt + offset, g.get(vt + 320))
        game.stub(0x258EF0, lambda *_: 0)
        packet = g.alloc(144)
        g.cpu.mem_write(peer + 64, start)
        g.cpu.mem_write(peer + 5076, b"\1")
        g.put(peer + 9472, 512 if case == "ready" else 0)

        def receive(position):
            g.cpu.mem_write(packet + 32, position)
            g.run(0x200A7C, packet, 1)

        receive(first)
        assert g.cpu.mem_read(peer + 64, 12) == (first if case == "ready" else start)
        g.run(0x2806E0, peer)
        if case == "late":
            receive(last)
        if case == "invalid":
            receive(struct.pack("<3f", 20., float("nan"), 30.))
        if case == "rebind":
            g.run(0x26FD90, g.get(peer + 5060), peer)
        if case == "unequip":
            game.select(None)
        if case == "retire":
            g.run(0x2776D4, game.manager, 1)
        if case == "replace":
            peer, _ = game.hunter(1, member=1)
            g.cpu.mem_write(peer + 64, start)
            g.cpu.mem_write(peer + 5076, b"\1")
        g.put(peer + 9472, 512)
        if case == "newer":
            receive(last)
        if case == "corrected":
            g.cpu.mem_write(peer + 5248, last)
            g.run(0x280548, peer, 0)
        g.run(0x2806E0, peer)
        assert g.cpu.mem_read(peer + 64, 12) == expected, case
        g.cpu.mem_write(peer + 64, start)
        g.run(0x2806E0, peer)
        assert g.cpu.mem_read(peer + 64, 12) == start, case


def verify_peer_refresh():
    game = Lobby()
    g = game.g
    peer, part = game.hunter(1, member=1)
    room = g.get(peer + 5060)
    game.native_mesh = game.stock
    assert g.run(0x2899FC, peer, 7, 1) == 1
    game.receive_peer_equipment()
    assert game.stat_owners == [peer] and g.get(room + 1292) == peer, "peer equipment copy lost its live hunter"
    assert g.get(peer + 9344) == 1
    game.update(peer, 1)
    assert g.get(peer + 9344) == 1, "refresh consumed while weapon was busy"
    assert game.part_requests == [(peer, 7, 1)]
    # A newer identity supersedes the first packet before GU can dispatch it.
    game.receive_peer_equipment(0x1002)
    game.update(peer, 24)
    assert game.mesh(part) == game.phantom and (part, game.trial) not in game.binds
    assert game.part_requests.count((peer, 7, 1)) == 2  # initial load and one equipment change
    assert game.binds.count((part, game.phantom)) == 1, game.binds

    # Returning to retail during a busy request also delivers the new selection.
    assert g.run(0x2899FC, peer, 7, 1) == 1
    game.receive_peer_equipment(None)
    game.update(peer, 1)
    assert g.get(peer + 9344) & 1
    game.update(peer, 24)
    assert game.mesh(part) == game.stock and g.get(peer + 9344) == 0
    assert g.get(room + 1292) == peer


def verify_late_packet_and_slot_reuse():
    game = Lobby()
    g = game.g
    actor, part = game.hunter(1, member=1)
    room = g.get(actor + 5060)
    game.native_mesh = game.stock
    assert g.run(0x2899FC, actor, 7, 1) == 1
    game.update(actor)
    assert game.binds == [(part, game.stock)] and not game.requests
    game.receive_peer_equipment(None)
    assert g.get(room + 1292) == 0
    game.receive_peer_equipment()
    game.update(actor)
    assert game.binds == [(part, game.stock), (part, game.trial)]
    game.receive_peer_equipment()
    game.update(actor)
    assert game.part_requests.count((actor, 7, 1)) == 2
    assert game.binds.count((part, game.trial)) == 1

    # The outgoing hunter still has a request in flight when its slot retires.
    assert g.run(0x2899FC, actor, 7, 1) == 1
    g.run(0x2776D4, game.manager, 1)
    assert not g.run(0x26FDDC, room)
    for equipment in (0x1002, None, 0x1002):
        game.receive_peer_equipment(equipment)
        assert game.stat_owners[-1] == 0 and g.get(actor + 9344) == 0
    game.update(actor)
    assert (part, game.phantom) not in game.binds, "outgoing hunter used replacement profile"
    replacement, new_part = game.hunter(1, member=1)
    assert g.get(room + 1292) == replacement
    assert g.run(0x2899FC, replacement, 7, 1) == 1
    game.update(replacement)
    assert game.mesh(new_part) == game.phantom

    # The same received bytes with no equipment provider follow GU's writer.
    native = Lobby(content=False)
    actor, _ = native.hunter(1, member=1)
    native.receive_peer_equipment()
    assert native.stat_owners == [0] and native.g.get(actor + 9344) == 0
    assert not native.requests


def verify_armor_change():
    game = Lobby()
    g = game.g
    peer, _ = game.hunter(1, member=1)
    room = g.get(peer + 5060)
    game.receive_peer_equipment()
    game.update(peer, 10)
    body_record = room + 24 + 2 * 44
    g.cpu.mem_write(body_record + 4, struct.pack("<HH", 2, 11))
    # Run 26E964's real actor/back-reference and dirty-bit path.
    game.stub(0x26EC84, lambda *_: 0)
    game.stub(0x26F024, lambda *_: 0)
    g.run(0x26E964, room, body_record, 0, 1)
    assert g.get(peer + 9344) == 4
    first = game.ticket(42, 0, 11)
    g.put(first + 80, 0)
    body_key = g.run(0x286658, peer, 0, 0, 0)
    game.native_models[game.cache_key(body_key + 11)] = game.stock
    game.native_models[game.cache_key(body_key + 12)] = game.phantom
    game.update(peer, 3)
    assert g.get(peer + 4984) == 2 and not game.mesh(peer)
    g.cpu.mem_write(body_record + 6, struct.pack("<H", 12))
    g.run(0x26E964, room, body_record, 0, 1)
    game.update(peer, 3)
    assert g.get(peer + 9344) == 4
    assert [r for r in game.part_requests if r[1] == 0] == [(peer, 0, 11)]
    g.put(first + 80, 1)
    game.update(peer, 24)
    assert [r for r in game.part_requests if r[1] == 0] == [(peer, 0, 11), (peer, 0, 12)]
    assert game.mesh(peer) == game.phantom and g.get(peer + 9344) == 0


def verify_rebuilt_hunter():
    # Run the original lobby constructor's equipment application for a second
    # hunter. Retain the real face/hair scheduling, armor dirty bits, ARC
    # readiness and mesh lookup by native resource key.
    for content in (False, True):
        game = Lobby(content=content)
        g = game.g
        quest, _ = game.hunter(0)
        actor, weapon = game.hunter(1, member=1)
        eq = g.get(actor + 5060)
        if content:
            game.receive_peer_equipment()
        for index, category in enumerate((7, 1, 2, 3, 4, 5, 6)):
            g.cpu.mem_write(eq + 28 + 44 * index, struct.pack("<HH", category, 9))
        g.cpu.mem_write(eq + 1242, bytes([2, 3]))
        for entry in (0x26EC84, 0x26EE54, 0x26F024, 0x286318):
            game.stub(entry, lambda *_: 0)
        parts = [actor] + [g.alloc(5152) for _ in range(6)]
        for slot, part in enumerate(parts[1:], 1):
            g.put(actor + 9092 + 4 * slot, part)
            g.put(part, g.get(weapon))
            g.put(part + 48, actor)
            g.put(part + 4984, 1)
            g.put(part + 4992, 0xffffffff)
        g.run(0x276478, 0, actor, eq)
        numbers = [9] * 5 + [2, 3]
        resources = [g.alloc(160) for _ in numbers]
        for slot, (number, resource) in enumerate(zip(numbers, resources)):
            key = g.run(0x286658, actor, 0, slot, number)
            game.native_models[game.cache_key(key)] = resource
        body_ticket = game.ticket(42, 0, 9)
        g.put(body_ticket + 80, 0)
        game.update(actor, 1)
        tickets = [g.get(actor + 9796 + (16 + slot) * 4) for slot in range(7)]
        assert all(tickets)
        # The body must still be loading when face and hair are ready.
        assert tickets[0] == body_ticket and g.get(actor + 4984) == 2
        game.update(actor, 12)
        assert not game.binds and g.get(parts[5] + 4984) == g.get(parts[6] + 4984) == 3
        g.put(body_ticket + 80, 1)
        game.update(actor, 16)
        assert all(game.mesh(part) == res for part, res in zip(parts, resources))
        for slot, number in enumerate(numbers):
            assert game.part_requests.count((actor, slot, number)) == 1
        assert all(owner != quest for owner, _, _ in game.part_requests)
        assert not game.releases
        assert all(game.ticket_opens.count((42, slot, 9)) == 1 for slot in range(5))
        assert game.ticket_opens.count((43, 2, 2)) == game.ticket_opens.count((43, 1, 3)) == 1
        assert all(game.binds.count(pair) == 1 for pair in zip(parts, resources))


def verify_first_bind():
    game = Lobby()
    g = game.g
    quest, quest_part = game.hunter(0)
    assert g.run(0x2899FC, quest, 7, 1) == 1
    game.update(quest)
    assert game.mesh(quest_part) == game.trial

    game = Lobby()
    g = game.g
    actor, part = game.hunter(1)
    game.native_mesh = game.stock
    g.put(game.archive + 80, 0)
    g.put(game.trial + 80, 0)
    assert g.run(0x2899FC, actor, 7, 1) == 1
    g.thread += 4
    game.update(actor, 8)
    assert g.get(part + 4984) == 3 and not game.binds
    g.put(game.archive + 80, 1)
    game.update(actor, 8)
    assert g.get(part + 4984) == 3 and not game.binds
    g.put(game.trial + 80, 1)
    game.update(actor, 16)
    g.thread -= 4
    game.update(actor)
    assert game.binds == [(part, game.trial)] and game.mesh(part) == game.trial
    assert game.part_requests == [(actor, 7, 1)] and not game.releases
    assert game.requests == [r"arc\frontier\magnet_spike", r"weapon\frontier\magnet_spike\wk400"]

    for content, custom_flags, stock_available in ((False, 0, True), (False, 0, False), (True, 0x10, True)):
        game = Lobby(content=content)
        g = game.g
        actor, part = game.hunter(1)
        g.put(game.trial + 80, custom_flags)
        game.native_mesh = game.stock if stock_available else 0
        assert g.run(0x2899FC, actor, 7, 1) == 1
        game.update(actor, 32)
        assert game.mesh(part) == game.native_mesh and g.get(part + 4984) == 1
        assert game.part_requests == [(actor, 7, 1)] and not game.releases
        if not content:
            assert not game.requests

    for path in (r"arc\frontier\magnet_spike", r"weapon\frontier\magnet_spike\wk400"):
        game = Lobby()
        g = game.g
        actor, part = game.hunter(1)
        game.native_mesh = game.stock
        game.unavailable = path
        assert g.run(0x2899FC, actor, 7, 1) == 1
        game.update(actor, 24)
        assert game.mesh(part) == game.stock and game.requests.count(path) == 1
        assert game.part_requests == [(actor, 7, 1)]


if __name__ == "__main__":
    verify_room_position()
    print("GU lobby: deferred position, native corrections, replacement and stock fallback passed")
    verify_peer_refresh()
    verify_late_packet_and_slot_reuse()
    verify_armor_change()
    verify_rebuilt_hunter()
    verify_first_bind()
    print("GU room equipment ownership, busy refresh, armor handoff and single first bind passed")
