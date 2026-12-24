"""ARM32 layout of combat::hit. Read the borrowed descriptor during bind."""
import struct

from unicorn import UC_HOOK_CODE, UC_HOOK_MEM_WRITE, arm_const as arm

HOOKS = (
    "begin_hunt", "enqueue", "expand", "attack_pass", "hurt_pass", "observe_hurt", "finish_pass",
    "target", "select_part", "weights", "physical", "deflection", "on_mark", "hitstop", "on_contact", "on_resolved", "on_monster",
    "on_part", "on_strike", "on_damage", "on_finish",
)
NATIVE, BEST_CUT, BEST_BLUNT, BEST_STUN = range(4)


def service(g):
    from verify_style import api_for
    return api_for(g, b"mhgu::HunterHitV1", b"HIT1")


def bind(g, style, **hooks):
    assert hooks.keys() <= set(HOOKS)
    descriptor = g.alloc(4 * len(HOOKS))
    for key, function in hooks.items():
        g.put(descriptor + 4 * HOOKS.index(key), function)
    return g.run(g.get(service(g)), style, descriptor)


def capture(g, receive):
    address = g.get(service(g))

    def watch(cpu, *_):
        table = cpu.reg_read(arm.UC_ARM_REG_R1)
        functions = struct.unpack(f"<{len(HOOKS)}I", cpu.mem_read(table, 4 * len(HOOKS)))
        receive(cpu.reg_read(arm.UC_ARM_REG_R0), {name: fn for name, fn in zip(HOOKS, functions) if fn})

    return g.cpu.hook_add(UC_HOOK_CODE, watch, begin=address, end=address)


def policy(g, priority=NATIVE, *, group=0, tag=0, targeted=False):
    p = g.alloc(44)
    g.cpu.mem_write(p, struct.pack("<I36xHBB", priority, tag, group, targeted))
    return p


def group_tag(g, p):
    tag, group, targeted = struct.unpack("<HBB", g.cpu.mem_read(p + 40, 4))
    return group, tag, bool(targeted)


def stun(g, p):
    return g.cpu.mem_read(p + 24, 1)[0] if g.get(p + 20) else None


def submit(g):
    return g.get(service(g) + 4)


def strike(g):
    return g.get(service(g) + 8)


def intersect(g, manager, hit, target, rows, count):
    # Snapshots at return would miss a temporary overwrite inside 16C0C0.
    status = g.get(target + 5160)
    regions = ((rows, count * 44 + 2), (status + 1280, 4),
               (manager + 28, 256 * 32), (manager + 8240, 64 * 32))
    writes = []

    def watch(cpu, access, address, size, *_):
        writes.append((hex(cpu.reg_read(arm.UC_ARM_REG_PC)), hex(address), size))

    hooks = [g.cpu.hook_add(UC_HOOK_MEM_WRITE, watch, begin=start, end=start + size - 1)
             for start, size in regions]
    try:
        g.run(0x16C0C0, manager, hit, target)
    finally:
        for hook in hooks:
            g.cpu.hook_del(hook)
    assert not writes, writes
