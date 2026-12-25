//! HCM1 binder mount/aim presentation. Exact yaw and pitch from source input
//! are independent visual updates, NOT a shot transaction or ammo receipt.
//! A real authoritative per-station claim is required for future firing.
#[path="binder_network_fire.rs"] pub(super) mod fire;
#[path="binder_network_remote.rs"] pub(crate) mod remote;
#[path="binder_network_visual.rs"] pub(crate) mod visualnet;
use super::{mount::{self,MODE,BANK},SLOTS,PICKUP,launch_trajectory,square,source_station,sight};
use crate::{gong_network::{self,Scope},native};
use mhgu_sdk::{hunter::{Hunter,party::{Member,Role}},monster::{context::MonsterContext,network::{self as wire_network,ActionSequence,Words}},sync::Shared,weapon::{controller,style::{Input,action,movement,input::{Buttons,PadButton,commands_enabled,item_selector_active}}}};
#[derive(Clone,Copy)]
struct View{yaw:u16,pitch:i8,origin:[f32;3],velocity:[f32;3],sight:sight::Sight}
#[derive(Clone,Copy)]
struct Run{scope:Scope,member:Member,slot:u8,packed:u16,from:[f32;3],align:f32,seen:bool,ready:bool,
 sender_ready:bool,episode:Option<u16>,episode_sent:bool,episode_refresh:bool,ready_order:u32,known_yaw:bool,known_pitch:bool,yaw:u16,pitch:i8,sent_yaw:Option<u16>,sent_pitch:Option<i8>,prefer_pitch:bool,last_wire:Option<u16>,clock:f32,refresh:f32,view:Option<View>,fire_held:bool,cooldown:f32}
