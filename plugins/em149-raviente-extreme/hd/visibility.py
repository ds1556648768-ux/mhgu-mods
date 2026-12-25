"""Compile Vita em149 appearance tables to the HD model's PartsDisp bits."""
from pathlib import Path
import os, re, struct, sys
HERE=Path(__file__).resolve().parent
sys.path.insert(0,str(Path(os.environ["WORKSHOP_ROOT"])/"equipment_workshop"))
import tool_activity

def compile_tables():
    elf=Path(os.environ["MHF_ELF"]).read_bytes()
    loads=[struct.unpack_from("<III",elf,52+i*32+4) for i in range(2)]
    def offset(address):
        for pos,va,_ in reversed(loads):
            if address>=va:
                return pos+address-va
        raise ValueError(hex(address))
    groups=(HERE/"groups.rs").read_text("utf8")
    first=int(re.search(r"FIRST_GROUP:\s*u16\s*=\s*(\d+)",groups)[1])
    slots=list(map(int,re.findall(r"\d+",groups.split("= [",1)[1])))
    assert first==10 and len(set(slots))==len(slots)==53
    base=(0,8,9,32,37,53,54,63,66,76,86)
    masks=[]
    domains=[]
    for index in range(2,39):
        ptr,=struct.unpack_from("<I",elf,offset(0x82C58890)+4*index)
        values={}
        # mhfz-monster-port/src/appearance.rs::read_table
        for j in range(87):
            obj,slot,on,_=struct.unpack_from("<BbBB",elf,offset(ptr)+4*j)
            if slot<0: break
            mat=base[obj]+slot
            assert mat<base[obj+1] and mat not in values
            values[mat]=bool(on)
        else:
            raise ValueError(index)
        if 0 in values:
            assert values.pop(0)
        domains.append(set(values))
        masks.append(sum(1<<(first+slots.index(m)) for m,v in values.items() if v))
    assert domains[:4]==[set(range(1,8))]*4
    assert all(domains[i]==domains[i+1] for i in range(4,26,2))
    assert domains[26]==set(range(66,86)) and masks[26]==0
    assert sorted(m for domain in [domains[0],*domains[4:26:2],domains[26]] for m in domain)==slots
    # Independent baseline: stage one hides 17 body materials and all but 74/84.
    hidden={3,4,5,6,7,15,26,28,29,30,31,33,39,41,52,60,62}
    default=masks[0]|sum(masks[4:26:2])
    assert {m for i,m in enumerate(slots,first) if m<66 and not default>>i&1}==hidden
    for n,mask in enumerate(masks[27:]):
        start=74-2*(n//2)+n%2
        assert {m for i,m in enumerate(slots,first) if mask>>i&1}=={start,start+10}
    return struct.pack("<37Q",*masks)

if __name__=="__main__":
    os.environ.setdefault("WORKSHOP_CALLER","Codex")
    with tool_activity.job("T164/visibility","原作体表与五期结晶显示表转为 GU 组位"):
        (HERE/"visibility.bin").write_bytes(compile_tables())
