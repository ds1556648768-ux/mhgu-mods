"""Shared staging, ARC unpacking, and Forge build helpers for plugin packages."""

import os
import shlex
import shutil
import struct
import subprocess
import tempfile
import zlib
from pathlib import Path

REPO = Path(__file__).resolve().parents[1]
CONVERTER = REPO / "tools/mhfz-weapon-port"

MOTION = {0x76820D81: "lmt"}
SOUND = {
    0x358012E8: "vib",
    0x1BCC4966: "srqr",
    0x15D782FB: "sbkr",
    0x79C47B59: "adpcm",
}
EFFECT = {
    0x5A525C16: "pel",
    0x6D5AE854: "efl",
    0x58A15856: "mod",
    0x2749C8A8: "mrl",
    0x241F5DEB: "tex",
}


def resource_root(value: Path | None, key: str) -> Path:
    """Explicit paths and shell exports take priority over the local .env."""
    if value is not None:
        return value.expanduser().resolve()
    if exported := os.environ.get(key):
        return Path(exported).expanduser().resolve()
    env = REPO / ".env"
    if env.is_file():
        for line in env.read_text(encoding="utf-8").splitlines():
            name, sep, raw = line.strip().removeprefix("export ").partition("=")
            if sep and name.strip() == key:
                parts = shlex.split(raw, comments=True)
                if len(parts) == 1 and parts[0]:
                    return (env.parent / Path(parts[0]).expanduser()).resolve()
    raise ValueError(f"Pass a path or set {key} in the environment or repository .env")


def build_forge(plugin_root: Path) -> None:
    """Build a Forge plugin NRO in release mode without toolchain overrides."""
    env = os.environ.copy()
    env.pop("RUSTUP_TOOLCHAIN", None)
    subprocess.run(["cargo", "forge", "build", "--release"], cwd=plugin_root, env=env, check=True)


def unpack_arc(archive: Path, destination: Path, prefix: str, kinds: dict[int, str]) -> set[Path]:
    """Extract ARC members under `prefix` into `destination`, validating paths and sizes."""
    data = archive.read_bytes()
    magic, version, count = struct.unpack_from("<4sHH", data)
    if (magic, version) != (b"ARC\0", 17):
        raise ValueError(f"Invalid ARC {archive.name}")
    paths: set[Path] = set()
    for i in range(count):
        name, kind, packed, size, start = struct.unpack_from("<64s4I", data, 12 + 80 * i)
        name = name.rstrip(b"\0").decode().replace("\\", "/")
        if not name.startswith(prefix) or ".." in name.split("/"):
            raise ValueError(f"Unexpected resource path {name}")
        raw = zlib.decompress(data[start : start + packed])
        if len(raw) != (size & 0x1FFFFFFF):
            raise ValueError(f"Incorrect size for {name}")
        path = destination / f"{name}.{kinds[kind]}"
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(raw)
        paths.add(path)
    return paths


def stage_overlay(output: Path, build_fn) -> Path:
    """Populate a clean `romfs/nativeNX` staging tree and atomically replace `output`."""
    output.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=output.parent) as tmp:
        tmp_path = Path(tmp)
        package = tmp_path / "new"
        nx = package / "romfs/nativeNX"
        nx.mkdir(parents=True, exist_ok=True)
        build_fn(nx)
        backup = tmp_path / "previous"
        if output.exists():
            output.rename(backup)
        try:
            package.rename(output)
        except OSError:
            if backup.exists():
                backup.rename(output)
            raise
    return output