#[derive(Clone,Copy)]
struct Claim{scope:Scope,member:Member,controller:u8,slot:u8,episode:u16}
static RUNS:Shared<[Option<Run>;4]>=Shared::new([None;4]);
static CLAIMS:Shared<[Option<Claim>;3]>=Shared::new([None;3]);
#[derive(Clone,Copy)]struct EpisodeCounter{scope:Option<Scope>,next:u16,order:u32}
static COUNTER:Shared<EpisodeCounter>=Shared::new(EpisodeCounter{scope:None,next:0,order:0});
fn next_episode(s:Scope)->Option<u16>{COUNTER.with(|x|{if x.scope!=Some(s){*x=EpisodeCounter{scope:Some(s),next:0,order:0}}if x.next>=1024{return None}let n=x.next;x.next+=1;Some(n)})}
fn ready_order(v:&mut Run){if v.ready&&v.sender_ready&&v.episode_sent&&v.episode.is_some()&&v.ready_order==0{COUNTER.with(|x|{if x.scope!=Some(v.scope){*x=EpisodeCounter{scope:Some(v.scope),next:0,order:0}}if let Some(next)=x.order.checked_add(1){x.order=next;v.ready_order=next;}});}}
#[derive(Clone,Copy,PartialEq,Eq)]struct Grant{player:u8,episode:u16}
struct Grants{scope:Option<Scope>,seq:Option<ActionSequence>,current:[Option<Grant>;3],sent:Option<[Option<Grant>;3]>,clock:f32}
const EMPTY_GRANTS:Grants=Grants{scope:None,seq:None,current:[None;3],sent:None,clock:0.};
static GRANTS:Shared<Grants>=Shared::new(EMPTY_GRANTS);
const GRANT_TAG:u32=0xe5e00000;
fn grant_for(s:Scope,slot:u8)->Option<Grant>{GRANTS.with(|g|if g.scope==Some(s){g.current[(slot-6)as usize]}else{None})}
fn granted(v:Run)->bool{v.episode.is_some_and(|episode|grant_for(v.scope,v.slot)==Some(Grant{player:v.member.slot,episode}))}
fn contested(v:Run)->bool{grant_for(v.scope,v.slot).is_some_and(|g|v.episode.is_some_and(|e|g!=Grant{player:v.member.slot,episode:e}))}
fn enc(g:Option<Grant>)->u32{0x40000000|g.map_or(0xffff,|g|u32::from(g.player)*1024+u32::from(g.episode))}
fn dec(x:u32)->Option<Option<Grant>>{if x==0x4000ffff{return Some(None)}if x&0xfffff000!=0x40000000{return None}Some(Some(Grant{player:((x>>10)&3)as u8,episode:(x&1023)as u16}))}
pub(crate) fn grant_tagged(w:&Words)->bool{w[0]&0xffff0000==GRANT_TAG&&w[1]&0xffff0000==0x40000000&&w[2]&0xffff0000==0x40000000&&w[3]&0xffff0000==0x40000000}
pub(crate) fn grant_receive(ctx:&MonsterContext<'_>,w:Words){if ctx.locally_owned()||!grant_tagged(&w)||!crate::body_network::scope(ctx){return}let Some(s)=gong_network::scope().filter(|s|ctx.network_controller()==Some(s.controller))else{return};
 let (Some(a),Some(b),Some(c))=(dec(w[1]),dec(w[2]),dec(w[3]))else{return};let next=[a,b,c];
 if next.iter().flatten().any(|g|next.iter().flatten().filter(|other|other.player==g.player).count()!=1){return}
 GRANTS.with(|g|{if g.scope!=Some(s){*g=Grants{scope:Some(s),..EMPTY_GRANTS}}if g.seq.get_or_insert_with(ActionSequence::default).accept(ctx,w[0]as u16){g.current=next;}});
}
fn publish_grants(ctx:&MonsterContext<'_>,s:Scope,next:[Option<Grant>;3]){let dt=ctx.character().scene_frames();if !dt.is_finite()||dt<0.{return}
 GRANTS.with(|g|{if g.scope!=Some(s){*g=Grants{scope:Some(s),..EMPTY_GRANTS}}g.current=next;g.clock+=dt;if g.sent!=Some(next)||g.clock>=30.{let serial=g.seq.get_or_insert_with(ActionSequence::default).issue();if wire_network::send(ctx,&[GRANT_TAG|u32::from(serial),enc(next[0]),enc(next[1]),enc(next[2])]){g.sent=Some(next);g.clock=0.;}}});
}
#[derive(Clone,Copy)]struct Stock{quest:u32,descriptor:u32,generation:u32,member:Option<Member>,count:u16,held:bool,visible:bool,serial:u32}
const NO_STOCK:Stock=Stock{quest:0,descriptor:0,generation:0,member:None,count:0,held:false,visible:false,serial:0};
static STOCK:Shared<Stock>=Shared::new(NO_STOCK);
static PHASE:Shared<Option<(Scope,u8)>>=Shared::new(None);
fn phase_allowed(s:Scope)->bool{PHASE.with(|p|p.is_some_and(|(scope,phase)|scope==s&&phase<=2))}
fn stock_key(s:Scope,m:Member)->Option<(u32,u32,u32,Member)>{
 let l=(crate::shared_world_api::world_life()?.current)(m.actor);
 (m.role==Role::Player&&l.quest!=0&&l.actor!=0&&l.hunter==m.actor).then_some((s.quest,s.descriptor,l.quest,m))
}
fn stock_matches(v:Stock,k:(u32,u32,u32,Member))->bool{(v.quest,v.descriptor,v.generation,v.member)==(k.0,k.1,k.2,Some(k.3))}
pub(crate) fn stock(actor:u32)->Option<u16>{let s=gong_network::scope()?;let m=member(actor)?;let k=stock_key(s,m)?;STOCK.with(|v|stock_matches(*v,k).then_some(v.count))}
fn pickup_visible(actor:u32)->bool{let Some(s)=gong_network::scope()else{return false};let Some(m)=member(actor)else{return false};let Some(k)=stock_key(s,m)else{return false};STOCK.with(|v|stock_matches(*v,k)&&v.visible&&v.count<10)}
pub(crate) fn pickup_tick(ctx:&MonsterContext<'_>,phase:u8){
 let Some(s)=gong_network::scope()else{PHASE.with(|p|*p=None);STOCK.with(|v|v.visible=false);return};if ctx.network_controller()!=Some(s.controller)||ctx.character().area()!=1{return}PHASE.with(|p|*p=Some((s,phase)));let Some(h)=(unsafe{Hunter::local()})else{return};
 let Some(m)=member(h.actor_address()).filter(|m|m.role==Role::Player)else{return};let Some(k)=stock_key(s,m)else{return};
 let pad=unsafe{Buttons::native(m.actor)};let mask=PadButton::A as u16;let held=pad.held&mask!=0;let dt=ctx.character().scene_frames();
 let actual=phase<=2&&ctx.character().area()==1&&ctx.network_controller()==Some(s.controller)&&dt.is_finite()&&dt>0.&&current(m.actor).is_none()&&hunter(m).is_some()&&
    crate::binder_camera::ordinary_deck_view(&h)&&!unsafe{action::weapon_drawn(m.actor)||!commands_enabled(m.actor)||item_selector_active(m.actor)}&&
    (movement::ground_idle(h.current_action())||movement::sheathed_movement(h.current_action()))&&square(h.character().position(),PICKUP)<=200.*200.;
 let request_pickup=STOCK.with(|v|{
  if !stock_matches(*v,k){*v=Stock{quest:k.0,descriptor:k.1,generation:k.2,member:Some(k.3),held,..NO_STOCK};}
  let edge=!v.held&&held&&pad.pressed&mask!=0;v.held=held;v.visible=actual&&v.count<10;
  if v.visible&&edge&&m.slot!=s.controller{return Some(v.count)}
  if v.visible&&edge{if let Some(serial)=v.serial.checked_add(1){v.serial=serial;v.count+=1;v.visible=v.count<10;forge::log::prelude::info!("T156 R98 real pickup player={} receipt={} local stock={}",m.slot,v.serial,v.count);}}
  None
 });if let Some(count)=request_pickup{remote::pickup(s,m,k.2,count);}
 remote::local_tick(ctx,s,m);
}

