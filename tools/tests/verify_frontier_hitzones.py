"""Compare Frontier's melee coefficients with GU's packaged style and strike resolvers."""
import argparse
import csv
from pathlib import Path
import struct
import sys

REPO = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(REPO / "plugins/mhgu-sdk-runtime/tests"))
from verify_strike_hitzones import replay
from verify_assets import Machine, MEM, arm

# FZ weapon -> plugin, program, direct melee event IDs, weighted cases
WEAPONS = {
    0: ("great-sword-extreme", "great_sword.fgsa", (16, 17, 18, 19), 72),
    4: ("sword-shield-extreme", "sword_shield.fsns", (12,), 51),
    6: ("dual-blades-extreme", "dual_blades.fdba", (11, 12), 110),
    7: ("long-sword-extreme", "long_sword.flsa", (17,), 84),
    9: ("gunlance-extreme", "gunlance.fgla", (10,), 29),
    11: ("tonfa", "tonfa.ftfa", (3,), 207),
    12: ("switch-axe-extreme", "switch_axe.fsaa", (4, 5), 179),
    13: ("magnet-spike", "magnet_spike.fmsa", (3, 43, 44), 132),
}
EQUIPMENT = {11: 0x1101, 13: 0x1001}


def word(data, pos):
    return struct.unpack_from("<I", data, pos)[0]


def rows(weapon, event, row, program):
    """Return SDT bank, converted offset and all candidate rows for this event."""
    bank = word(program, 12)
    if weapon == 0 and event == 18:
        return 0, bank, (3, 91, 92, 93)
    if weapon == 0 and event == 19:
        return 0, bank, range(110, 116)
    if weapon == 12 and event == 5:
        return 7, program.index(b"SAFX") + 4, (row,)
    if weapon == 13 and event in (43, 44):
        return 10, program.index(b"MSFX") + 8, (8,)
    return {11: 5, 12: 6, 13: 9}.get(weapon, 0), bank, (row,)


def gu_template(weapon, event, row, contact):
    """Map the selected SDT row to the template and hand used by the style."""
    shape, = struct.unpack_from("<H", contact, 16)
    if weapon == 0:
        if row == 1 or 164 <= row <= 168:
            return 5, False
        return (6 if row in (2, 261) else 1), False
    if weapon == 4:
        assert (contact[15] == 1) == (shape in (7, 23, 28, 29))
        return (3 if contact[15] == 1 else 1), row == 179
    if weapon == 6:
        secondary = (shape in (10, 35)) ^ (event == 12)
        templates = (62, 61) if shape in (34, 35) else (1, 2)
        return templates[secondary], secondary
    return 1, weapon == 12 and event == 5


def init_contacts(m, system, weapon):
    # Supply SDT bytes directly. Leave the original family-0 dispatch,
    # 8182D3CC flags and 81DBDAC8 shield selector intact. No equipment
    # skills, pose updates, attributes, affinity rolls or ignition effects.
    grade = MEM + 0x18000
    m.put(0x823D43DC, 0x823D43E0)
    m.put(system + 0x658, grade)
    m.c.mem_write(grade, struct.pack("<3f", 1, 1, 1) * 7)
    m.c.mem_write(0x83A28E70 + 3, bytes([weapon]))
    for address in (0x81EC6C8C, 0x8183F946, 0x816D82B4, 0x81DBC010, 0x8182C996,
                    0x81202230, 0x816D8690, 0x81EC7692, 0x81EC73F0, 0x8183F048,
                    0x8181A892, 0x8100C61E, 0x8182B4AA, 0x81DBDCD0, 0x81DBC6C8,
                    0x81EC7526, 0x8114690C):
        m.trap(address, lambda *_: 0)
    m.trap(0x816D815C, lambda *_: grade + 0x100)


def run(m, start, end):
    m.c.emu_start(start | 1, end, count=280)
    assert m.c.reg_read(arm.UC_ARM_REG_PC) == end, hex(start)


def percent(m, reg):
    value, = struct.unpack("<f", struct.pack("<I", m.c.reg_read(reg)))
    return round(value * 100)


