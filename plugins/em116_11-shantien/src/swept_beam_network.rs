// Fixed source-owned breaths and the single M135 source episode across two native row bindings.
// Moving shells share the same canonical geometry transport, separate real HRU1 hit-stop ownership.
const BEAM_TAG:u32=0xe5c80000;
const BEAM_MASK:u32=0xfff80000;
#[derive(Clone,Copy)]struct BeamHost{event:Event,id:u32,serial:u16,yaw:u16,last_tick:Option<u16>,closed:bool,initial:Motion,at:[f32;3],overlap:f32}
#[derive(Clone,Copy)]struct BeamPeer{event:Event,id:u32,serial:u16,sequence:u16,yaw:u16,remaining:f32,source_closed:bool,life:api::Life,fx:u32}
#[derive(Clone,Copy)]struct BeamAssembly{seq:u16,parts:[Option<[u32;3]>;4],wait:f32}
struct Beams{key:Option<Key>,seq:Option<ActionSequence>,host:Vec<BeamHost>,peer:Vec<BeamPeer>,assembly:Vec<BeamAssembly>}
const EMPTY_BEAMS:Beams=Beams{key:None,seq:None,host:Vec::new(),peer:Vec::new(),assembly:Vec::new()};
static BEAMS:Shared<Beams>=Shared::new(EMPTY_BEAMS);
fn beam_header(seq:u16,part:u32)->u32{BEAM_TAG|(part<<16)|u32::from(seq)}
fn beam_tagged(w:&Words)->bool{w[0]&BEAM_MASK==BEAM_TAG&&w[2]&0xffff8000!=0x8000}
fn reset_beams(ctx:&MonsterContext<'_>,s:&mut Beams,k:Option<Key>){
 if let Some(old)=s.key{close_moving_owner(old.actor);if old.actor==ctx.actor_address()&&old.spawn==ctx.spawn()&&old.area==ctx.character().area(){
  let new=Key{actor:old.actor,spawn:old.spawn,controller:ctx.network_controller().unwrap_or(old.controller),owned:ctx.locally_owned(),area:old.area,generation:old.generation};
  for h in &s.host{close_moving_receipt(new.actor,h.id);cancel(ctx,new,h.id,h.serial)}for p in &s.peer{if p.id!=0{cancel(ctx,new,p.id,p.serial)}crate::volcano_fx::stop(p.fx);}
 }}
 for p in &s.peer{crate::volcano_fx::stop(p.fx)}
 *s=Beams{key:k,..EMPTY_BEAMS};
}
fn beam_identity(ctx:&MonsterContext<'_>){let k=key(ctx);BEAMS.with(|s|if s.key!=k{reset_beams(ctx,s,k);});}
fn beam_destroy(actor:u32){close_moving_owner(actor);BEAMS.with(|s|if s.key.is_some_and(|k|k.actor==actor){for p in &s.peer{crate::volcano_fx::stop(p.fx)}*s=EMPTY_BEAMS;});}
pub(crate) fn beam_spawn(ctx:&mut MonsterContext<'_>,a:&WorldAttack)->Option<u32>{beam_spawn_episode(ctx,a,None).map(|x|x.0)}
pub(crate) fn moving_spawn(ctx:&mut MonsterContext<'_>,a:&WorldAttack)->Option<u32>{if !moving_row(a.row){return None}beam_spawn_episode(ctx,a,None).map(|x|x.0)}
pub(crate) fn beam_spawn_episode(ctx:&mut MonsterContext<'_>,a:&WorldAttack,prior:Option<[u32;2]>)->Option<(u32,[u32;2])>{
 if !party(){let id=ds_sdk::world::spawn_world_attack(ctx,a)?;return Some((id,prior.unwrap_or([id,0])))}
 if !scope(ctx)||!beam_row(a.row)||prior.is_some()&&a.row!=30||a.scale!=1.||a.delay!=0.||!a.elapsed.is_finite()||a.elapsed<0.||(!moving_row(a.row)&&a.elapsed!=0.)||a.damage_flags!=0{return None}
 let k=key(ctx).filter(|k|k.owned)?;let _=life(k)?;if !(hlr()?.ready)()||wmc().is_none()||mha().is_none(){return None}
 let id=ds_sdk::world::spawn_world_attack(ctx,a)?;
 let got=(||{
  let n=native(k,id)?;if n.row!=a.row||n.group>255{return None}
  let m=motion(k,id)?;if m.position!=a.position{return None}
  let identity=prior.unwrap_or([id,u32::from(n.serial)]);
  let serial=u16::try_from(identity[1]).ok()?;
  if identity[0]==0||serial==u16::MAX{return None}
  let e=Event{source:identity[0],serial,row:n.row,group:n.group};let n=bound(k,id,e)?;
  if stop_on_hit(a.row)&&!track_moving(k,id,e,n.serial){return None}
  BEAMS.with(|s|{if s.key!=Some(k){reset_beams(ctx,s,Some(k));}s.host.push(BeamHost{event:e,id,serial:n.serial,yaw:a.yaw,last_tick:None,closed:false,initial:m,at:a.position,overlap:a.elapsed});});Some((id,identity))
 })();
 if got.is_none(){close_moving_receipt(k.actor,id);ds_sdk::world::cancel_world_attack(ctx,id);if let Some(h)=hlr(){(h.unbind)(k.actor,id)}}got
}
#[inline(never)]
fn segment(ctx:&MonsterContext<'_>,k:Key,id:u32,serial:u16,start:[f32;3],end:[f32;3])->Option<Motion>{
 if !start.into_iter().chain(end).all(f32::is_finite){return None}
 let n=native(k,id)?;if n.registered!=1||n.serial!=serial{return None}
 // Original native reset clears the previous swept legs. WMC1 validates
 // the exact real non-swept origin and window before submitting the new leg.
 ds_sdk::world::sustain_world_attack(ctx,id,start);
 let m=motion(k,id)?;if m.position!=start{return None}
 if !ds_sdk::world::sustain_world_attack_swept(ctx,id,end){return None}
 let n2=native(k,id)?;if n2!=n{return None}Some(m)
}
#[inline(never)]
fn beam_emit(ctx:&MonsterContext<'_>,seq:u16,h:BeamHost,start:[f32;3],end:[f32;3],m:Motion,remaining:f32)->bool{
 let a=[beam_header(seq,0),h.event.source,metadata(h.event),u32::from(h.yaw)];
 let b=[beam_header(seq,1),start[0].to_bits(),start[1].to_bits(),start[2].to_bits()];
 let c=[beam_header(seq,2),end[0].to_bits(),end[1].to_bits(),end[2].to_bits()];
 let d=[beam_header(seq,3),remaining.to_bits(),m.delay.to_bits(),m.duration.to_bits()];
 network::send(ctx,&a)&&network::send(ctx,&b)&&network::send(ctx,&c)&&network::send(ctx,&d)
}
pub(crate) fn beam_segment(ctx:&MonsterContext<'_>,id:u32,start:[f32;3],end:[f32;3],age:f32,limit:f32)->bool{
 if !party(){ds_sdk::world::sustain_world_attack(ctx,id,start);return ds_sdk::world::sustain_world_attack_swept(ctx,id,end)}
 let Some(k)=key(ctx).filter(|k|k.owned)else{return false};
 if !scope(ctx)||!age.is_finite()||age<0.||!limit.is_finite()||limit<=age{return false}
 BEAMS.with(|s|{
  if s.key!=Some(k){reset_beams(ctx,s,Some(k));return false}
  let Some(h)=s.host.iter_mut().find(|h|h.id==id&&!h.closed)else{return false};
  let Some(m)=segment(ctx,k,id,h.serial,start,end)else{return false};
  // Native GU collision may sample twice per original source tick. Publish
  // the actual accepted source segment once each original owner's 30Hz tick;
  // never infer geometry from guest aim or independently reroll the beam.
  let tick=libm::floorf(age)as u16;let remaining=(limit-age)*2.;
  if h.last_tick!=Some(tick)&&remaining.is_finite()&&remaining>0.{let seq=s.seq.get_or_insert_with(ActionSequence::default).issue();if beam_emit(ctx,seq,*h,start,end,m,remaining){h.last_tick=Some(tick);}}
  true
 })
}
fn beam_owner_tick(ctx:&MonsterContext<'_>){
 let Some(k)=key(ctx).filter(|k|k.owned)else{return};BEAMS.with(|s|{
  if s.key!=Some(k){reset_beams(ctx,s,Some(k));}
  let active=scope(ctx)&&life(k).is_some();
  for h in &mut s.host{
   if !active||!native(k,h.id).is_some_and(|n|n.registered==1&&n.serial==h.serial&&n.row==h.event.row&&n.group==h.event.group){
    close_moving_receipt(k.actor,h.id);cancel(ctx,k,h.id,h.serial);let seq=s.seq.get_or_insert_with(ActionSequence::default).issue();
    if network::send(ctx,&[beam_header(seq,4),h.event.source,metadata(h.event),0]){h.closed=true;}
   }
  }
  s.host.retain(|h|!h.closed);
 });
}
fn close_peer_beam(ctx:&MonsterContext<'_>,k:Key,s:&mut Beams,e:Event,seq:u16){
 if let Some(p)=s.peer.iter_mut().find(|p|p.event==e){if !newer(seq,p.sequence)&&seq!=p.sequence{return}if p.id!=0{cancel(ctx,k,p.id,p.serial);p.id=0;}p.sequence=seq;p.source_closed=true;p.remaining=0.;crate::volcano_fx::stop(p.fx);p.fx=0;}
 else{s.peer.push(BeamPeer{event:e,id:0,serial:0,sequence:seq,yaw:0,remaining:0.,source_closed:true,life:life(k).unwrap_or_default(),fx:0});}
}
fn beam_receive(ctx:&MonsterContext<'_>,w:Words){
 let Some(k)=key(ctx).filter(|k|!k.owned)else{return};if !beam_tagged(&w)||!scope(ctx){return}
 let seq=w[0]as u16;let part=((w[0]>>16)&7)as usize;if part>4{return}
 BEAMS.with(|s|{
  if s.key!=Some(k){reset_beams(ctx,s,Some(k));}
  if part==4{if w[3]==0{if let Some(e)=decode_event(w[1],w[2]){if beam_row(e.row){close_peer_beam(ctx,k,s,e,seq);}}}return}
  let payload=[w[1],w[2],w[3]];
  if let Some(a)=s.assembly.iter_mut().find(|a|a.seq==seq){if a.parts[part].is_none(){a.parts[part]=Some(payload)}else if a.parts[part]!=Some(payload){a.wait=f32::INFINITY;}}
  else if s.assembly.len()<128{let mut a=BeamAssembly{seq,parts:[None;4],wait:0.};a.parts[part]=Some(payload);s.assembly.push(a);}
 });
}
fn apply_beam(ctx:&mut MonsterContext<'_>,k:Key,s:&mut Beams,a:BeamAssembly){
 let (Some([source,meta,yaw]),Some(start),Some(end),Some([remaining,delay,duration]))=(a.parts[0],a.parts[1],a.parts[2],a.parts[3])else{return};
 let Some(e)=decode_event(source,meta)else{return};let Ok(yaw)=u16::try_from(yaw)else{return};if !beam_row(e.row){return}
 let start=start.map(f32::from_bits);let end=end.map(f32::from_bits);let [remaining,delay,duration]=[remaining,delay,duration].map(f32::from_bits);
 // True source geometry length is 3500; tolerance only for f32 rounding.
 let length=libm::sqrtf((0..3).map(|i|{let x=end[i]-start[i];x*x}).sum());
 let original_length=if matches!(e.row,29|30){4000.}else{3500.};let moving=moving_row(e.row);
 let geometry=if moving{let speed=moving_speed(e.row);length>=0.&&length<=speed+0.02&&(e.row==38||length>0.)}else{(length-original_length).abs()<=0.02};
 if !start.into_iter().chain(end).all(f32::is_finite)||!length.is_finite()||!geometry||!remaining.is_finite()||remaining<=0.||!delay.is_finite()||delay<0.||(!moving&&delay!=0.)||!duration.is_finite()||duration<=0.||!a.wait.is_finite()||a.wait<0.||!scope(ctx){return}
 let left=remaining.min(duration)-a.wait;let left=if moving{left.min(12.)}else{left};if left<=0.{return}
 let Some(l)=life(k)else{return};if !crate::runtime::flight_hit_asset(k.actor,e.row)||!hlr().is_some_and(|h|(h.ready)()){return}
 let mut id=0;let mut serial=0;let mut fx=0;
 if let Some(p)=s.peer.iter_mut().find(|p|p.event==e){
  if p.source_closed||!newer(a.seq,p.sequence)||p.yaw!=yaw{return}p.sequence=a.seq;fx=p.fx;
  if p.life==l&&p.id!=0&&native(k,p.id).is_some_and(|n|n.registered==1&&n.serial==p.serial){id=p.id;serial=p.serial;}
  else{if p.id!=0{cancel(ctx,k,p.id,p.serial);p.id=0;}p.life=l;}
 }
 if id==0{
  let Some(new)=ctx.spawn_world_attack(&WorldAttack{row:e.row,yaw,position:start,scale:1.,delay:0.,elapsed:if moving{delay+a.wait}else{0.},damage_flags:0})else{return};
  id=new;if let Some(n)=bound(k,id,e){serial=n.serial}else{ds_sdk::world::cancel_world_attack(ctx,id);if let Some(h)=hlr(){(h.unbind)(k.actor,id)}return}
 }
 // Same canonical original source event even if a stale local world lease
 // expired: HLR1 retains the actual local life/event receipt, not old serial.
 let valid=if moving&&e.row==38&&length==0.{ds_sdk::world::sustain_world_attack(ctx,id,start);motion(k,id).is_some_and(|m|m.position==start)}
  else{segment(ctx,k,id,serial,start,end).is_some_and(|m|moving||m.delay==0.)};
 if !valid{cancel(ctx,k,id,serial);id=0;}
 if moving&&valid{if fx==0{fx=moving_visual(e.row,k.area,start,yaw);}crate::volcano_fx::follow(fx,end);}
 if !valid{crate::volcano_fx::stop(fx);fx=0;}
 let p=BeamPeer{event:e,id,serial,sequence:a.seq,yaw,remaining:if valid{left}else{0.},source_closed:false,life:l,fx};
 if let Some(old)=s.peer.iter_mut().find(|p|p.event==e){*old=p}else{s.peer.push(p)}
}
fn beam_replica_tick(ctx:&mut MonsterContext<'_>){
 let Some(k)=key(ctx).filter(|k|!k.owned)else{return};let dt=ctx.character().scene_frames();if !dt.is_finite()||dt<0.{return}
 BEAMS.with(|s|{
  if s.key!=Some(k){reset_beams(ctx,s,Some(k));}
  if !scope(ctx){for p in &mut s.peer{if p.id!=0{cancel(ctx,k,p.id,p.serial);p.id=0;}crate::volcano_fx::stop(p.fx);p.fx=0;}s.assembly.clear();return}
  for p in &mut s.peer{p.remaining-=dt;if p.id!=0&&(p.remaining<=0.||life(k)!=Some(p.life)||!native(k,p.id).is_some_and(|n|n.serial==p.serial&&n.registered==1)){cancel(ctx,k,p.id,p.serial);p.id=0;}if p.remaining<=0.{crate::volcano_fx::stop(p.fx);p.fx=0;}}
  let mut i=0;while i<s.assembly.len(){if s.assembly[i].parts.iter().all(Option::is_some){let a=s.assembly.swap_remove(i);apply_beam(ctx,k,s,a);continue} s.assembly[i].wait+=dt;if s.assembly[i].wait>=64.||!s.assembly[i].wait.is_finite(){s.assembly.swap_remove(i);continue}i+=1;}
 });
}


pub(crate) fn moving_segment(ctx:&MonsterContext<'_>,id:u32,start:[f32;3],end:[f32;3],age:f32,limit:f32)->bool{
 if !party(){return ds_sdk::world::sustain_world_attack_swept(ctx,id,end)}
 let Some(k)=key(ctx).filter(|k|k.owned)else{return false};
 if !scope(ctx)||!start.into_iter().chain(end).all(f32::is_finite)||!age.is_finite()||age<0.||!limit.is_finite()||limit<=age{return false}
 BEAMS.with(|s|{
  if s.key!=Some(k){reset_beams(ctx,s,Some(k));return false}
  let Some(h)=s.host.iter_mut().find(|h|h.id==id&&!h.closed&&moving_row(h.event.row))else{return false};
  if h.at!=start{return false}
  let Some(n)=native(k,id).filter(|n|n.registered==1&&n.serial==h.serial)else{return false};
  if !ds_sdk::world::sustain_world_attack_swept(ctx,id,end)||native(k,id)!=Some(n){return false}
  h.at=end;let tick=libm::floorf(age)as u16;
  // On a source moving object, the accepted native swept segment is real.
  // The wire carries its original remaining source lifetime plus initial
  // admitted native duration; no invented WMC post-sweep native sample.
  let mut m=h.initial;m.delay=h.overlap+age*2.;m.duration=h.initial.delay+h.initial.duration;
  let remaining=if h.event.row==38{m.duration}else{(limit-age)*2.};
  if h.last_tick!=Some(tick)&&remaining>0.{let seq=s.seq.get_or_insert_with(ActionSequence::default).issue();if beam_emit(ctx,seq,*h,start,end,m,remaining){h.last_tick=Some(tick);}}
  true
 })
}
pub(crate) fn moving_hold(ctx:&MonsterContext<'_>,id:u32,p:[f32;3]){
 if !party(){ds_sdk::world::sustain_world_attack(ctx,id,p);return}
 let Some(k)=key(ctx).filter(|k|k.owned)else{return};if !scope(ctx){return}
 BEAMS.with(|s|{
  if s.key!=Some(k){reset_beams(ctx,s,Some(k));return}
  let Some(h)=s.host.iter_mut().find(|h|h.id==id&&!h.closed&&h.event.row==38&&h.at==p)else{return};
  ds_sdk::world::sustain_world_attack(ctx,id,p);
  if let Some(mut m)=motion(k,id).filter(|m|m.position==p){let left=m.delay+m.duration;m.delay=(h.initial.delay+h.initial.duration-left).max(0.)+h.overlap;
   m.duration=h.initial.delay+h.initial.duration;
   let seq=s.seq.get_or_insert_with(ActionSequence::default).issue();let _=beam_emit(ctx,seq,*h,p,p,m,left);}
 });
}

fn moving_visual(row:u16,area:u8,p:[f32;3],yaw:u16)->u32{
 crate::volcano_fx::prepare();let _=crate::volcano_fx::prepare_recovered();
 match row{
  40=>crate::volcano_fx::moving(0,p,0xc001,yaw),41=>crate::volcano_fx::moving(1,p,0x4000,yaw),
  38=>crate::volcano_fx::moving(4,p,0,0),26=>crate::volcano_fx::moving_recovered(67,p,0x2000,yaw),
  22 if area==2=>crate::volcano_fx::moving_stage(12,p,0x4000,yaw),
  24 if area==2=>crate::volcano_fx::moving_stage(18,p,0,yaw),_=>0
 }
}
