//! Read-only binder presentation using GU HUD0's native status meter polygons.
//! Reuses the team's weapon/hud.rs group and rectangle helpers. This private
//! candidate never claims a weapon meter slot, writes stock nodes, or shares an
//! address with SDK status/render hooks or the independent wirebug HUD.
use crate::{binder_pull,rd,runtime::entry};
use core::sync::atomic::{AtomicBool,AtomicU32,Ordering};
use mhgu_sdk::{archive::{self,Route},hunter::Hunter,service::on_game_thread,sync::Shared,weapon::style::hud::GaugePlate};

use crate::binder::sight::{CX,CY,RX,RY,WIDTH as VIEW_W,HEIGHT as VIEW_H};
static AIM_OWNER:AtomicU32=AtomicU32::new(0);
pub(crate) fn sight_shown(h:u32)->bool{h!=0&&AIM_OWNER.load(Ordering::Acquire)==h}
pub(crate) fn forget_sight(h:u32){let _=AIM_OWNER.compare_exchange(h,0,Ordering::AcqRel,Ordering::Acquire);}
const VITAL_WIDGET:u32=0x1777d58;
const HUD_ROOT:u32=10;
const BAR_TEMPLATE:u32=5;
const WIDTH:f32=256.;
const HEIGHT:f32=12.;
const ORIGIN:[f32;2]=[512.,372.]; // keep clear of native/team name+tracks and wirebugs
const FILL:u32=0xff63cfff;
const TRACK:u32=0xe025333d;

