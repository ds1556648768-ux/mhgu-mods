// Attached MAA2 source is a separately allocated native joint-bound HDE;
// its native root remains on the original skeleton. No position approximation.
const ATTACHED_TAG:u32=0xe5cc0000;
const ATTACHED_MASK:u32=0xfffc0000;
#[derive(Clone,Copy)]struct AttachedHost{e:Event,origin:u8,id:u32,serial:u16,clip:u16,life:api::Life,action:mhgu_sdk::monster::ActionId,entry:Option<(u16,u16)>,total:f32,elapsed:f32,closed:bool}
#[derive(Clone,Copy)]struct AttachedPeer{e:Event,origin:u8,id:u32,serial:u16,clip:u16,action:mhgu_sdk::monster::ActionId,retained:bool,last_frame:f32,entry:(u16,u16),seq:u16,life:api::Life,closed:bool,source_closed:bool}
#[derive(Clone,Copy)]struct AttachedParts{seq:u16,parts:[Option<[u32;3]>;2],wait:f32}
struct AttachedState{key:Option<Key>,seq:Option<ActionSequence>,host:Vec<AttachedHost>,peer:Vec<AttachedPeer>,parts:Vec<AttachedParts>}
const ATTACHED_EMPTY:AttachedState=AttachedState{key:None,seq:None,host:Vec::new(),peer:Vec::new(),parts:Vec::new()};
static ATTACHED:Shared<AttachedState>=Shared::new(ATTACHED_EMPTY);
fn attached_party(ctx:&MonsterContext<'_>)->bool{crate::quest_party::network_hunt().is_some()&&body_network::scope(ctx)&&ctx.character().area()==1}
fn attached_row(clip:u16,row:u16)->bool{crate::action_batch::ground_events(clip).is_some_and(|v|v.iter().any(|(_,r)|*r==row))}
pub(crate) fn attached_tagged(w:&Words)->bool{w[0]&ATTACHED_MASK==ATTACHED_TAG}
fn attached_header(seq:u16,part:u32)->u32{ATTACHED_TAG|(part<<16)|u32::from(seq)}
// This protocol preserves the immutable source controller in the two unused
// high bits of the original six-bit HDE row. The shared local Rule also
// uses that source controller, not the currently observed controller.
fn attached_meta(e:Event,origin:u8)->u32{metadata(e)|(u32::from(origin)<<22)}
fn attached_event(source:u32,meta:u32)->Option<(Event,u8)>{
 let origin=((meta>>22)&3)as u8;
 let e=decode_event(source,meta&!(3<<22))?;Some((e,origin))
}
fn attached_remaining(k:Key,id:u32,serial:u16)->Option<f32>{
 let n=native(k,id)?;if n.serial!=serial{return None}
 let (delay,duration)=unsafe{(crate::rd::<f32>(n.raw+92),crate::rd::<f32>(n.raw+96))};
 (delay.is_finite()&&duration.is_finite()&&delay>=0.&&duration>0.&&(delay+duration).is_finite()).then_some(delay+duration)
}
fn attached_clear(ctx:&MonsterContext<'_>,s:&mut AttachedState,now:Option<Key>){
 if let Some(old)=s.key.filter(|k|k.actor==ctx.actor_address()&&k.spawn==ctx.spawn()){
  let actual=Key{controller:ctx.network_controller().unwrap_or(old.controller),owned:ctx.locally_owned(),area:ctx.character().area(),..old};
  for h in &s.host{cancel(ctx,actual,h.id,h.serial)}
  for p in &s.peer{if p.id!=0{cancel(ctx,actual,p.id,p.serial)}}
 }
 *s=AttachedState{key:now,..ATTACHED_EMPTY};
}
#[repr(C)]struct AttachedHandoff{rule:Rule,id:u32,previous_controller:u8,current_controller:u8,previous_local:u8,current_local:u8}
#[repr(C)]struct AttachedHandoffApi{rebind:extern "C" fn(&AttachedHandoff)->bool}
const _:()=assert!(core::mem::size_of::<AttachedHandoff>()==40);
fn attached_handoff_api()->Option<&'static AttachedHandoffApi>{unsafe{service::find_on_game_thread(c"dongshu::FrontierHdeLocalHandoffV1",u32::from_le_bytes(*b"HLT1"))}}
#[inline(never)]
fn attached_rebind_local(ctx:&MonsterContext<'_>,old:Key,k:Key,p:&mut AttachedPeer)->bool{
 let Some(l)=life(k)else{return false};let Some(h)=attached_handoff_api()else{return false};
 if p.closed||p.source_closed||p.id==0||p.life!=l||!attached_party(ctx)||
    !body_network::attached_previous(ctx,old.controller,p.entry,p.clip,p.action){return false}
 let Some(before)=native(k,p.id)else{return false};
 if before.serial!=p.serial||before.row!=p.e.row||before.group!=p.e.group||before.registered!=1||
    !matches!(before.targets,1|23)||attached_remaining(k,p.id,p.serial).is_none(){return false}
 let req=AttachedHandoff{rule:rule_origin(old,l,p.e,p.origin),id:p.id,previous_controller:old.controller,current_controller:k.controller,
   previous_local:u8::from(old.owned),current_local:u8::from(k.owned)};
 if !(h.rebind)(&req){return false}
 let Some(after)=native(k,p.id)else{return false};
 if after!=(Native{targets:1,..before}){return false}
 p.retained=true;p.last_frame=ctx.character().motion_frame().frame;true
}
#[inline(never)]
fn attached_control(ctx:&MonsterContext<'_>,s:&mut AttachedState,k:Key)->bool{
 let Some(old)=s.key else{return false};
 if old.actor!=k.actor||old.spawn!=k.spawn||old.area!=k.area||old.generation!=k.generation||old.controller==k.controller||
    !attached_party(ctx){return false}
 // Rebind each existing local root exactly once. No allocation, no attack
 // replay, no new event. A failed admission follows the original cancellation.
 let l=life(k);
 let mut retained=Vec::new();
 for h in s.host.drain(..){
   if !h.closed{if let (Some(entry),Some(l))=(h.entry,l){if h.life==l{
     let mut p=AttachedPeer{e:h.e,origin:h.origin,id:h.id,serial:h.serial,clip:h.clip,action:h.action,retained:false,last_frame:ctx.character().motion_frame().frame,entry,seq:0,life:l,closed:false,source_closed:false};
     if attached_rebind_local(ctx,old,k,&mut p){retained.push(p);continue}
   }}}
   cancel(ctx,k,h.id,h.serial);
 }
 for mut p in s.peer.drain(..){
   if attached_rebind_local(ctx,old,k,&mut p){retained.push(p);continue}
   if p.id!=0{cancel(ctx,k,p.id,p.serial);}
 }
 *s=AttachedState{key:Some(k),peer:retained,..ATTACHED_EMPTY};true
}
#[inline(never)]
fn attached_retained_tick(ctx:&MonsterContext<'_>,k:Key,s:&mut AttachedState){
 if !s.peer.iter().any(|p|p.retained&&p.id!=0){return}
 let live=attached_party(ctx);let l=life(k);let m=ctx.character().motion_frame();let stamp=body_network::accepted_entry(ctx);
 for p in s.peer.iter_mut().filter(|p|p.retained&&p.id!=0){
   if !live||l!=Some(p.life)||ctx.current_action()!=p.action||ctx.character().packed_motion()!=p.clip||m.ended||
      !m.frame.is_finite()||!m.blend.is_finite()||m.blend>0.||stamp.is_some_and(|stamp|stamp!=p.entry)||
      (m.frame<p.last_frame&&!(p.clip==89&&m.restart==56.&&m.frame>=56.))||attached_remaining(k,p.id,p.serial).is_none(){
     // Natural expiration or source-motion end, not a hit report.
     cancel(ctx,k,p.id,p.serial);p.id=0;p.closed=true;p.source_closed=true;
   }else{p.last_frame=m.frame;}
 }
 s.peer.retain(|p|!p.retained||p.id!=0);
}
pub(crate) fn attached_identity(ctx:&MonsterContext<'_>){let k=key(ctx);ATTACHED.with(|s|{
 if s.key!=k{if !k.is_some_and(|k|attached_control(ctx,s,k)){attached_clear(ctx,s,k);}}
 if let Some(k)=k{attached_retained_tick(ctx,k,s);}
});}
// Former Ground owner relinquishes only this exact successful local rebind.
// Other retained roots and all failed transfers continue normal retirement.
#[inline(never)]
pub(crate) fn attached_relinquished(ctx:&MonsterContext<'_>,id:u32)->bool{
 let Some(k)=key(ctx).filter(|k|!k.owned)else{return false};
 ATTACHED.with(|s|s.key==Some(k)&&s.peer.iter().any(|p|p.retained&&p.id==id&&p.id!=0&&!p.closed&&
   native(k,id).is_some_and(|n|n.serial==p.serial&&n.row==p.e.row&&n.group==p.e.group&&n.targets==1&&n.registered==1)))
}
pub(crate) fn attached_destroy(actor:u32){ATTACHED.with(|s|if s.key.is_some_and(|k|k.actor==actor){*s=ATTACHED_EMPTY});}
pub(crate) fn attached_idle()->bool{ATTACHED.with(|s|s.host.is_empty()&&s.peer.iter().all(|p|p.id==0&&p.source_closed)&&s.parts.is_empty())}
pub(crate) fn attached_spawn(ctx:&mut MonsterContext<'_>,row:u16,elapsed:f32)->Option<u32>{
 if crate::native::solo().is_some(){return ctx.spawn_attached_attack_with_handle(row,elapsed)}
 if !attached_party(ctx)||!elapsed.is_finite()||elapsed<0.{return None}
 let k=key(ctx).filter(|k|k.owned)?;let local_life=life(k)?;let clip=ctx.character().packed_motion();
 if !attached_row(clip,row)||!(hlr()?.ready)(){return None}
 let id=ctx.spawn_attached_attack_with_handle(row,elapsed)?;
 let result=(||{
  let n=native(k,id)?;if n.row!=row||n.group>255{return None}
  let total=attached_remaining(k,id,n.serial)?+elapsed;if !total.is_finite(){return None}
  let e=Event{source:id,serial:n.serial,row:n.row,group:n.group};let n=bound_origin(k,id,e,k.controller)?;
  let h=AttachedHost{e,origin:k.controller,id,serial:n.serial,clip,life:local_life,action:ctx.current_action(),entry:body_network::accepted_entry(ctx),total,elapsed:4.,closed:false};
  ATTACHED.with(|s|{if s.key!=Some(k){attached_clear(ctx,s,Some(k));}s.host.push(h);});Some(id)
 })();
 if result.is_none(){ctx.cancel_world_attack(id);if let Some(h)=hlr(){(h.unbind)(k.actor,id);}}result
}
fn attached_emit(ctx:&MonsterContext<'_>,seq:u16,h:AttachedHost,remaining:f32)->bool{
 let Some((entry,epoch))=h.entry else{return false};let age=h.total-remaining;
 if !age.is_finite()||age<0.||remaining<=0.{return false}
 let first=[attached_header(seq,0),h.e.source,attached_meta(h.e,h.origin),u32::from(entry)|(u32::from(epoch)<<16)];
 let second=[attached_header(seq,1),age.to_bits(),remaining.to_bits(),u32::from(h.clip)|(u32::from(ctx.character().area())<<16)];
 network::send(ctx,&first)&&network::send(ctx,&second)
}
pub(crate) fn attached_owner_tick(ctx:&MonsterContext<'_>){
 let Some(k)=key(ctx).filter(|k|k.owned)else{return};let dt=ctx.character().scene_frames();
 if !dt.is_finite()||dt<0.{return}
 let stamp=body_network::accepted_entry(ctx);
 ATTACHED.with(|s|{
  if s.key!=Some(k){attached_clear(ctx,s,Some(k));}
  let active=attached_party(ctx)&&life(k).is_some();
  for h in &mut s.host{
    let same=active&&ctx.current_action()==h.action&&ctx.character().packed_motion()==h.clip;
    if h.entry.is_none()&&same{h.entry=stamp;}
    let rem=if same&&h.entry==stamp{attached_remaining(k,h.id,h.serial)}else{None};
    if let Some(rem)=rem{
      h.elapsed+=dt;if h.elapsed>=4.{let seq=s.seq.get_or_insert_with(ActionSequence::default).issue();if attached_emit(ctx,seq,*h,rem){h.elapsed=0.;}}
    }else{
      if !h.closed{cancel(ctx,k,h.id,h.serial);h.closed=true;}
      if let Some((entry,epoch))=h.entry{
        let seq=s.seq.get_or_insert_with(ActionSequence::default).issue();
        if network::send(ctx,&[attached_header(seq,2),h.e.source,attached_meta(h.e,h.origin),u32::from(entry)|(u32::from(epoch)<<16)]){h.elapsed=f32::INFINITY;}
      }else{h.elapsed=f32::INFINITY;}
    }
  }
  s.host.retain(|h|!h.closed||h.elapsed.is_finite());
 });
}
fn attached_close_peer(ctx:&MonsterContext<'_>,k:Key,s:&mut AttachedState,e:Event,origin:u8,entry:(u16,u16),seq:u16){
 if let Some(p)=s.peer.iter_mut().find(|p|p.e==e&&p.origin==origin&&p.entry==entry){
  if !newer(seq,p.seq)&&seq!=p.seq{return}
  if p.id!=0{cancel(ctx,k,p.id,p.serial);p.id=0;}p.seq=seq;p.closed=true;p.source_closed=true;
 }else{let Some(l)=life(k)else{return};s.peer.push(AttachedPeer{e,origin,id:0,serial:0,clip:0,action:ctx.current_action(),retained:false,last_frame:ctx.character().motion_frame().frame,entry,seq,life:l,closed:true,source_closed:true});}
}
pub(crate) fn attached_receive(ctx:&MonsterContext<'_>,w:Words){
 let Some(k)=key(ctx).filter(|k|!k.owned)else{return};
 if !attached_tagged(&w)||!attached_party(ctx){return}
 let seq=w[0]as u16;let part=((w[0]>>16)&3)as usize;
 ATTACHED.with(|s|{
  if s.key!=Some(k){attached_clear(ctx,s,Some(k));}
  if part==2{
    if let Some((e,origin))=attached_event(w[1],w[2]){if origin==k.controller{attached_close_peer(ctx,k,s,e,origin,(w[3]as u16,(w[3]>>16)as u16),seq);}}return
  }
  if part>1{return}let data=[w[1],w[2],w[3]];
  if let Some(a)=s.parts.iter_mut().find(|a|a.seq==seq){
    if a.parts[part].is_none(){a.parts[part]=Some(data)}else if a.parts[part]!=Some(data){a.wait=f32::INFINITY;}
  }else if s.parts.len()<128{let mut a=AttachedParts{seq,parts:[None;2],wait:0.};a.parts[part]=Some(data);s.parts.push(a);}
 });
}
fn attached_apply(ctx:&mut MonsterContext<'_>,k:Key,s:&mut AttachedState,a:AttachedParts){
 let [Some(first),Some(second)]=a.parts else{return};
 let Some((e,origin))=attached_event(first[0],first[1])else{return};if origin!=k.controller{return}let entry=(first[2]as u16,(first[2]>>16)as u16);
 let [age,rem]=[second[0],second[1]].map(f32::from_bits);let clip=second[2]as u16;let area=(second[2]>>16)as u16;
 if !age.is_finite()||age<0.||!rem.is_finite()||rem<=a.wait||!a.wait.is_finite()||area!=1||
   !attached_row(clip,e.row)||!attached_party(ctx)||body_network::accepted_entry(ctx)!=Some(entry)||ctx.character().packed_motion()!=clip{return}
 let Some(l)=life(k)else{return};
 if let Some(p)=s.peer.iter_mut().find(|p|p.e==e&&p.origin==origin&&p.entry==entry){
   if p.source_closed||!newer(a.seq,p.seq){return}p.seq=a.seq;
   // Same local hunter life never resubmits an already accepted source.
   if p.life==l{return}
   if p.id!=0{cancel(ctx,k,p.id,p.serial);p.id=0;}
 }
 let elapsed=age+a.wait;if !elapsed.is_finite(){return}
 let Some(id)=ctx.spawn_attached_attack_with_handle(e.row,elapsed)else{return};
 let accepted=(||{
   let n=native(k,id)?;if n.row!=e.row||n.group!=e.group||(attached_remaining(k,id,n.serial)?-(rem-a.wait)).abs()>0.02{return None}
   Some(bound_origin(k,id,e,origin)?.serial)
 })();
 if let Some(serial)=accepted{
   let p=AttachedPeer{e,origin,id,serial,clip,action:ctx.current_action(),retained:false,last_frame:ctx.character().motion_frame().frame,entry,seq:a.seq,life:l,closed:false,source_closed:false};
   if let Some(old)=s.peer.iter_mut().find(|p|p.e==e&&p.origin==origin&&p.entry==entry){*old=p}else{s.peer.push(p)}
 }else{ctx.cancel_world_attack(id);if let Some(h)=hlr(){(h.unbind)(k.actor,id);}}
}
pub(crate) fn attached_replica_tick(ctx:&mut MonsterContext<'_>){
 let Some(k)=key(ctx).filter(|k|!k.owned)else{return};let dt=ctx.character().scene_frames();if !dt.is_finite()||dt<0.{return}
 ATTACHED.with(|s|{
  if s.key!=Some(k){attached_clear(ctx,s,Some(k));}
  let stamp=body_network::accepted_entry(ctx);let l=life(k);let active=attached_party(ctx)&&l.is_some();
  for p in &mut s.peer{
    if p.retained{continue}
    let source_ended=stamp.is_some()&&(stamp!=Some(p.entry)||ctx.character().packed_motion()!=p.clip);
    if p.id!=0&&(!active||l!=Some(p.life)||source_ended||attached_remaining(k,p.id,p.serial).is_none()){
      cancel(ctx,k,p.id,p.serial);p.id=0;p.closed=l==Some(p.life);
    }
    // An authenticated accepted new body episode proves original old attached
    // source ended, even if the final transport close packet was delayed.
    if source_ended{p.source_closed=true;}
  }
  s.peer.retain(|p|p.retained||!p.source_closed||p.id!=0||stamp==Some(p.entry));
  if !active{s.parts.clear();return}
  let mut i=0;while i<s.parts.len(){
    if s.parts[i].parts.iter().all(Option::is_some){
      let a=s.parts[i];if let Some(first)=a.parts[0]{
       let stamp=(first[2]as u16,(first[2]>>16)as u16);
       if body_network::accepted_entry(ctx)==Some(stamp){let a=s.parts.swap_remove(i);attached_apply(ctx,k,s,a);continue}
      }
    }
    s.parts[i].wait+=dt;if !s.parts[i].wait.is_finite()||s.parts[i].wait>=64.{s.parts.swap_remove(i);continue}i+=1;
  }
 });
}
