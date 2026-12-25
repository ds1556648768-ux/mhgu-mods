// Shared HRU1 receiver for original moving class1 source shells. The only
// accepted stop receipts are actual local HLR1 HP-loss/guard or provider-
// authenticated guest receipts for the currently registered source event.
fn moving_row(row:u16)->bool{matches!(row,6|22|24|26|38|40|41)}
fn beam_row(row:u16)->bool{moving_row(row)||matches!(row,29|30|43|44|45)}
fn stop_on_hit(row:u16)->bool{moving_row(row)&&row!=38}
fn moving_speed(row:u16)->f32{match row{6|22=>120.,24=>200.,26=>180.,38=>20.,40=>240.,41=>140.,_=>0.}}
#[repr(C)]#[derive(Clone,Copy,Default)]struct HitReceipt{rule:Rule,life:api::Life,native_serial:u16,outcome:u8,reserved:u8,native_result:u32,hp_before:i16,hp_after:i16}
#[repr(C)]struct RemoteHit{rule:Rule,sender:u32,sender_generation:u32,remote_quest:u32,remote_life:u32,sender_slot:u8,outcome:u8,native_serial:u16,native_result:u32,hp_before:i16,hp_after:i16}
#[repr(C)]struct Hru{ready:extern "C" fn()->bool,track:extern "C" fn(&Rule,u32,extern "C" fn(&RemoteHit))->bool,close:extern "C" fn(&Rule),_report:usize}
const _:()={assert!(core::mem::size_of::<HitReceipt>()==56);assert!(core::mem::size_of::<RemoteHit>()==60);};
fn hru()->Option<&'static Hru>{unsafe{service::find_on_game_thread(c"dongshu::FrontierHdeReceiptUplinkV1",u32::from_le_bytes(*b"HRU1"))}}
#[derive(Clone,Copy)]struct Contact{key:Key,id:u32,rule:Rule,serial:u16,remote_hit:bool}
static MOVING_HITS:Shared<Vec<Contact>>=Shared::new(Vec::new());
fn actual_result(outcome:u8,prior:i16,after:i16,native:u32)->bool{
 prior>0&&after>=0&&after<=prior&&(outcome==2||(outcome==1&&after<prior&&native!=0))
}
extern "C" fn remote_hit(r:&RemoteHit){
 let Some(ctx)=(unsafe{MonsterContext::from_raw(r.rule.owner)})else{return};
 let Some(k)=key(&ctx).filter(|k|k.owned)else{return};
 if !scope(&ctx)||r.sender_slot>=4||r.sender_slot==k.controller||r.sender_generation==0||r.remote_quest==0||r.remote_life==0||r.native_serial==u16::MAX||
   !actual_result(r.outcome,r.hp_before,r.hp_after,r.native_result){return}
 let Some(m)=mhgu_sdk::hunter::party::member(r.sender)else{return};
 if m.role!=Role::Remote||m.slot!=r.sender_slot||m.generation!=r.sender_generation||!m.current(){return}
 MOVING_HITS.with(|hits|if let Some(h)=hits.iter_mut().find(|h|h.key==k&&h.rule==r.rule){h.remote_hit=true;});
}
fn track_moving(k:Key,id:u32,e:Event,serial:u16)->bool{
 let Some(l)=life(k)else{return false};let Some(u)=hru()else{return false};let r=rule(k,l,e);
 if !(u.ready)()||!(u.track)(&r,id,remote_hit){return false}
 MOVING_HITS.with(|hits|{
  if hits.iter().any(|h|h.key==k&&h.id==id){return false}
  hits.push(Contact{key:k,id,rule:r,serial,remote_hit:false});true
 })
}
fn close_moving_receipt(owner:u32,id:u32){
 let old=MOVING_HITS.with(|hits|hits.iter().position(|h|h.key.actor==owner&&h.id==id).map(|i|hits.swap_remove(i)));
 if let(Some(h),Some(u))=(old,hru()){(u.close)(&h.rule);}
}
fn close_moving_owner(owner:u32){
 let old=MOVING_HITS.with(|hits|{let mut rows=Vec::new();let mut i=0;while i<hits.len(){if hits[i].key.actor==owner{rows.push(hits.swap_remove(i));}else{i+=1;}}rows});
 if let Some(u)=hru(){for h in old{(u.close)(&h.rule);}}
}
pub(crate) fn moving_hit(ctx:&MonsterContext<'_>,id:u32)->bool{
 if !party(){return ctx.world_attack_contact(id).is_some_and(|v|v!=255)}
 let Some(k)=key(ctx).filter(|k|k.owned)else{return false};
 let Some(h)=MOVING_HITS.with(|hits|hits.iter().copied().find(|h|h.key==k&&h.id==id))else{return false};
 if h.remote_hit{return true}
 let Some(l)=life(k)else{return false};let Some(api)=hlr()else{return false};let mut r=HitReceipt::default();
 (api.view)(&h.rule,&l,&mut r)&&r.rule==h.rule&&r.life==l&&r.native_serial==h.serial&&actual_result(r.outcome,r.hp_before,r.hp_after,r.native_result)
}
pub(crate) fn moving_close(ctx:&MonsterContext<'_>,id:u32){
 if party(){close_moving_receipt(ctx.actor_address(),id);}
 ds_sdk::world::cancel_world_attack(ctx,id);
}
