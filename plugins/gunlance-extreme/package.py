"""Build the Extreme Gunlance Forge overlay from local game data."""

import argparse
import math
import shutil
import struct
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent
sys.path.insert(0, str(ROOT.parents[1] / "tools"))
from frontier_package import CONVERTER, EFFECT, MOTION, SOUND, build_forge, stage_overlay, unpack_arc


def extract_shell_geometry(vita_elf, output):
    elf = vita_elf.read_bytes()
    header, = struct.unpack_from("<I", elf, 28)
    stride, count = struct.unpack_from("<HH", elf, 42)
    segments = [struct.unpack_from("<8I", elf, header + stride * i) for i in range(count)]

    def read(address, size):
        for kind, start, base, _, length, *_ in segments:
            if kind == 1 and base <= address and address + size <= base + length:
                offset = start + address - base
                return elf[offset:offset + size]
        raise ValueError(f"Vita shell address outside loaded segments: {address:08x}")

    # 81E482A0 indexes these type-38 attack and shape tables.
    attacks, = struct.unpack("<I", read(0x827409E4, 4))
    shapes = struct.unpack("<13I", read(0x82C7A470, 13 * 4))
    geometry = bytearray(read(attacks, 8 * 40))
    pitch, yaw, roll = struct.unpack("<3f", struct.pack("<3I", 0x3D80ADFC, 0xBF0A8264, 0xC04307B3))
    x, y = math.sin(yaw) * math.cos(pitch), -math.sin(pitch)
    forward = (x * math.cos(roll) - y * math.sin(roll),
               x * math.sin(roll) + y * math.cos(roll), math.cos(yaw) * math.cos(pitch))
    for pointer in shapes:
        row = read(pointer, 40)
        if row[:2] != b"\x7e\0":
            raise ValueError("Unexpected Vita shell shape anchor")
        # 81E482A0 and 81E469A2 both apply 8100BFC8 before the node pose.
        # Every w09 endpoint lies on the local Z axis, including elevated shots.
        radius, x1, y1, z1, x2, y2, z2 = struct.unpack_from("<7f", row, 12)
        if (x1, y1, x2, y2) != (0., 0., 0., 0.):
            raise ValueError("Unexpected off-axis type 38 endpoint")
        geometry.extend(struct.pack("<7f", radius, *(z * axis for z in (z1, z2) for axis in forward)))
    output.write_bytes(geometry)
    # 81908A32 uses these frame/angle pairs for motions 1404 and 1482.
    output.with_name("reload_hinges.bin").write_bytes(read(0x825B4318, 15 * 8) + read(0x825B4398, 12 * 8))


def package(dat, romfs):
    assets = ROOT / "target/assets"
    subprocess.run(
        [
            "cargo",
            "run",
            "--release",
            "--manifest-path",
            CONVERTER / "Cargo.toml",
            "--",
            "gunlance",
            dat,
            "--gu-weapon",
            romfs / "nativeNX/arc/player/quest/w00.arc",
            "-o",
            assets,
        ],
        check=True,
    )
    extract_shell_geometry(ROOT.parents[1] / "research/mhfz/eboot.bin.elf", assets / "shell_geometry.bin")
    motions = assets / "motions.arc"
    for sex in "mf":
        (assets / f"{sex}.arc").unlink(missing_ok=True)
    build_forge(ROOT)

    def populate(nx):
        unpack_arc(motions, nx, "player/mot/frontier_gl/", MOTION)
        unpack_arc(assets / "sound.arc", nx, "sound/se/pl/frontier_gl/", SOUND)
        unpack_arc(assets / "effects/geometry.arc", nx, "effect/frontier_gl/", EFFECT)
        # GU retains one shape row for each submitted world contact.
        hit = nx / "player/hit/frontier_gl/shell.hts"
        hit.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(assets / "ignition.hts", hit.with_name("ignition.hts"))
        hit.write_bytes(struct.pack("<4s5I", b"HTS\0", 0x20131015, 1, 0, 1, 24)
                        + struct.pack("<4H10f", 255, 0, 1, 0, *([0.] * 10)))
        (nx / "plugins").mkdir(parents=True, exist_ok=True)
        shutil.copy2(ROOT / "gunlance_extreme.nro", nx / "plugins")

    return stage_overlay(ROOT / "dist/gunlance-extreme", populate)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("dat", type=Path)
    parser.add_argument("romfs", type=Path)
    arguments = parser.parse_args()
    print(package(arguments.dat, arguments.romfs))
