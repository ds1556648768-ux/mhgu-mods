#![no_std]
extern crate alloc;
use alloc::{borrow::ToOwned,vec::Vec,collections::BTreeMap,ffi::CString,format};
mod classification;
mod save_fs;
mod saved_choices;
use core::ffi::{CStr,c_void};
use mhgu_sdk::{quest::is_valid_custom_quest_id,scene,sync::Shared};

fn read<T:Copy>(addr:u32)->T {unsafe{(addr as *const T).read_volatile()}}
fn byte(addr:u32)->u8{read(addr)}
fn set(addr:u32,v:u8){unsafe{(addr as *mut u8).write_volatile(v)}}
fn base()->u32{forge::mem::text_addr()}
macro_rules! call {
 ($off:expr,$($a:expr),+) => {{
 let args=[$($a as u32),+];
 native($off,&args)
 }};
}
fn native(off:u32,args:&[u32])->u32{
 let f=(base()+off) as usize;
 unsafe{match *args{
 [a]=>core::mem::transmute::<usize,unsafe extern "C" fn(u32)->u32>(f)(a),
 [a,b]=>core::mem::transmute::<usize,unsafe extern "C" fn(u32,u32)->u32>(f)(a,b),
 [a,b,c]=>core::mem::transmute::<usize,unsafe extern "C" fn(u32,u32,u32)->u32>(f)(a,b,c),
 [a,b,c,d]=>core::mem::transmute::<usize,unsafe extern "C" fn(u32,u32,u32,u32)->u32>(f)(a,b,c,d),
 _=>unreachable!()
 }}
}

const SOURCES:[&CStr;9]=[c"全部扩展任务",c"边境",c"探索",c"怪物猎人 4G",c"怪物猎人 Online",c"曙光",c"原创任务",c"其他来源",c"未分类"];
const STARS:[&CStr;4]=[c"G1",c"G2",c"G3",c"G4"];
const NORMAL:[&CStr;10]=[c"★1",c"★2",c"★3",c"★4",c"★5",c"★6",c"★7",c"★8",c"★9",c"★10"];
const FAMILIES:[(u32,usize);5]=[(0,6),(0,3),(6,4),(3,4),(10,4)];

