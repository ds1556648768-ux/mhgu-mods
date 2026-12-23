"""Replay PEL lookup, manager registration and live unit references in GU 1.4."""
from pathlib import Path
from tempfile import TemporaryDirectory

from unicorn import UC_HOOK_CODE, arm_const as arm

from gu_replay import MANAGER, StrictGame, build_probe
from verify_equipment_registry import install_libc_stubs

ROOT = Path(__file__).resolve().parents[3]
PROBE = r'''#![no_std]
use mhgu_sdk::particle::{Anchor, Bank, BankSource};

#[forge::entry]
fn start() {}

const PATH: &core::ffi::CStr = c"effect\\probe\\particles";
const ROUTES: &[u8] = &[0, 0, 2, 0];
const SOURCE: BankSource = BankSource::new(PATH, ROUTES);
static CACHED: Bank = Bank::new(PATH, ROUTES);
const AT: Anchor = Anchor::World([0.; 3], 0);

#[unsafe(no_mangle)]
pub unsafe extern "C" fn emit(mask: u32) -> u32 {
    unsafe { SOURCE.emit_layers(0, AT, mask, |_, _| {}) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn shared() -> u32 {
    let Some(first) = (unsafe { SOURCE.open() }) else { return 3 };
    let second = first.clone();
    unsafe { first.emit(0, AT) };
    drop(first);
    unsafe { second.emit_layers(0, AT, 3, |_, _| {}) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn cached() -> u32 {
    unsafe {
        CACHED.preload();
        CACHED.emit(0, AT);
        CACHED.resource()
    }
}
'''


