"""Replay the GU character status renderer against quest-owned equipment."""
import json

from verify_climbing import PLUGINS, create_expanded_hunter
import verify_style as style


def verify(elf, plugin, order):
    save = json.loads(style.character_save({}))
    nro = None
    if plugin:
        equipment = {"tonfa": 0x1101, "magnet-spike": 0x1001}[plugin]
        save["data"]["inventory"] = {
            "instances": {"1": {"equipment": equipment, "upgrade": 0}},
            "equipped": 1, "sets": {},
        }
        nro = PLUGINS / plugin / "dist" / plugin / "romfs/nativeNX/plugins" / (plugin.replace("-", "_") + ".nro")
    g = style.boot(elf, json.dumps(save).encode(), order, content=nro)
    actor, _, _ = style.hunters(g)
    manager = g.get(0x1885B58)
    source = g.run(0x275A30, manager)
    assert source == manager + 124
    gear = create_expanded_hunter(g, manager, 0, actor, source) if plugin else source
    panel, unrelated = g.alloc(112), g.alloc(1376)
    drawn = []
    g.stub(0x3F8634, lambda *_: 0)
    g.stub(0x62F138, lambda *_: 0)
    g.stub(0x56FDE0, lambda _, group, part, value: drawn.append((group, part, value)))
    g.put(panel + 76, source)

    g.stub(0x55BC4C, lambda *_: 0)
    g.stub(0x56E808, lambda *_: 0)

    def refresh(expected, opening=False):
        drawn.clear()
        if opening:
            g.run(0x62E910, panel, source)
        else:
            g.run(0x62EAE0, panel)
        assert drawn == [(0x28, 3, expected)], (plugin, drawn, expected)
        assert g.half(panel + 96) == expected

    # Supply GU's calculated attack (E173C index 15) before, during and
    # after a buff. The original equipment stays unchanged throughout.
    if plugin:
        g.run(0xE174C, source + 4, 15, 100)
    for index, attack in enumerate((105, 100, 105, 100)):
        g.run(0xE174C, gear + 4, 15, attack)
        refresh(attack, opening=index == 0)
    g.run(0xE174C, unrelated + 4, 15, 210)
    g.put(panel + 76, unrelated)
    refresh(210)
    if plugin:
        g.put(panel + 76, source)
        g.run(0xE174C, gear + 4, 15, 107)
        refresh(107)
        g.stub(g.originals[0x27A858], lambda *_: 0)
        g.stub(0x26E50C, lambda *_: 0)
        g.run(0x27A858, actor)
        refresh(100)
    print(f"{plugin or 'SDK only'}: {order} GU status attack refresh passed")


if __name__ == "__main__":
    elf = (PLUGINS.parent / "mhgu/main.elf").read_bytes()
    verify(elf, None, ("registry",))
    for plugin in ("tonfa", "magnet-spike"):
        for order in (("registry", "content"), ("content", "registry")):
            verify(elf, plugin, order)
