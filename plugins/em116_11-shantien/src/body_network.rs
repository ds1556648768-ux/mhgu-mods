//! Native controller-only source clip checkpoints using team checked replication.
//! No AI decisions, position writes, damage, stage/facility commits on a peer.
use mhgu_sdk::{entity::MonsterSpawn,monster::{ActionId,context::MonsterContext,network::{self,ActionSequence,CheckedCodec,Words}},sync::Shared};
const ACTION_TAG:u32=0x53484131; // Shantien version 1 action payload
const SNAP_TAG:u32=0x8000; // checked motion snapshot metadata version marker
const SHAPES:&[[u8;6]]=include_bytes!("primary_voice_shape.bin").as_chunks::<6>().0;
#[derive(Clone,Copy,PartialEq)]
struct Key{actor:u32,spawn:MonsterSpawn,controller:u8,owned:bool}
#[derive(Clone,Copy)]
struct Pose{action:ActionId,entry:u16,epoch:u16,clip:u16,phase:u8,area:u8,target:u8,frame:f32,serial:u16}
struct Stream{
 key:Option<Key>,actions:Option<ActionSequence>,snapshots:Option<ActionSequence>,
 action:Option<(ActionId,u16)>,pose:Option<Pose>,applied:Option<(u16,u16)>,phase:Option<(u8,u8)>,
 last:Option<Pose>,sent:Option<(u16,u16,u8,u8,u8,u16)>,elapsed:f32,epoch:u16,
}
const EMPTY:Stream=Stream{key:None,actions:None,snapshots:None,action:None,pose:None,applied:None,phase:None,last:None,sent:None,elapsed:0.,epoch:0};
static STREAM:Shared<Stream>=Shared::new(EMPTY);
pub(super) static CODEC:CheckedCodec=CheckedCodec{pack,unpack,snapshot:Some(receive)};
fn key(ctx:&MonsterContext<'_>)->Option<Key>{
 let spawn=ctx.spawn();let controller=ctx.network_controller()?;
 if spawn.kind!=crate::private_host::KIND||ctx.roster_slot().is_none()||controller>=4{return None}
 Some(Key{actor:ctx.actor_address(),spawn,controller,owned:ctx.locally_owned()})
}
pub(super) fn scope(ctx:&MonsterContext<'_>)->bool{
 crate::private_host::final_files_present()&&crate::formal_deck::actual_hunt(None)&&
 ctx.health().0!=0&&ctx.in_active_area()&&matches!(ctx.character().area(),1|2)
}
fn with<R>(key:Key,f:impl FnOnce(&mut Stream)->R)->R{
 STREAM.with(|s|{if s.key!=Some(key){*s=Stream{key:Some(key),..EMPTY};}f(s)})
}
pub(super) fn destroy(actor:u32){crate::original_motion_fx::peer::destroy(actor);crate::volcano_fx::peer::destroy(actor);STREAM.with(|s|if s.key.is_some_and(|k|k.actor==actor){*s=EMPTY;});GROUND_HISTORY.with(|s|if s.is_some_and(|(k,_)|k.actor==actor){*s=None});}
fn action_bits(a:ActionId)->u32{u32::from(a.group)|(u32::from(a.slot)<<8)}
fn action_from(v:u32)->ActionId{ActionId::new(v as u8,(v>>8)as u8)}
extern "C" fn pack(ctx:&MonsterContext<'_>,action:ActionId,out:&mut Words){
 *out=[0;4];
 let Some(k)=key(ctx).filter(|k|k.owned)else{return};
 // GU serializes a request before its first actual motion tick. Do not
 // serialize any preceding motion as part of this action entry.
 with(k,|s|{
   let serial=s.actions.get_or_insert_with(ActionSequence::default).issue();
   s.action=Some((action,serial));s.sent=None;
   *out=[ACTION_TAG,u32::from(serial),action_bits(action),0];
 });
}
extern "C" fn unpack(ctx:&MonsterContext<'_>,action:ActionId,words:&Words)->bool{
 let Some(k)=key(ctx).filter(|k|!k.owned)else{return false};
 let [tag,serial,encoded,reserved]=*words;
 let Ok(serial)=u16::try_from(serial)else{return false};
 if tag!=ACTION_TAG||encoded!=action_bits(action)||reserved!=0{return false}
 with(k,|s|{
   if !s.actions.get_or_insert_with(ActionSequence::default).accept(ctx,serial){return false}
   s.action=Some((action,serial));
   // An action and its snapshot can arrive in either order. Leave a matching
   // pre-arrived pose pending, but never retain a different earlier action.
   if s.pose.is_some_and(|p|(serial.wrapping_sub(p.entry) as i16)>0||p.entry==serial&&p.action!=action){s.pose=None;}
   true
 })
}
fn shape(clip:u16)->Option<(u16,u16,u16)>{
 let [a,b,c,d,e,f]=*SHAPES.get(clip as usize)?;
 let tracks=u16::from_le_bytes([a,b]);let frames=u16::from_le_bytes([c,d]);let restart=u16::from_le_bytes([e,f]);
 (tracks!=0&&frames!=0&&clip<=255).then_some((tracks,frames,restart))
}
fn real_clip(ctx:&MonsterContext<'_>,clip:u16,frame:f32)->bool{
 let Some((tracks,frames,restart))=shape(clip)else{return false};
 frame.is_finite()&&frame>=0.&&frame<f32::from(frames)&&
 crate::runtime::primary_voice_shape(unsafe{crate::rd::<u32>(ctx.actor_address()+0xf04)},clip,tracks,frames,restart)
}
fn decode(words:Words)->Option<Pose>{
 let [seq,action,meta,frame]=words;
 let clip=(meta&255)as u16;let phase=((meta>>8)&3)as u8;let area=((meta>>10)&3)as u8;let target=((meta>>12)&7)as u8;
 let frame=f32::from_bits(frame);let (_,limit,_)=shape(clip)?;
 if meta&SNAP_TAG==0||meta>>16!=0||!matches!(area,1|2)||target>4||!frame.is_finite()||frame<0.||frame>=f32::from(limit){return None}
 Some(Pose{action:action_from(action),entry:(action>>16)as u16,epoch:(seq>>16)as u16,clip,phase,area,target,frame,serial:seq as u16})
}
extern "C" fn receive(ctx:&MonsterContext<'_>,words:&Words){
 if crate::volcano_fx::peer::tagged(words){crate::volcano_fx::peer::receive(ctx,*words);return}
 if crate::original_motion_fx::peer::tagged(words){crate::original_motion_fx::peer::receive(ctx,*words);return}
 if crate::binder::network::stock_tagged(words){crate::binder::network::stock_receive(ctx,*words);return}
 if crate::collapse_movie::tagged(words){crate::collapse_movie::receive(ctx,*words);return}
 if crate::world_child_fx::collapse_net::tagged(words){crate::world_child_fx::collapse_net::receive(ctx,*words);return}
 if crate::collapse_checkpoint::tagged(words){crate::collapse_checkpoint::receive(ctx,*words);return}
 if crate::formation_checkpoint::tagged(words){crate::formation_checkpoint::receive(ctx,*words);return}
 if crate::volcano_checkpoint::tagged(words){crate::volcano_checkpoint::receive(ctx,*words);return}
 if crate::source_checkpoint::tagged(words){crate::source_checkpoint::receive(ctx,*words);return}
 if crate::party_route::tagged(words){crate::party_route::receive(ctx,*words);return}
 if crate::binder::network::visualnet::tagged(words){crate::binder::network::visualnet::receive(ctx,*words);return}
 if crate::binder::network::remote::tagged(words){crate::binder::network::remote::ack_receive(ctx,*words);return}
 if crate::binder_pull::net::tagged(words){crate::binder_pull::net::receive(ctx,*words);return}
 if crate::binder::network::grant_tagged(words){crate::binder::network::grant_receive(ctx,*words);return}
 if crate::world_special::net::tagged(words){crate::world_special::net::receive(ctx,*words);return}
 if crate::stationary_world_network::tagged(words){crate::stationary_world_network::receive(ctx,*words);return}
 if crate::storm_network::tagged(words){crate::storm_network::receive(ctx,*words);return}
 if crate::primary_contact_network::tagged(words){crate::primary_contact_network::receive(ctx,*words);return}
 let Some(k)=key(ctx).filter(|k|!k.owned)else{return};
 let Some(p)=decode(*words)else{return};
 if !scope(ctx)||!real_clip(ctx,p.clip,p.frame){return}
 // Genuine CONTROL and previous actual accepted episode, then new controller
 // authentic snapshot; preserve continuity only for the same ground clip.
 let ground=GROUND_HISTORY.with(|s|s.filter(|(old,q)|old.actor==k.actor&&old.spawn==k.spawn&&old.controller!=k.controller&&p.action==q.action&&p.entry==q.entry&&p.epoch==q.epoch&&p.phase==q.phase&&p.clip==q.clip&&p.area==q.area&&ctx.current_action()==q.action&&ctx.character().packed_motion()==q.clip&&ctx.character().area()==q.area));
 let used=with(k,|s|{
   if !s.snapshots.get_or_insert_with(ActionSequence::default).accept(ctx,p.serial){return false}
   let used=s.action.is_none()&&ground.is_some();
   if used{s.action=Some((p.action,p.entry));s.applied=Some((p.entry,p.epoch));s.phase=Some((p.phase,p.area));}
   s.pose=Some(p);
   if s.action==Some((p.action,p.entry))&&s.applied==Some((p.entry,p.epoch))&&ctx.current_action()==p.action&&ctx.character().packed_motion()==p.clip&&ctx.character().area()==p.area{s.phase=Some((p.phase,p.area));}
   used
 });
 if used{GROUND_HISTORY.with(|s|*s=None);}
}
pub(super) fn accepted_entry(ctx:&MonsterContext<'_>)->Option<(u16,u16)>{
 let k=key(ctx)?;with(k,|s|{
   let (id,entry)=s.action?;
   if ctx.current_action()!=id{return None}
   let p=if k.owned{s.last?}else{s.pose?};
   (p.entry==entry&&p.action==id&&p.clip==ctx.character().packed_motion()&&p.area==ctx.character().area()&&
       (k.owned||s.applied==Some((entry,p.epoch)))).then_some((entry,p.epoch))
 })
}
pub(super) fn owner_tick(ctx:&MonsterContext<'_>,phase:u8){
 let Some(k)=key(ctx).filter(|k|k.owned)else{return};
 if !scope(ctx)||phase>3{return}
 let c=ctx.character();let q=c.motion_frame();let clip=c.packed_motion();let action=ctx.current_action();let dt=c.scene_frames();
 if !dt.is_finite()||dt<=0.||!q.blend.is_finite()||q.blend>0.||!real_clip(ctx,clip,q.frame){return}
 let target=ctx.primary_hunter().filter(|&i|i<4).unwrap_or(4);
 let area=c.area();
 let Some((words,meta))=with(k,|s|{
   let (id,entry)=s.action?;
   if id!=action{return None}
   // A loop wrap is not a new raw clip entry. Track actual native restart,
   // real action entry or changed primary clip; never infer a source action.
   let restart=shape(clip)?.2;
   let new=s.last.is_none_or(|last|last.action!=action||last.entry!=entry||last.clip!=clip||last.area!=area||
        (q.frame<last.frame&&(restart==u16::MAX||q.frame<f32::from(restart))));
   if new{s.epoch=s.epoch.wrapping_add(1);}
   let pose=Pose{action,entry,epoch:s.epoch,clip,phase,area,target,frame:q.frame,serial:0};
   s.last=Some(pose);
   let sig=(entry,clip,phase,area,target,s.epoch);
   // Team Voljang's 60-scene-frame periodic snapshot recovery cadence;
   // send significant changes now, and retry a real failed submission.
   s.elapsed+=dt;
   if s.sent==Some(sig)&&s.elapsed<60.{return None}
   let seq=s.snapshots.get_or_insert_with(ActionSequence::default).issue();
   let meta=u32::from(clip)|(u32::from(phase)<<8)|(u32::from(area)<<10)|(u32::from(target)<<12)|SNAP_TAG;
   Some(([u32::from(seq)|(u32::from(s.epoch)<<16),action_bits(action)|(u32::from(entry)<<16),meta,q.frame.to_bits()],sig))
 })else{return};
 if network::send(ctx,&words){with(k,|s|{s.sent=Some(meta);s.elapsed=0.;});}
}
/// Only persistent phase from a source pose that was actually accepted and
/// played by this native replica. Does not change AI phase or commit a transition.
pub(super) fn replica_phase(ctx:&MonsterContext<'_>)->Option<u8>{
 let k=key(ctx).filter(|k|!k.owned)?;
 if !scope(ctx){return None}
 with(k,|s|s.phase.filter(|(_,area)|*area==ctx.character().area()).map(|p|p.0))
}
pub(super) fn replica_tick(ctx:&mut MonsterContext<'_>){
 let Some(k)=key(ctx).filter(|k|!k.owned)else{return};
 if !scope(ctx){with(k,|s|{s.applied=None;s.pose=None;s.phase=None;});return}
 let Some(p)=with(k,|s|{
   let p=s.pose?;
   (s.action==Some((p.action,p.entry))&&ctx.current_action()==p.action&&
      p.area==ctx.character().area()&&s.applied!=Some((p.entry,p.epoch))).then_some(p)
 })else{return};
 if !real_clip(ctx,p.clip,p.frame){return}
 // This is only GU's local animation player for a verified replica clip.
 // It neither writes the AI phase nor submits a transition or attack.
 ctx.play_clip_blended(p.clip,p.frame as u32,0.);
 if ctx.character().packed_motion()==p.clip {
   with(k,|s|{s.applied=Some((p.entry,p.epoch));s.phase=Some((p.phase,p.area));});
 }
}

