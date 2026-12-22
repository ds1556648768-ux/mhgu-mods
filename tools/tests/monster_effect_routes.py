"""Resolve source effect names in the Rust bindings paired with a monster ARC."""

import re
import struct


def effect_routes(bindings):
    source = re.search(
        r'pub const EFFECTS: [^(]+\((c"[^"]+"),\s*&\[([0-9, ]+)\]\);',
        bindings,
    )
    assert source, "missing constant EFFECTS in monster bindings, rerun the plugin's package.py"
    path, encoded = source.groups()
    assert f"ResourceSlot::EffectUnique, path: {path}" in bindings, path
    rows = list(struct.iter_unpack("<HH", bytes(map(int, encoded.split(",")))))
    ranges = []
    end = 0
    for first, count in rows:
        assert first == end and count > 0, (first, count, end)
        end += count
        ranges.append(range(first, end))

    result = {}
    indices = []
    for name, value in re.findall(r"pub const FX_(\w+):(?:usize|\[usize;\d+\])=(\d+|\[[0-9, ]+\]);", bindings):
        group = [int(n) for n in value.strip("[]").split(",")]
        assert group == list(range(group[0], group[-1] + 1)) and name not in result
        if value.startswith("["):
            assert all(len(ranges[i]) == 1 for i in group), name
        indices.extend(group)
        result[name] = range(ranges[group[0]].start, ranges[group[-1]].stop)
    assert sorted(indices) == list(range(len(rows)))
    return result
