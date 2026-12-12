"""Build the Extreme Long Sword Forge overlay from local game data."""

import argparse
import shutil
import struct
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent
sys.path.insert(0, str(ROOT.parents[1] / "tools"))
from frontier_package import CONVERTER, EFFECT, MOTION, SOUND, build_forge, stage_overlay, unpack_arc


def package(dat, romfs):
    assets = ROOT / "target/assets"
    assets.mkdir(parents=True, exist_ok=True)
    subprocess.run(
        ["cargo", "build", "--release", "--manifest-path", CONVERTER / "Cargo.toml"],
        check=True,
    )
    tool = CONVERTER / "target/release" / CONVERTER.name
    motions = assets / "motions.arc"
    subprocess.run(
        [tool, "long-sword-motions", dat, "-o", motions],
        check=True,
    )
    subprocess.run(
        [tool, "long-sword-actions", dat, "-o", assets / "long_sword.flsa"],
        check=True,
    )
    sound = assets / "frontier_ls_sound.arc"
    subprocess.run([tool, "long-sword-sound", dat, "-o", sound], check=True)
    effects = assets / "effects"
    subprocess.run(
        [
            tool, "long-sword-effects", dat,
            "--gu-weapon", romfs / "nativeNX/arc/player/quest/w00.arc",
            "-o", effects,
        ],
        check=True,
    )
    for sex in "mf":
        (assets / f"{sex}.arc").unlink(missing_ok=True)
    build_forge(ROOT)

    def populate(nx):
        unpack_arc(motions, nx, "player/mot/frontier_ls/", MOTION)
        hud = nx / "GUI/frontier_ls/gauge.tex"
        hud.parent.mkdir(parents=True, exist_ok=True)
        subprocess.run([tool, "long-sword-hud", dat, "-o", hud], check=True)
        hit = nx / "player/hit/frontier_ls/release.hts"
        hit.parent.mkdir(parents=True, exist_ok=True)
        for selector in (0, 32, 33):
            shutil.copy2(assets / f"blade_{selector}.hts", hit.parent)
        # The delayed strike reads this sphere's radius and submits its
        # world center from the marked monster volume on each collision pass.
        hit.write_bytes(struct.pack("<4s5I4H10f", b"HTS\0", 0x20131015, 1, 0, 1, 24,
                                    0, 0, 0, 0, 0., 10., *([0.] * 8)))
        # GU retains the group sizes for collision traversal. The world-contact
        # callback supplies the actual discharge and instant-slash capsules.
        header = struct.pack("<4s3I", b"HTS\0", 0x20131015, 1, 0)
        capsule = struct.pack("<4H10f", 0, 0, 1, 0, 0., 40., *([0.] * 8))
        (hit.parent / "discharge.hts").write_bytes(
            header + struct.pack("<2I", 4, 24) + capsule * 4
        )
        (hit.parent / "instant.hts").write_bytes(header + struct.pack("<2I", 1, 24) + capsule)
        unpack_arc(sound, nx, "sound/se/pl/frontier_ls/", SOUND)
        unpack_arc(effects / "geometry.arc", nx, "effect/frontier_ls/", EFFECT)
        (nx / "plugins").mkdir(parents=True, exist_ok=True)
        shutil.copy2(ROOT / "long_sword_extreme.nro", nx / "plugins/long_sword_extreme.nro")

    return stage_overlay(ROOT / "dist/long-sword-extreme", populate)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("dat", type=Path)
    parser.add_argument("romfs", type=Path)
    arguments = parser.parse_args()
    print(package(arguments.dat, arguments.romfs))
