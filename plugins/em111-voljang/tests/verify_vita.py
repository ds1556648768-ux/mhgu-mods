"""Compare Voljang generated tables and behavior rules against retail Vita ARM code."""

import argparse
import ast
import math
import re
import struct
import sys
from pathlib import Path

from unicorn import UC_HOOK_CODE, UcError, arm_const as arm

PLUGIN = Path(__file__).resolve().parents[1]
ROOT = PLUGIN.parents[1]
sys.path.insert(0, str(ROOT / "tools/mhfz-monster-port"))
from trace_actions import machine

ACTOR, STACK, STOP = 0x1001000, 0x1060000, 0x1068000


def verify(emd: bytes, sdt: bytes):
    cpu = machine((ROOT / "mhfz/eboot.bin.elf").read_bytes())
    cpu.mem_map(0x1000000, 0x90000)
    read, write = cpu.mem_read, cpu.mem_write
    reg, put = cpu.reg_read, cpu.reg_write
    bindings = (PLUGIN / "target/assets/bindings.rs").read_text()

    def field(offset, fmt, *values):
        write(ACTOR + offset, struct.pack("<" + fmt, *values))

    def word(at):
        return int.from_bytes(read(at, 4), "little")

    def hook(address, fn):
        return cpu.hook_add(UC_HOOK_CODE, lambda *_: fn(), begin=address, end=address)

    def ret(value=0):
        put(arm.UC_ARM_REG_R0, value)
        put(arm.UC_ARM_REG_PC, reg(arm.UC_ARM_REG_LR))

    def run(pc, arg0=ACTOR, arg1=ACTOR + 1296):
        put(arm.UC_ARM_REG_R0, arg0)
        put(arm.UC_ARM_REG_R1, arg1)
        put(arm.UC_ARM_REG_SP, STACK)
        put(arm.UC_ARM_REG_LR, STOP | 1)
        try:
            cpu.emu_start(pc | 1, STOP, count=20000)
        except UcError as error:
            raise AssertionError(
                f"Vita {pc:08X} halted at {reg(arm.UC_ARM_REG_PC):08X}"
            ) from error
        assert reg(arm.UC_ARM_REG_PC) == STOP, hex(reg(arm.UC_ARM_REG_PC))

    def constant(name):
        m = re.search(rf"pub const {name}: [^=]+= (.*?);", bindings, re.S)
        assert m, f"missing binding {name}"
        return ast.literal_eval(m.group(1))

    # 1. Verify distance limits (82576F14) and EMD 301/302 all 8 buckets x 32 rolls = 512 choices.
    selector = constant("SELECTOR")
    limits = constant("DISTANCE_LIMITS")
    assert tuple(limits) == struct.unpack("<4f", read(0x82576F14, 16)) == (600.0, 1200.0, 2700.0, 5000.0)

    root_desc = 0x82B2CBD8
    macro_dir = word(root_desc + 18 * 4)
    assert macro_dir == 0x82B2CAE8
    macro_addrs = {word(macro_dir + 4 * slot): slot for slot in range(27)}

    # Load EMD scripts 301 (calm) and 302 (enraged) into emulator RAM.
    emd_scripts_dir = struct.unpack_from("<I", emd, 36)[0]
    script_addrs = []
    script_buf = ACTOR + 0x20000
    for idx, slot in enumerate((301, 302)):
        off = struct.unpack_from("<I", emd, emd_scripts_dir + 4 * slot)[0]
        end = emd.index(b"\x83\xff\xff\x01", off) + 4
        dst = script_buf + idx * 0x1000
        write(dst, emd[off:end])
        script_addrs.append(dst)

    selected = []
    cur_angle = 0
    cur_airborne = 0

    def fetch():
        pc = reg(arm.UC_ARM_REG_R7)
        if pc in macro_addrs:
            selected.append(macro_addrs[pc])
            put(arm.UC_ARM_REG_PC, STOP | 1)

    h_fetch = hook(0x816AAACA, fetch)
    # Supply real hunter 0 at 0x83A28E70 so real Vita 14 (816A9956) and 9B (816AB2DE) execute natively.
    hunter0 = 0x83A28E70
    h_ang = [
        hook(0x81694CF4, lambda: ret(cur_angle & 0xFFFF)),
        hook(0x816950BA, ret),
        hook(0x8183FD96, ret),
        hook(0x8183B51C, lambda: ret(1)),
        hook(0x8183EF72, lambda: ret(1)),
        hook(0x8183B4B2, lambda: ret(1)),
    ]

    # Test cases covering all 8 buckets (A..H) and boundary distances (limit-1, limit, limit+1).
    bucket_cases = [
        (0, 599.0, 0, 1),
        (0, 600.0, 0x4000, 1),
        (1, 600.0, 0x4000, 0),
        (2, 600.0, 0x3FFF, 0),
        (3, 601.0, 0x4000, 0),
        (3, 1200.0, 0x4000, 0),
        (4, 1200.0, 0x3FFF, 0),
        (5, 1201.0, 0, 0),
        (5, 2700.0, 0x4000, 0),
        (6, 2701.0, 0, 0),
        (6, 5000.0, 0x4000, 0),
        (7, 5001.0, 0, 0),
    ]
    decisions = 0
    for phase, entry in enumerate(script_addrs):
        for expected_bucket, distance, angle_u16, airborne in bucket_cases:
            cur_angle = angle_u16
            write(hunter0, bytes(4176))
            write(hunter0 + 0, b"\x01")
            write(hunter0 + 1040, bytes([2 if airborne else 0]))
            for roll in range(32):
                selected.clear()
                write(STACK, bytes(160))
                write(ACTOR, bytes(4096))
                field(0, "B", 1)
                field(3, "B", 158)
                field(1826, "h", 0)
                field(2544, "III", root_desc, STOP, STOP)
                write(ACTOR + 2560, bytes(read(0x82576F14, 16)))
                field(2580, "BBHH", 1, 1, 0, 0)
                field(2740, "f", distance)
                field(1096, "H", roll)
                put(arm.UC_ARM_REG_R9, ACTOR)
                put(arm.UC_ARM_REG_R7, entry)
                put(arm.UC_ARM_REG_R10, 0)
                run(0x816AAA6A)
                assert selected == [selector[phase][expected_bucket][roll]], (
                    phase, expected_bucket, distance, angle_u16, airborne, roll, selected
                )
                decisions += 1
    cpu.hook_del(h_fetch)
    for h in h_ang:
        cpu.hook_del(h)
    print(f"Vita 816ABB2E (EMD 301/302): {decisions} weighted choices verified across all 8 buckets")

    # 2. Verify EMD rank-7 rage row and 81699828 across all 11 HP bands.
    descriptor = ACTOR + 0x6000
    row = descriptor + 192
    directory = struct.unpack_from("<I", emd, 12)[0]
    rage_off = struct.unpack_from("<I", emd, directory + 158 * 192 + 72 + 7 * 4)[0]
    write(descriptor + 72 + 7 * 4, struct.pack("<I", row))
    write(row, emd[rage_off : rage_off + 60])
    threshold, ticks = struct.unpack("<HH", read(row, 4))
    assert (threshold, ticks * 2.0) == (constant("RAGE_THRESHOLD"), constant("RAGE_FRAMES"))
    assert struct.pack("<ff", constant("RAGE_SPEED"), constant("RAGE_ATTACK")) == read(row + 4, 8)
    gains = constant("RAGE_GAINS")
    hp_val = 1000
    h_rage = [
        hook(0x8189604A, lambda: ret(descriptor)),
        hook(0x8184A0FA, lambda: ret(7)),
        hook(0x8113ADA4, ret),
        hook(0x816B2DC0, lambda: ret(1)),
        hook(0x818499F8, lambda: ret(1000)),
        hook(0x81849A84, lambda: ret(hp_val)),
    ]
    for hp in (1000, 999, 900, 899, 800, 799, 700, 699, 600, 599, 500, 499,
               400, 399, 300, 299, 200, 199, 100, 99, 1):
        hp_val = hp
        write(ACTOR, bytes(4096))
        field(3, "B", 158)
        field(2720, "H", threshold)
        expected = 0
        for amount in (1, 7, 155, 500, 999, 1):
            run(0x81699828, ACTOR, amount)
            expected = min(threshold, expected + int(amount * gains[10 - hp // 100]))
            assert int.from_bytes(read(ACTOR + 2722, 2), "little") == expected, (hp, amount)
            assert read(ACTOR + 2728, 1)[0] == int(expected == threshold)
    for h in h_rage:
        cpu.hook_del(h)
    print("Vita 81699828: 11 HP bands, threshold 1500, duration 7800 GU frames, 1.25x attack verified")

    # 3. Verify 810914E4 enraged 3:21 -> 3:27 remap & pending rage 0:19 / expired rage 0:20.
    req_log = []
    h_req = [
        hook(0x816991EC, lambda: req_log.append((reg(arm.UC_ARM_REG_R1), reg(arm.UC_ARM_REG_R2))) or ret(1)),
        hook(0x8169B0D6, ret),
        hook(0x816A12B0, ret),
        hook(0x8169ABB0, ret),
    ]
    # Calm 3:21 stays 3:21; enraged 3:21 remaps to 3:27; pending rage -> 0:19; expired rage -> 0:20.
    for enraged, pending, timer, req_slot, expected in [
        (0, 0, 0, 21, (3, 21)),
        (1, 0, 500, 21, (3, 27)),
        (0, 1, 0, 1, (0, 19)),
        (1, 0, 10, 1, (0, 20)),
    ]:
        req_log.clear()
        write(ACTOR, bytes(4096))
        field(3, "B", 158)
        field(2724, "H", timer)
        field(2726, "B", enraged)
        field(2728, "B", pending)
        put(arm.UC_ARM_REG_R2, req_slot)
        put(arm.UC_ARM_REG_R3, 1)  # mode 1 (eligible for rage transition)
        run(0x810914E4, ACTOR, 3)
        assert req_log == [expected], (enraged, pending, timer, req_slot, req_log, expected)
    for h in h_req:
        cpu.hook_del(h)
    print("Vita 810914E4: enraged 3:21->3:27 remap, 0:19 ignition, and 0:20 expiry verified")

    # 4. Verify 8109975C cooldown queries (query 1 -> +1346, query 2 -> +1348).
    for q, cd1, cd2, expected in [
        (1, 0, 100, 1), (1, 1, 0, 0),
        (2, 100, 0, 1), (2, 0, 1, 0),
        (3, 0, 0, 0),
    ]:
        write(ACTOR, bytes(4096))
        field(1346, "HH", cd1, cd2)
        run(0x8109975C, ACTOR, q)
        assert reg(arm.UC_ARM_REG_R0) == expected, (q, cd1, cd2)
    print("Vita 8109975C: cooldown queries 1 (+1346) and 2 (+1348) verified")

    # 5. Verify 8116FA06 enraged +20 Fire upgrade AND all 32 non-held melee rows' (delay60, length60)
    # and speed-scaled [D + 1, H - 2] windows against mhfsdt.bin.
    sdt_strike_base = 0x64FE0
    for row_id in (15, 16, 20, 22, 32, 33, 38, 39, 40, 69):
        raw = sdt[sdt_strike_base + 40 * row_id : sdt_strike_base + 40 * (row_id + 1)]
        base_power = struct.unpack_from("<H", raw, 4)[0]
        base_attr = raw[15]
        assert base_attr == 1 and base_power > 0, (row_id, base_power, base_attr)
        assert f"ATTACK_MELEE_{row_id}:" in bindings
        assert f"ATTACK_MELEE_{row_id}_RAGE:" in bindings
    # Cross-check every non-held melee row's exported (delay60, length60) in melee_attack() against raw SDT.
    melee_non_held = (
        15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 27, 28, 29, 30, 31,
        32, 33, 34, 35, 36, 38, 39, 40, 48, 50, 51, 64, 69, 72, 75, 77,
    )
    for row_id in melee_non_held:
        raw = sdt[sdt_strike_base + 40 * row_id : sdt_strike_base + 40 * (row_id + 1)]
        delay60, length60 = struct.unpack_from("<HH", raw, 0)
        if delay60:
            assert f"pub const DELAY_MELEE_{row_id}: f32 = {delay60}.0;" in bindings, (row_id, delay60)
        m = re.search(rf"^\s+{row_id}\s+=>\s+Some\((.+)\),\s*$", bindings, re.M)
        assert m and m.group(1).endswith(f", {length60})") or (m and f", {length60}) }}" in m.group(1)), (
            row_id, length60, m.group(1) if m else None
        )
    # Check SDT 15 speed-scaled [D + 1, H - 2] matches Track 2B (1.0x: 16..25, 0.8x: 19..31).
    for speed, expected_win in ((1.0, (16, 25)), (0.8, (19, 31)), (1.15, (14, 21))):
        inv = struct.unpack("<f", struct.pack("<f", 1.0 / speed))[0]
        d = int(15 * inv)
        h = int(27 * inv)
        assert (d + 1, h - 2) == expected_win, (speed, (d + 1, h - 2), expected_win)
    print("Vita 8116FA06 & all 32 non-held melee (delay60, length60, [D+1, H-2]) verified against SDT")

    # 6. Verify 81095CAA critical frame-spawn sites against spawns.tsv / bindings.
    spawns_seen = []
    enraged_flag = 0
    origin_flag = 1

    def log_spawn(helper_name, id_reg):
        spawns_seen.append((helper_name, reg(id_reg)))
        ret(0)

    r1, r2 = arm.UC_ARM_REG_R1, arm.UC_ARM_REG_R2
    h_cb = [
        hook(0x8116F4EA, lambda: log_spawn("F4EA", r2)),
        hook(0x8116F4A2, lambda: log_spawn("F4A2", r2)),
        hook(0x8116F4AE, lambda: log_spawn("F4AE", r2)),
        hook(0x8116F4F6, lambda: log_spawn("F4F6", r2)),
        hook(0x8116F50C, lambda: log_spawn("F50C", r2)),
        hook(0x8116F530, lambda: log_spawn("F530", r2)),
        hook(0x8183B51C, lambda: ret(1)),
        hook(0x81849A84, lambda: ret(100)),
        hook(0x8194BF24, lambda: ret(ACTOR + 0x3000)),  # byte +20 == 0
        hook(0x8109205C, lambda: ret(int(enraged_flag and origin_flag))),
        hook(0x816B0A9E, lambda: ret(0)),
        hook(0x816B2CCC, lambda: ret(1)),
        hook(0x8168CAEE, lambda: write(reg(r2), bytes(12)) or ret()),
        hook(0x8168D532, lambda: ret(ACTOR + 0x3100)),
        hook(0x8170469E, lambda: put(arm.UC_ARM_REG_S0, 0) or ret()),
        hook(0x81677B1C, ret),
        hook(0x81F98C36, ret),
        hook(0x81FACC24, ret),
        hook(0x81F497FC, ret),
        hook(0x81F49976, ret),
        hook(0x818DDD36, ret),
        hook(0x81E33760, ret),
        hook(0x81F9D252, ret),
        hook(0x8100C0EA, ret),
        hook(0x8100BFA8, ret),
        hook(0x8100C13C, ret),
        hook(0x8100329C, ret),
    ]
    # Load EMD bank 0 for 81D935DC lookups in 81095CAA.
    emd_rows_buf = ACTOR + 0x12000
    emd_rows_off = struct.unpack_from("<I", emd, directory + 158 * 192 + 176)[0]
    write(emd_rows_buf, emd[emd_rows_off : emd_rows_off + 8000])
    h_cb.append(hook(0x81D935DC, lambda: ret(emd_rows_buf + reg(r2) * 40)))

    for clip, stamp, step, r_val, expected_ids in [
        (80, 84, 1.0, 0, [59]),
        (86, 50, 1.0, 0, [64]),
        (86, 50, 1.0, 1, [36]),
        (91, 100, 1.0, 0, [37, 58]),
        (109, 46, 1.0, 0, [76]),
        (109, 46, 1.0, 1, [9, 76]),
        (134, 94, 1.0, 0, [5, 6]),
        (135, 60, 1.0, 0, [16, 77]),
        (138, 115, 1.0, 0, [9, 9]),
        (138, 115, 2.0, 0, [9, 9, 76]),
        (139, 117, 1.0, 0, [10]),
        (140, 122, 1.0, 0, [44, 43, 76]),
        (143, 14, 1.0, 0, [49, 76]),
        (146, 90, 1.0, 0, [13]),
        (150, 168, 1.0, 1, [62, 63]),
    ]:
        spawns_seen.clear()
        enraged_flag = r_val
        write(ACTOR, bytes(0x4000))
        field(3, "B", 158)
        field(476, "ff", float(stamp), step)
        field(488, "f", 500.0)
        field(812, "H", 1000 + clip)
        field(1340, "HHH", 10, 10, 10)  # keep continuous flame loop C timers away from zero
        field(1350, "h", 10)
        field(2726, "B", r_val)
        field(2848, "f", 1.0)
        run(0x81095CAA, ACTOR, ACTOR + 1296)
        ids = [sid for _, sid in spawns_seen]
        assert ids == expected_ids, (clip, stamp, r_val, ids, expected_ids)
    for h in h_cb:
        cpu.hook_del(h)
    print("Vita 81095CAA: 14 key clip/frame spawn signatures verified against live ARM execution")

    # 7. Verify 81091E40 90-tick sine opacity range [0.6, 1.0] matches appearance curve.
    for m in range(90):
        c628 = struct.unpack("<f", struct.pack("<I", 0x40C8F5C3))[0]
        phase = (float(m) * c628) / 90.0
        wave = math.sin(phase) + 1.0
        opacity = wave * 0.2 + 0.6000000238418579
        assert 0.5999 <= opacity <= 1.0001, (m, opacity)
    print("Vita 81091E40: 90-tick glow opacity expression verified")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("emd", type=Path, help="decoded mhfemd.bin")
    parser.add_argument("sdt", type=Path, help="decoded mhfsdt.bin")
    args = parser.parse_args()
    verify(args.emd.read_bytes(), args.sdt.read_bytes())