def verify(probe):
    g = StrictGame((ROOT / "research/mhgu/main.elf").read_bytes())
    install_libc_stubs(g)
    api = g.load(probe, 0x6000000)
    for name in ("forge_onLoad", "forge_onInit"):
        g.run(api[name], MANAGER)
    assert g.run(api["emit"], 3) == 3  # Managers unavailable.

    def stub(fn):
        address = g.alloc(4)
        g.stub(address, fn)
        return address

    def divmod64(lo, hi, dlo, dhi):
        quotient, remainder = divmod(lo | hi << 32, dlo | dhi << 32)
        g.cpu.reg_write(arm.UC_ARM_REG_R1, quotient >> 32)
        g.cpu.reg_write(arm.UC_ARM_REG_R2, remainder & 0xFFFFFFFF)
        g.cpu.reg_write(arm.UC_ARM_REG_R3, remainder >> 32)
        return quotient & 0xFFFFFFFF

    # A resident owner supplies one PEL. Execute GU's lookup and final slot removal.
    g.stub(0x13F0118, divmod64)
    resources, methods = g.alloc(0x30000), g.alloc(64)
    g.put(0x2126A64, resources)
    g.put(resources, methods)
    g.put(methods + 48, 0xBCAD18)
    g.put(methods + 60, 0xBC8414)
    path = g.alloc(32)
    g.cpu.mem_write(path, b"effect\\probe\\particles\0")
    tag, key = 0x5A525C16, g.run(0x7CBDB4, path, 0xFFFFFFFF)
    g.put(0x1889FDC + 28, tag)
    slot = resources + 16436 + 20 * ((tag << 32 | key) % 0xC00)
    freed, units, rejected, lookups, refs = [], [], [], [], []
    pel_methods = g.alloc(8)
    g.put(pel_methods + 4, stub(lambda obj, *_: freed.append(obj)))

    def resident():
        assert not g.get(slot)
        pel, rows = g.alloc(240), g.alloc(8)
        for offset, value in ((0, pel_methods), (72, 1), (80, 1), (88, key), (92, tag),
                              (124, 2), (136, rows)):
            g.put(pel + offset, value)
        for selector in range(2):
            row = g.alloc(112)
            g.put(row + 80, selector)
            g.put(rows + 4 * selector, row)
        g.put(slot, pel)
        return pel

    # One native registration slot. Stub allocation, virtual callbacks and the draw queue.
    manager, pointers, handles, counts, invalid = (g.alloc(n) for n in (192, 16, 32, 16, 8))
    g.put(0x188A0D4, manager)
    g.put(0x2126F48, g.alloc(256))
    for i, value in enumerate((1, pointers, handles, counts, invalid)):
        g.put(manager + 92 + 4 * i, value)
    g.put(invalid + 4, 0xFFFFFFFF)
    g.put(handles + 4, 0xFFFFFFFF)
    unit_methods = g.alloc(80)
    g.put(unit_methods + 4, stub(lambda obj, *_: rejected.append(obj)))
    for offset in (72, 76):
        g.put(unit_methods + offset, stub(lambda *_: 1))
    alloc_ok = True
    g.stub(0x3288C4, lambda size, *_: g.alloc(size) if alloc_ok else 0)
    g.stub(0x328900, lambda obj, *_: g.put(obj, unit_methods))
    g.stub(0xC067EC, lambda _, __, unit, ___: units.append(unit))
    g.cpu.hook_add(UC_HOOK_CODE, lambda cpu, *_: lookups.append(cpu.reg_read(arm.UC_ARM_REG_R3)),
                   begin=0xBCAD18, end=0xBCAD18)
    g.cpu.hook_add(UC_HOOK_CODE, lambda *_: refs.append(g.get(pel + 72)),
                   begin=0x3267D0, end=0x3267D0)

    def finish():
        while units:
            unit = units.pop()
            assert g.get(unit + 52) == pel and g.get(slot) == pel
            g.run(0x32A104, unit)
            assert not g.get(unit + 52)

    def unavailable():
        assert g.run(api["emit"], 3) == 3
        assert not units and not g.get(counts) and g.get(pel + 72) == 1

    pel = resident()
    assert g.run(api["emit"], 0) == 0 and not lookups
    g.put(pel + 80, 0)  # Pending lookup still adds one reference.
    unavailable()
    g.put(pel + 80, 1)
    g.put(methods + 48, stub(lambda *_: 0))
    unavailable()

    def failed(*_):
        g.put(pel + 80, 0x50)
        g.put(pel + 72, g.get(pel + 72) + 1)
        return pel

    g.put(methods + 48, stub(failed))
    unavailable()
    g.put(methods + 48, 0xBCAD18)
    g.put(pel + 80, 1)
    g.put(pointers, 0x1234)  # Manager full.
    unavailable()
    g.put(pointers, 0)
    alloc_ok = False
    unavailable()
    alloc_ok = True
    g.put(pel + 124, 1)  # Only the first layer can spawn.
    assert g.run(api["emit"], 3) == 2 and len(rejected) == 1
    assert len(units) == 1 and not g.get(counts) and g.get(pel + 72) == 2
    finish()
    g.put(pel + 124, 2)
    other = g.run(0x3268D8, manager, pel, 0)
    assert g.run(api["emit"], 3) == 0 and g.get(counts) == 1
    finish()
    assert g.get(pel + 72) == 2
    g.run(0x326C78, manager, other, 0)
    g.run(0x887660, pel)
    assert freed == [pel]

    for name, expected in (("emit", [2, 3]), ("shared", [4, 5, 5, 6])):
        pel = resident()
        for _ in range(100):
            lookups.clear()
            refs.clear()
            assert g.run(api[name], 3) == 0 and lookups == [1]
            assert refs == expected and len(units) == len(expected), refs
            assert not g.get(pointers) and not g.get(counts)
            assert g.get(pel + 72) == 1 + len(units)
            finish()
            assert g.get(pel + 72) == 1
        # The owner leaves first. The last live unit must release the slot.
        assert g.run(api[name], 3) == 0
        g.run(0x887660, pel)
        assert g.get(pel + 72) == len(units) and pel not in freed
        finish()
        assert not g.get(slot) and not g.get(pel + 72) and freed[-1] == pel

    pel = resident()
    lookups.clear()
    for _ in range(2):
        assert g.run(api["cached"]) == pel
        finish()
    assert lookups == [2] and g.get(pel + 72) == 2
    g.run(0x887660, pel)
    assert g.get(pel + 72) == 1 and g.get(slot) == pel
    print("GU PEL references balanced across failures, shared handles, clones and owner exit. Preload retained.")


if __name__ == "__main__":
    with TemporaryDirectory() as directory:
        verify(build_probe(Path(directory), "particle-bank-probe", PROBE))