// Proven native list title path: 54D030 -> 616BA0 -> 616CB0 -> 3B57D0.
// 3B9FD4 wraps 3BA50C + 39B848. Copy, never retain resource-owned pointers.
fn quest_title(id:u32)->Option<alloc::string::String>{
 let b=base();
 if read::<[u32;3]>(b+0x3b9fd4)!=[0xe92d4800,0xeb00014b,0xe3500000]||
 read::<[u32;3]>(b+0x3b57d0)!=[0xe92d4010,0xe1a04000,0xebff12c1]{return None}
 let mgr=read::<u32>(b+0x188ae38);if mgr==0{return None}
 let data=call!(0x3b9fd4,mgr,id);if data==0||data&3!=0||read::<u32>(data+8)!=id{return None}
 let title=call!(0x3b57d0,data);if title==0{return None}
 let mut raw=Vec::new();
 for i in 0..256{let c=byte(title+i);if c==0{
 let s=core::str::from_utf8(&raw).ok()?;
 if s.is_empty(){return None}
 return Some(s.chars().take(15).collect())
 }else{raw.push(c)}}
 None
}
fn source(id:u32,classes:&BTreeMap<u32,usize>)->usize{classes.get(&id).copied().unwrap_or(8)}
#[derive(PartialEq,Clone,Copy)]
enum Page{Stock,Sources,SourcesMore,Stars,List,EditRank,EditQuest,EditChoice,EditChoiceMore,EditResult}
struct Menu{
 panel:u32,manager:u32,scene_root:u32,location:u8,stock:u8,page:Page,
 inherited:BTreeMap<u32,usize>,classes:BTreeMap<u32,usize>,saved:Option<saved_choices::Choices>,
 family:usize,first:u32,rank_count:usize,quests:[Vec<u32>;6],stock_quests:[Vec<u32>;6],sources:Vec<usize>,stars:Vec<usize>,
 src:usize,star_row:usize,selected:Vec<u32>,edit_rank:usize,edit_offset:usize,edit_id:u32,
 edit_success:bool,labels:Vec<CString>,
}
static MENU:Shared<Option<Menu>>=Shared::new(None);
fn cursor(ui:u32,n:u8,row:u8){
 call!(0x54edec,ui+0x1370,n,1,0);
 set(ui+0x137d,row.min(n-1));
}
impl Menu{
 fn open(ui:u32)->Option<Self>{
 let p=ui+0x3c;
 let stock=byte(p+0x60);
 let family=byte(p+0x59)as usize;
 let &(first,rank_count)=FAMILIES.get(family)?;
 if stock==0||stock>=8{return None}
 let mgr=read::<u32>(base()+0x188ae38);
 if mgr==0{return None}
 let scene_root=read::<u32>(base()+0x188ca48);if scene_root==0{return None}
 let location=byte(scene_root+76);if location>7{return None}
 let mut inherited=classification::load();
 let saved=saved_choices::Choices::load().inspect_err(|e|forge::log::prelude::warn!("Quest category save unavailable: {e}")).ok();
 let quests=core::array::from_fn(|star|{
 let mut v=Vec::new();
 if star>=rank_count{return v}
 let category=first+star as u32;
 if !(0..stock).any(|i|byte(p+0x61+i as u32)==category as u8){return v}
 let n=call!(0x3bc9f8,mgr,category+1);
 let ptr=call!(0x3bc96c,mgr,category+1);
 if ptr!=0{
 for i in 0..n{
 let id=read::<u32>(ptr+4*i);
 if is_valid_custom_quest_id(id)&&call!(0x54af8c,id,255,0)&255!=0{
 classification::resolve(id,&mut inherited);
 if !v.contains(&id){v.push(id)}
 }
 }
 }
 v
 });
 if quests.iter().all(Vec::is_empty){return None}
 let stock_quests=core::array::from_fn(|star|{
 let mut ids=Vec::new();
 if star>=rank_count{return ids}
 let index=first+1+star as u32;
 let n=call!(0x3bc9f8,mgr,index);
 let ptr=call!(0x3bc96c,mgr,index);
 if ptr!=0{for i in 0..n{let id=read::<u32>(ptr+4*i);if !quests[star].contains(&id){ids.push(id)}}}
 ids
 });
 let row=byte(ui+0x137d);
 cursor(ui,stock+1,row);
 let mut m=Self{panel:p,manager:mgr,scene_root,location,stock,page:Page::Stock,inherited,classes:BTreeMap::new(),saved,family,first,rank_count,quests,stock_quests,sources:Vec::new(),stars:Vec::new(),src:0,star_row:0,selected:Vec::new(),edit_rank:0,edit_offset:0,edit_id:0,edit_success:false,labels:Vec::new()};
 m.reclassify();
 Some(m)
 }
 fn context_valid(&self)->bool{
 // 3BC96C selects the original bucket by location byte at scene_root+76.
 // Preserve exactly the owner/location/family of the snapshot that built it.
 self.manager==read::<u32>(base()+0x188ae38)&&
 self.scene_root==read::<u32>(base()+0x188ca48)&&
 self.location==byte(self.scene_root+76)&&self.family==byte(self.panel+89)as usize
 }
 fn reclassify(&mut self){
 self.classes=self.inherited.clone();
 if let Some(ref saved)=self.saved{for (&id,&row) in &saved.map{self.classes.insert(id,row);}}
 let mut seen=[false;9];seen[0]=true;
 for id in self.quests.iter().flatten(){seen[source(*id,&self.classes)]=true;}
 self.sources=(0..9).filter(|i|seen[*i]).collect();
 }
 fn rank_label(&self,r:usize)->&'static CStr{if self.family==4{STARS[r]}else{NORMAL[self.first as usize+r]}}
 fn edit_ranks(&self)->Vec<usize>{(0..self.rank_count).filter(|&r|!self.quests[r].is_empty()).collect()}
 fn page_len(&self)->usize{self.quests[self.edit_rank].len().saturating_sub(self.edit_offset).min(6)}
 fn add_label(&mut self,text:&CStr){self.labels.push(text.to_owned())}
 fn activate(&mut self,page:Page){
 self.page=page;self.labels.clear();
 match page{
 Page::Stock=>{cursor(self.panel-0x3c,self.stock+1,self.stock);return},
 Page::Sources=>{
 for &src in self.sources.iter().take(6){self.labels.push(SOURCES[src].to_owned())}
 self.add_label(c"更多分类 / 分类设置");
 },
 Page::SourcesMore=>{
 for &src in self.sources.iter().skip(6){self.labels.push(SOURCES[src].to_owned())}
 self.add_label(c"手动分配任务分类");
 },
 Page::Stars=>{for &star in &self.stars{self.labels.push(self.rank_label(star).to_owned())}},
 Page::EditRank=>{for r in self.edit_ranks(){self.labels.push(self.rank_label(r).to_owned())}},
 Page::EditQuest=>{
 for &id in self.quests[self.edit_rank].iter().skip(self.edit_offset).take(6){
 let src=SOURCES[source(id,&self.classes)].to_str().unwrap_or("");
 let label=match quest_title(id){
 Some(name)=>format!("{} [{}] {}",name,id,src),
 None=>format!("{} {}",id,src),
 };
 self.labels.push(CString::new(label).unwrap())
 }
 // Always retain a previous and next button in the same two positions relative to rows.
 self.add_label(c"上一页");self.add_label(c"下一页");
 },
 Page::EditChoice=>{
 for &src in SOURCES.iter().skip(1).take(6){self.labels.push(src.to_owned())}
 self.add_label(c"更多 / 恢复继承");
 },
 Page::EditChoiceMore=>{
 self.add_label(SOURCES[7]);
 let label=format!("恢复继承：{}",SOURCES[source(self.edit_id,&self.inherited)].to_str().unwrap_or(""));
 self.labels.push(CString::new(label).unwrap());
 },
 Page::EditResult=>{
 self.add_label(if self.edit_success{c"已保存 · 返回任务选择"}else{c"保存失败 · 请重试"});
 },
 Page::List=>return,
 }
 if !self.labels.is_empty(){cursor(self.panel-0x3c,self.labels.len()as u8,0)}
 }
 fn select_source(&mut self,src:usize){
 self.src=src;
 self.stars=(0..self.rank_count).filter(|&s|self.quests[s].iter().any(|&q|src==0||source(q,&self.classes)==src)).collect();
 self.star_row=0;self.activate(Page::Stars);
 }
 fn save_edit(&mut self,row:Option<usize>){
 // Only the selected visible quest from this snapshot, no arbitrary retail IDs.
 self.edit_success=false;
 if self.quests[self.edit_rank].contains(&self.edit_id){
 if let Some(ref mut saved)=self.saved{
 match saved.put(self.edit_id,row){
 Ok(())=>{self.edit_success=true;self.reclassify();},
 Err(e)=>forge::log::prelude::warn!("Quest category save failed: {e}"),
 }
 }
 }
 self.activate(Page::EditResult);
 }
 fn input(&mut self,ui:u32)->Option<u32>{
 let p=self.panel;
 if byte(p+1)!=1{return None}
 let row=byte(ui+0x137d)as usize;
 let pad=read::<u32>(base()+0x188c670);
 if pad==0{return None}
 let key=read::<u32>(pad+0x6bfc);
 if key&0x2000!=0{
 match self.page{
 Page::Stock=>{if row!=self.stock as usize{return None}self.activate(Page::Sources);}
 Page::Sources=>{if row==self.sources.len().min(6){self.activate(Page::SourcesMore)}else{self.select_source(*self.sources.get(row)?)}}
 Page::SourcesMore=>{if row==self.sources.len().saturating_sub(6){self.activate(Page::EditRank)}else{self.select_source(*self.sources.get(row+6)?)}}
 Page::Stars=>{
 let &star=self.stars.get(row)?;let src=self.src;
 self.selected=self.quests[star].iter().copied().filter(|&q|src==0||source(q,&self.classes)==src).collect();
 self.star_row=row;self.page=Page::List;set(p+7,self.first as u8+star as u8);call!(0x54f260,1,0x9a);return Some(1)
 }
 Page::EditRank=>{self.edit_rank=*self.edit_ranks().get(row)?;self.edit_offset=0;self.activate(Page::EditQuest)}
 Page::EditQuest=>{
 let n=self.page_len();
 if row<n{self.edit_id=self.quests[self.edit_rank][self.edit_offset+row];self.activate(Page::EditChoice)}
 else if row==n{self.edit_offset=self.edit_offset.saturating_sub(6);self.activate(Page::EditQuest)}
 else if row==n+1 && self.edit_offset+n<self.quests[self.edit_rank].len(){self.edit_offset+=6;self.activate(Page::EditQuest)}
 }
 Page::EditChoice=>{if row<6{self.save_edit(Some(row+1))}else if row==6{self.activate(Page::EditChoiceMore)}}
 Page::EditChoiceMore=>{if row==0{self.save_edit(Some(7))}else if row==1{self.save_edit(None)}}
 Page::EditResult=>self.activate(Page::EditQuest),
 Page::List=>return None,
 }
 call!(0x54f260,1,0x9a);return Some(0)
 }
 if key&0x4000!=0{
 match self.page{
 Page::Sources=>self.activate(Page::Stock),
 Page::SourcesMore=>self.activate(Page::Sources),
 Page::Stars=>self.activate(Page::Sources),
 Page::EditRank=>self.activate(Page::SourcesMore),
 Page::EditQuest=>self.activate(Page::EditRank),
 Page::EditChoice=>self.activate(Page::EditQuest),
 Page::EditChoiceMore=>self.activate(Page::EditChoice),
 Page::EditResult=>self.activate(Page::EditQuest),
 _=>return None,
 }
 call!(0x54f260,0,2);return Some(0)
 }
 None
 }
 fn draw(&self,ui:u32){
 let view=call!(0x65cb3c,ui,2);if view==0{return}
 let focus=byte(ui+0x137d)as usize;
 for (i,w) in [8,9,10,11,12,13,14,24].into_iter().enumerate(){
 let label=match self.page{
 Page::Stock if i==self.stock as usize=>Some(c"扩展任务"),
 Page::Stock|Page::List=>continue,
 _=>self.labels.get(i).map(|s|s.as_c_str()),
 };
 call!(0x56e528,view,36+i,0);
 call!(0x56e528,view,w,label.is_some()as u32);
 if let Some(text)=label{
 call!(0x56e530,view,w,2,0);
 call!(0x56ea08,view,w,4,text.as_ptr());
 call!(0x56e538,view,w,1_000_007);
 call!(0x56e530,view,w,7,(focus!=i)as u32);
 unsafe{shift(read(view+0x24),w,if focus==i{0xc2000000}else{0},base()+0x545a40)}
 }
 }
 }
}
#[unsafe(naked)]
unsafe extern "C" fn shift(_layout:u32,_widget:u32,_bits:u32,_target:u32){
 core::arch::naked_asm!("vmov s0,r2","bx r3")
}

