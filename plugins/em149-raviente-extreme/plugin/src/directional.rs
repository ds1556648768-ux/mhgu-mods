//! em149 only. Keep the SDK's sole admission/commit listeners untouched.
use alloc::vec::Vec;
use core::{ops::Range,sync::atomic::{AtomicU32,AtomicBool,Ordering}};
use mhgu_sdk::{hunter::Hunter,weapon::style::{action,movement},particle::transform_offset,
    sync::Shared,combat::collision::HitShape,
    monster::{context::MonsterContext,world::{WorldCapsuleSweep,WorldShellAttack}}};
use forge::log::prelude::{info,error};
include!("../../attacks/directional.rs");

static NEXT:AtomicU32=AtomicU32::new(1);
static READY:AtomicBool=AtomicBool::new(false);
const QUEST:u32=11055596;
const CONTACT:u32=0x13a8;

// Installed SDK monster.rs::WorldContactApi. Only use its read-only describe slot.
#[repr(C)]
#[derive(Copy,Clone,Default,PartialEq,Eq)]
struct Source{owner:u32,id:u32,shell:u32,group:u16,serial:u16,area:u8}
#[repr(C)]
struct WorldApi{_listen:usize,describe:extern "C" fn(u32,u32,&mut Source)->bool}
fn describe(owner:u32,id:u32)->Option<Source>{
    let api:&WorldApi=unsafe{mhgu_sdk::service::find_on_game_thread(
        c"mhgu::WorldContactCommitV1",u32::from_le_bytes(*b"WCP1"))}?;
    let mut s=Source::default();
    ((api.describe)(owner,id,&mut s)&&s.owner==owner&&s.id==id&&s.shell!=0&&s.serial!=u16::MAX).then_some(s)
}
fn quest()->bool{
    matches!(mhgu_sdk::scene::Scene::current(),Some(mhgu_sdk::scene::Scene::Quest(q)) if q.number()==QUEST)
}

#[derive(Clone,Copy)]
struct Admission{actor:u32,cursor:u8,action:(u16,u16),phase:u8}
#[derive(Clone,Copy)]
struct Live{source:Source,epoch:u32,admission:Option<Admission>}
static LIVE:Shared<[Option<Live>;2]>=Shared::new([None,None]);
static ACTIVE:AtomicU32=AtomicU32::new(0);
struct Contact{owner:u32,id:u32,index:usize,origin:[f32;3]}
impl Drop for Contact{
    fn drop(&mut self){
        LIVE.with(|slots|{
            if slots[self.index].is_some_and(|v|v.source.owner==self.owner&&v.source.id==self.id){
                slots[self.index]=None;
                ACTIVE.fetch_and(!(1<<self.index),Ordering::Relaxed);
            }
        });
    }
}

// Called only with the current local quest hunter, or an SDK-identified live shell.
unsafe fn read<T:Copy>(base:u32,off:u32)->T{unsafe{((base+off) as *const T).read_unaligned()}}
fn grounded(h:Hunter<'_>)->bool{
    !h.airborne() && unsafe{read::<u8>(h.actor_address(),9477)}!=2
}
fn local(actor:u32,area:u8)->Option<Hunter<'static>>{
    if !quest(){return None}
    let h=unsafe{Hunter::local()}?;
    (h.actor_address()==actor && h.is_quest() && h.area()==area &&
        unsafe{h.is_alive() && !h.is_restrained() && !action::forced(actor)
            && h.evade_invulnerability_remaining()<=0.}).then_some(h)
}
fn admit(s:Source,actor:u32)->Option<Admission>{
    let h=local(actor,s.area)?;
    let (group,slot)=h.current_action();
    let phase=unsafe{action::phase(actor)};
    let cursor=unsafe{read::<u8>(actor,12776)};
    if cursor>=20||phase==0||group==64{return None}
    if s.group==DIRECTIONAL_GROUP{
        let private=group==action::GROUP && slot>=action::FIRST && !action::custom(group,slot);
        if private||!grounded(h)||!h.character().floor_at(h.character().position()).is_some_and(f32::is_finite){return None}
    }
    Some(Admission{actor,cursor,action:(group,slot),phase})
}

