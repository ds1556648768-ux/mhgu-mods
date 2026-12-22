"""Set up the GU smithy for Frontier weapon upgrades."""


def setup_smithy(g):
    """Provide a local hunter, wallet and full item table for the GU facilities."""
    from verify_trade import setup_items

    manager = g.alloc(40032)
    g.put(0x1885B58, manager)
    local = manager + 124
    g.put(local + 28, 7 | (1 << 16))
    g.stub(0x276278, lambda *_: 0)
    g.stub(0x275A30, lambda *_: local)
    g.put(0x188C670, g.alloc(27704))
    money = g.get(0x1897F78) + 36
    pouch, _, _ = setup_items(g)
    table = g.get(0x18583A8)
    entries, records = g.get(table + 28), g.alloc(2991 * 56)
    g.put(entries + 100, 2991)
    g.put(entries + 108, records)
    g.stub(0xB84114, lambda *_: 0)
    return local, money, pouch, records


def supply_recipe(g, pouch, records, recipe, price):
    g.put(g.get(0x1897F78) + 36, price)
    g.cpu.mem_write(pouch + 26, bytes(200))
    for i, (item, qty) in enumerate(recipe["materials"]):
        g.put(records + 56 * item + 8, item)
        g.cpu.mem_write(records + 56 * item + 14, b"\x63")
        g.put(pouch + 26 + 4 * i, item | (qty << 16))
