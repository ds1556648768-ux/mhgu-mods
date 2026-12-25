//! Atomically assemble three tagged words packets from the same real controller.
//! No partial object, reissued collision, or remote direct damage.
extern crate alloc;
use alloc::{collections::BTreeMap,vec::Vec};
use mhgu_sdk::monster::{context::MonsterContext,network::{ActionSequence,Words}};
use em043_11_source_bindings::world_net44::{self,Wire};
pub const META:u32=0x47430000;pub const POS:u32=0x47440000;pub const TAIL:u32=0x47450000;pub const CANCEL:u32=0x47460000;const MOVE_META:u32=0x47470000;const MOVE_POS:u32=0x47480000;const MOVE_TAIL:u32=0x47490000;const MOVE_TIME:u32=0x474a0000;const MOVE_CANCEL:u32=0x474b0000;
#[derive(Default)]struct Fragments{words:[Option<Words>;4]}
struct Object{order:ActionSequence,signature:Option<Wire>,handle:Option<u32>,closed:bool,lease:Option<f32>}
impl Default for Object{fn default()->Self{Self{order:Default::default(),signature:None,handle:None,closed:false,lease:None}}}
#[derive(Clone,Copy)]pub struct Pending{wire:Wire,arrival:f32}
#[derive(Default)]pub struct Rx{parts:BTreeMap<(bool,u16),Fragments>,objects:BTreeMap<u16,Object>,ready:Vec<Pending>,clock:f32,latest:f32}
fn same(a:Wire,b:Wire)->bool{a.origin==b.origin&&a.row==b.row&&a.yaw==b.yaw&&a.area==b.area&&(a.moving||a.position==b.position)&&a.moving==b.moving&&a.scale==b.scale&&a.attached==b.attached&&a.key==b.key&&a.clip==b.clip&&a.frame==b.frame}
pub fn packets(tx:u16,w:Wire)->([Words;4],usize){if w.cancel{return ([[if w.moving{MOVE_CANCEL}else{CANCEL}|u32::from(tx),u32::from(w.id)|(u32::from(w.row)<<16),u32::from(w.area)|(u32::from(w.attached)<<8),w.clock.to_bits()],[0;4],[0;4],[0;4]],1)}
 ([[if w.moving{MOVE_META}else{META}|u32::from(tx),u32::from(w.id)|(u32::from(w.row)<<16),u32::from(w.yaw)|(u32::from(w.area)<<16)|(u32::from(w.attached)<<24),w.elapsed.to_bits()],
   if w.attached{[POS|u32::from(tx),w.key,u32::from(w.clip),w.frame.to_bits()]}else{[if w.moving{MOVE_POS}else{POS}|u32::from(tx),w.position[0].to_bits(),w.position[1].to_bits(),w.position[2].to_bits()]},
   [if w.moving{MOVE_TAIL}else{TAIL}|u32::from(tx),w.scale.to_bits(),w.clock.to_bits(),w.origin.to_bits()],
   if w.moving{[MOVE_TIME|u32::from(tx),w.delay.to_bits(),w.duration.to_bits(),0]}else{[0;4]}],if w.moving{4}else{3})}