/// Inspect the previous source's *accepted and actually applied* current body
/// episode without rekeying the stream on local takeover.
pub(super) fn previous_episode(ctx:&MonsterContext<'_>,controller:u8,entry:u16,epoch:u16,phase:u8)->bool{
 STREAM.with(|s|{
  let Some(k)=s.key else{return false};let Some(p)=s.pose else{return false};
  !k.owned&&k.actor==ctx.actor_address()&&k.spawn==ctx.spawn()&&k.controller==controller&&
   s.applied==Some((entry,epoch))&&s.action==Some((p.action,entry))&&(p.entry,p.epoch,p.phase)==(entry,epoch,phase)&&
   p.action==ctx.current_action()&&p.clip==ctx.character().packed_motion()&&p.area==ctx.character().area()
 })
}

// The source collapse has already been actually played by this native
// replica. A verified control transfer may retain that exact accepted
// episode. Never invent a new action request or play the clip again.

static TERMINAL:Shared<Option<(Key,Pose)>>=Shared::new(None);
pub(super) fn observe_terminal_control(ctx:&MonsterContext<'_>,prior:u8){
 if ctx.character().packed_motion()!=160{return}
 let record=STREAM.with(|s|{
  let k=s.key?;if k.actor!=ctx.actor_address()||k.spawn!=ctx.spawn()||k.controller!=prior{return None}
  let p=if k.owned{s.last?}else{s.pose?};
  (p.phase==3&&p.clip==160&&p.action==ctx.current_action()&&s.action==Some((p.action,p.entry))&&(k.owned||s.applied==Some((p.entry,p.epoch)))).then_some((k,p))
 });
 TERMINAL.with(|s|*s=record);
}
pub(super) fn terminal_previous(ctx:&MonsterContext<'_>,prior:u8,entry:u16,epoch:u16)->bool{
 if previous_episode(ctx,prior,entry,epoch,3){return true}
 TERMINAL.with(|s|s.is_some_and(|(k,p)|k.actor==ctx.actor_address()&&k.spawn==ctx.spawn()&&k.controller==prior&&p.clip==160&&p.phase==3&&
 p.entry==entry&&p.epoch==epoch&&p.action==ctx.current_action()&&p.area==ctx.character().area()))
}
pub(super) fn adopt_terminal_episode(ctx:&MonsterContext<'_>,prior:u8,entry:u16,epoch:u16)->bool{
 if !terminal_previous(ctx,prior,entry,epoch)||ctx.character().packed_motion()!=160{return false}
 let Some(k)=key(ctx)else{return false};
 let remembered=TERMINAL.with(|s|s.filter(|(old,p)|old.actor==k.actor&&old.spawn==k.spawn&&old.controller==prior&&p.entry==entry&&p.epoch==epoch).map(|(_,p)|p));
 let ok=STREAM.with(|s|{
  let old=remembered.or_else(||s.pose.filter(|p|p.entry==entry&&p.epoch==epoch));let Some(old)=old else{return false};let action=old.action;
  *s=Stream{key:Some(k),action:Some((action,entry)),pose:Some(old),applied:Some((entry,epoch)),phase:Some((3,ctx.character().area())),
    last:if k.owned{Some(old)}else{None},epoch,..EMPTY};true
 });
 if ok{TERMINAL.with(|s|*s=None);}ok
}

