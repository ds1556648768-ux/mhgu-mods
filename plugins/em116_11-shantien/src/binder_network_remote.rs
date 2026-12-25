//! Typed authenticated guest pickup and F66 discharge request. The native
//! MUP1 sender is the remote player; only the monster authority owns their
//! private source stock and accepts the resulting immutable source shot.
use super::*;
const CHANNEL:u32=u32::from_le_bytes(*b"SBND");
const ACK_TAG:u32=0xe5f10000;
#[repr(C)]struct Request{owner:u32,sender:u32,sender_generation:u32,quest_number:u32,sender_slot:u8,part:u8,controller:u8,area:u8,words:[u32;6]}
#[repr(C)]struct Api{bind:extern "C" fn(u32,extern "C" fn(&Request))->bool,send:extern "C" fn(u32,u32,&[u32;5])->bool}
const _:()=assert!(core::mem::size_of::<Request>()==44);
fn api()->Option<&'static Api>{unsafe{mhgu_sdk::service::find_on_game_thread(c"mhgu::MonsterPeerRequestV1",u32::from_le_bytes(*b"MUP1"))}}
pub(super) fn prepare(){if let Some(a)=api(){let _=(a.bind)(CHANNEL,receive);}}
#[derive(Clone,Copy)]struct Pending{scope:Scope,member:Member,generation:u32,tx:u32,kind:u8,count:u16,episode:Option<u16>,packets:[[u32;5];6],clock:f32}
struct Client{scope:Option<Scope>,member:Option<Member>,generation:u32,next:u32,pending:Option<Pending>,seq:Option<ActionSequence>}
const EMPTY_CLIENT:Client=Client{scope:None,member:None,generation:0,next:0,pending:None,seq:None};
static CLIENT:Shared<Client>=Shared::new(EMPTY_CLIENT);
#[derive(Clone,Copy)]struct Assembly{tx:u32,kind:u8,cells:[Option<[u32;3]>;6],bad:bool}
#[derive(Clone,Copy)]struct Ack{tx:u32,count:u16,code:u8,shot:u32}
#[derive(Clone,Copy)]struct Account{member:Option<Member>,stock:u16,last:u32,assembly:Option<Assembly>,ack:Option<Ack>,send:bool,cooldown:f32}
const ZERO:Account=Account{member:None,stock:0,last:0,assembly:None,ack:None,send:false,cooldown:0.};
struct Book{scope:Option<Scope>,generation:u32,seq:Option<ActionSequence>,accounts:[Account;4]}
const EMPTY_BOOK:Book=Book{scope:None,generation:0,seq:None,accounts:[ZERO;4]};
static BOOK:Shared<Book>=Shared::new(EMPTY_BOOK);
pub(super) fn reset_hub(){CLIENT.with(|c|*c=EMPTY_CLIENT);BOOK.with(|b|*b=EMPTY_BOOK);}
fn client_scope(c:&mut Client,s:Scope,m:Member,generation:u32){if c.scope!=Some(s)||c.member!=Some(m)||c.generation!=generation{let next=if c.scope.is_some_and(|old|old.same_run(s))&&c.member==Some(m)&&c.generation==generation{c.next}else{0};*c=Client{scope:Some(s),member:Some(m),generation,next,..EMPTY_CLIENT};}}
fn book_scope(b:&mut Book,s:Scope,generation:u32){if b.scope!=Some(s)||b.generation!=generation{*b=Book{scope:Some(s),generation,..EMPTY_BOOK};}}
fn owner_generation(s:Scope)->Option<u32>{let h=unsafe{Hunter::local()}?;let m=member(h.actor_address())?;if m.slot!=s.controller||m.role!=Role::Player{return None}stock_key(s,m).map(|k|k.2)}
pub(super) fn pending(actor:u32)->bool{CLIENT.with(|c|c.pending.is_some_and(|p|p.member.actor==actor))}
fn book_member(a:&mut Account,m:Member)->bool{if a.member==Some(m){return true}if a.member.is_some_and(|old|old.current()){return false}*a=Account{member:Some(m),..ZERO};true}
pub(super) fn clear_scene(){CLIENT.with(|c|c.pending=None);}
// Do not erase current same-quest source stock or replay dedupe merely for
// exiting the deck. A new actual source scope/Member resets the ledger.
pub(super) fn pickup(s:Scope,m:Member,generation:u32,count:u16){
 if m.role!=Role::Player||m.slot==s.controller||count>=10{return}
 CLIENT.with(|c|{client_scope(c,s,m,generation);if c.pending.is_some(){return}
   let Some(tx)=c.next.checked_add(1)else{return};c.next=tx;
   let mut packets=[[0;5];6];packets[0]=[tx,0x100,u32::from(count),0,0];
   c.pending=Some(Pending{scope:s,member:m,generation,tx,kind:1,count,episode:None,packets,clock:10.});
 });
}
pub(super) fn fire(r:Run,v:View,generation:u32,count:u16){
 let Some(episode)=r.episode else{return};if count==0||count>10||r.member.slot==r.scope.controller{return}
 let (clip,size)=v.sight.wire();if size.into_iter().any(|n|n<=0||n>65535){return}
 let free=CLIENT.with(|c|{client_scope(c,r.scope,r.member,generation);c.pending.is_none()&&c.next!=u32::MAX});if !free{return}
 // The local source action must actually be accepted BEFORE any outbound
 // shot request. This is not a source ammo debit or hit receipt.
 let request=u32::from(r.packed>>8)*1000+u32::from(r.packed&255);
 if unsafe{action::play_motion(r.member.actor,request,66.,0.)}!=Some(r.packed){return}
 unsafe{action::set_motion_rate(r.member.actor,0.);}
 CLIENT.with(|c|{client_scope(c,r.scope,r.member,generation);if c.pending.is_some(){return}let Some(tx)=c.next.checked_add(1)else{return};c.next=tx;
   let mut packets=[[0;5];6];let meta=u32::from(r.slot)|(u32::from(episode)<<8)|(u32::from(count)<<18);
   let aim=u32::from(v.yaw)|(u32::from(v.pitch as u8)<<16);
   packets[0]=[tx,0x200,meta,aim,u32::from(size[0]as u16)|(u32::from(size[1]as u16)<<16)];
   packets[1]=[tx,0x201,v.origin[0].to_bits(),v.origin[1].to_bits(),v.origin[2].to_bits()];
   let flat: [u32;12]=core::array::from_fn(|i|clip[i/4][i%4].to_bits());
   for j in 0..4{packets[j+2]=[tx,0x202+j as u32,flat[3*j],flat[3*j+1],flat[3*j+2]];}
   c.pending=Some(Pending{scope:r.scope,member:r.member,generation,tx,kind:2,count,episode:Some(episode),packets,clock:10.});
 });
}
pub(super) fn local_tick(ctx:&MonsterContext<'_>,s:Scope,m:Member){
 if ctx.locally_owned()||m.role!=Role::Player||m.slot==s.controller||!phase_allowed(s){return}
 let dt=ctx.character().scene_frames();if !dt.is_finite()||dt<=0.||dt>4.{return}
 let Some(a)=api()else{return};if !(a.bind)(CHANNEL,receive){return}
 let Some((_,_,generation,_))=stock_key(s,m)else{return};
 CLIENT.with(|c|{client_scope(c,s,m,generation);let Some(p)=c.pending.as_mut()else{return};p.clock+=dt;
  if p.clock<10.{return}p.clock=0.;
  for w in &p.packets[..if p.kind==1{1}else{6}]{let _=(a.send)(ctx.actor_address(),CHANNEL,w);}
 });
}
extern "C" fn receive(p:&Request){
 if p.words[0]!=CHANNEL||p.part!=0||p.sender_slot>=4||p.sender_generation==0||p.area!=1||p.sender_slot==p.controller{return}
 let Some(ctx)=(unsafe{MonsterContext::from_raw(p.owner)})else{return};
 let Some(s)=gong_network::scope().filter(|s|s.controller==p.controller)else{return};
 if !ctx.locally_owned()||!gong_network::matches_scope(&ctx,s)||!phase_allowed(s)||!crate::body_network::scope(&ctx){return}
 let Some(mhgu_sdk::scene::Scene::Quest(q))=mhgu_sdk::scene::Scene::current()else{return};if q.number()!=p.quest_number{return}
 let Some(m)=member(p.sender).filter(|m|m.role==Role::Remote&&m.slot==p.sender_slot&&m.generation==p.sender_generation&&m.current())else{return};
 let [_,tx,kind,a,b,c]=p.words;
 let (ty,part)=if kind==0x100{(1,0)}else if (0x200..=0x205).contains(&kind){(2,(kind-0x200)as usize)}else{return};
 if tx==0{return}
 let Some(generation)=owner_generation(s)else{return};
 BOOK.with(|book|{book_scope(book,s,generation);let slot=&mut book.accounts[m.index()];if !book_member(slot,m){return}
  if tx==slot.last{if slot.ack.is_some(){slot.send=true;}return}
  if tx<slot.last{return}
  if slot.assembly.is_none_or(|v|v.tx!=tx){if slot.assembly.is_some_and(|v|v.tx>tx){return}slot.assembly=Some(Assembly{tx,kind:ty,cells:[None;6],bad:false});}
  let x=slot.assembly.as_mut().unwrap();if x.kind!=ty{x.bad=true;return}
  let datum=[a,b,c];if x.cells[part].is_some_and(|old|old!=datum){x.bad=true;return}x.cells[part]=Some(datum);
 });
}
fn pickup_valid(m:Member,count:u16,cells:[Option<[u32;3]>;6])->bool{
 let Some([before,0,0])=cells[0]else{return false};if before!=u32::from(count)||count>=10{return false}
 let Some(h)=hunter(m)else{return false};
 (movement::ground_idle(h.current_action())||movement::sheathed_movement(h.current_action()))&&
 !unsafe{action::weapon_drawn(m.actor)}&&square(h.character().position(),PICKUP)<=200.*200.&&current(m.actor).is_none()
}
fn shot(ctx:&MonsterContext<'_>,lease:u32,s:Scope,m:Member,count:u16,cells:[Option<[u32;3]>;6])->Option<u32>{
 let [Some(meta),Some(o),Some(a),Some(b),Some(c),Some(d)]=cells else{return None};
 let [x,y,size]=meta;let slot=x as u8;let episode=((x>>8)&1023)as u16;let before=((x>>18)&15)as u16;
 if x>>22!=0||!matches!(slot,6..=8)||before!=count||count==0||y>>24!=0{return None}
 let yaw=y as u16;let pitch=(y>>16)as u8 as i8;
 if !(-100..=100).contains(&pitch)||(yaw.wrapping_sub(mount::source_yaw(slot))as i16).unsigned_abs()>0x271c{return None}
 let r=current(m.actor).filter(|r|r.member==m&&r.scope==s&&r.slot==slot&&r.episode==Some(episode)&&r.ready&&r.sender_ready&&r.episode_sent&&granted(*r)&&live(*r).is_some())?;
 if !CLAIMS.with(|q|q[(slot-6)as usize].is_some_and(|q|q.scope==s&&q.controller==s.controller&&q.member==m&&q.episode==episode&&q.slot==slot)){return None}
 let origin=o.map(f32::from_bits);if !origin.into_iter().all(f32::is_finite){return None}
 let az=yaw as f32*core::f32::consts::TAU/65536.;
 let pos=[origin[0]-170.9*libm::sinf(az),origin[1]-100.,origin[2]-170.9*libm::cosf(az)];
 if square(pos,SLOTS[(slot-6)as usize])>4.01{return None} // actual F66 alignment terminal, float inverse roundoff only
 let (calc,velocity)=launch_trajectory(pos,slot,yaw,pitch)?;
 if square(origin,calc)>0.0001{return None}
 let flat=[a,b,c,d];let clip=core::array::from_fn(|i|core::array::from_fn(|j|f32::from_bits(flat[(4*i+j)/3][(4*i+j)%3])));
 let (eye,_,forward)=sight::source_pose(pos,yaw,pitch)?;
 let view=sight::Sight::from_wire(eye,forward,clip,[i32::from(size as u16),i32::from((size>>16)as u16)])?;
 let _=r;
 super::fire::accept_remote(ctx,lease,s,m,slot,View{yaw,pitch,origin,velocity,sight:view})
}
pub(super) fn authority_tick(ctx:&MonsterContext<'_>,lease:u32,s:Scope){
 let dt=ctx.character().scene_frames();if !dt.is_finite()||dt<=0.||dt>4.{return}
 if !native::facility_authority(ctx,lease,s.quest,s.descriptor)||!phase_allowed(s){return}
 let Some(generation)=owner_generation(s)else{return};
 BOOK.with(|book|{
  book_scope(book,s,generation);
  for (i,a) in book.accounts.iter_mut().enumerate(){
   a.cooldown=(a.cooldown-dt*0.5).max(0.);
   let Some(m)=a.member.filter(|m|m.current())else{continue};
   let ready=a.assembly.is_some_and(|x|x.bad||x.cells[..if x.kind==1{1}else{6}].iter().all(Option::is_some));
   if ready{
    let x=a.assembly.take().unwrap();let mut code=0;let mut serial=0;
    if !x.bad&&x.tx>a.last{
     if x.kind==1&&pickup_valid(m,a.stock,x.cells){a.stock+=1;code=1;}
     else if x.kind==2&&a.cooldown==0. {
      if let Some(n)=shot(ctx,lease,s,m,a.stock,x.cells){a.stock-=1;a.cooldown=40.;code=2;serial=n;}
     }
    }
    a.last=x.tx;a.ack=Some(Ack{tx:x.tx,count:a.stock,code,shot:serial});a.send=true;
   }
   if a.send{if let Some(ack)=a.ack{
    let seq=book.seq.get_or_insert_with(ActionSequence::default).issue();let meta=i as u32|(u32::from(ack.count)<<8)|(u32::from(ack.code)<<16);
    if wire_network::send(ctx,&[ACK_TAG|u32::from(seq),ack.tx,meta,ack.shot]){a.send=false;}
   }}
  }
 });
}
pub(crate) fn tagged(w:&Words)->bool{w[0]&0xffff0000==ACK_TAG}
pub(crate) fn ack_receive(ctx:&MonsterContext<'_>,w:Words){
 if ctx.locally_owned()||!tagged(&w)||!crate::body_network::scope(ctx){return}
 let Some(s)=gong_network::scope().filter(|s|ctx.network_controller()==Some(s.controller))else{return};
 let Some(h)=(unsafe{Hunter::local()})else{return};let Some(m)=member(h.actor_address()).filter(|m|m.role==Role::Player)else{return};
 let [_,tx,meta,shot]=w;let count=((meta>>8)&255)as u16;let code=((meta>>16)&255)as u8;
 if (meta&255)!=u32::from(m.slot)||meta>>24!=0||count>10||code>2||(code==2)!=(shot!=0){return}
 let Some((_,_,generation,_))=stock_key(s,m)else{return};
 CLIENT.with(|c|{
  client_scope(c,s,m,generation);if !c.seq.get_or_insert_with(ActionSequence::default).accept(ctx,w[0]as u16){return}
  let Some(p)=c.pending.filter(|p|p.scope==s&&p.member==m&&p.tx==tx)else{return};
  if code!=0&&code!=p.kind||code==1&&p.count.checked_add(1)!=Some(count)||code==2&&p.count.checked_sub(1)!=Some(count){return}
  let Some(k)=stock_key(s,m).filter(|k|k.2==p.generation)else{return};
  STOCK.with(|v|if stock_matches(*v,k){v.count=count;v.visible=v.visible&&count<10;});
  if code==2{RUNS.with(|rs|if let Some(r)=rs[m.index()].as_mut().filter(|r|r.member==m&&r.scope==s&&r.episode==p.episode){r.cooldown=40.;});}
  c.pending=None;
 });
}

