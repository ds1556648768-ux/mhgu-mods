"""Shared ARM32 GU replay harness with in-memory Forge savedata."""

import os
import shutil
import struct
import subprocess
from pathlib import Path

from unicorn import (
    UC_ARCH_ARM, UC_HOOK_CODE, UC_HOOK_MEM_READ, UC_HOOK_MEM_WRITE,
    UC_MEM_WRITE, UC_MODE_ARM, UC_PROT_EXEC, Uc,
)
from unicorn import arm_const as arm

SDK_NRO = Path(__file__).resolve().parents[1] / "dist/mhgu-sdk/romfs/nativeNX/plugins/mhgu-sdk.nro"

REGS = [arm.UC_ARM_REG_R0, arm.UC_ARM_REG_R1, arm.UC_ARM_REG_R2, arm.UC_ARM_REG_R3]
STOP, STACK, HEAP = 0x7780000, 0x77FF000, 0x7200000
QUEST, PLAYER, MANAGER = 0x7010000, 0x7020000, 0x7030000


def build_probe(directory, crate_name, source):
    """Build a freestanding ARM32 SDK client with the runtime's target and lockfile."""
    runtime = Path(__file__).resolve().parents[1]
    root = runtime.parents[1]
    for name in (".cargo", "link", "rust-toolchain.toml", "armv7a-none-eabi.json", "build.rs"):
        (directory / name).symlink_to(runtime / name)
    shutil.copyfile(runtime / "Cargo.lock", directory / "Cargo.lock")
    (directory / "Cargo.toml").write_text(f"""
[package]
name = "{crate_name}"
version = "0.1.0"
edition = "2024"

[lib]
crate-type = ["cdylib"]
path = "probe.rs"

[dependencies]
mhgu-sdk = {{ path = "{(root / 'crates/mhgu-sdk').as_posix()}" }}
mhgu-forge = "1.5.0"
""")
    (directory / "probe.rs").write_text(source)
    subprocess.run(["cargo", "forge", "build", "--release"], cwd=directory, check=True,
                   env={**os.environ, "CARGO_NET_OFFLINE": "true"})
    return directory / f"{crate_name.replace('-', '_')}.nro"


