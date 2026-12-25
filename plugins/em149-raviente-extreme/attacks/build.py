"""Generate em149 contacts from the resolved P0 tables."""
import json
import struct
import sys
import os
from pathlib import Path

OUT = Path(__file__).resolve().parent
sys.path.insert(0, str(Path(os.environ["WORKSHOP_ROOT"]) / "equipment_workshop"))
import tool_activity

# Source dispatcher 81E58304 is the direct ordinary attached-attack path.
# Generate for every available HD clip; the runtime consumes only the actual
# clip/frame. Do not use a manually-maintained AI clip whitelist. Source 51/52
# retain their independent special-reaction path instead of ordinary damage.
DIRECT = '0x81e58304'
DIRECTIONAL = {51, 52}
# Same mapping as the shared mhfz-monster-port/src/combat.rs, including 38->43.
REACTION = {1:1, 2:2, 3:2, 34:18, 38:43, 156:3}


def f32(x):
    return struct.unpack('<f', struct.pack('<f', x))[0]


def volume_group(entries):
    # mhfz-monster-port/src/combat.rs shapes / attack_shapes. R02 Rig::parse
    # established FSKL IDs 0..62 are also GU joint indices.
    data = bytearray()
    gate = count = 0
    for bone, kind, span, _, flags, _, radius, x, y, z, u, v, w in entries:
        if bone == 125:
            assert count == 0 and kind.bit_count() == 1 and span > 0
            gate, count = kind, span
            continue
        if bone in (126, 127):
            assert len(entries) == 1 and kind == 0 and radius > 0
            data.extend(struct.pack('<HH8xf32x', 65535, 65535, radius))
            continue
        assert 0 <= bone <= 62 and flags == 0 and kind in (0, 1) and radius > 0
        data.extend(struct.pack('<HHH2xH2x4f4x3f4x', bone, 65535, kind,
                                gate if count else 0, radius, x, y, z, u, v, w))
        if count:
            count -= 1
    assert not count and data
    return data


def contact(row, emd, group, duration=None):
    # Restricted combat.rs hit_record subset. Native direction for attached strikes.
    raw = bytes.fromhex(row['raw'])
    delay, active, power, reaction, _, flags = struct.unpack_from('<6H', raw)
    assert flags in (0x52, 0x54, 0x94)
    assert raw[15] in (1, 5, 17) and raw[20] in (0, 4) and emd[:3] == [1, 1, 1]
    assert power <= 255 and raw[33] < 128
    ticks = min(255, int(f32((active >> 1) * f32(1 / emd[3]))))
    data = bytearray(32)
    struct.pack_into('<HHHB', data, 0, (delay>>1)*2, duration or 2*ticks, power, REACTION[reaction])
    data[8] = (0x10 if flags & 6 == 4 else 0) | (0x20 if flags & 0x80 else 0)
    data[11], data[12], data[25], data[29] = raw[14], raw[15] & 4, group, raw[33]
    if raw[20] == 4:
        data[16], data[24] = 4, raw[24]
    data[31] = 6 if power >= 95 else 5 if power >= 75 else 4 if power >= 55 else 3 if power >= 35 else 0
    return data