pub(in crate::binder) fn checkpoint_idle()->bool{BOOK.with(|b|b.accounts.iter().all(|a|a.last==0&&a.stock==0&&a.assembly.is_none()&&a.ack.is_none()&&a.cooldown==0.))&&CLIENT.with(|c|c.next==0&&c.pending.is_none())}


pub(super) fn settled_peer()->bool{CLIENT.with(|c|c.pending.is_none())}
/// Only committed authority accounts, no incomplete or not-yet-submitted
/// trade/shot, no remote shot cooldown. Unused seats have true zero stock.
pub(super) fn settled_stock(s:Scope)->Option<([u16;4],[u32;4])>{
 let generation=owner_generation(s)?;let party=crate::quest_party::network_hunt()?;
 BOOK.with(|b|{
  if b.scope!=Some(s)||b.generation!=generation{return Some(([0;4],[0;4]))}
  let mut counts=[0;4];let mut last=[0;4];
  for (i,a) in b.accounts.iter().enumerate(){
   if a.assembly.is_some()||a.send||a.cooldown!=0.||a.stock>10{return None}
   if (a.stock!=0||a.last!=0)&&!a.member.is_some_and(|m|m.slot as usize==i&&party.member(m,false)){return None}
   counts[i]=a.stock;last[i]=a.last;
  }
  Some((counts,last))
 })
}
/// Publish stock even while normal authority actions are in flight; the
/// client with a pending transaction consumes the actual existing ACK instead.
pub(super) fn committed_stock(s:Scope)->Option<[u16;4]>{
 let generation=owner_generation(s)?;let p=crate::quest_party::network_hunt()?;
 BOOK.with(|b|{
  if b.scope!=Some(s)||b.generation!=generation{return Some([0;4])}
  let mut counts=[0;4];for (i,a) in b.accounts.iter().enumerate(){
   if a.stock>10||a.stock!=0&&!a.member.is_some_and(|m|m.slot as usize==i&&p.member(m,false)){return None}counts[i]=a.stock;
  }Some(counts)
 })
}
pub(super) fn resume_stock(s:Scope,counts:[u16;4],last:[u32;4])->bool{
 let Some(generation)=owner_generation(s)else{return false};let Some(p)=crate::quest_party::network_hunt()else{return false};
 let Some(roster)=(unsafe{mhgu_sdk::hunter::party::Roster::current()})else{return false};
 let mut accounts=[ZERO;4];
 for i in 0..4{if i==usize::from(s.controller){continue}
  if p.departed&p.loaded&(1<<i)==0{if counts[i]!=0||last[i]!=0{return false}continue}
  let Some(m)=roster.get(i).filter(|m|m.role==Role::Remote&&p.member(*m,false))else{return false};
  if counts[i]>10{return false}accounts[i]=Account{member:Some(m),stock:counts[i],last:last[i],..ZERO};
 }
 BOOK.with(|b|*b=Book{scope:Some(s),generation,accounts,..EMPTY_BOOK});true
}



pub(super) fn stock_sync_ready(s:Scope,m:Member,generation:u32)->bool{CLIENT.with(|c|{client_scope(c,s,m,generation);c.pending.is_none()})}


pub(super) fn local_last(s:Scope,m:Member,generation:u32)->Option<u32>{CLIENT.with(|c|{if c.pending.is_some(){return None}Some(if c.scope.is_some_and(|old|old.same_run(s))&&c.member==Some(m)&&c.generation==generation{c.next}else{0})})}

pub(super) fn resume_local_last(s:Scope,m:Member,generation:u32,last:u32)->bool{CLIENT.with(|c|{client_scope(c,s,m,generation);if c.pending.is_some(){return false}c.next=c.next.max(last);true})}