#[forge::hook(offset=0x781e60)]
unsafe fn update(ui:u32)->u32{
 let panel=ui+0x3c;
 let before=byte(panel);
 let result=original!(ui);
 let after=byte(panel);
 if before!=after{
 MENU.with(|slot|{
 if after==2{
 if let Some(m)=slot.as_mut().filter(|m|m.panel==panel&&m.context_valid()&&m.page==Page::List){
 m.activate(Page::Stars);
 }else if before==1{*slot=Menu::open(ui)}
 }else if after<=1||before==1{*slot=None}
 });
 }
 result
}
#[forge::hook(offset=0x784288)]
unsafe fn input(ui:u32,p:u32)->u32{
 let handled=MENU.with(|m|m.as_mut().filter(|s|s.panel==p&&s.context_valid()).and_then(|s|s.input(ui)));
 if let Some(r)=handled{return r}
 original!(ui,p)
}
#[forge::hook(offset=0x782af8)]
unsafe fn draw(ui:u32)->u32{
 let r=original!(ui);
 if byte(ui+0x3c)==2{
 MENU.with(|m|if let Some(s)=m.as_ref().filter(|s|s.panel==ui+0x3c&&s.context_valid()){s.draw(ui)});
 }
 r
}

// Only the normal list's bucket read. Keep the SDK's existing page,
// urgent, unlock, resource and quest-accept hooks in the call chain.
extern "C" fn bucket(mgr:u32,index:u32,panel:u32,n:u32)->u64{
 let filtered=MENU.with(|m|m.as_ref().filter(|s|s.panel==panel&&s.manager==mgr&&s.context_valid()&&byte(panel)==5)
 .and_then(|s|{
 if s.page==Page::List && index==s.first+1+s.stars[s.star_row] as u32{
 Some((s.selected.as_ptr()as u32,s.selected.len()as u32))
 }else if s.page==Page::Stock && (s.first+1..s.first+1+s.rank_count as u32).contains(&index) &&
 byte(panel+7)==(index-1)as u8 && !s.quests[(index-s.first-1)as usize].is_empty(){
 let ids=&s.stock_quests[(index-s.first-1)as usize];
 Some((ids.as_ptr()as u32,ids.len()as u32))
 }else{None}
 }));
 let(ptr,len)=filtered.unwrap_or_else(||(call!(0x3bc96c,mgr,index),n));
 (len as u64)<<32|ptr as u64
}
extern "C" fn resume()->u32{base()+0x54bba4}
#[unsafe(naked)]
unsafe extern "C" fn bridge(){
 core::arch::naked_asm!(
 "mov r2,r4","mov r3,r9","bl {bucket}","mov r9,r1",
 "push {{r0,r1}}","bl {resume}","mov ip,r0","pop {{r0,r1}}",
 "mov r11,#0","bx ip",bucket=sym bucket,resume=sym resume)
}
extern "C" fn install(){
 let b=base();
 if read::<[u32;2]>(b+0x54bb9c)!=[0xebf9c372,0xe3a0b000]||
 read::<u32>(b+0x781e60)!=0xe92d48f0||read::<u32>(b+0x784288)!=0xe92d4070||
 read::<u32>(b+0x782af8)!=0xe92d47f0{return}
 let mut displaced:*const c_void=core::ptr::null();
 let h=unsafe{forge::sys::hook::forge_hook_create((b+0x54bb9c)as *const c_void,
 bridge as *const c_void,&raw mut displaced)};
 if h.original.is_null()&&displaced.is_null(){return}
 forge::install_hook!(b,input);
 forge::install_hook!(b,draw);
 forge::install_hook!(b,update);
 forge::log::prelude::info!("GU Quest Manager 0.3.0 installed");
}
#[forge::entry]
fn start(){scene::when_ready(install)}