macro_rules! gu {
 ($addr:literal, $($arg:expr),*)=>{{
  let f=core::mem::transmute::<u32,unsafe extern "C" fn($(gu!(@arg $arg)),*)->u32>(entry($addr));
  f($($arg),*)
 }};
 (@arg $_x:expr)=>{u32};
}
unsafe fn put(addr:u32,value:u32){unsafe{(addr as *mut u32).write(value)}}
#[derive(Clone,Copy)]
struct Group {index:u32,node:u32}
struct Layout {owner:u32,root:u32,asset:u32,caption:Option<Group>,label:Option<&'static core::ffi::CStr>,bar:Option<Group>,aim_groups:[Option<(Group,u32)>;6]}
impl Layout{const EMPTY:Self=Self{owner:0,root:0,asset:0,caption:None,label:None,bar:None,aim_groups:[None;6]};}
static STATE:Shared<Layout>=Shared::new(Layout::EMPTY);
static INSTALLED:AtomicBool=AtomicBool::new(false);

unsafe fn group(layout:u32,index:u32)->u32{
 unsafe{
  let stock=rd::<u32>(layout+664);
  if index<stock{
   if rd::<u32>(layout+248)==0{return 0}
  }else if index-stock>=rd::<u32>(layout+648)||rd::<u32>(layout+660)==0{return 0}
  gu!(0x544fe8,layout,index)
 }
}

unsafe fn polygons(node:u32)->Option<[u32;2]>{
 unsafe{
  if node==0||rd::<u32>(node+212)!=BAR_TEMPLATE||gu!(0xa38ffc,node)!=3{return None}
  let members=rd::<u32>(node+216);
  if members==0{return None}
  let bars=rd::<[u32;2]>(members+4);
  bars.into_iter().all(|p|p!=0&&matches!(rd::<u32>(p).wrapping_sub(entry(0)),0x178fc48|0x176c744)).then_some(bars)
 }
}

unsafe fn rect(layout:u32,index:u32,part:u32,node:u32,xy:[f32;2],size:[f32;2],color:u32){
 unsafe{
  let align=rd::<u32>(node+160);
  if align&15!=0{put(node+160,align&!15);put(node+84,rd::<u32>(node+84)|0x20000);}
  gu!(0x545d60,layout,index,part,xy.as_ptr() as u32);
  gu!(0xa4e214,node,size.as_ptr() as u32);
  gu!(0xa4e074,node,&color as *const u32 as u32);
 }
}

// HD 1095DDE1/1095DEB1: exact source normal reticle's 3 rectangles and
// 4 triangles. Pair each two affine triangles into its identical vertical
// sprite. Original atlas 1ECDCF44=mhf_90c.bin entry2 B09, source pixel RGBA
// read back independently. Preserve original UV orientation and red
// modulation in the private unmipped native GU atlas.
const SOURCE_RECT:[[f32;4];5]=[
 [318.,222.,4.,4.],[268.,220.,44.,8.],[328.,220.,44.,8.],
 [316.,187.,8.,32.],[316.,229.,8.,32.]
];
const SOURCE_CELL:[[f32;2];5]=[[2.,2.],[83.,11.],[83.,11.],[11.,83.],[11.,83.]];
static RETICLE:GaugePlate=GaugePlate::new(0x53425254,cr"GUI\dongshu_shantien_reticle\atlas",[0.;4]).with_cells(1,[128,96]);
static RETICLE_ROUTE:AtomicBool=AtomicBool::new(false);

// Same native GU cGUIInstAnimation / cGUIObject texture creation and
// attachment as mhgu-sdk-runtime weapon/hud.rs::create_overlay_sprite.
unsafe fn create_reticle_sprite(layout:u32,parent:u32)->u32{
 unsafe{
  let root=rd::<u32>(parent+220);if root==0{return 0}
  let create:unsafe extern "C" fn()->u32=core::mem::transmute(entry(0xa4f550));
  let sprite=create();if sprite==0{return 0}
  put(sprite+116,layout);put(sprite+120,rd::<u32>(root+120));
  put(sprite+84,(rd::<u32>(sprite+84)&!0x400000)|(rd::<u32>(root+84)&0x400000));
  let mut child=rd::<u32>(root+104);
  if child==0{gu!(0xa48460,root,sprite);}
  else{
   loop{let next=rd::<u32>(child+108);if next==0{break}child=next;}
   gu!(0xa4844c,child,sprite);
  }
  sprite
 }
}
unsafe fn draw_aim(state:&mut Layout,show:bool)->bool{
 let mut complete=0u8;
 unsafe{
  let layout=state.owner;
  if show&&!RETICLE_ROUTE.load(Ordering::Acquire){
   if archive::bind(Route{namespace:c"dongshu_shantien_reticle",archive:cr"arc\dongshu\shantien_binder_reticle",dependency:None}){
     RETICLE_ROUTE.store(true,Ordering::Release);RETICLE.preload();
   }
  }
  let show=show&&RETICLE_ROUTE.load(Ordering::Acquire);
  for (i,cell) in state.aim_groups.iter_mut().enumerate(){
   if cell.is_some_and(|(g,_)|group(layout,g.index)!=g.node||rd::<u32>(g.node+104)!=state.root){*cell=None;}
   if cell.is_none()&&show{
    let index=gu!(0x54501c,layout,u32::MAX,BAR_TEMPLATE,HUD_ROOT,entry(0x2123290));
    if index>=rd::<u32>(layout+664){
     let node=group(layout,index);
     if node!=0&&rd::<u32>(node+104)==state.root{*cell=Some((Group{index,node},0));}
    }
   }
   let Some((Group{index,node},sprite))=cell.as_mut() else{continue};
   if !show{gu!(0x54533c,layout,*index,0);continue}
   if *sprite==0{
    let Some(bars)=polygons(*node) else{gu!(0x54533c,layout,*index,0);continue};
    for part in bars{put(part+84,rd::<u32>(part+84)&!1);}
    *sprite=create_reticle_sprite(layout,*node);
   }
   if *sprite==0||RETICLE.paint_meter_sprite(*sprite,i as u16).is_none(){
    gu!(0x54533c,layout,*index,0);continue
   }
   // Exact original subrects, copied with matching texel borders, in
   // fixed-height GaugePlate cells. Use the same native crop setter
   // as GaugePlate::paint_meter_sprite after binding its descriptor.
   let [w,h]=if i<5{SOURCE_CELL[i]}else{[121.,81.]};let top=96.*i as f32+1.;
   let crop=[1.,top,1.+w,top+h];
   gu!(0xa4fb58,*sprite,crop.as_ptr() as u32);
   let (origin,size)=if i<5{let [x,y,w,h]=SOURCE_RECT[i];([x*(VIEW_W/640.),y*(VIEW_H/448.)+CY-VIEW_H*0.5],[w*(VIEW_W/640.),h*(VIEW_H/448.)])}
      else{([CX-RX-RX/120.,CY-RY-RY/80.],[2.*RX*(121./120.),2.*RY*(81./80.)])};
   gu!(0x545bcc,layout,*index,origin.as_ptr() as u32);
   gu!(0xa4fbf4,*sprite,size.as_ptr() as u32);
   put(*sprite+84,rd::<u32>(*sprite+84)|1);
   gu!(0x54533c,layout,*index,1);complete+=1;
  }
 }
 complete==6
}

// Same HUD0 pl_name template and message checks as mhgu-sdk-runtime weapon/hud.rs.
#[cfg(feature="formal-original-deck")]
unsafe fn caption(state:&mut Layout,label:Option<&'static core::ffi::CStr>){
 unsafe{
  let layout=state.owner;
  if state.caption.is_some_and(|g|group(layout,g.index)!=g.node||rd::<u32>(g.node+104)!=state.root){
    state.caption=None;state.label=None;
  }
  if label.is_some()&&state.caption.is_none(){
    let index=gu!(0x54501c,layout,u32::MAX,16,HUD_ROOT,entry(0x2123290));
    if index<rd::<u32>(layout+664){return}
    let node=group(layout,index);
    if node==0||rd::<u32>(node+104)!=state.root{return}
    state.caption=Some(Group{index,node});
  }
  let Some(Group{index,node})=state.caption else{return};
  if state.label==label{return}
  if let Some(text)=label{
    if rd::<u32>(node+212)!=16||gu!(0xa38ffc,node)!=2{return}
    let members=rd::<u32>(node+216);
    if members==0{return}
    let msg=rd::<u32>(members+4);
    if msg==0||!matches!(rd::<u32>(msg).wrapping_sub(entry(0)),0x178fdc8|0x178fe58){return}
    put(msg+160,(rd::<u32>(msg+160)&!15)|1);
    put(msg+84,rd::<u32>(msg+84)|0x20000);
    let corner=[0f32;2];let xy=[640f32,392.];
    gu!(0x545d60,layout,index,1,corner.as_ptr() as u32);
    gu!(0x545bcc,layout,index,xy.as_ptr() as u32);
    gu!(0xa537d0,msg,text.as_ptr() as u32,text.to_bytes().len() as u32);
  }
  gu!(0x54533c,layout,index,u32::from(label.is_some()));
  state.label=label;
 }
}
unsafe fn update(widget:u32){
 unsafe{
  if widget==0||rd::<u32>(widget)!=entry(VITAL_WIDGET){return}
  AIM_OWNER.store(0,Ordering::Release);
  let layout=rd::<u32>(widget+36);
  if layout==0{return}
  let count=rd::<u32>(layout+608);
  let widgets=rd::<u32>(layout+620);
  if widgets==0||count==0||count>96||
      !(0..count).any(|i|rd::<u32>(widgets+4*i)==widget){return}
  let root=group(layout,HUD_ROOT);
  let asset=rd::<u32>(layout+240);
  if root==0||asset==0{return}
  #[cfg(feature="formal-original-deck")]
  let mut label=None;
  #[allow(unused_mut)]
  let mut aim=false;
  let mut aim_hunter=0u32;
  let progress=(rd::<u32>(root+84)&3==3).then(||{
    // The native pause, cut-in and result flags always take precedence.
    if gu!(0x666380,0)==0{return None}
    let observer=Hunter::local()?;
    if !observer.is_quest()||!observer.is_alive(){return None}
    let actor=observer.actor_address();
    let progress=binder_pull::hud_sample_for(actor);
    #[cfg(feature="formal-original-deck")]
    if progress.is_none(){
      if let Some(prompt)=crate::deck_gong::prompt(actor){label=Some(prompt);return None;}
    }
    #[cfg(feature="formal-original-deck")]
    {
      label=if progress.is_some(){Some(c"连按按键或转动摇杆拉回天翔龙")}else{crate::binder::prompt(actor)};
      aim=progress.is_none()&&crate::binder::aiming(actor);
      if aim {aim_hunter=actor;}
      if (aim||label.is_some())&&progress.is_none(){
        if !crate::binder::network::has_mount(actor)||crate::binder::network::stock(actor).is_some(){return Some((crate::binder::stock(actor),10))}else{return None}
      }
    }
    progress
  }).flatten();
  STATE.with(|state|{
   if (state.owner,state.root,state.asset)!=(layout,root,asset){
       *state=Layout{owner:layout,root,asset,..Layout::EMPTY};
   }
   #[cfg(feature="formal-original-deck")]
   caption(state,label);
   let visible=draw_aim(state,aim);
   AIM_OWNER.store(if visible{aim_hunter}else{0},Ordering::Release);
   if state.bar.is_some_and(|b|group(layout,b.index)!=b.node||rd::<u32>(b.node+104)!=root){
       state.bar=None;
   }
   if state.bar.is_none()&&progress.is_some(){
       let index=gu!(0x54501c,layout,u32::MAX,BAR_TEMPLATE,HUD_ROOT,entry(0x2123290));
       // Never accept a stock group slot, even if failed creation returns one.
       if index>=rd::<u32>(layout+664){
        let node=group(layout,index);
        if node!=0&&rd::<u32>(node+104)==root{state.bar=Some(Group{index,node});}
       }
   }
   let Some(Group{index,node})=state.bar else{return};
   if aim{gu!(0x54533c,layout,index,0);return}
   if let Some(((count,total),parts))=progress.zip(polygons(node)){
    let fill=WIDTH*f32::from(count)/f32::from(total);
    gu!(0x545bcc,layout,index,ORIGIN.as_ptr() as u32);
    rect(layout,index,1,parts[0],[0.,0.],[fill,HEIGHT],FILL);
    rect(layout,index,2,parts[1],[fill,0.],[WIDTH-fill,HEIGHT],TRACK);
    gu!(0x54533c,layout,index,1);
   }else if rd::<u32>(node+84)&3!=0{
    gu!(0x54533c,layout,index,0);
   }
  });
 }
}

// Unique call from 64576c, AFTER the stock HUD0 visibility call at 645764.
// The status update and visibility functions are already owned by the team's
// SDK and independent wire HUD, respectively, so do not hook either.
#[forge::hook(offset=0x645868)]
unsafe fn after_vital(widget:u32)->u32{
 let out=original!(widget);
 if on_game_thread(){unsafe{update(widget)}}
 out
}

pub(super) fn install(){
 let base=entry(0);
 if INSTALLED.load(Ordering::Acquire){return}
 #[cfg(not(feature="formal-original-deck"))]
 if unsafe{rd::<[u32;2]>(base+0x645868)}!=[0xe92d48f0,0xe1a04000]{return}
 if !INSTALLED.swap(true,Ordering::AcqRel){forge::install_hook!(base,after_vital);}
}

// Do not touch an old layout: its normal native owner retires the GUI nodes.
pub(super) fn forget_hub_sight(){AIM_OWNER.store(0,Ordering::Release);}
