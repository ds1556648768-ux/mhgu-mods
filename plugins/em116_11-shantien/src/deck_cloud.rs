//! NSO546 deck and NSO543 camp original stage weather, rotation and color independently owned.
use core::{mem::transmute,sync::atomic::{AtomicU32,Ordering}};
use mhgu_sdk::{hunter::Hunter,service::on_game_thread,sync::Shared};
use crate::{ambient_music,formal_deck,private_host,rd,runtime::entry};
type Scope=(u32,u32,u32);
struct Layer{slot:u32,period:u32,raw:&'static[u8],delay:f32,fade:f32}
include!("deck_cloud_geometry.rs");
include!("camp_cloud_geometry.rs");
#[derive(Clone,Copy,PartialEq,Eq)]
struct Fingerprint{stage:u32,scheduler:u32,resource:u32,model:u32,material:u32,cb:u32,globals:u32}
#[derive(Clone,Copy)]
struct Seen{bound:Fingerprint,rgba:[u32;4]}
#[derive(Clone,Copy)]
struct Clock{scope:Scope,area:u8,mode:u32,ticks:f32,seen:[Option<Seen>;3]}
const EMPTY:Clock=Clock{scope:(0,0,0),area:255,mode:0,ticks:0.,seen:[None;3]};
static UPDATE:Shared<Clock>=Shared::new(EMPTY);
fn tint(l:&Layer,mode:u32,t:f32)->[f32;4]{
 match mode {
 2 if t>=l.delay=>[1.,1.,1.,((t-l.delay)/l.fade).clamp(0.,1.)],
 3=>[1.-(t/FADE3).clamp(0.,1.);4],
 _=>[0.;4],
 }
}
fn ready(r:u32)->bool{
 r!=0 && unsafe{AtomicU32::from_ptr((r+80) as *mut u32)}.load(Ordering::Acquire)&0x51==1
}
fn identity(stage:u32,l:&Layer,area:u8)->Option<Fingerprint>{
 let scheduler=unsafe{rd::<u32>(stage+0x154+4*l.slot)};
 if scheduler==0||unsafe{rd::<u32>(scheduler)}!=entry(0x178c660)||
   unsafe{rd::<[u8;2]>(scheduler+0x40)}!=[0,1]||unsafe{rd::<u32>(scheduler+0x30)}!=u32::from(u16::from_le_bytes([l.raw[6],l.raw[7]])){return None}
 let resource=unsafe{rd::<u32>(scheduler+0x54)};
 if !ready(resource){return None}
 let raw=unsafe{rd::<u32>(resource+0x64)};
 if raw==0{return None}
 let rows=unsafe{rd::<u32>(scheduler+0x48)};
 if rows==0||unsafe{rd::<u32>(rows+0x44)}!=raw+24+32||
   unsafe{rd::<u8>(rows+0x44+4)}!=2{return None}
 let model=unsafe{rd::<u32>(rows+0x44+8)};
 if model==0||unsafe{rd::<u32>(model)}!=entry(0x178bf48)||
   !matches!(unsafe{rd::<u32>(model+12)}&7,1|2){return None}
 let (property,path)=crate::deck_scene_sdl::model_reference(l.raw,1)?;
 let value=unsafe{rd::<u32>(raw+24+32*property+28)};
 if value==0||value%4!=0{return None}
 let asset=unsafe{rd::<u32>(value)};
 if unsafe{rd::<u32>(model+0xf0)}==0&&!resource_matches(resource,l,area){return None}
 if !crate::deck_scene_sdl::bind_scene_model(model,asset,path,1){return None}
 let bank=unsafe{rd::<u32>(model+0xf8)};
 if bank==0{return None}
 let material=unsafe{rd::<u32>(bank)};
 if material==0||unsafe{rd::<u32>(material)}!=entry(0x17994c4)||
   unsafe{rd::<u32>(entry(0x17994c4)+0x24)}!=entry(0xb0d960){return None}
 let k=crate::deck_sky::constant(material)?;
 Some(Fingerprint{stage,scheduler,resource,model,material,cb:k.cb,globals:k.globals})
}
fn resource_matches(resource:u32,l:&Layer,area:u8)->bool{
 let manager=unsafe{rd::<u32>(entry(0x18571e8))};
 if manager==0{return false}
 let lookup:extern "C" fn(u32,u32,u32)->u32=unsafe{transmute(entry(0x152960))};
 let release:extern "C" fn(u32)=unsafe{transmute(entry(0x887660))};
 // R54 native -a00 key: carrier 2 contributes 65*2; room contributes 5*area.
 let r=lookup(manager,0xae29+5*u32::from(area)+l.slot-1,entry(0x21254b8));
 if r==0{return false}
 let same=r==resource;release(r);
 if !same{return false}
 let vt=unsafe{rd::<u32>(resource)};
 if vt==0{return false}
 let d=unsafe{rd::<u32>(vt+0x44)};
 if d==0{return false}
 let duration:extern "C" fn(u32)->u32=unsafe{transmute(d)};
 duration(resource)==l.period && crate::deck_scene_sdl::matches(resource,l.raw,if area==1&&l.slot==2{33}else{1})
}
static SEA_GATE:AtomicU32=AtomicU32::new(u32::MAX);
fn sea_gate(area:u8,state:u32){
 if area==1&&SEA_GATE.swap(state,Ordering::Relaxed)!=state{
  forge::log::prelude::info!("T156 sea terrain scope/display gate={} (0=waiting owner,1=waiting displayed hunter,2=active)",state);
 }
}
pub(super) fn step(area:u8){
 if !on_game_thread(){return}
 let Some(scope)=private_host::ambient_session().or_else(private_host::camp_music_session)else{sea_gate(area,0);UPDATE.with(|s|*s=EMPTY);crate::deck_sky::clear();crate::deck_weather::clear();return};
 let mut s=UPDATE.with(|p|*p);
 if s.scope!=scope{s=Clock{scope,..EMPTY}}
 let scene=unsafe{rd::<u32>(entry(0x188ca48))};
 let hunter=unsafe{Hunter::local()};
 // SDK STU1 map 71 already owns this callback. Quest number + day/original
 // map + true displayed room + local hunter + the terrain model/44-material
 // fingerprint are authoritative for the sky. Raw scene+72 is an engine
 // carrier detail for SDL lookup, not identity of the original terrain.
 let display=mhgu_sdk::scene::Scene::active_area()==Some(area)&&
  hunter.is_some_and(|h|h.area()==area&&h.in_displayed_area());
 let owned=match area{0=>private_host::at_camp(scope.0,scope.1),1|2=>formal_deck::actual_hunt(Some(area)),_=>false};
 if owned&&display{
  let stage=unsafe{rd::<u32>(entry(0x18977a0))};
  let dt=hunter.unwrap().character().scene_frames();
  sea_gate(area,2);
  crate::deck_sky::step(scope,ambient_music::stage_mode(scope),dt,area,stage);
 }else{sea_gate(area,1);}
 if scene==0||area>2||unsafe{rd::<[u8;2]>(scene+72)}!=[2,area]||
  !hunter.is_some_and(|h|h.area()==area&&h.in_displayed_area()){
   s.area=255;s.seen=[None;3];UPDATE.with(|p|*p=s);crate::deck_weather::detach();return
 }
 // Original map63 replay uses its global elapsed mode counter, not time since room entry.
 // A scene change drops stale instance identities while preserving that mode/counter.
 if s.area!=area{s.seen=[None;3];s.area=area}
 let mode=ambient_music::stage_mode(scope);
 if mode!=s.mode{s.mode=mode;s.ticks=0.}
 // The audio path uses half-sized logical units; NSO C1 tracks use source animation ticks.
 let dt=hunter.unwrap().character().scene_frames();
 let stage=unsafe{rd::<u32>(entry(0x18977a0))};
 crate::deck_weather::step(scope,mode,dt,area,stage);
 let layers=match area {
  0 if private_host::at_camp(scope.0,scope.1)=>Some(&CAMP_LAYERS),
  1 if formal_deck::actual_hunt(Some(1))=>Some(&LAYERS),
  _=>None,
 };
 if let Some(layers)=layers.filter(|_|stage!=0&&
  unsafe{rd::<u32>(stage)}==entry(0x176a6a8)&&
  unsafe{rd::<u32>(entry(0x176a6a8)+0x30)}==entry(0x5009e4)&&
  unsafe{rd::<u16>(stage+0x1a2)}&1==0) {
   let key:[Option<Fingerprint>;3]=core::array::from_fn(|i|identity(stage,&layers[i],area));
   for (i,l) in layers.iter().enumerate(){
    let Some(k)=key[i]else{s.seen[i]=None;continue};
    if key.iter().enumerate().any(|(j,v)|i!=j&&v.is_some_and(|v|k.cb==v.cb||k.globals==v.globals||k.material==v.material)){
     s.seen[i]=None;continue
    }
    let rgba=tint(l,s.mode,s.ticks);
    let same=s.seen[i].is_some_and(|v|v.bound==k);
    if same&&s.seen[i].is_some_and(|v|v.rgba==rgba.map(f32::to_bits)){continue}
    if !same&&!resource_matches(k.resource,l,area){s.seen[i]=None;continue}
    if unsafe{rd::<u32>(entry(0x18977a0))}!=stage||identity(stage,l,area)!=Some(k){s.seen[i]=None;continue}
    if !crate::deck_sky::tint(k.material,crate::deck_sky::Constant{cb:k.cb,globals:k.globals},rgba){s.seen[i]=None;continue}
    let old=s.seen[i];
    s.seen[i]=Some(Seen{bound:k,rgba:rgba.map(f32::to_bits)});
    if !same||old.is_some_and(|v|v.rgba[3]==0)!=(rgba[3]==0.){
     forge::log::prelude::info!("T156 stage cloud area={} slot={} phase={} alpha={}",area,l.slot,s.mode,rgba[3]);
    }
   }
 }
 if dt.is_finite()&&dt>0.&&dt<=32.{s.ticks=(s.ticks+dt).min(4096.);}
 UPDATE.with(|p|*p=s);
}

// On a confirmed native hub return, discard stale private cache identities.
pub(super) fn forget_hub(){
 UPDATE.with(|s|*s=EMPTY);
 SEA_GATE.store(u32::MAX,Ordering::Relaxed);
 crate::deck_sky::clear();
 crate::deck_weather::forget_hub();
}
