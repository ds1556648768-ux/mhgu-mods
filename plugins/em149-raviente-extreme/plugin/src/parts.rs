//! T164, GU 1.4.0. The em149 BDD resource belongs to the single main actor.
use mhgu_sdk::{monster::context::MonsterContext,sync::Shared};
use forge::log::prelude::{info,warn};

const NORMAL: &[u8] = include_bytes!("../../parts/normal.bdd");
const BACK: &[u8] = include_bytes!("../../parts/em149_00_bodydata.bdd");
const CRYSTALS: &[u8; 220] = include_bytes!("../../parts/crystals.bin");
const BANKS: &[u8; 420] = include_bytes!("../../parts/zones.bin");
const STRIDE: usize = 44;
const SLOT7: usize = 958 + 12 * 7;

pub struct Selection {
    pub bank: u8,
    pub body: &'static [u8],
    pub zones: &'static [u8],
    pub threshold: u16,
    crystal: Option<&'static [u8]>,
    tail: bool,
}

/// Source phases 1..=5. Alternate is the independent +2726 flag.
pub fn select(phase:u8, mode:u8, action:(u8,u8), mot:u16, frame:f32, running:bool,
              broken:bool, alternate:bool) -> Selection {
    let bank = match action {
        (4, 1 | 2 | 21 | 22 | 11) => 10,
        _ if mode == 1 => 8,
        _ => 6,
    } + u8::from(alternate);
    let offset = usize::from(bank - 6) * 70;
    // 81B7B5D6 and 8173331C. The final bone 29 row is after the crystal.
    let back = mode == 1 || (action == (4,21) && !(running && frame >= 24.));
    let body = if back { BACK } else { NORMAL };
    let start = usize::from(phase - 1) * STRIDE;
    Selection {
        bank,
        body,
        zones: &BANKS[offset..offset+70],
        threshold: if phase == 5 {600} else {1500},
        crystal: (!broken).then(|| &CRYSTALS[start..start+STRIDE]),
        tail: back && !broken && !(mot == 76 && running && frame >= 150.),
    }
}

// GU 71078, BABF4, 97DDC and 99DB8. Storage is owned by the current actor.
// Same status layout as unknown-23605/plugin/src/zones.rs.
fn status(ctx:&MonsterContext<'_>) -> Option<usize> {
    let actor = ctx.actor_address() as usize;
    if actor < 0x10000 || actor & 3 != 0 || unsafe { *((actor + 30188) as *const usize) } == 0 {return None}
    let base = unsafe { *((actor + 5160) as *const usize) };
    (base >= 0x10000 && base & 3 == 0).then_some(base)
}

pub fn crystal(ctx:&MonsterContext<'_>) -> Option<u16> {
    status(ctx).map(|s| unsafe { ((s + SLOT7) as *const u16).read_volatile() })
}

pub fn reset_crystal(ctx:&MonsterContext<'_>, remaining:u16) -> bool {
    let Some(s)=status(ctx) else{return false};
    let p=(s+SLOT7) as *mut u16;
    unsafe{p.write_volatile(remaining);p.read_volatile()==remaining}
}

// Only real native storage + readback can acknowledge a completed update.
// Report transitions instead of logging the same table each frame.
#[derive(Clone,Copy,PartialEq,Eq)]
struct Receipt{actor:u32,status:usize,header:usize,bank:u8,rows:usize,crystal:u8,tail:bool}
static COMMITTED:Shared<Option<Receipt>>=Shared::new(None);
static FAILED:Shared<Option<(u32,u8)>>=Shared::new(None);
fn refused(ctx:&MonsterContext<'_>,reason:u8)->bool{
    let key=(ctx.actor_address(),reason);
    if FAILED.with(|s|{let changed=*s!=Some(key);*s=Some(key);changed}){
        warn!("em149 live parts deferred actor={} reason={reason}",key.0);
    }
    false
}

pub fn apply(ctx:&MonsterContext<'_>, selection:Selection, reset:bool) -> bool {
    let Some(s)=status(ctx) else{return refused(ctx,1)};
    // GU 709E0/710B0, 50EF4: validate the actual BDD allocation before
    // changing *any* zone pointer or reset value. A deferred BDD must not
    // leave a new bank referencing the old shape or consume phase admission.
    let actor=ctx.actor_address() as usize;
    let resource=unsafe{*((actor+30156) as *const usize)};
    if resource==0{return refused(ctx,2)}
    let header=unsafe{*((resource+100) as *const usize)};
    let rows=unsafe{*((resource+104) as *const usize)};
    if header==0||rows!=header+16||unsafe{
        core::slice::from_raw_parts(header as *const u8,16)!=&BACK[..16]
    }{return refused(ctx,3)}
    let live=unsafe{core::slice::from_raw_parts_mut(rows as *mut u8,BACK.len()-16)};
    let base=selection.body;
    let prefix=&base[16..16+STRIDE*if base.len()==BACK.len(){242}else{208}];
    let mut pos=prefix.len();
    if &live[..pos]!=prefix{live[..pos].copy_from_slice(prefix)}
    if let Some(row)=selection.crystal{
        live[pos..pos+STRIDE].copy_from_slice(row);
        pos+=STRIDE;
    }
    if selection.tail{
        live[pos..pos+STRIDE].copy_from_slice(&BACK[BACK.len()-2*STRIDE..BACK.len()-STRIDE]);
        pos+=STRIDE;
    }
    let sentinel=&BACK[BACK.len()-STRIDE..];
    live[pos..pos+STRIDE].copy_from_slice(sentinel);
    // Require the live rows and terminator actually read back, not only a valid source blob.
    let mut check=prefix.len();
    let mut valid=&live[..check]==prefix;
    if let Some(row)=selection.crystal{
        valid&=&live[check..check+STRIDE]==row;check+=STRIDE;
    }
    if selection.tail{
        valid&=&live[check..check+STRIDE]==&BACK[BACK.len()-2*STRIDE..BACK.len()-STRIDE];check+=STRIDE;
    }
    if !valid||check!=pos||&live[pos..pos+STRIDE]!=sentinel{return refused(ctx,4)}
    let slots=(s+1048) as *mut *const u8;
    for(i,row)in selection.zones.chunks_exact(10).enumerate(){
        unsafe{slots.add(i).write_volatile(row.as_ptr())};
    }
    if !selection.zones.chunks_exact(10).enumerate().all(|(i,row)|unsafe{slots.add(i).read_volatile()==row.as_ptr()}){
        return refused(ctx,5)
    }
    if reset&&ctx.locally_owned()&&!reset_crystal(ctx,selection.threshold){return refused(ctx,6)}
    let receipt=Receipt{actor:ctx.actor_address(),status:s,header,bank:selection.bank,rows:pos/STRIDE,
        crystal:selection.crystal.map_or(0,|r|1+((r.as_ptr() as usize-CRYSTALS.as_ptr() as usize)/STRIDE) as u8),tail:selection.tail};
    FAILED.with(|s|*s=None);
    if COMMITTED.with(|s|{let changed=*s!=Some(receipt);*s=Some(receipt);changed})||reset{
        info!("em149 live parts committed actor={} bank={} rows={} crystal_phase={} tail={} balance={:?} reset={}",receipt.actor,receipt.bank,receipt.rows,receipt.crystal,receipt.tail,crystal(ctx),reset&&ctx.locally_owned());
    }
    true
}