// GU 16B2A4 checks target eligibility before geometry. A successful check
// does not imply a hit. Never cast a pet, monster, or remote target to a hunter.
#[forge::hook(offset=0x169878)]
unsafe fn target(hit:u32,actor:u32)->u32{
    let native=original!(hit,actor);
    if native==0||ACTIVE.load(Ordering::Relaxed)==0||!mhgu_sdk::service::on_game_thread(){return native}
    let Some(v)=LIVE.with(|slots|slots.iter().flatten().find(|v|v.source.shell+CONTACT==hit).copied())else{return native};
    let s=v.source;
    if !quest()||describe(s.owner,s.id)!=Some(s){return native}
    if unsafe{read::<u16>(hit,52)!=s.serial||
        read::<u8>(hit,58)!=1||read::<u8>(hit,60)!=50||read::<u8>(hit,56)!=0}{return 0}
    let Some(a)=admit(s,actor)else{return 0};
    LIVE.with(|slots|{
        if let Some(l)=slots[(s.group-DIRECTIONAL_GROUP) as usize].as_mut().filter(|l|l.source==s&&l.epoch==v.epoch){
            l.admission=Some(a);
        }
    });
    native
}

fn pending(actor:u32,s:Source,a:Admission)->bool{
    unsafe{read::<u8>(actor,12776)==(a.cursor+1)%20
        && read::<u16>(actor,12778+2*u32::from(a.cursor))==s.serial
        && read::<u8>(actor,12886)==2 && read::<u8>(actor,12822)==1 && read::<u8>(actor,12823)==50}
}
// Preserve GU's status/action dispatch even if a timer is refreshed between
// native hit selection and recoil. Never discard the contact or extend a timer.
fn native_protection(h:Hunter<'_>)->bool{
    let actor=h.actor_address();
    unsafe{
        read::<u8>(actor,10057)&0xc0!=0 ||
        [10288,10292,10296].into_iter().any(|off|read::<f32>(actor,off)>0.) ||
        read::<u32>(actor,10308)&0xc0!=0 ||
        read::<u32>(actor,10328)&0x80000!=0 ||
        (h.equipped_weapon()==Some(11) && mhgu_sdk::weapon::style::selected(11)==Some(11)
            && read::<u8>(actor,13168)&1!=0)
    }
}
fn plan(actor:u32,yaw:u32)->Option<(Source,Admission,u16,u16,u16)>{
    let h=unsafe{Hunter::local()}?;
    if h.actor_address()!=actor||!h.is_quest()||!grounded(h){return None}
    let (s,a)=LIVE.with(|slots|{
        for v in slots.iter_mut().flatten(){
            if let Some(a)=v.admission.filter(|a|a.actor==actor&&pending(actor,v.source,*a)){
                v.admission=None;
                return Some((v.source,a))
            }
        }
        None
    })?;
    let h=local(actor,s.area)?;
    if describe(s.owner,s.id)!=Some(s)||h.current_action()!=a.action||unsafe{action::phase(actor)}!=a.phase{return None}
    // GU 2F1C60 handles alternate status routes and D(56) short recoil itself.
    let incoming=unsafe{
        if read::<u8>(s.shell+CONTACT,181)&4!=0 || read::<u32>(actor,9488)&0x4000!=0{return None}
        if h.has_food_skill(56)||native_protection(h){return None}
        read::<u16>(actor,12824)
    };
    let relative=unsafe{read::<u16>(actor,4076)}.wrapping_sub(incoming).wrapping_add(0x4000);
    if yaw!=u32::from(relative){return None}
    let (slot,face)=if relative<0x8000{(3,incoming)}else{(2,incoming.wrapping_add(0x8000))};
    Some((s,a,slot,face,incoming))
}

// GU 2EFFC0 gets here only after native guard, protection and reaction selection.
// Call the existing dispatcher once, preserving all native action side effects.
#[forge::hook(offset=0x2f1c60)]
unsafe fn recoil(actor:u32,yaw:u32,kind:u32,route:u32,strength:u32)->u32{
    if ACTIVE.load(Ordering::Relaxed)==0||(kind,route,strength)!=(1,1,50)||!mhgu_sdk::service::on_game_thread(){
        return original!(actor,yaw,kind,route,strength)
    }
    let Some((s,a,slot,face,incoming))=plan(actor,yaw)else{return original!(actor,yaw,kind,route,strength)};
    let branch=if slot==3{0x8001}else{0x8000};
    let result=original!(actor,branch,kind,route,strength);
    if let Some(h)=local(actor,s.area){
        if !native_protection(h)&&h.current_action()==(64,slot)&&unsafe{action::waiting_to_start(actor)}
            && pending(actor,s,a)&&unsafe{read::<u16>(actor,12824)}==incoming&&grounded(h)
            && describe(s.owner,s.id)==Some(s){
            unsafe{movement::set_facing(actor,face);}
            info!("em149 local direction group={} serial={} slot={} face={}",s.group,s.serial,slot,face);
        }
    }
    result
}