class Game:
    strict_low_memory = False

    # Tests may add GU entries whose first ARM instruction is PC-independent.
    inline_hooks = {0x27EBBC, 0x50B64, 0x152960, 0x4A858, 0x3D7E90, 0x3A75C8, 0x3A3178, 0x56EF50, 0x592FE0, 0x593514, 0x6EB9FC, 0x6EB6C0, 0x6EC2CC, 0x6ECE8C, 0x6ED128, 0x6ED200, 0x6F53E4, 0x6F8648, 0x6F9B18, 0x6FCABC, 0x6FB224, 0x6FB364, 0x6ED344, 0x6FBF4C, 0x54F260, 0x6ED600, 0x6FC2C8, 0x6F9438, 0x6FF02C, 0x6FFD40, 0x702D9C, 0x7045DC, 0x6E8558, 0x6F1AE8}
    grid_hooks = {0x2875C0, 0x288D10, 0x143390, 0x1437E0, 0x143A14, 0x14426C, 0x144DAC, 0x144F94,
                  0x1450F0, 0x14526C, 0x1454A8, 0x1456BC, 0x148340, 0x72C7E0,
                  0x72CEC4, 0x26E964, 0x5B90A8, 0x718084, 0x1418E0, 0x14394C, 0x143894,
                     0x144C04, 0x1440C8, 0x144190, 0x141944, 0x144590, 0x1449B4,
                     0x144B68, 0x145B58, 0x144768, 0x14935C, 0x1424EC, 0x149E6C,
                     0x72AA48, 0x72AB38, 0x56EA38, 0x5B973C, 0x5B91E0, 0x5B6C78,
                     0x62A408, 0x62A7DC, 0x2ACFA4}
    equipment_hooks = {
        0x6FCBCC, 0x6F2B30, 0x6F7220, 0x6F2FD8, 0x6F5940, 0x6E9388, 0x6EAE68, 0x144E6C, 0x6FE2DC,
        0x26EAA8, 0x3E0EA4, 0x142938, 0x142A38, 0x1436C0, 0x146408, 0x146424, 0x146BA0, 0x1474FC, 0x147E10,
        0x147ED8, 0x147F94, 0x148044, 0x7182F4,
    }
    item_box_hooks = {
        0x19A55C, 0x19A4EC, 0x1990DC, 0x19945C, 0x1995B4, 0x199048,
        0x199390, 0x199934, 0x1999B4, 0x1996D4, 0x199A58, 0x198F44, 0x198F90,
        0x198FE8, 0x19974C, 0x199830, 0x199AE4, 0x199D6C, 0x199E98,
        0x5530B8, 0x5B9D88, 0x5B8014, 0x5B87FC,
    }
    grid_hooks |= equipment_hooks
    inline_hooks |= grid_hooks

    def __init__(self, elf):
        self.controller_exits = {}
        self.cpu = c = Uc(UC_ARCH_ARM, UC_MODE_ARM)
        c.ctl_set_cpu_model(arm.UC_CPU_ARM_MAX)
        ph = struct.unpack_from("<I", elf, 28)[0]
        stride, n = struct.unpack_from("<HH", elf, 42)
        segs = [struct.unpack_from("<8I", elf, ph + i * stride) for i in range(n)]
        for typ, off, va, _, size, mem, *_ in segs:
            if typ == 1:
                c.mem_map(va, (mem + 4095) & ~4095)
                c.mem_write(va, elf[off : off + size])
        if self.strict_low_memory:
            # GU is linked at zero in the replay. Keep real instructions (e.g.
            # 0x288) executable, but never use their bytes as null-object data.
            # Permissions prevent stores from corrupting code. Watch the
            # accesses too: Unicorn can cache a read after a previous fault.
            c.mem_protect(0, 0x10000, UC_PROT_EXEC)
            c.hook_add(UC_HOOK_MEM_READ | UC_HOOK_MEM_WRITE, self._low_access, begin=0, end=0xFFFF)
        c.mem_map(0x7000000, 0x800000)
        c.reg_write(
            arm.UC_ARM_REG_C1_C0_2, c.reg_read(arm.UC_ARM_REG_C1_C0_2) | 0xF00000
        )
        c.reg_write(arm.UC_ARM_REG_FPEXC, 0x40000000)
        self.next, self.allocs, self.hooks = HEAP, {}, {}
        self.trampolines = {}
        self.traps, self.files, self.romfs, self.opened = {}, {}, {}, {}
        self._init_callbacks = set()
        self.dirs, self.open_dirs = set(), {}
        self.logs = []
        self.write_success, self.io_mount = True, False
        self.mount_available = True
        self.put(0x188AD90, QUEST)
        self.put(0x1897F78, PLAYER)
        # Run GU's actual startup initializer, including the allocator's owner-thread
        # assignment. Supply only the OS thread/mutex, formatting and atexit services.
        self.thread = MANAGER + 0x800
        for addr in (0x13EFFB0, 0x13EFE00, 0x13EFE0C, 0x13EFF2C, 0x288):
            self.stub(addr, lambda *_: 0)
        self.stub(0x13EFFD4, lambda *_: self.thread)
        self.run(0x7AF404)
        for addr in [
            0x227A98,
            0x264240,
            0x3A400C,
            0x3A83A4,
            0x65DDC4,
            0x65CB3C,
            0x524580,
            0x5245A8,
            0x38DCDC,
            0x1C95A4,
        ]:
            self.stub(addr, lambda *_: 0)
        self.stub(0x3E6434, self.save_update)
        self.mount_string = self.alloc(16)
        c.mem_write(self.mount_string, b"savedata\0")
        self.romfs_mount_string = self.alloc(8)
        c.mem_write(self.romfs_mount_string, b"app\0")
        self.install_file_service()

    def get(self, p):
        return int.from_bytes(self.cpu.mem_read(p, 4), "little")

    def put(self, p, x):
        self.cpu.mem_write(p, struct.pack("<I", x))

    w = put

    def half(self, p):
        return int.from_bytes(self.cpu.mem_read(p, 2), "little")

    def controller_group(self, ident, priority, *, matches=0, select=0, notify=0):
        group = self.alloc(20)
        self.cpu.mem_write(group, struct.pack("<5I", ident, priority, matches, select, notify))
        return group

    def hunter_controller(self, group, ident, update, on_exit, *, slot=0, packet=0,
                          enter=0, suspend=0, resume=0, keep_native=0, receive=0,
                          filter_input=0, yaw=0, lens=0, offset=0, physical=0, row=0,
                          hitstop=0, effect=0):
        data = struct.pack("<4I2H13I", update, on_exit, group, ident, slot, packet,
                           enter, suspend, resume, keep_native, receive, filter_input,
                           yaw, lens, offset, physical, row, hitstop, effect)
        address = self.alloc(len(data))
        self.cpu.mem_write(address, data)
        return address

    def bind_controller(self, style, update, on_exit=0, **callbacks):
        if not on_exit:
            on_exit = self.alloc(4)
            self.stub(on_exit, lambda *_: 0)
        group = self.controller_group(1, 0)
        controls = self.hunter_controller(group, self.get(style), update, on_exit, **callbacks)
        self.put(style + 20, controls)
        return controls

    def style_update(self, style):
        controls = self.get(style + 20)
        assert controls and self.get(controls + 12) == self.get(style)
        update = self.get(controls)
        self.controller_exits[update] = self.get(controls + 4)
        return update

    def observe_controller(self, controls, callback):
        """Count SDK dispatches, not internal calls between controller methods."""
        for name, offset in (("update", 0), ("exit", 4), ("suspend", 24)):
            target = self.get(controls + offset)
            assert target
            # ldr pc, [pc, #-4] forwards the original arguments and link register.
            entry = self.alloc(8)
            self.cpu.mem_write(entry, struct.pack("<II", 0xE51FF004, target))
            self.put(controls + offset, entry)
            self.cpu.hook_add(
                UC_HOOK_CODE,
                lambda cpu, *_, label=name: callback(label, cpu.reg_read(arm.UC_ARM_REG_R0)),
                begin=entry, end=entry,
            )

    def exit_controller(self, update, actor):
        # In single-player fixtures zero requests retirement. Like retire_slot,
        # pass the retiring actor's address as an opaque key even for Retired.
        reason = 6 if actor else 5
        if not actor:
            actor = self.run(0x276278, self.get(0x1885B58))
            assert actor
        self.run(self.controller_exits[update], actor, reason)

    def alloc(self, n, *_):
        p = self.next
        self.next += (max(n, 1) + 15) & ~15
        assert self.next < STOP
        self.allocs[p] = n
        return p

    def calloc(self, count, size, *_):
        n = count * size
        p = self.alloc(n)
        if n:
            self.cpu.mem_write(p, bytes(n))
        return p

    def resize(self, p, n, *_):
        dest = self.alloc(n)
        if p:
            self.cpu.mem_write(
                dest, bytes(self.cpu.mem_read(p, min(n, self.allocs[p])))
            )
        return dest

    def string(self, p):
        out = bytearray()
        while b := self.cpu.mem_read(p + len(out), 1)[0]:
            out.append(b)
        return out.decode()

    def stub(self, p, fn):
        def callback(c, _pc, _size, _):
            val = fn(*(c.reg_read(r) for r in REGS))
            c.reg_write(REGS[0], val or 0)
            c.reg_write(arm.UC_ARM_REG_PC, c.reg_read(arm.UC_ARM_REG_LR))

        self.traps[p] = self.cpu.hook_add(UC_HOOK_CODE, callback, begin=p, end=p)

    def hook(self, ret, addr, detour, saved):
        self.hooks[addr] = detour
        if addr in self.inline_hooks or not saved:
            if saved:
                # The Switch Forge loader copies two ARM instructions verbatim.
                # Keep the single-instruction fixture for unrelated hook families.
                size = 8 if addr in self.grid_hooks else 4
                trampoline = self.alloc(size + 8)
                self.cpu.mem_write(
                    trampoline,
                    bytes(self.cpu.mem_read(addr, size))
                    + struct.pack("<II", 0xE51FF004, addr + size),
                )
                self.put(saved, trampoline)
                self.trampolines[addr] = trampoline
            self.cpu.hook_add(
                UC_HOOK_CODE,
                lambda c, *_: c.reg_write(arm.UC_ARM_REG_PC, detour),
                begin=addr,
                end=addr,
            )
        else:
            self.put(saved, addr)
        self.cpu.mem_write(ret, bytes(24))
        return ret

    def _low_access(self, cpu, access, address, size, value, user):
        op = "write" if access == UC_MEM_WRITE else "read"
        self._fault = f"low-address {op} at {address:#x} ({size} bytes), "
        cpu.emu_stop()

    def run(self, pc, *args, until=STOP, count=None):
        if count is None:
            # On reverse load the SDK can register multiple complete equipment
            # trees in one forge_onInit. Keep every other guest call bounded as before.
            count = 45_000_000 if pc in self._init_callbacks else 4_500_000
        c = self.cpu
        self._fault = ""
        c.reg_write(arm.UC_ARM_REG_SP, STACK)
        c.reg_write(arm.UC_ARM_REG_LR, STOP)
        for r, x in zip(REGS, args):
            c.reg_write(r, x)
        for i, x in enumerate(args[4:]):
            self.put(STACK + 4 * i, x)
        try:
            c.emu_start(pc, until, count=count)
            if self._fault:
                raise RuntimeError("protected GU memory access")
        except Exception as e:
            raise RuntimeError(
                f"{self._fault}guest {pc:#x}, PC={c.reg_read(arm.UC_ARM_REG_PC):#x} "
                f"LR={c.reg_read(arm.UC_ARM_REG_LR):#x}"
            ) from e
        end = c.reg_read(arm.UC_ARM_REG_PC)
        assert end == until, hex(end)
        return c.reg_read(REGS[0])

    def save_update(self, mgr, *_):
        mode, state = self.get(mgr + 56), self.get(mgr + 60)
        if mode == 0:
            assert state == 6
            self.put(mgr + 60, 9)
            self.cpu.mem_write(mgr + 108, b"\x01")
            return
        if mode in (1, 4, 5):
            assert state == 14
            self.put(mgr + 60, 17)
            return
        submit, writing, done, failed = {
            2: (20, 21, 24, 22), 3: (19, 21, 24, 22), 6: (20, 21, 24, 22),
            8: (36, 37, 40, 38), 10: (61, 62, 65, 63), 11: (61, 62, 65, 63),
        }[mode]
        if state == submit:
            self.put(mgr + 60, writing)
            return
        assert state == writing
        self.put(mgr + 60, done if self.write_success else failed)
        self.cpu.mem_write(mgr + 112, bytes([self.write_success]))

    def install_file_service(self):
        # GU 1.4 nn::fs ARM32 imports. Files have a fixed extent in write-only mode.
        self.fs_failures = {}
        self.defer_creates = False
        self.pending_creates = set()

        def bind(offset, operation, fn, *, require_mount=True):
            def call(*args):
                if require_mount:
                    assert self.io_mount
                return self.fs_failures.pop(operation, None) or fn(*args)
            self.stub(offset, call)

        def romfs_bytes(path):
            if path in self.files:
                return self.files[path]
            return self.romfs.get(path)

        def create(path, _, size, high):
            path = self.string(path)
            assert not high
            if path in self.files:
                return 0x402
            self.files[path] = bytes(size)
            if self.defer_creates:
                self.pending_creates.add(path)
            return 0

        def open_file(out, path, mode, _):
            path = self.string(path)
            is_romfs = path.startswith("app:/") and mode == 1
            if not is_romfs:
                assert self.io_mount
            data = romfs_bytes(path) if is_romfs else self.files.get(path)
            if data is None:
                return 0x202
            assert mode in (1, 2)
            handle = self.alloc(4)
            self.opened[handle] = (path, mode)
            self.put(out, handle)
            return 0

        def size(out, handle, *_):
            path, mode = self.opened[handle]
            is_romfs = path.startswith("app:/") and mode == 1
            if not is_romfs:
                assert self.io_mount
            source = romfs_bytes(path) if is_romfs else self.files[path]
            self.cpu.mem_write(out, struct.pack("<q", len(source)))
            return 0

        def read(out, handle, offset, high):
            path, mode = self.opened[handle]
            assert mode == 1 and not high
            if not path.startswith("app:/"):
                assert self.io_mount
            sp = self.cpu.reg_read(arm.UC_ARM_REG_SP)
            dest, length = self.get(sp), self.get(sp + 4)
            source = romfs_bytes(path) if path.startswith("app:/") else self.files[path]
            data = source[offset:offset + length]
            self.cpu.mem_write(dest, data)
            self.put(out, len(data))
            return 0

        def write(handle, _, offset, high):
            path, mode = self.opened[handle]
            sp = self.cpu.reg_read(arm.UC_ARM_REG_SP)
            src, length, options = self.get(sp), self.get(sp + 4), self.get(sp + 8)
            assert mode == 2 and not high and self.get(options) == 1
            old = self.files[path]
            assert offset + length <= len(old)
            self.files[path] = old[:offset] + bytes(self.cpu.mem_read(src, length)) + old[offset + length:]
            return 0

        def set_size(handle, _, new_size, high):
            path, mode = self.opened[handle]
            assert mode == 2 and not high
            old = self.files[path]
            if new_size <= len(old):
                self.files[path] = old[:new_size]
            else:
                self.files[path] = old + bytes(new_size - len(old))
            return 0

        def close(handle, *_):
            path, mode = self.opened.pop(handle)
            if not (path.startswith("app:/") and mode == 1):
                assert self.io_mount

        def delete(path, *_):
            path = self.string(path)
            self.pending_creates.discard(path)
            return 0 if self.files.pop(path, None) is not None else 0x202

        def rename(src, dest, *_):
            src, dest = self.string(src), self.string(dest)
            # Recomp opens pending files by their guest names, but renames the host path.
            if src not in self.files or src in self.pending_creates:
                return 0x202
            if dest in self.files:
                return 0x402
            failure = self.fs_failures.pop(("rename", src), None)
            if failure:
                return failure
            self.files[dest] = self.files.pop(src)
            return 0

        def commit(mount, *_):
            assert self.string(mount) == "savedata" and not self.opened
            self.commit_attempt += 1
            if failure := self.fs_failures.pop(("commit", self.commit_attempt), None):
                return failure
            self.pending_creates.clear()
            return 0

        bind(0x13F04A8, "create", create)
        bind(0x13F04B4, "open", open_file, require_mount=False)
        bind(0x13F043C, "size", size, require_mount=False)
        bind(0x13F0448, "read", read, require_mount=False)
        bind(0x13F0454, "write", write)
        bind(0x13F04C0, "set_size", set_size)
        bind(0x13F046C, "close", close, require_mount=False)
        bind(0x13F0424, "delete", delete)
        bind(0x13F0430, "rename", rename)
        bind(0x13F0DB4, "commit", commit)

        def collect_dir_entries(dir_path, mode):
            is_romfs = dir_path.startswith("app:/")
            if not is_romfs:
                assert self.io_mount
            prefix = dir_path.rstrip("/") + "/"
            source = dict(self.files)
            if is_romfs:
                source.update(self.romfs)
            entries = {}
            found = dir_path.rstrip("/") in self.dirs or dir_path in self.dirs
            for p, data in source.items():
                if not p.startswith(prefix):
                    continue
                found = True
                rest = p[len(prefix):]
                if not rest:
                    continue
                if "/" in rest:
                    name = rest.split("/", 1)[0]
                    entries.setdefault(name, (True, 0))
                else:
                    entries[rest] = (False, len(data))
            for d in self.dirs:
                if not d.startswith(prefix):
                    continue
                found = True
                rest = d[len(prefix):].rstrip("/")
                if rest:
                    entries.setdefault(rest.split("/", 1)[0], (True, 0))
            if not found:
                return None
            out = []
            for name in sorted(entries):
                is_dir, length = entries[name]
                if (is_dir and (mode & 1)) or (not is_dir and (mode & 2)):
                    out.append((name, is_dir, length))
            return out

        def open_directory(out, path, mode, _):
            path = self.string(path)
            entries = collect_dir_entries(path, mode)
            if entries is None:
                return 0x202
            handle = self.alloc(4)
            self.open_dirs[handle] = [path, entries, 0]
            self.put(out, handle)
            return 0

        def get_dir_entry_count(out, handle, *_):
            _, entries, cursor = self.open_dirs[handle]
            self.cpu.mem_write(out, struct.pack("<q", max(0, len(entries) - cursor)))
            return 0

        def read_directory(out, buf, handle, _pad):
            path, entries, cursor = self.open_dirs[handle]
            if not path.startswith("app:/"):
                assert self.io_mount
            sp = self.cpu.reg_read(arm.UC_ARM_REG_SP)
            max_entries = struct.unpack("<q", self.cpu.mem_read(sp, 8))[0]
            count = 0
            while count < max_entries and cursor < len(entries):
                name, is_dir, length = entries[cursor]
                cursor += 1
                raw_name = name.encode("utf-8")[:768] + b"\0"
                rec = bytearray(784)
                rec[:len(raw_name)] = raw_name
                rec[772] = 0 if is_dir else 1
                struct.pack_into("<q", rec, 776, length)
                self.cpu.mem_write(buf + 784 * count, bytes(rec))
                count += 1
            self.open_dirs[handle][2] = cursor
            self.cpu.mem_write(out, struct.pack("<q", count))
            return 0

        def close_directory(handle, *_):
            path, _, _ = self.open_dirs.pop(handle)
            if not path.startswith("app:/"):
                assert self.io_mount

        bind(0x13F0478, "open_dir", open_directory, require_mount=False)
        bind(0x13F0484, "dir_count", get_dir_entry_count, require_mount=False)
        bind(0x13F0490, "read_dir", read_directory, require_mount=False)
        bind(0x13F03E8, "close_dir", close_directory, require_mount=False)

    def mount(self, *_):
        assert not self.io_mount
        if not self.mount_available:
            return 0
        self.io_mount = True
        self.commit_attempt = 0
        return 1

    def unmount(self, *_):
        assert self.io_mount and not self.opened
        for path in self.pending_creates:
            self.files.pop(path)
        self.pending_creates.clear()
        self.io_mount = False

    def mount_equipment(self, native):
        """Expose a RomFS equipment overlay, including packs without a plugin."""
        for manifest in sorted((native / "table/equipment").rglob("*.json")):
            rel = manifest.relative_to(native).as_posix()
            self.romfs.setdefault(f"app:/nativeNX/{rel}", manifest.read_bytes())

    def load(self, path, base, host=None):
        path = Path(path)
        if path.parent.name == "plugins":
            loc = path.parents[1] / "loc/frontier"
            if loc.is_dir():
                for manifest in loc.glob("*.bin"):
                    self.romfs.setdefault(
                        f"app:/nativeNX/loc/frontier/{manifest.name}",
                        manifest.read_bytes(),
                    )
            self.mount_equipment(path.parents[1])
        b = path.read_bytes()
        c = self.cpu
        bss = struct.unpack_from("<I", b, 0x38)[0] if len(b) >= 0x3C else 0
        span = max(0x100000, (len(b) + bss + 0xFFFF) & ~0xFFFF)
        c.mem_map(base, span)
        c.mem_write(base, b)
        mod = self.get(base + 4)
        d = base + mod + self.get(base + mod + 4)
        tags = {}
        while self.get(d):
            tags[self.get(d)] = self.get(d + 4)
            d += 8
        names, ex = {}, {}
        for i in range(self.get(base + tags[4] + 4)):
            off, val = struct.unpack_from("<II", b, tags[6] + 16 * i)
            name = self.string(base + tags[5] + off)
            names[i] = name
            if val:
                ex[name] = base + val
        services = {
            "forge_hook_create": self.hook,
            "forge_log": lambda level, fmt, msg, _: self.logs.append(
                (level, self.string(msg))
            ),
            "malloc": self.alloc,
            "calloc": self.calloc,
            "realloc": self.resize,
            "free": lambda *_: 0,
            "forge_mem_getMainTextAddr": lambda *_: 0,
            "forge_fs_mountSaveData": self.mount,
            "forge_fs_unmountSaveData": self.unmount,
            "forge_fs_getSaveDataMountPoint": lambda *_: self.mount_string,
            "forge_fs_getRomFsMountPoint": lambda *_: self.romfs_mount_string,
            "forge_fs_fileExists": lambda p, *_: int(self.string(p) in self.files),
        }
        if host:
            services.update(host)
        imports = {}
        for tab, sz in [(17, 18), (23, 2)]:
            for off in range(tags[tab], tags[tab] + tags[sz], 8):
                dest, info = struct.unpack_from("<II", b, off)
                kind = info & 255
                if kind == 23:
                    self.put(base + dest, base + self.get(base + dest))
                else:
                    assert kind in (21, 22)
                    name = names[info >> 8]
                    if name not in imports:
                        # Import thunks must never overlap the NRO's text or BSS.
                        p = imports[name] = self.alloc(4)

                        def unsupported(*_, name=name):
                            raise AssertionError(f"unexpected call: {name}")

                        ignored = name in (
                            "forge_log_getLevel",
                            "forge_hook_getContext",
                        )
                        self.stub(
                            p,
                            services.get(
                                name, (lambda *_: 0) if ignored else unsupported
                            ),
                        )
                    self.put(base + dest, imports[name])
        if "forge_onInit" in ex:
            self._init_callbacks.add(ex["forge_onInit"])
        return ex


class StrictGame(Game):
    """GU replay with the low 64 KiB protected against ARM data reads and writes."""

    strict_low_memory = True