impl Rx{
 pub fn receive(&mut self,c:&MonsterContext<'_>,w:&Words)->bool{
    let tag=w[0]&0xffff0000;let tx=w[0] as u16;let area=c.character().area();
    if tag==CANCEL||tag==MOVE_CANCEL{let moving=tag==MOVE_CANCEL;
       let clock=f32::from_bits(w[3]);if !clock.is_finite()||!(0. ..16_777_216.).contains(&clock){return true}
       let id=w[1] as u16;let row=(w[1]>>16) as u16;let attached=w[2]&0x100!=0;if id==0||w[2]&!0x100!=u32::from(area)||world_net44::limit(row,attached).is_none(){return true}
       let o=self.objects.entry(id).or_default();if !o.order.accept(c,tx){return true}if o.signature.is_some_and(|s|s.row!=row||s.area!=area||s.attached!=attached||s.moving!=moving){return true}
       o.closed=true;self.latest=self.latest.max(clock);self.ready.push(Pending{wire:Wire{id,row,yaw:0,area,position:[0.;3],scale:1.,elapsed:0.,epoch:(clock*0.5)as u32,clock,cancel:true,attached,key:0,clip:0,frame:0.,moving,delay:0.,duration:0.,origin:0.},arrival:self.clock});return true
    }
    let (moving,i)=match tag{META=>(false,0),POS=>(false,1),TAIL=>(false,2),MOVE_META=>(true,0),MOVE_POS=>(true,1),MOVE_TAIL=>(true,2),MOVE_TIME=>(true,3),_=>return false};let txn=(moving,tx);
    // Bound incomplete transactions; all fragments are required.
    if self.parts.len()>=64&&!self.parts.contains_key(&txn){if let Some(k)=self.parts.keys().next().copied(){self.parts.remove(&k);}}
    let f=self.parts.entry(txn).or_default();if f.words[i].is_some_and(|v|v!=*w){self.parts.remove(&txn);return true}f.words[i]=Some(*w);
    let [Some(a),Some(b),Some(d),t]=f.words else{return true};if moving&&t.is_none(){return true}self.parts.remove(&txn);let (delay,duration)=if let Some(t)=t{if t[3]!=0{return true}(f32::from_bits(t[1]),f32::from_bits(t[2]))}else{(0.,0.)};
    if a[2]>>24>1{return true}let attached=a[2]>>24==1;if moving&&attached{return true}if attached&&b[2]>u32::from(u16::MAX){return true}
    let clock=f32::from_bits(d[2]);if !clock.is_finite()||!(0. ..16_777_216.).contains(&clock){return true}
    let event=Wire{id:a[1] as u16,row:(a[1]>>16) as u16,yaw:a[2] as u16,area:(a[2]>>16) as u8,position:if attached{[0.;3]}else{[f32::from_bits(b[1]),f32::from_bits(b[2]),f32::from_bits(b[3])]},scale:f32::from_bits(d[1]),elapsed:f32::from_bits(a[3]),epoch:(clock*0.5)as u32,clock,cancel:false,attached,key:if attached{b[1]}else{0},clip:if attached{b[2]as u16}else{0},frame:if attached{f32::from_bits(b[3])}else{0.},moving,delay,duration,origin:f32::from_bits(d[3])};
    if event.area!=area||!world_net44::valid(&event){return true}
    let o=self.objects.entry(event.id).or_default();if o.closed||o.signature.is_some_and(|s|!same(s,event))||!o.order.accept(c,tx){return true}
    if moving&&o.signature.is_some_and(|s|event.clock<s.clock){return true}o.signature=Some(event);self.latest=self.latest.max(event.clock);
    if self.ready.len()>=128{self.ready.remove(0);}self.ready.push(Pending{wire:event,arrival:self.clock});true
 }
 pub fn advance(&mut self,dt:f32,ready:bool)->Vec<Wire>{
    if dt.is_finite()&&dt>0.{self.clock+=dt}if !ready{return Vec::new()}
    core::mem::take(&mut self.ready).into_iter().filter_map(|p|{let mut w=p.wire;if !w.cancel{let age=(self.clock-p.arrival).max((self.latest-w.clock).max(0.));w.elapsed+=age;if w.moving{w.duration-=age;let o=self.objects.get_mut(&w.id)?;if o.signature.is_none_or(|s|s.clock!=w.clock||s.position!=w.position){return None}if w.duration<=0.||!w.duration.is_finite(){o.closed=true;w.cancel=true;return Some(w)}}if !world_net44::valid(&w){return None}}Some(w)}).collect()
 }
 pub fn wanted(&self,w:&Wire)->bool{self.objects.get(&w.id).is_some_and(|o|!o.closed&&o.handle.is_none()&&o.signature.is_some_and(|s|same(s,*w)))}
 /// A lease is tied to this existing peer handle and source clock; an expired
 /// one is retired before any update, never re-created.
 pub fn expire(&mut self)->Vec<u32>{let now=self.clock;self.objects.values_mut().filter_map(|o|if o.lease.is_some_and(|n|now>=n){o.closed=true;o.handle.take()}else{None}).collect()}
 pub fn moving_handle(&self,w:&Wire)->Option<u32>{let o=self.objects.get(&w.id)?;if o.closed||!w.moving||o.signature.is_none_or(|s|!same(s,*w)||s.clock!=w.clock){return None}o.handle}
 pub fn moved(&mut self,w:&Wire)->bool{let Some(o)=self.objects.get_mut(&w.id).filter(|o|!o.closed&&o.handle.is_some())else{return false};o.lease=Some(self.clock+w.duration);true}
 pub fn close(&mut self,id:u16){if let Some(o)=self.objects.get_mut(&id){o.closed=true;o.lease=None;}}
 pub fn take_cancel(&mut self,id:u16)->Option<u32>{let o=self.objects.get_mut(&id)?;o.closed=true;o.handle.take()}
 pub fn accept(&mut self,w:&Wire,h:u32)->bool{let Some(o)=self.objects.get_mut(&w.id).filter(|o|!o.closed&&o.handle.is_none())else{return false};o.handle=Some(h);o.lease=Some(self.clock+if w.moving{w.duration}else{world_net44::limit(w.row,w.attached).unwrap_or(w.elapsed)-w.elapsed});true}
 pub fn retire(&mut self)->Vec<(Wire,Option<u32>)>{core::mem::take(&mut self.objects).into_values().filter_map(|o|Some((o.signature?,o.handle))).collect()}
}
