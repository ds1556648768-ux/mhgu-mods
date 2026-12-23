"""Compare every w11 gate with the Vita dispatcher and the shipped Cursor implementation."""
from functools import lru_cache
import itertools
import json
from pathlib import Path
import struct
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[1]
REPO = ROOT.parents[1]
sys.path.insert(0, str(REPO / "plugins/great-sword-extreme/tests"))
from verify_assets import Machine, MEM, arm


def verify(original):
    ftfa = (ROOT / "target/assets/tonfa.ftfa").read_bytes()
    nro = ROOT / "dist/tonfa/romfs/nativeNX/plugins/tonfa.nro"
    assert ftfa in nro.read_bytes()
    data = original.read_bytes()
    assert data[:4] == b"mhf\x1a", "provide the decoded mhfdat.bin"
    weights = struct.unpack_from("<I", data, 0x65c)[0] + 228 * 11 + 2
    attacks, = struct.unpack_from("<I", ftfa, 12)
    assert ftfa[:8] == struct.pack("<4sHH", b"FTFA", 3, 153)
    assert ftfa[attacks-4:attacks] == b"HZ" + data[weights:weights+2] == b"HZ\x00\x64"
    bank = struct.unpack_from("<I", data, 0x614)[0] + 8 * 11
    count, directory = struct.unpack_from("<II", data, bank)
    assert count == 153
    m = Machine(REPO / "research/mhfz/eboot.bin.elf", True)
    system, weapon, entry, row_addr, hunter, extension, cb = (
        MEM + n for n in (0x1000, 0x2000, 0x3000, 0x4000, 0x6000, 0x9000, 0xb000)
    )
    m.put(0x82BB48C0, system)
    m.put(system + 0x614, weapon)
    m.put(weapon + 8 * 11, 1)
    m.put(weapon + 8 * 11 + 4, entry)
    m.c.mem_write(hunter + 3, bytes([11]))
    m.c.mem_write(hunter + 820, bytes([1]))
    m.put(entry + 8, 1)
    m.put(entry + 12, row_addr)
    m.put(entry + 16, 1)
    m.put(entry + 20, row_addr)
    m.trap(0x8182B54E, lambda *_: 1)
    m.trap(0x81818BF8, lambda *_: extension)
    m.trap(cb, lambda *_: 0)
    finished = []
    m.trap(0x8182BA5C, lambda *_: finished.append(True))

    @lru_cache(maxsize=None)
    def expected(kind, row, step, cycle, frame, blend):
        m.c.mem_write(row_addr, row)
        m.c.mem_write(hunter + 3990, struct.pack("<3H", step + 1, cycle, 0))
        m.c.mem_write(hunter + 476, struct.pack("<f", frame))
        m.put(hunter + 516, int(blend != 0))
        m.put(hunter + 520, blend)
        if kind == 2:
            m.call(0x81816422, hunter, cb | 1)
            return m.c.mem_read(hunter + 3994, 1)[0], 0
        # 81815F30 opens and closes two independently latched windows.
        # Visit the same pose twice to settle an open and close crossed together.
        m.c.mem_write(extension + 28, bytes(16))
        for _ in range(2):
            m.c.reg_write(arm.UC_ARM_REG_R0, hunter)
            m.c.reg_write(arm.UC_ARM_REG_SP, MEM + 0x3ff000)
            m.c.emu_start(0x81815F31, 0x81816298, count=5000)
            assert m.c.reg_read(arm.UC_ARM_REG_PC) == 0x81816298
        a, b, c, d = struct.unpack("<4I", m.c.mem_read(extension + 28, 16))
        return a ^ b, c ^ d

    trace = []
    totals = [0, 0, 0]
    active = 0
    step_probes = 0
    delayed_probes = 0
    for state in range(count):
        for field, stride in enumerate((12, 40, 12)):
            n, ptr = struct.unpack_from("<II", data, directory + 24 * state + 8 * field)
            packed, at = struct.unpack_from("<II", ftfa, 16 + 24 * state + 8 * field)
            assert packed == n and data[ptr:ptr+n*stride] == ftfa[at:at+n*stride], (state, field)
            totals[field] += n
            if field == 0:
                steps = n
                active += bool(n)
                for index in range(n):
                    row = data[ptr+12*index:ptr+12*(index+1)]
                    op, _, _, _, until, loops = struct.unpack("<6H", row)
                    # A one-step program makes the original common return
                    # callback observable for every step of multi-clip actions.
                    m.put(entry, 1)
                    m.put(entry + 4, row_addr)
                    m.c.mem_write(row_addr, row)
                    cycles = range(max(1, loops + int(op == 4)))
                    for cycle, frame, blend, boundary in itertools.product(
                        cycles, sorted({max(0, until-1), until, until+1}), (0, 1), (0, 1, 2)
                    ):
                        if boundary and (blend or op == 4 and frame < until):
                            continue
                        m.c.mem_write(hunter + 3990, struct.pack("<2H", 1, cycle))
                        m.c.mem_write(hunter + 476, struct.pack("<f", frame))
                        m.put(hunter + 468, int(boundary == 0))
                        m.put(hunter + 516, blend)
                        finished.clear()
                        m.call(0x81815D60, hunter, 0, 0)
                        trace.append(f"3 {state} {index} {boundary} {cycle} {frame} {blend} {int(bool(finished))}")
                        step_probes += 1
                continue
            for index in range(n):
                row = data[ptr + stride * index:ptr + stride * (index + 1)]
                poses = set()
                for offset in ((6, 14, 24, 32) if field == 1 else (0,)):
                    step, mode, blend, frame, cycle = struct.unpack_from("<HBbHH", row, offset)
                    for ds, dc, df, db in ((0,0,0,0),(-1,0,0,0),(1,0,0,0),(0,-1,0,0),
                                           (0,1,0,0),(0,0,-1,0),(0,0,1,0),(0,0,0,-1),(0,0,0,1)):
                        pose = (step+ds, cycle+dc, frame+df, max(0,blend)+db)
                        if min(pose) >= 0 and pose[0] < steps and max(pose) < 65535:
                            poses.add(pose)
                for pose in sorted(poses):
                    flags = expected(field, row, *pose)
                    trace.append(" ".join(map(str, (field, state, index, *pose, *flags))))
                    if field == 1:
                        step, cycle, frame, blend = pose
                        confirm = (frame + 2 if blend == 0 else frame, max(0, blend - 1))
                        # Ask the Vita interpreter for the expiry and execute
                        # gates independently of the other half of that window.
                        live = expected(1, row[:24] + b"\0\0\1\0\0\0\0\0" + row[32:], *pose)[1]
                        execute = expected(1, row[:32] + b"\xff\xff\0\0\0\0\0\0",
                                           step, cycle, *confirm)[1]
                        trace.append(" ".join(map(str, (4, state, index, *pose, *confirm,
                                                        flags[0] & live, execute))))
                        delayed_probes += 1

    windows = len(trace) - step_probes - delayed_probes
    params = struct.unpack_from("<I", data, 0x660)[0]
    m.put(system + 0x660, MEM + 0xc000)
    m.c.mem_write(MEM + 0xc000, data[params:params+1552])
    m.c.mem_write(hunter, bytes([1]))
    m.c.mem_write(hunter + 3394, bytes([3]))  # Extreme style.
    m.trap(0x8184373A, lambda *_: 150)
    for form, stamina, ex, charged in itertools.product((0,2), (149,150), (499,500), (0,1)):
        m.c.mem_write(extension + 478, bytes([form]))
        m.c.mem_write(extension + 496, struct.pack("<h", ex))
        m.c.mem_write(extension + 533, bytes([2*charged]))
        m.trap(0x81818AAC, lambda *_: stamina)
        for condition in range(25):
            allowed = m.call(0x81ECBDB8, hunter, condition) == 2
            trace.append(f"0 {condition} {form} {int(stamina >= 150)} {int(ex >= 500)} "
                         f"{charged} {int(allowed)}")

    sdk = REPO / "crates/mhfz-sdk/Cargo.toml"
    out = subprocess.check_output(["cargo", "build", "--locked", "--manifest-path", str(sdk),
                                   "--message-format=json"], cwd=REPO, text=True)
    libs = {message["target"]["name"]: Path(f) for message in map(json.loads, out.splitlines())
            if message.get("target", {}).get("name") in ("mhfz_sdk","mhgu_sdk")
            for f in message.get("filenames", []) if f.endswith(".rlib")}
    with tempfile.TemporaryDirectory() as temp:
        probe = Path(temp) / "check-windows"
        subprocess.run(["rustc", "--edition=2024", str(ROOT / "tests/program.rs"),
                        "--extern", f"mhfz_sdk={libs['mhfz_sdk']}", "--extern", f"mhgu_sdk={libs['mhgu_sdk']}",
                        "-L", f"dependency={libs['mhfz_sdk'].parent / 'deps'}",
                        "-o", str(probe)], cwd=REPO, check=True)
        subprocess.run([probe], input="\n".join(trace), text=True, check=True)
    print(f"{active}/{count} actions, {totals[0]} steps, {totals[1]} branches, "
          f"{totals[2]} events; {step_probes} step, {windows} window, "
          f"{delayed_probes} delayed-confirmation and 400 condition probes passed")


if __name__ == "__main__":
    verify(Path(sys.argv[1]))