pub fn install(){
    let b=forge::mem::text_addr();
    let word=|off:u32|unsafe{((b+off)as *const u32).read_volatile()};
    if word(0x169878)!=0xe1a02000||word(0x2f1c60)!=0xe92d47f0||
        word(0x16b2a4)!=0xebfff973||word(0x2effc0)!=0xeb000726{
        error!("em149 native direction unavailable: GU entry mismatch");return
    }
    forge::install_hook!(b,target);
    forge::install_hook!(b,recoil);
    let ready=word(0x169878)!=0xe1a02000&&word(0x2f1c60)!=0xe92d47f0;
    READY.store(ready,Ordering::Relaxed);
    info!("em149 local direction ready={ready}");
}
fn cancel(slot:&mut Option<Contact>,ctx:&MonsterContext<'_>){
    if let Some(c)=slot.take(){
        let id=c.id;
        drop(c);
        ctx.cancel_world_attack(id);
    }
}

fn start(ctx:&MonsterContext<'_>,epoch:u32,row:u16)->Option<Contact>{
    let (group,count)=match row{51=>(DIRECTIONAL_GROUP,32),52=>(DIRECTIONAL_GROUP+1,1),_=>return None};
    if !READY.load(Ordering::Relaxed)||!quest(){return None}
    let h=unsafe{Hunter::local()}?;
    if !h.is_quest()||h.area()!=ctx.character().area()||!unsafe{h.is_alive()}{return None}
    let owner=ctx.actor_address();
    let hts=unsafe{HitShape::load(cr"enemy\hit_data\em149_00_hitsize")}?;
    // GU HDS: native long directional reaction, Guard Up, zero power/status.
    let mut data=[0u8;56];
    data[2]=2;
    data[6]=1;
    data[8]=0x30;
    data[11]=50;
    data[25]=group as u8;
    data[30..32].fill(255);
    data[40..44].copy_from_slice(&1f32.to_le_bytes());
    let attack=WorldShellAttack{row:data,hts:hts.as_raw(),group:group as u8,targets:23,monster_reaction:255};
    let id=unsafe{ctx.spawn_world_shell_group(&attack,count,u16::MAX)}?;
    let Some(source)=describe(owner,id).filter(|s|s.group==group && s.area==h.area())else{
        ctx.cancel_world_attack(id);
        error!("em149 missing live shell row={row}");return None
    };
    let index=usize::from(group-DIRECTIONAL_GROUP);
    LIVE.with(|slots|slots[index]=Some(Live{source,epoch,admission:None}));
    ACTIVE.fetch_or(1<<index,Ordering::Relaxed);
    info!("em149 local shell row={row} serial={} id={id} epoch={epoch}",source.serial);
    Some(Contact{owner,id,index,origin:h.character().position()})
}

fn shape(previous:[f32;3],current:[f32;3],radius:f32)->WorldCapsuleSweep{
    WorldCapsuleSweep{previous,current,radius,duration:2.,power:0,amount:0,status_flags:0}
}
pub struct Pair{
    epoch:u32,attached:Option<Contact>,local:Option<Contact>,shapes:Vec<WorldCapsuleSweep>,
}
impl Pair {
    pub const EMPTY:Self=Self{epoch:0,attached:None,local:None,shapes:Vec::new()};
    pub fn born(&mut self){self.epoch=NEXT.fetch_add(1,Ordering::Relaxed);}
    pub fn end_clip(&mut self,ctx:&MonsterContext<'_>){cancel(&mut self.attached,ctx);}
    pub fn clear(&mut self,ctx:&MonsterContext<'_>){cancel(&mut self.local,ctx);}
    pub fn tick(&mut self,ctx:&MonsterContext<'_>,mot:u16,w:&Range<f32>,active:bool){
        if mot==52 && w.contains(&18.) && self.attached.is_none(){
            self.attached=start(ctx,self.epoch,51);
        }
        if !active {self.clear(ctx);}
        else if mot==48 && w.contains(&200.){
            self.clear(ctx);
            self.local=start(ctx,self.epoch,52);
        }
        if let Some(c)=&self.local && !ctx.sweep_world_attack(c.id,&shape(c.origin,c.origin,6000.)){
            self.clear(ctx);
        }
        if let Some(c)=&self.attached {
            self.shapes.clear();
            for &(joint,radius,a,b) in BONES{
                let Some(m)=ctx.character().joint_transform(joint) else{return};
                self.shapes.push(shape(transform_offset(&m,a),transform_offset(&m,b),radius));
            }
            if !ctx.sweep_world_group(c.id,&self.shapes){self.end_clip(ctx);}
        }
    }
}