def encode_hts(groups):
    # mhgu-resource/src/hts.rs ShapeGroups::encode
    hts = bytearray(struct.pack('<8sI4x', b'HTS\0\x15\x10\x13\x20', len(groups)))
    hts.extend(bytes(8*len(groups)))
    for i, data in enumerate(groups):
        struct.pack_into('<II', hts, 16+8*i, len(data)//48, len(hts))
        hts.extend(data)
    return hts


def directional_shapes(src):
    # Keep the two source rules independent of active HDE indices. A contact
    # requires a verified hunter reaction before it can be registered.
    groups, rules = [], []
    for index in (51,52):
        site, = [e for e in src['class58'] if e['row']==index and e['hdEnd']]
        row=src['rows'][index]
        raw=bytes.fromhex(row['raw'])
        entries=src['geometry'][str(row['resolved'])]['entries']
        assert row['power']==0 and raw[14]==50 and row['reaction']==(45 if index==51 else 78)
        assert row['delay']==0 and raw[10:12]==b'\x94\x00'
        rules.append(dict(source=index, group=len(groups), motion=site['mot'], frame=site['frames'][0],
                          reaction=row['reaction'], strength=raw[14], power=0, guard_bits=0x30,
                          space='joint' if index==51 else 'local_hunter_at_spawn',
                          lifetime='action' if index==51 else 'independent_fade',
                          skip_airborne=index==51, source_record=row['raw']))
        groups.append(volume_group(entries))
    path=OUT/'directional.hts'
    lines=['// Class 58 source row 51. The SDK takes a single group with one serial.',
           'const BONES:&[(u16,f32,[f32;3],[f32;3])]=&[']
    for bone,kind,_,_,_,_,r,x,y,z,u,v,w in src['geometry']['31']['entries']:
        a=[x,y,z]
        b=[u,v,w] if kind else a
        lines.append(f'    ({bone},{r},{a},{b}),')
    lines.append('];')
    (OUT/'directional.rs').write_text('\n'.join(lines)+'\n','utf8')
    path.write_bytes(encode_hts(groups))
    buf=path.read_bytes()
    # Independent shape 31/32 reference: 14 spheres + 18 capsules, one world sphere.
    assert struct.unpack_from('<4I',buf,16)==(32,32,1,1568) and len(buf)==1616
    assert [struct.unpack_from('<H',buf,36+48*i)[0] for i in range(32)].count(1)==18
    assert struct.unpack_from('<HH8xf',buf,1568)==(65535,65535,6000.)
    assert [(r['motion'],r['frame']) for r in rules]==[(52,18),(48,200)]
    (OUT/'directional.json').write_text(json.dumps(rules,indent=2)+'\n','utf8')
    print("51/52, 33 volumes, guard 0x30, strength 50")
    return groups


def build():
    src = json.loads((OUT.parent/'local/attack-timing.json').read_text(encoding='utf-8-sig'))
    directional=directional_shapes(src)
    sites = [e for e in src['class58'] if e['hdEnd'] and e['callee']==DIRECT
             and e['row'] not in DIRECTIONAL]
    # 81B793C2..942E. Five comparisons converge on one source call.
    sweep,=[e for e in sites if e['pc']=='0x81b7942e']
    assert (sweep['mot'],sweep['row'],sweep['frames'][-1])==(53,24,408)
    sweep['frames']=[8,108,208,308,408]
    ordinal = {}
    coverage = []
    groups = {}
    hde = bytearray(struct.pack('<8sI4x', b'HDE\0\x21\x01\x16\x20', len(sites)))
    events = ['// (clip, crossed frame, HDE row, channel) generated by build.py',
              'const EVENTS: &[(u16, u16, u16, AttackChannel)] = &[']
    for i, site in enumerate(sites):
        pc = site['pc']
        row = src['rows'][site['row']]
        shape = str(row['resolved'])
        if shape not in groups:
            groups[shape] = volume_group(src['geometry'][shape]['entries'])
        hde.extend(contact(row, site['emd0'], list(groups).index(shape),
                           32766 if row['row'] in (3, 7, 18) else None))
        for j, at in enumerate(site['frames']):
            assert at == int(at) and at <= site['hdEnd']
            # 20@1040 and 37@190 overlap the next attack. 78 has 112-frame sweeps.
            mot=site['mot']
            # Adjacent original turn contacts have overlapping lifetimes at
            # the source 0.8 rate. Preserve both active rows, not one last-write.
            index=ordinal.get(mot,0); ordinal[mot]=index+1
            second = ((mot,at) in ((20,1150),(37,190),(36,190),(38,190))
                      or (mot in (53,78) and j%2) or (mot in (3,4,5,6,8,9) and index%2))
            coverage.append(dict(mot=mot,frame=int(at),pc=pc,source=row['row'],
                                 power=row['power'],reaction=row['reaction'],shape=int(shape),hde=i,
                                 channel='Secondary' if second else 'Primary'))
            channel = 'Secondary' if second else 'Primary'
            events.append(f"    ({site['mot']}, {int(at)}, {i}, AttackChannel::{channel}), // {pc} source {row['row']} shape {shape}")
        tool_activity.progress(i+1, total=len(sites))
    events.append('];')
    def append(row, key, geometry, emd=(1,1,1,1), duration=None):
        if key not in groups:
            groups[key] = volume_group(geometry)
        hde.extend(contact(row, list(emd), list(groups).index(key), duration))
        return (len(hde)-16)//32-1

    events.append('const RAGE: &[(u16,u16,u16)] = &[')
    rage = {}
    for e in src['class58']:
        if e['row'] != 58 or not e['hdEnd']:
            continue
        k = e['emd0'][3]
        row = src['rows'][58]
        shape = str(row['resolved'])
        if k not in rage:
            rage[k] = append(row, shape, src['geometry'][shape]['entries'], e['emd0'])
        events.append(f"    ({e['mot']}, {e['frames'][0]}, {rage[k]}), // {e['pc']}")
    events.append('];')
    row = src['rows'][34]
    shape = str(row['resolved'])
    for name, speed in [('BURST',0.8),('BURST48',0.6)]:
        i = append(row, shape, src['geometry'][shape]['entries'], (1,1,1,f32(speed)))
        events.append(f'const {name}: u16 = {i};')
    objects = json.loads((OUT.parent/'local/p0-followup.json').read_bytes())['objects']
    for key in ('62/77','62/78','62/80','62/81','98/117','98/118'):
        obj = objects[key]
        raw = struct.pack('<20H',*obj['raw'])
        i = append({'raw':raw.hex()}, key, [obj['geometry']])
        events.append(f"const ROW{key.split('/')[1]}: u16 = {i};")
        if key == '98/118':
            upgraded = bytearray(raw)
            # The second serial starts at timer 18, including the initial 4 delay.
            struct.pack_into('<HHHH',upgraded,0,0,4+210-18,60,156)
            i = append({'raw':upgraded.hex()}, key, [obj['geometry']])
            events.append(f'const LAUNCH: u16 = {i};')
    struct.pack_into('<I',hde,8,(len(hde)-16)//32)
    for obj in (76,79,83):
        events.append(f'const SEQ{obj}: &[(u16,f32,f32)] = &[')
        for t,x,z in objects[f'62/{obj}']['tickXZ']:
            events.append(f'    ({t},{x},{z}),')
        events.append('];')
    events.append('const SPAWNS: &[(u16,u16,u16)] = &[')
    for e in src['class62']:
        if e['hdEnd']:
            events.append(f"    ({e['mot']},{int(e['frames'][0])},{e['arg2']}), // {e['pc']}")
    # Append only HTS groups. No ordinary channel may fire these reactions.
    assert len(groups)+2 <= 255
    with (OUT/'directional.rs').open('a',encoding='utf8') as f:
        f.write(f'const DIRECTIONAL_GROUP: u16 = {len(groups)};\n')
    hts = encode_hts([*groups.values(),*directional])
    assert struct.unpack_from('<I',hts,16+len(groups)*8)[0]==32
    assert struct.unpack_from('<I',hts,16+(len(groups)+1)*8)[0]==1
    expected={(e['mot'],int(f),e['pc'],e['row']) for e in sites for f in e['frames']}
    actual={(e['mot'],e['frame'],e['pc'],e['source']) for e in coverage}
    assert expected==actual and len(actual)==len(coverage)
    (OUT/'coverage.json').write_text(json.dumps(dict(source_calls=len(src['class58']),
        ordinary_hd_sites=len(sites),ordinary_events=coverage,groups=len(groups)+2,
        excluded_direct=[e for e in src['class58'] if e['callee']==DIRECT and e not in sites]),indent=2)+'\n','utf8')
    (OUT/'attack.hde').write_bytes(hde)
    (OUT/'hit_size.hts').write_bytes(hts)
    (OUT/'windows.rs').write_text('\n'.join(events+ ['];', '']), encoding='utf-8')


if __name__ == '__main__':
    with tool_activity.job('T164/attacks/build', '极蛇攻击时序与判定体'):
        build()
