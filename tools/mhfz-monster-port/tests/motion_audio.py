"""Replay generated monster sound timelines through the original Vita selector and dispatcher."""
import argparse
import ast
import re
import struct
import sys
from pathlib import Path

from unicorn import UC_HOOK_CODE, arm_const as arm

ROOT = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(ROOT / "tools/mhfz-monster-port"))
from trace_actions import machine


def read_timeline(bindings, function):
    timeline = bindings.split(f"pub fn {function}(", 1)[1].split("\n}", 1)[0]
    return {
        int(clip): ast.literal_eval(rows.replace("true", "True").replace("false", "False"))
        for clip, rows in re.findall(r"^ +(\d+) => &(\[.*\]),$", timeline, re.M)
    }


def verify(dat, bindings, supremacy=False):
    monster = 95 if supremacy else 146
    program = 254 if supremacy else 243
    normal = read_timeline(bindings, "motion_sounds")
    parameters = {(int(clip), int(i)): int(value) for clip, i, value in re.findall(
        r"^ +\((\d+), (\d+)\) => (-?\d+),$", bindings.partition("pub fn motion_sound_parameter(")[2], re.M)}
    awake = {clip: [(f, plus, param if plus and (param := parameters.get((clip, i), 0)) > 0 else cue, bone)
                    for i, (f, plus, cue, bone) in enumerate(rows)] for clip, rows in normal.items()}
    cpu = machine((ROOT / "research/mhfz/eboot.bin.elf").read_bytes())
    cpu.mem_map(0x1000000, 0x50000)
    actor, header, species, clips, data = (0x1001000, 0x1003000, 0x1004000, 0x1005000, 0x1006000)
    stack, stop = 0x1047000, 0x1048000
    write = cpu.mem_write
    reg = cpu.reg_read

    def put(address, value):
        write(address, struct.pack("<I", value))

    put(0x82BB48C0, header)
    put(header + 0x900, species)
    put(species + monster * 4, clips)
    write(actor + 3, bytes([monster]))
    write(actor + 16, bytes([1]))
    put(0x82C3B320, 0x1040000)
    put(actor + 2848, 0x3F800000)
    directory = struct.unpack_from("<I", dat, 0x8FC)[0]
    def relocate(source, target):
        nonlocal data
        for clip in range(200):
            offset, count = struct.unpack_from("<II", dat, source + 8 * clip)
            write(target + 8 * clip, struct.pack("<II", data if count else 0, count))
            if count:
                write(data, dat[offset:offset + count * 16])
                data += count * 16

    relocate(struct.unpack_from("<I", dat, directory + 4 * monster)[0], clips)
    if supremacy:
        alternate, other_clips = 0x1038000, 0x1039000
        source_dir, = struct.unpack_from("<I", dat, 0x5c0)
        owner, flags, table = struct.unpack_from("<HHI", dat, source_dir)
        assert (owner, flags) == (95, 1)
        put(header + 0x5c0, alternate)
        put(alternate, owner | flags << 16)
        put(alternate + 4, other_clips)
        relocate(table, other_clips)

    heard = []
    joint = 0
    def observe(_, pc, *__):
        nonlocal joint
        result = 0
        if pc in (0x81733142, 0x8183B51C):
            result = 1
        elif pc == 0x816B0A9E:
            result = int(reg(arm.UC_ARM_REG_R0) == monster and reg(arm.UC_ARM_REG_R1) == (9 if supremacy else 11))
        elif pc == 0x816A141A:
            result = 6
        elif pc == 0x8168CAEE:
            joint = reg(arm.UC_ARM_REG_R1)
        elif pc in (0x816A1844, 0x816A1ACA):
            frame, cue, bone = (reg(r) for r in (arm.UC_ARM_REG_R1, arm.UC_ARM_REG_R2, arm.UC_ARM_REG_R3))
            heard.append((frame, False, cue, bone))
        elif pc == 0x818DCBC2:
            assert (reg(arm.UC_ARM_REG_R0), reg(arm.UC_ARM_REG_R2)) == (6, program)
            frame = struct.unpack("<H", cpu.mem_read(reg(arm.UC_ARM_REG_SP) + 0x270, 2))[0]
            heard.append((frame, True, reg(arm.UC_ARM_REG_R1), joint))
        cpu.reg_write(arm.UC_ARM_REG_R0, result)
        cpu.reg_write(arm.UC_ARM_REG_PC, reg(arm.UC_ARM_REG_LR))

    for pc in (0x816B0A9E, 0x8183B51C, 0x816A141A, 0x8168CAEE, 0x816A1844, 0x816A1ACA, 0x818DCBC2):
        cpu.hook_add(UC_HOOK_CODE, observe, begin=pc, end=pc)

    def dispatch(clip, layer=0):
        heard.clear()
        write(actor + 812, struct.pack("<3H", 1000 + clip, 1200 + clip, 1400 + clip))
        for register, value in ((arm.UC_ARM_REG_R0, actor), (arm.UC_ARM_REG_R1, layer),
                                (arm.UC_ARM_REG_SP, stack), (arm.UC_ARM_REG_LR, stop | 1)):
            cpu.reg_write(register, value)
        cpu.emu_start(0x81D93B1D, stop, count=750000)
        assert reg(arm.UC_ARM_REG_PC) == stop
        return sorted(heard, key=lambda event: event[0])

    # Admit all events once to compare the bank, cue and bone of every row.
    gate = cpu.hook_add(UC_HOOK_CODE, observe, begin=0x81733142, end=0x81733142)
    for state, expected in ([(0, normal), (1, awake)] if supremacy else [(0, normal)]):
        write(actor + 0xcc7, bytes([state]))
        for clip in range(200):
            actual = dispatch(clip)
            if supremacy:
                for layer in (1, 2):
                    actual.extend(dispatch(clip, layer))
                actual.sort(key=lambda e: e[0])
            assert actual == expected.get(clip, []), (state, clip, actual, expected.get(clip))
    cpu.hook_del(gate)
    cases = ((120, 40, 50), (163, 60, 74), (168, 204, 216)) if supremacy else (
        (195, 20, 124), (8, 0, 48), (151, 0, 240), (177, 0, 518))
    for state, expected in ([(0, normal), (1, awake)] if supremacy else [(0, normal)]):
        write(actor + 0xcc7, bytes([state]))
        for clip, start, end in cases:
            for frame in range(start, end, 2):
                write(actor + 476, struct.pack("<4f", frame, 2, 0, 1000))
                assert dispatch(clip) == [e for e in expected[clip] if frame <= e[0] < frame + 2], (state, clip, frame)
    print(f"Vita species {monster}: {sum(map(len, normal.values()))} motion sound events in {len(normal)} clips")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("decoded_mhfdat", type=Path)
    parser.add_argument("bindings", type=Path, help="bindings.rs from the same monster build")
    parser.add_argument("--supremacy", action="store_true", help="check Doragyurosu variant 9 in both awakening states")
    args = parser.parse_args()
    verify(args.decoded_mhfdat.read_bytes(), args.bindings.read_text(), args.supremacy)


if __name__ == "__main__":
    main()
