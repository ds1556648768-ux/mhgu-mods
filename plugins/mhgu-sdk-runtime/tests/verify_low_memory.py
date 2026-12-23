"""Check the GU replay's data guard with actual ARM loads and stores."""

from pathlib import Path

from gu_replay import STOP, StrictGame


def verify():
    game = StrictGame((Path(__file__).resolve().parents[3] / "research/mhgu/main.elf").read_bytes())
    probe = game.alloc(16)
    game.put(probe, 0xE5900000)       # ldr r0, [r0]
    game.put(probe + 4, 0xE12FFF1E)   # bx lr
    game.put(probe + 8, 0xE5801000)   # str r1, [r0]
    game.put(probe + 12, 0xE12FFF1E)

    def denied(entry, op, address, *args, pc=None, until=STOP):
        try:
            game.run(entry, *args, until=until)
        except RuntimeError as exc:
            assert f"low-address {op} at {address:#x} (4 bytes)" in str(exc), exc
            assert f"guest {entry:#x}, PC={pc or entry:#x} LR={STOP:#x}" in str(exc), exc
        else:
            raise AssertionError(f"unexpected ARM {op} at {address:#x}")

    # The two GU reads that failed on missing monster resources. Stop before
    # continuing the surrounding threat routine with an incomplete stack.
    denied(0x69E6F0, "read", 0x68, 0, 0, 0, 0, pc=0x69E6F4)
    denied(0xBB154, "read", 0, 0, until=0xBB158)

    for address in (0, 0x68, 0x202C, 0xFFFC):
        before = game.get(address)
        denied(probe, "read", address, address)
        denied(probe + 8, "write", address, address, before ^ 0xFFFFFFFF)
        assert game.get(address) == before

    # The simulator still executes GU code at low offsets, and normal data
    # accesses immediately above the guard still work.
    assert game.run(0x288) == 0
    assert game.run(probe, 0x10000) == game.get(0x10000)
    cell = game.alloc(4)
    game.run(probe + 8, cell, 42)
    assert game.run(probe, cell) == 42
    print("GU low-address reads and writes rejected, code and normal data accessible")


if __name__ == "__main__":
    verify()
