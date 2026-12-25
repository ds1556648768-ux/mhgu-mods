//! GU's real type1 world item pool (48CBA4/48CBB8), originally 12 slots.
//! Source em155 placed-food selection uses the original 5000 radius and
//! selector roll (MHF 81F940D8/8108D538), not GU BF858's 3000/chance.
use super::*;
#[derive(Clone,Copy)]
pub(crate) struct Food {base:u32,manager:u32,object:u32,pub(crate) slot:u8,area:u8,variant:u8,owner:u16,pub(crate) point:[f32;3]}
unsafe fn word(addr:u32)->u32{unsafe{(addr as *const u32).read_volatile()}}
unsafe fn byte(addr:u32)->u8{unsafe{(addr as *const u8).read_volatile()}}
unsafe fn half(addr:u32)->u16{unsafe{(addr as *const u16).read_volatile()}}
fn code(base:u32,offset:u32,ops:&[u32])->bool{offset.checked_add((4*ops.len())as u32).and_then(|x|base.checked_add(x)).is_some()&&ops.iter().enumerate().all(|(i,&v)|unsafe{word(base+offset+4*i as u32)==v})}
fn base(c:&MonsterContext<'_>)->Option<u32>{with_controller(c,|h,i,_|Some(h.targets[i].retail_reader()?.0)).flatten()}
fn manager(base:u32)->Option<u32>{
 if !mhgu_sdk::service::on_game_thread()||base==0||base&3!=0{return None}
 if !code(base,0x48cba4,&[0xe0611181,0xe0800101,0xe3061fe8,0xe0800001])||
    !code(base,0xbfaf4,&[0xe59f00e0,0xe79f9000])||!code(base,0xbfb0c,&[0xe5990000])||
    !code(base,0xbfb18,&[0xe5d0100c])||!code(base,0x162b7e0,&[0,3])||
    !code(base,0x4a1b38,&[0xe301136c,0xe7900001,0xe3500000,0x15900004]){return None}
 unsafe{
  if word(base.checked_add(0x1838da0)?)!=base.checked_add(0x1892550)?{return None}
  let m=word(base.checked_add(0x1892550)?);(m!=0&&m&3==0).then_some(m)
 }
}
fn row(m:u32,slot:u8)->Option<u32>{if slot>=12{return None}m.checked_add(28648+28*u32::from(slot))}
fn entry(base:u32,m:u32,slot:u8,owner:u16)->Option<Option<(Food,u8)>>{
 let r=row(m,slot)?;
 unsafe{
  let state=byte(r.checked_add(12)?);if state==0{return Some(None)}
  if state>8||word(r.checked_add(8)?)!=1{return None}
  let obj=word(r.checked_add(4)?);if obj==0||obj&3!=0||word(obj.checked_add(5528)?)!=u32::from(slot){return None}
  let d=word(obj.checked_add(4972)?);if d==0||d&3!=0||word(d.checked_add(4)?)!=22{return None}
  let variant=word(d.checked_add(8)?);if variant>3{return None}
  let area=byte(obj.checked_add(4180)?);if area==u8::MAX{return None}
  let point=[f32::from_bits(word(obj.checked_add(64)?)),f32::from_bits(word(obj.checked_add(68)?)),f32::from_bits(word(obj.checked_add(72)?))];
  point.iter().all(|x|x.is_finite()).then_some(Some((Food{base,manager:m,object:obj,slot,area,variant:variant as u8,owner,point},state)))
 }
}
#[inline(never)] fn empty_native_area(c:&MonsterContext<'_>,base:u32)->Option<bool>{
 if !permit(c)||!c.locally_owned()||c.character().area()==u8::MAX{return None}
 let m=manager(base)?;let mut occupied=false;
 for slot in 0..12 {if let Some((q,_))=entry(base,m,slot,0)?{if q.area==c.character().area(){occupied=true}}}
 Some(!occupied)
}
fn source_roll(c:&MonsterContext<'_>)->Option<bool>{
 // Source +A78==1 is the admitted active battle state; source 1096 is the
 // actual accepted action's original word, not a new GU or source RNG draw.
 if !c.in_battle(){return None}
 let epoch=with_controller(c,|h,i,_|NonZeroU64::new(h.live[i]?.opening.next_admission)).flatten()?;
 current_source_word(c,epoch).map(|w|w%100<30)
}
fn no_source_scan(c:&MonsterContext<'_>)->bool{source_roll(c)==Some(false)}
#[inline(never)] pub(super) fn no_request(c:&MonsterContext<'_>)->bool{
 let Some((mode8,known,reader))=with_controller(c,|h,i,e|{let l=h.live[i]?;if l.epoch!=e{return None}
    Some((l.flags&8!=0,l.opening.no_meat29,h.targets[i].retail_reader()?))}).flatten()else{return false};
 !mode8 || (known&&(no_source_scan(c)||empty_native_area(c,reader.0)==Some(true)||matches!(source_candidate(c),Some(None))))
}
fn owner_id(c:&MonsterContext<'_>)->Option<u16>{let s=unsafe{word(c.actor_address().checked_add(5160)?)};if s==0||s&3!=0{return None}Some(unsafe{half(s.checked_add(438)?)})}
fn source_inside(p:[f32;3])->bool{p.iter().all(|x|x.is_finite())&&(8. ..20032.).contains(&(p[0]+8044.))&&(8. ..20032.).contains(&(p[2]+8600.))}
#[inline(never)] fn visible(c:&MonsterContext<'_>,q:Food)->Option<bool>{
 if !source_inside(c.simulation_position())||!source_inside(q.point){return Some(false)}
 if !code(q.base,0x49cc4,&[0xe92d4800,0xe24dd008,0xe1a0c002,0xe1a02001]){return None}
 let p=c.simulation_position();let from=[p[0],p[1]+100.,p[2],0.];let to=[q.point[0],q.point[1],q.point[2],0.];
 let f=unsafe{core::mem::transmute::<usize,extern "C" fn(u32,*const f32,*const f32,u32,u32)->i32>((q.base+0x49cc4)as usize)};
 let v=f(c.actor_address(),from.as_ptr(),to.as_ptr(),u32::from(q.area),0);
 match v {0=>Some(true),1=>Some(false),_=>None}
}
// Pending native contexts are distinct from a definite source negative. The
// closest source object wins before the source ray test; never try the next one.
#[inline(never)] fn source_candidate(c:&MonsterContext<'_>)->Option<Option<Food>>{
 if !permit(c)||source_roll(c)!=Some(true)||!c.in_battle()||c.character().area()!=1{return None}
 let base=base(c)?;let m=manager(base)?;let owner=owner_id(c)?;let at=c.simulation_position();
 if c.primary_hunter_actor().is_none_or(|h|!h.is_quest()||h.area()!=c.character().area()){return None}
 let mut best:Option<(Food,f32,u8)>=None;
 for n in 0..12 {let Some((f,state))=entry(base,m,n,owner)?else{continue};if f.area!=c.character().area(){continue}
  let d=f.point[0]-at[0];let y=f.point[1]-at[1];let z=f.point[2]-at[2];let sq=d*d+y*y+z*z;if !sq.is_finite(){return None}
  if sq>25_000_000.{continue}
  // A consumed native row is no longer food. Do not let a second Gold
  // claim an already genuinely reserved object from the first Gold's lane.
  // This is GU's real object ownership, not an invented Frontier roll.
  if state==8 {continue}
  if matches!(state,3|4){let r=row(m,n)?;let(res,flags)=unsafe{(half(r.checked_add(20)?),word(r.checked_add(24)?))};if flags&0x10!=0&&res!=owner{continue}}
  if best.is_some_and(|(_,x,_)|sq==x){return None} // original insertion order not recoverable after equal-distance translation
  if best.is_none_or(|(_,x,_)|sq<x){best=Some((f,sq,state))}
 }
 let Some((f,_,state))=best else{return Some(None)};if state!=2{return None}
 if visible(c,f)? {Some(Some(f))}else{Some(None)}
}
#[inline(never)] pub(super) fn choose_food(c:&MonsterContext<'_>)->Option<Food>{source_candidate(c).flatten()}
fn same_live(q:Food)->Option<(u32,u8,u32,u16)>{
 let m=manager(q.base)?;if m!=q.manager{return None}let r=row(m,q.slot)?;
 let(f,state)=entry(q.base,m,q.slot,q.owner)??;
 if f.object!=q.object||f.area!=q.area||f.variant!=q.variant||f.point!=q.point{return None}
 Some((r,state,unsafe{word(r.checked_add(24)?)},unsafe{half(r.checked_add(20)?) }))
}
#[inline(never)] pub(super) fn reserve(q:Food)->bool{
 if !matches!(same_live(q),Some((_,2,flags,_))if flags&0x10==0)||!code(q.base,0x48ccb4,&[0xe92d41f0,0xe1a08002,0xe3012598,0xe3a04000]){return false}
 let f=unsafe{core::mem::transmute::<usize,extern "C" fn(u32,u32,u16)->i32>((q.base+0x48ccb4)as usize)};
 f(q.manager,q.object,q.owner)==1&&matches!(same_live(q),Some((_,3|4,flags,owner))if flags&0x10!=0&&owner==q.owner)
}
pub(crate) fn reserved(q:Food)->bool{matches!(same_live(q),Some((_,3|4,flags,owner))if flags&0x10!=0&&flags&0x100==0&&owner==q.owner)}
#[inline(never)] pub(crate) fn release(q:Food)->bool{
 if !reserved(q)||!code(q.base,0x48cd9c,&[0xe92d48f0,0xe3013598,0xe3a04000,0xe7915003]){return false}
 let f=unsafe{core::mem::transmute::<usize,extern "C" fn(u32,u32,u16)->i32>((q.base+0x48cd9c)as usize)};
 f(q.manager,q.object,q.owner)==1&&matches!(same_live(q),Some((_,5|6,flags,owner))if flags&0x40!=0&&owner==q.owner)
}
#[inline(never)] pub(super) fn consume(c:&MonsterContext<'_>,q:Food)->bool{
 if !permit(c)||c.character().area()!=q.area||owner_id(c)!=Some(q.owner)||!matches!(same_live(q),Some((_,4,flags,owner))if flags&0x10!=0&&flags&0x100==0&&owner==q.owner)||
    !code(q.base,0x48d018,&[0xe92d41f0,0xe24dd020,0xe3012598,0xe3a04000]){return false}
 let (offset,word3)=match q.variant{0=>(0,0),1=>(0xa2388,0xebff3b37),2=>(0xa2b10,0xebff3955),3=>(0xa27c8,0xebff3a27),_=>return false};
 if offset!=0&&!code(q.base,offset,&[0xe92d4bf0,0xe1a06001,0xe1a05000,word3]){return false}
 let f=unsafe{core::mem::transmute::<usize,extern "C" fn(u32,u32)->i32>((q.base+0x48d018)as usize)};
 if f(q.manager,q.object)!=1||!matches!(same_live(q),Some((_,8,flags,owner))if flags&0x100!=0&&owner==q.owner){return false}
 if offset!=0 {let apply=unsafe{core::mem::transmute::<usize,extern "C" fn(u32,i32)->i32>((q.base+offset)as usize)};apply(c.actor_address(),200);}
 true
}