def physical(m, hunter, weapon, family, row, contact):
    """Run the Vita weapon/row selector, then isolate the neutral hitzone term."""
    work, hit = MEM + 0x14000, MEM + 0x16000
    m.c.mem_write(work, bytes(0x200))
    m.put(work + 0xFC, MEM + 0x18100)
    if weapon not in EQUIPMENT:
        m.c.mem_write(hit, bytes(0x200))
        m.c.mem_write(hit + 4, struct.pack("<HH", family, row))
        m.c.mem_write(hit + 104, contact)
        m.put(hit + 172, hunter)
        if family == 0:
            m.call(0x81DBE87E, hit)
        else:
            # 8116419C and 81164A10 initialize both Switch Axe families here.
            assert family in (106, 107)
            m.call(0x81EC762C, hunter, hit)
        assert m.c.mem_read(hit + 119, 1)[0] == contact[15]
    m.c.reg_write(arm.UC_ARM_REG_R9, hunter)
    m.c.reg_write(arm.UC_ARM_REG_R10, hit)
    m.c.reg_write(arm.UC_ARM_REG_R11, work)
    m.c.reg_write(arm.UC_ARM_REG_R7, 0)
    m.c.reg_write(arm.UC_ARM_REG_LR, weapon)
    if weapon in EQUIPMENT:
        run(m, 0x816FCC86, 0x816FCCDE)
    elif not m.c.mem_read(hit + 144, 1)[0] & 0x40:
        assert (weapon, row) == (0, 4)
        run(m, 0x816FCB5A, 0x816FD924)
        return None, []
    else:
        run(m, 0x816FCB5A, 0x816FCCDE)
    weights = (percent(m, arm.UC_ARM_REG_S20), percent(m, arm.UC_ARM_REG_S19))
    saved = m.c.context_save()
    zones = []
    for cut, blunt in ((20, 60), (60, 20)):
        m.c.context_restore(saved)
        m.c.mem_write(work + 0x5E, struct.pack("<hh", cut, blunt))
        m.c.reg_write(arm.UC_ARM_REG_S26, 0x3F800000)
        m.c.reg_write(arm.UC_ARM_REG_S18, 0x3F800000)
        run(m, 0x816FD534, 0x816FD58A)
        assert m.c.reg_read(arm.UC_ARM_REG_S26) == m.c.reg_read(arm.UC_ARM_REG_S18)
        zones.append((cut, blunt, percent(m, arm.UC_ARM_REG_S26)))
    return weights, zones