fn member(actor:u32)->Option<Member>{
 let m=mhgu_sdk::hunter::party::member(actor)?;
 crate::quest_party::active_member(m).then_some(m)
}
fn hunter(m:Member)->Option<Hunter<'static>>{
 if !m.current(){return None}
 let h=unsafe{Hunter::from_raw(m.actor)}?;
 (h.is_quest()&&h.area()==1&&h.in_displayed_area()&&!h.airborne()&&unsafe{h.is_alive()&&!h.is_restrained()&&!action::forced(m.actor)}).then_some(h)
}
fn current(actor:u32)->Option<Run>{
 let m=member(actor)?;let s=gong_network::scope()?;
 RUNS.with(|r|r[m.index()].filter(|v|v.scope==s&&v.member==m))
}
fn available(scope:Scope,m:Member,slot:u8)->bool{
 grant_for(scope,slot).is_none_or(|g|g.player==m.slot)&&RUNS.with(|r|!r.iter().flatten().any(|v|v.scope==scope&&v.slot==slot&&v.member!=m&&v.member.current()&&granted(*v)))
}
fn candidate(actor:u32)->Option<(Scope,Member,u8,Hunter<'static>)>{
 let s=gong_network::scope()?;if !phase_allowed(s){return None}let m=member(actor).filter(|m|m.role==Role::Player)?;
 let h=hunter(m)?;if !mount::registered()||!crate::binder_camera::ordinary_deck_view(&h){return None}
 let slot=SLOTS.iter().position(|p|source_station(h.character().position(),*p,180.))? as u8+6;
 let a=h.current_action();
 if !available(s,m,slot)||!(movement::ground_idle(a)||movement::sheathed_movement(a))||
    unsafe{action::weapon_drawn(actor)||!commands_enabled(actor)||item_selector_active(actor)}{return None}
 Some((s,m,slot,h))
}
pub(crate) fn prepare(){
 if gong_network::scope().is_none(){return}
 mount::prepare();remote::prepare();crate::binder_hud::install();crate::binder_camera::install();
}
pub(super) fn matches(actor:u32)->Option<bool>{gong_network::scope()?;Some(current(actor).is_some()||candidate(actor).is_some())}
pub(super) fn select(actor:u32,value:&mut u16)->Option<u32>{
 gong_network::scope()?;
 if current(actor).is_some(){return Some(1)}
 let Some((_,_,slot,_))=candidate(actor)else{return Some(0)};
 if unsafe{Buttons::native(actor)}.pressed&PadButton::A as u16==0{return Some(0)}
 *value=slot.into();Some(1)
}
// Every visual update contains its real physical slot. This permits late
// HCM1 peer playback at accepted terminal F66 without replaying old mount
// history. Exact original full yaw and pitch are retained independently.
#[derive(Clone,Copy)] enum Wire{Enter,Ready,Yaw(u16),Pitch(i8),Episode(u16)}
fn decode(value:u16)->Option<(u8,Wire)>{
 if matches!(value,6..=8){return Some((value as u8,Wire::Enter))}
 if (0xfff0..=0xfff2).contains(&value){return Some(((value-0xfff0)as u8+6,Wire::Ready))}
 if (0x100..0x100+3*20025).contains(&value){
  let x=value-0x100;let slot=(x/20025)as u8+6;let rel=i32::from(x%20025)-0x271c;
  return Some((slot,Wire::Yaw(mount::source_yaw(slot).wrapping_add(rel as i16 as u16))))
 }
 if (0xf300..0xf300+3*1024).contains(&value){let x=value-0xf300;return Some(((x/1024)as u8+6,Wire::Episode(x%1024)))}
 if (0xf000..0xf000+3*201).contains(&value){
  let x=value-0xf000;return Some(((x/201)as u8+6,Wire::Pitch(((x%201)as i16-100)as i8)))
 }
 None
}
pub(super) fn enter(actor:u32,peer:bool,value:u16)->Option<bool>{
 let Some(s)=gong_network::scope()else{return peer.then_some(false)};
 if !phase_allowed(s){return Some(false)}
 let Some(m)=member(actor)else{return Some(false)};
 if (peer&&m.role!=Role::Remote)||(!peer&&m.role!=Role::Player){return Some(false)}
 let Some((slot,wire))=decode(value)else{return Some(false)};
 let late=!matches!(wire,Wire::Enter);if late&&!peer{return Some(false)}
 let episode=if !peer{let Some(e)=next_episode(s)else{return Some(false)};Some(e)}else if let Wire::Episode(e)=wire{Some(e)}else{None};
 let Some(h)=hunter(m)else{return Some(false)};
 let from=h.character().position();
 if h.current_action()!=(16,MODE.slot)||!source_station(from,SLOTS[(slot-6)as usize],180.)||
    !from.into_iter().all(f32::is_finite)||(!peer&&!available(s,m,slot)){return Some(false)}
 let Some(packed)=(unsafe{BANK.encode(actor,0,0)})else{return Some(false)};
 let request=u32::from(packed>>8)*1000+u32::from(packed&255);
 if unsafe{BANK.group(actor,packed)}!=Some(0)||unsafe{action::play_motion(actor,request,if late{66.}else{0.},if late{0.}else{2.})}!=Some(packed){return Some(false)}
 if late{unsafe{action::set_motion_rate(actor,0.);}}
 if !peer{unsafe{movement::set_facing(actor,mount::source_yaw(slot));}}
 unsafe{action::start_weapon_state(actor);}
 let mut run=Run{scope:s,member:m,slot,packed,from,align:0.,seen:late,ready:late,sender_ready:late,episode,episode_sent:peer&&episode.is_some(),episode_refresh:false,ready_order:0,known_yaw:!late||matches!(wire,Wire::Yaw(_)),known_pitch:!late||matches!(wire,Wire::Pitch(_)),
    yaw:if let Wire::Yaw(a)=wire{a}else{mount::source_yaw(slot)},pitch:if let Wire::Pitch(a)=wire{a}else{0},sent_yaw:None,sent_pitch:None,prefer_pitch:false,last_wire:None,clock:0.,refresh:0.,view:None,fire_held:true,cooldown:0.};ready_order(&mut run);RUNS.with(|rs|rs[m.index()]=Some(run));
 Some(true)
}
fn live(v:Run)->Option<Hunter<'static>>{
 let h=hunter(v.member)?;
 (gong_network::scope()==Some(v.scope)&&phase_allowed(v.scope)&&h.current_action()==(16,MODE.slot)&&h.character().packed_motion()==v.packed&&
   unsafe{BANK.group(v.member.actor,v.packed)}==Some(0)&&source_station(h.character().position(),SLOTS[(v.slot-6)as usize],180.)).then_some(h)
}
pub(super) fn update(actor:u32,input:&Input)->Option<u32>{
 let mut v=current(actor)?;let Some(h)=live(v)else{return Some(controller::FINISH)};
 let local=v.member.role==Role::Player;
 let fire=if local{let pad=unsafe{Buttons::native(actor)};let held=pad.held&PadButton::A as u16!=0;
   let fire=v.ready&&!v.fire_held&&held&&pad.pressed&PadButton::A as u16!=0;v.fire_held=held;fire}else{false};
 if contested(v){return Some(controller::FINISH)}
 if local&&unsafe{Buttons::native(actor)}.pressed&PadButton::B as u16!=0{return Some(controller::FINISH)}
 let c=h.character();let f=c.motion_sample();if !f.is_finite(){return Some(controller::FINISH)}
 if !v.ready{
   if local&&!mount::align_axes(v.slot,&mut v.align,v.from,&h){return Some(controller::FINISH)}
   v.seen|=f>0.&&f<66.;
   if v.seen&&c.motion_ended()&&(local&&v.align>=20.||!local&&v.sender_ready){
    if local&&square(c.position(),SLOTS[(v.slot-6)as usize])>4.{return Some(controller::FINISH)}
    let request=u32::from(v.packed>>8)*1000+u32::from(v.packed&255);
    if unsafe{action::play_motion(actor,request,66.,0.)}!=Some(v.packed){return Some(controller::FINISH)}
    unsafe{action::set_motion_rate(actor,0.);}
    v.ready=true;
   }
 }else if local{
   unsafe{action::set_motion_rate(actor,0.);}
   let dt=c.scene_frames();
   if dt.is_finite()&&dt>0.&&dt<=4.{
    v.cooldown=(v.cooldown-dt*0.5).max(0.);v.refresh+=dt;if v.refresh>=60.{v.refresh=0.;v.sent_yaw=None;v.sent_pitch=None;v.episode_refresh=true;}
    let before=(v.yaw,v.pitch);v.clock+=dt*0.5;
    while v.clock>=1.{v.clock-=1.;if !fire{mount::aim_axes(v.slot,&mut v.yaw,&mut v.pitch,input)}}
    if before!=(v.yaw,v.pitch){v.view=None;}
   }
   unsafe{movement::set_facing(actor,v.yaw);}
 }else{unsafe{action::set_motion_rate(actor,0.);}}
 if local&&v.ready{
  // First actual source F66 receipt. Later visual updates are exact
  // integer axes, sent separately, not atomic fire parameters.
  if !v.sender_ready{
   let ready=0xfff0+u16::from(v.slot-6);
   if unsafe{MODE.sync(actor,ready)}{v.sender_ready=true;v.last_wire=Some(ready);}
  }else if !v.episode_sent||v.episode_refresh{
   if let Some(e)=v.episode{let code=0xf300+u16::from(v.slot-6)*1024+e;if v.last_wire==Some(code)||unsafe{MODE.sync(actor,code)}{v.episode_sent=true;v.episode_refresh=false;v.last_wire=Some(code);}}
  }else{
   let yc=0x100+u16::from(v.slot-6)*20025+(i32::from(v.yaw.wrapping_sub(mount::source_yaw(v.slot))as i16)+0x271c)as u16;
   let pc=0xf000+u16::from(v.slot-6)*201+(i16::from(v.pitch)+100)as u16;
   let dy=v.sent_yaw!=Some(v.yaw);let dp=v.sent_pitch!=Some(v.pitch);
   // HCM1 deliberately refuses unchanged values. Send the other axis
   // first on an actual periodic recovery refresh instead of stalling.
   if dy&&v.last_wire!=Some(yc)&&(!v.prefer_pitch||!dp||v.last_wire==Some(pc)){
    if unsafe{MODE.sync(actor,yc)}{v.sent_yaw=Some(v.yaw);v.prefer_pitch=true;v.last_wire=Some(yc);}
   }else if dp&&v.last_wire!=Some(pc){
    if unsafe{MODE.sync(actor,pc)}{v.sent_pitch=Some(v.pitch);v.prefer_pitch=false;v.last_wire=Some(pc);}
   }else if dy&&v.last_wire==Some(yc){v.sent_yaw=Some(v.yaw);}
   else if dp&&v.last_wire==Some(pc){v.sent_pitch=Some(v.pitch);}
  }
 }
 ready_order(&mut v);RUNS.with(|rs|rs[v.member.index()]=Some(v));
 if fire{fire::request(v,h);}
 Some(0)
}
pub(super) fn receive(actor:u32,value:u16){
 let Some(mut v)=current(actor).filter(|v|v.member.role==Role::Remote)else{return};
 if live(v).is_none(){return}
 let Some((slot,wire))=decode(value)else{return};
 if slot!=v.slot{return}
 match wire{
  Wire::Ready=>v.sender_ready=true,
  Wire::Episode(e) if v.sender_ready&&v.episode.is_none_or(|old|old==e)=>{v.episode=Some(e);v.episode_sent=true;},
  Wire::Yaw(y) if v.sender_ready=>{v.yaw=y;v.known_yaw=true;},
  Wire::Pitch(p) if v.sender_ready=>{v.pitch=p;v.known_pitch=true;},
  _=>return
 }
 ready_order(&mut v);RUNS.with(|rs|rs[v.member.index()]=Some(v));
}
/// Actual owner reserves each occupied physical station from accepted source
/// F66 + local replica native motion. A provisional guest mount is not a
/// firing grant; no shot or inventory entry exists in this review.
pub(crate) fn authority_tick(ctx:&MonsterContext<'_>,lease:u32){
 let Some(s)=gong_network::scope()else{CLAIMS.with(|x|*x=[None;3]);return};
 if !native::facility_authority(ctx,lease,s.quest,s.descriptor){return}
 if !phase_allowed(s){fire::clear();CLAIMS.with(|cs|*cs=[None;3]);publish_grants(ctx,s,[None;3]);return}
 let Some(controller)=ctx.network_controller()else{return};
 let rs=RUNS.with(|r|*r);
 let grants=CLAIMS.with(|cs|{
   for (i,c) in cs.iter_mut().enumerate(){
    let slot=i as u8+6;
    if c.is_some_and(|v|v.scope!=s||v.slot!=slot||v.controller!=controller||
      !rs.iter().flatten().any(|r|r.member==v.member&&r.slot==slot&&r.scope==s&&r.ready&&r.sender_ready&&r.episode_sent&&r.episode==Some(v.episode)&&r.ready_order!=0&&live(*r).is_some())){*c=None;}
    if c.is_none(){
     if let Some(r)=rs.iter().flatten().filter(|r|r.scope==s&&r.slot==slot&&r.ready&&r.sender_ready&&r.episode_sent&&r.episode.is_some()&&r.ready_order!=0&&live(**r).is_some()).min_by_key(|r|r.ready_order){
      *c=Some(Claim{scope:s,member:r.member,controller,slot,episode:r.episode.unwrap()});
     }
    }
   }
   core::array::from_fn(|i|cs[i].map(|c|Grant{player:c.member.slot,episode:c.episode}))
 });publish_grants(ctx,s,grants);fire::tick(ctx,lease,s);remote::authority_tick(ctx,lease,s);
}
pub(crate) fn poses()->Option<[Option<(u8,u16,i8)>;3]>{
 let s=gong_network::scope()?;let rs=RUNS.with(|r|*r);
 Some(core::array::from_fn(|i|{
  let slot=i as u8+6;
  rs.iter().flatten().find(|r|r.scope==s&&r.slot==slot&&r.ready&&r.sender_ready&&r.known_yaw&&r.known_pitch&&granted(**r)&&live(**r).is_some()).map(|r|(slot,r.yaw,r.pitch))
 }))
}
fn local(actor:u32)->Option<(Run,Hunter<'static>)>{
 let r=current(actor).filter(|v|v.member.role==Role::Player&&v.ready&&v.sender_ready&&granted(*v))?;
 let h=live(r)?;Some((r,h))
}
pub(super) fn camera_yaw(actor:u32)->Option<u16>{local(actor).map(|r|r.0.yaw)}
pub(super) fn view(actor:u32)->Option<(u8,u16,i8,[f32;3],[f32;3])>{
 let (r,h)=local(actor)?;let (origin,velocity)=launch_trajectory(h.character().position(),r.slot,r.yaw,r.pitch)?;
 Some((r.slot,r.yaw,r.pitch,origin,velocity))
}
pub(super) fn view_accepted(actor:u32,slot:u8,yaw:u16,pitch:i8,origin:[f32;3],velocity:[f32;3],sight:sight::Sight)->bool{
 let Some((r,h))=local(actor)else{return false};
 if (r.slot,r.yaw,r.pitch)!=(slot,yaw,pitch)||launch_trajectory(h.character().position(),slot,yaw,pitch)!=Some((origin,velocity)){return true}
 RUNS.with(|rs|if let Some(v)=rs[r.member.index()].as_mut().filter(|v|v.member==r.member){v.view=Some(View{yaw,pitch,origin,velocity,sight})});
 true
}
pub(super) fn view_rejected(actor:u32){if let Some(r)=current(actor){RUNS.with(|rs|if let Some(v)=rs[r.member.index()].as_mut(){v.view=None})}}
pub(super) fn aiming(actor:u32)->bool{
 let Some((r,h))=local(actor)else{return false};
 r.view.is_some_and(|v|{
   let length=libm::sqrtf(v.velocity.into_iter().map(|x|x*x).sum::<f32>());
   length.is_finite()&&length>0.&&(v.yaw,v.pitch)==(r.yaw,r.pitch)&&
   launch_trajectory(h.character().position(),r.slot,v.yaw,v.pitch)==Some((v.origin,v.velocity))})
}
pub(crate) fn has_mount(actor:u32)->bool{current(actor).is_some()}
pub(super) fn prompt(actor:u32)->Option<&'static core::ffi::CStr>{
 if let Some(r)=current(actor){if r.member.role==Role::Player{return Some(if r.ready&&granted(r){if remote::pending(actor){c"等待拘束弹回执    B 退出"}else if stock(actor).unwrap_or(0)==0{c"没有拘束弹    B 退出"}else if aiming(actor){c"A 发射    B 退出"}else{c"等待瞄准确认    B 退出"}}else if r.ready{c"等待炮位确认    B 退出"}else{c"正在操作拘束弹..."})}}
 if pickup_visible(actor){return Some(c"A  采集拘束弹")}
 candidate(actor).map(|_|c"A  操作拘束弹")
}
pub(super) fn exit(actor:u32){fire::cancel_intent(actor);RUNS.with(|rs|for r in rs{if r.is_some_and(|v|v.member.actor==actor){*r=None}})}
pub(crate) fn leave_deck(){fire::clear();remote::clear_scene();RUNS.with(|x|*x=[None;4]);CLAIMS.with(|x|*x=[None;3]);GRANTS.with(|g|*g=EMPTY_GRANTS);STOCK.with(|v|v.visible=false);PHASE.with(|p|*p=None);}
pub(crate) fn reset_hub(){leave_deck();remote::reset_hub();visualnet::reset_hub();STOCK.with(|s|*s=NO_STOCK);STOCK_SYNC.with(|s|*s=EMPTY_STOCK_SYNC);}