// Prior actually accepted body record; no synthetic native action event.
static GROUND_HISTORY:Shared<Option<(Key,Pose)>>=Shared::new(None);
pub(super) fn observe_ground_control(ctx:&MonsterContext<'_>,prior:u8){
 let record=STREAM.with(|s|{
  let k=s.key?;if k.actor!=ctx.actor_address()||k.spawn!=ctx.spawn()||k.controller!=prior{return None}
  let p=if k.owned{s.last?}else{s.pose?};
  (p.phase<=2&&(matches!(p.clip,22|24|25|26|80..=85|88|89|132|133|144..=146)||crate::runtime::air_checkpoint_clip(p.clip))&&
    p.action==ctx.current_action()&&p.clip==ctx.character().packed_motion()&&p.area==ctx.character().area()&&
    s.action==Some((p.action,p.entry))&&(k.owned||s.applied==Some((p.entry,p.epoch)))).then_some((k,p))
 });
 GROUND_HISTORY.with(|s|*s=record);
}
// This is the exact previously accepted native pose, collected by the real
// CONTROL lifecycle callback before changing the stream key. It is not a
// new owner episode and authorizes only a previously existing local contact.
pub(super) fn attached_previous(ctx:&MonsterContext<'_>,prior:u8,entry:(u16,u16),clip:u16,action:ActionId)->bool{
 GROUND_HISTORY.with(|s|s.is_some_and(|(old,p)|old.actor==ctx.actor_address()&&old.spawn==ctx.spawn()&&old.controller==prior&&
    (p.entry,p.epoch)==entry&&p.action==action&&p.clip==clip&&p.area==ctx.character().area()&&
    ctx.current_action()==p.action&&ctx.character().packed_motion()==p.clip))
}
pub(super) fn ground_previous(ctx:&MonsterContext<'_>,prior:u8,entry:u16,epoch:u16,phase:u8)->bool{
 if previous_episode(ctx,prior,entry,epoch,phase){return true}
 GROUND_HISTORY.with(|s|s.is_some_and(|(old,p)|!old.owned&&old.actor==ctx.actor_address()&&old.spawn==ctx.spawn()&&old.controller==prior&&
  p.entry==entry&&p.epoch==epoch&&p.phase==phase&&p.action==ctx.current_action()&&p.clip==ctx.character().packed_motion()&&p.area==ctx.character().area()))
}
pub(super) fn adopt_ground_episode(ctx:&MonsterContext<'_>,prior:u8,entry:u16,epoch:u16,phase:u8)->bool{
 let Some(k)=key(ctx).filter(|k|k.owned)else{return false};
 let Some((_,p))=GROUND_HISTORY.with(|s|s.filter(|(old,p)|!old.owned&&old.actor==k.actor&&old.spawn==k.spawn&&old.controller==prior&&
  p.entry==entry&&p.epoch==epoch&&p.phase==phase&&p.action==ctx.current_action()&&p.clip==ctx.character().packed_motion()&&p.area==ctx.character().area()))else{return false};
 STREAM.with(|s|{*s=Stream{key:Some(k),action:Some((p.action,entry)),pose:Some(p),applied:Some((entry,epoch)),phase:Some((phase,p.area)),last:Some(p),epoch,..EMPTY};});
 GROUND_HISTORY.with(|s|*s=None);true
}