def vita_samples(data, sdt, weapon, program, report=None):
    m = Machine(REPO / "research/mhfz/eboot.bin.elf", True)
    system, hunter, scene, table, modes = (
        MEM + i for i in (0x1000, 0x4000, 0x8000, 0x10000, 0x12000)
    )
    m.put(0x82BB48C0, system)
    m.put(0x82C3B320, scene)
    m.put(system + 0x65C, table)
    base = word(data, 0x65C)
    m.c.mem_write(table, data[base:base + 228 * 14])
    pair = base + 228 * weapon + 2
    bank = word(program, 12)
    assert program[bank - 4:bank] == b"HZ" + data[pair:pair + 2]
    m.c.mem_write(hunter + 3, bytes([weapon]))
    m.c.mem_write(hunter + 18, b"\1")
    if weapon not in EQUIPMENT:
        init_contacts(m, system, weapon)
    if weapon == 13:
        extension = m.call(0x81818BF8, hunter)
        # The PC mode directory is one word later than Vita's.
        directory = word(data, 0xB90)
        m.put(system + 0xB8C, modes)
        m.c.mem_write(modes, data[directory:directory + 36])
        for mode in range(3):
            count, = struct.unpack_from("<H", data, directory + 2 + mode * 2)
            start = word(data, directory + 24 + mode * 4)
            dest = modes + 0x200 * (mode + 1)
            m.put(modes + 24 + mode * 4, dest)
            m.c.mem_write(dest, data[start:start + 2 * count])
        m.c.mem_write(0x82B3ADB8, b"\xff" * 201)

    states, records = struct.unpack_from("<II", data, word(data, 0x614) + 8 * weapon)
    assert states == struct.unpack_from("<H", program, 6)[0]
    plugin, _, events, expected = WEAPONS[weapon]
    samples = []
    for state in range(states):
        m.c.mem_write(hunter + 20, bytes([state, 1]))
        if weapon == 13:
            # 8121F57C stores the current action mode at extension +548.
            for previous in (0, 1):
                m.c.mem_write(extension + 548, bytes([previous]))
                mode = m.call(0x8121DA12, hunter)
                authored = program[state - states]
                assert mode == (previous if authored == 2 else authored), state
                m.c.mem_write(extension + 548, bytes([mode]))
        m.call(0x8184722E, hunter)
        drawn = tuple(m.c.mem_read(hunter + 3149, 2))
        count, start = struct.unpack_from("<II", data, records + 24 * state + 16)
        converted, offset = struct.unpack_from("<II", program, 16 + 24 * state + 16)
        raw = data[start:start + 12 * count]
        assert count == converted and raw == program[offset:offset + len(raw)]
        for step, _, frame, _, event, value in struct.iter_unpack("<6H", raw):
            if event not in events:
                continue
            source, dest, candidates = rows(weapon, event, value, program)
            family = word(sdt, 28 * source) >> 16
            for row in candidates:
                offset = word(sdt, 28 * source + 8) + 40 * row
                contact = sdt[offset:offset + 40]
                assert contact == program[dest + row * 40:dest + (row + 1) * 40]
                weights, zones = physical(m, hunter, weapon, family, row, contact)
                if report is not None:
                    terms = [physical for _, _, physical in zones] or ["", ""]
                    branch = "蓄力候选" if len(candidates) > 1 else "直接"
                    if weights is None:
                        branch = "跳过普通斩打"
                    report.append([
                        plugin, weapon, state, step, frame, event, family, row,
                        *data[pair:pair + 2], *(weights or ("", "")), contact[15],
                        *terms, branch, f"0x{pair:X}", f"0x{offset:X}",
                    ])
                if weights is None:
                    assert (weapon, state, row) == (0, 4, 4)
                    continue
                if weapon in EQUIPMENT:
                    assert weights == drawn
                    samples.append((state, contact[15], weights, zones))
                else:
                    template, secondary = gu_template(weapon, event, row, contact)
                    assert weights == ((0, 100) if template == 3 else drawn)
                    samples.append((state, template, secondary, weights, zones))
    assert len(samples) == expected, (weapon, len(samples), expected)
    return samples


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("dat", type=Path, help="decoded mhfdat.bin")
    parser.add_argument("sdt", type=Path, help="decoded mhfsdt.bin")
    parser.add_argument("--csv", type=Path, help="write per-event source coefficients and neutral physical terms")
    args = parser.parse_args()
    dat, sdt = args.dat.read_bytes(), args.sdt.read_bytes()
    assert dat.startswith(b"mhf\x1a")
    image = (REPO / "research/mhgu/main.elf").read_bytes()
    report = []
    for weapon, (plugin, filename, _, _) in WEAPONS.items():
        folder = REPO / "plugins" / plugin
        program = (folder / "target/assets" / filename).read_bytes()
        nro = folder / "dist" / plugin / "romfs/nativeNX/plugins" / (plugin.replace("-", "_") + ".nro")
        assert program in nro.read_bytes()
        samples = vita_samples(dat, sdt, weapon, program, report if args.csv else None)
        replay(image, plugin, EQUIPMENT.get(weapon), samples=samples)
    if args.csv:
        with args.csv.open("w", encoding="utf-8-sig", newline="") as out:
            writer = csv.writer(out)
            writer.writerow(["武器插件", "FZ武器号", "动作状态", "步骤", "事件帧原值", "事件号", "SDT族", "SDT行",
                             "基础斩", "基础打", "有效斩", "有效打", "部位标记原值", "斩20打60加权结果",
                             "斩60打20加权结果", "分支", "DAT权重偏移", "SDT行偏移"])
            writer.writerows(report)