pub(in crate::binder) fn checkpoint_idle()->bool{
 RUNS.with(|r|r.iter().all(Option::is_none))&&CLAIMS.with(|c|c.iter().all(Option::is_none))&&
 STOCK.with(|s|s.count==0&&s.serial==0)&&remote::checkpoint_idle()&&fire::checkpoint_idle()&&visualnet::checkpoint_idle()
}


// Settled stock is a per-hunter canonical count, not a raw owner pointer.
// Actual pending mount, grant, projectile and typed transaction remain gated.
pub(crate) fn settled_peer()->bool{
 RUNS.with(|r|r.iter().all(Option::is_none))&&CLAIMS.with(|c|c.iter().all(Option::is_none))&&
 remote::settled_peer()&&fire::settled_idle()&&visualnet::checkpoint_idle()
}
fn local_stock(s:Scope)->Option<u16>{
 let h=unsafe{Hunter::local()}?;let m=member(h.actor_address())?;let k=stock_key(s,m)?;
 STOCK.with(|v|stock_matches(*v,k).then_some(v.count))
}
pub(crate) fn settled_stock()->Option<([u16;4],[u32;4])>{
 let s=gong_network::scope()?;if !settled_peer(){return None}
 let p=crate::quest_party::network_hunt()?;if p.local_slot!=s.controller{return None}
 let (mut counts,mut last)=remote::settled_stock(s)?;
 let h=unsafe{Hunter::local()}?;let m=member(h.actor_address())?;let k=stock_key(s,m)?;
 counts[s.controller as usize]=local_stock(s)?;last[s.controller as usize]=remote::local_last(s,m,k.2)?;Some((counts,last))
}
pub(crate) fn resume_stock(counts:[u16;4],last:[u32;4])->bool{
 let Some(s)=gong_network::scope()else{return false};let Some(p)=crate::quest_party::network_hunt()else{return false};
 if p.local_slot!=s.controller||!settled_peer()||counts.into_iter().any(|n|n>10){return false}
 let Some(h)=(unsafe{Hunter::local()})else{return false};let Some(m)=member(h.actor_address())else{return false};let Some(k)=stock_key(s,m)else{return false};
 if !remote::resume_stock(s,counts,last)||!remote::resume_local_last(s,m,k.2,last[s.controller as usize]){return false}
 STOCK.with(|v|{if !stock_matches(*v,k){*v=Stock{quest:k.0,descriptor:k.1,generation:k.2,member:Some(k.3),..NO_STOCK}}v.count=counts[s.controller as usize];v.visible=false;});
 true
}
const STOCK_TAG:u32=0xe5a60000;
struct SyncStock{scope:Option<Scope>,seq:Option<ActionSequence>,sent:Option<u32>,clock:f32}
const EMPTY_STOCK_SYNC:SyncStock=SyncStock{scope:None,seq:None,sent:None,clock:0.};
static STOCK_SYNC:Shared<SyncStock>=Shared::new(EMPTY_STOCK_SYNC);
pub(crate) fn stock_tagged(w:&Words)->bool{w[0]&0xffff0000==STOCK_TAG}
#[inline(never)]
pub(crate) fn stock_publish(ctx:&MonsterContext<'_>){
 let Some(s)=gong_network::scope()else{return};if !ctx.locally_owned()||!gong_network::matches_scope(ctx,s){return}
 let Some(p)=crate::quest_party::network_hunt()else{return};if p.local_slot!=s.controller{return}
 let Some(mut counts)=remote::committed_stock(s)else{return};let Some(count)=local_stock(s)else{return};counts[s.controller as usize]=count;
 let packed=counts.into_iter().enumerate().fold(0u32,|v,(i,n)|v|(u32::from(n)<<4*i));let dt=ctx.character().scene_frames();if !dt.is_finite()||dt<=0.{return}
 STOCK_SYNC.with(|x|{
  if x.scope!=Some(s){*x=SyncStock{scope:Some(s),..EMPTY_STOCK_SYNC}}
  x.clock+=dt;if x.sent==Some(packed)&&x.clock<30.{return}
  let seq=x.seq.get_or_insert_with(ActionSequence::default).issue();
  if wire_network::send(ctx,&[STOCK_TAG|u32::from(seq),packed,u32::from(p.departed),0]){x.sent=Some(packed);x.clock=0.;}
 });
}
#[inline(never)]
pub(crate) fn stock_receive(ctx:&MonsterContext<'_>,w:Words){
 if ctx.locally_owned()||!crate::body_network::scope(ctx)||w[1]>>16!=0||w[2]>>4!=0||w[3]!=0{return}
 let Some(s)=gong_network::scope().filter(|s|gong_network::matches_scope(ctx,*s))else{return};
 let Some(p)=crate::quest_party::network_hunt()else{return};if p.departed!=w[2]as u8||p.local_slot==s.controller{return}
 let counts:[u16;4]=core::array::from_fn(|i|((w[1]>>(4*i))&15)as u16);
 if counts.iter().enumerate().any(|(i,n)|*n>10||p.departed&(1<<i)==0&&*n!=0){return}
 let Some(h)=(unsafe{Hunter::local()})else{return};let Some(m)=member(h.actor_address())else{return};let Some(k)=stock_key(s,m)else{return};
 // Pending request stays owned by the explicit ACK. A controller change
 // retires the old request epoch before this authoritative stock is applied.
 if !remote::stock_sync_ready(s,m,k.2){return}
 let accepted=STOCK_SYNC.with(|x|{if x.scope!=Some(s){*x=SyncStock{scope:Some(s),..EMPTY_STOCK_SYNC}}x.seq.get_or_insert_with(ActionSequence::default).accept(ctx,w[0]as u16)});
 if accepted{STOCK.with(|v|{if !stock_matches(*v,k){*v=Stock{quest:k.0,descriptor:k.1,generation:k.2,member:Some(k.3),..NO_STOCK}}v.count=counts[m.slot as usize];v.visible=v.visible&&v.count<10;});}
}


pub(crate) fn stock_control_changed(){STOCK_SYNC.with(|x|*x=EMPTY_STOCK_SYNC);}
