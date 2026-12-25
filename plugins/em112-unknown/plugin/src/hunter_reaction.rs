//! Row-scoped Frontier hit reactions using GU's confirmed-hit and fall paths.

use alloc::{collections::BTreeMap, vec::Vec};
use mhgu_sdk::{
    hunter::{Hunter,party::{self,Member}},
    monster::{context::MonsterContext, hit::HunterHit},
    sync::Shared,
    weapon::style::{action, movement},
};

const BLOW_AWAY: u8 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u16)]
enum Reaction {
    HeavyRecoil = 3,
    Stun = 50,
    Upward = 74,
    Suspension = 75,
    UpwardShortProtection = 118,
}

impl Reaction {
    fn source(value: u16) -> Option<Self> {
        match value {
            3 => Some(Self::HeavyRecoil),
            50 => Some(Self::Stun),
            74 => Some(Self::Upward),
            75 => Some(Self::Suspension),
            118 => Some(Self::UpwardShortProtection),
            _ => None,
        }
    }
}

#[derive(Clone, Copy)]
struct Hit {
    serial: u16,
    row: u32,
    hde: u32,
    hts: u32,
    reaction: Reaction,
}

#[derive(Clone, Copy)]
struct Launch {
    hunter: u32,
    member: Member,
    life:crate::fhr::Life,area:u8,owner_generation:u32,
    owner: u32,
    serial: u16,
    raw: u32,
    hit: Hit,
    generation: u32,
    reaction: Reaction,
    age: f32,
    yaw: u16,
    action: Option<(u16, u16)>,
}

#[derive(Clone,Copy)]
struct MotionLease {
    hunter:u32,member:Member,life:crate::fhr::Life,area:u8,owner:u32,owner_generation:u32,
    reaction:Reaction,age:f32,yaw:u16,action:(u16,u16),
}
impl MotionLease {
    fn live(self)->bool{actual_life(self.member,self.area)==Some(self.life)&&crate::hde_local::owner_generation(self.owner)==Some(self.owner_generation)}
    fn from_launch(l:Launch,a:(u16,u16))->Self{Self{hunter:l.hunter,member:l.member,life:l.life,area:l.area,owner:l.owner,owner_generation:l.owner_generation,reaction:l.reaction,age:l.age,yaw:l.yaw,action:a}}
}
fn actual_life(member:Member,area:u8)->Option<crate::fhr::Life>{
    if !member.current()||!member.role.controlled()||member.generation==0{return None}
    let h=unsafe{member.hunter()}.filter(|h|h.is_quest()&&unsafe{h.is_alive()}&&h.area()==area)?;
    let l=(crate::world_receipt::world_life()?.current)(h.actor_address());
    (l.hunter==member.actor&&l.quest!=0&&l.actor!=0).then_some(l)
}
fn live(launch:&Launch)->bool{
    actual_life(launch.member,launch.area)==Some(launch.life)&&crate::hde_local::owner_generation(launch.owner)==Some(launch.owner_generation)
}
// The table is scoped to an em112 instance. Values are the HDE contact's
// native serial, which stays consistent even when GU expands its HTS geometry.
static HITS: Shared<BTreeMap<u32, BTreeMap<u32, Hit>>> = Shared::new(BTreeMap::new());
// FHR1 registers a passive tracking row; no status driver/dose is attached.
const REACTION_TRACK:u32=u32::from_le_bytes(*b"UBHR");
static READY:Shared<BTreeMap<u32,bool>>=Shared::new(BTreeMap::new());
static PENDING: Shared<BTreeMap<u32,Launch>> = Shared::new(BTreeMap::new());
static ACTIVE: Shared<BTreeMap<u32,MotionLease>> = Shared::new(BTreeMap::new());
struct Settlement {
    hunter: u32,
    serial: u32,
    launch: Option<Launch>,
    hp_before:Option<i16>,
}
// Synchronous provider callbacks can nest. Pair the precise before/after
// event rather than keeping a single outstanding owner or hunter.
static IN_FLIGHT: Shared<Vec<Settlement>> = Shared::new(Vec::new());

pub fn bind_owner(owner: u32) {
    HITS.with(|hits| { hits.insert(owner, BTreeMap::new()); });
    if let Some(provider) = crate::fhr::api() {
        (provider.subscribe)(event);
        let registered = crate::hunter_reaction_data::SOURCE_REACTIONS.iter()
            .enumerate().filter(|(_,v)|Reaction::source(**v).is_some())
            .all(|(row,_)|(provider.register)(owner,row as u32,REACTION_TRACK,1));
        READY.with(|keys|{keys.insert(owner,registered);});
        forge::log::prelude::info!("23605 reaction rows owner={owner:x} registered={registered}");
    }
}

pub fn retire(owner: u32) -> bool {
    let tracked=HITS.with(|hits|hits.remove(&owner).is_some());
    let registered=READY.with(|keys|keys.remove(&owner).is_some());
    IN_FLIGHT.with(|stack| {
        for entry in stack {
            if entry.launch.is_some_and(|launch| launch.owner == owner) {
                entry.launch = None;
            }
        }
    });
    PENDING.with(|slots|slots.retain(|_,launch|launch.owner!=owner));
    ACTIVE.with(|slots|slots.retain(|_,launch|launch.owner!=owner));
    tracked||registered
}

extern "C" fn event(e: &crate::fhr::Event) {
    use crate::fhr::{AFTER, BEFORE, INIT};
    match e.phase {
        INIT => {
            // The sole provider filters native class 1 / source 2 at INIT.
            let Ok(serial) = u16::try_from(e.serial) else { return };
            if e.raw != 0 && e.hde != 0 && e.hts != 0 {
                init_hde(e.raw, e.owner, e.hde, e.hts, serial);
            }
        }
        BEFORE => before(e),
        AFTER => after(e),
        _ => {}
    }
}

fn init_hde(raw: u32, owner: u32, hde: u32, hts:u32, serial: u16) {
    // An engine address can be recycled by another attack/owner.
    HITS.with(|hits|for contacts in hits.values_mut(){contacts.remove(&raw);});
    if !READY.with(|keys|keys.get(&owner)==Some(&true)) {
        return;
    }
    let row: unsafe extern "C" fn(u32, u32) -> u32 =
        unsafe { core::mem::transmute((forge::mem::text_addr() + 0x70ffc) as usize) };
    let reaction = crate::hunter_reaction_data::SOURCE_REACTIONS.iter().enumerate()
        .filter_map(|(idx, &code)| Some((idx, Reaction::source(code)?)))
        .find_map(|(idx, reaction)| (unsafe { row(owner, idx as u32) } == hde).then_some((idx,reaction)));
    HITS.with(|hits| {
        if let Some(contacts) = hits.get_mut(&owner) {
            contacts.remove(&raw);
            if let Some((idx,reaction)) = reaction {
                contacts.insert(raw, Hit { serial,row:idx as u32,hde,hts,reaction });
            }
        }
    });
}

pub fn accepted(ctx: &MonsterContext<'_>, hit: &mut HunterHit<'_>, native_observed:bool) {
    let owner = ctx.actor_address();
    let serial = hit.hit_serial();
    if hit.is_hunter_airborne(){
        forge::log::prelude::info!("23605 R12 air accepted owner={owner:x} serial={serial} reaction={}",hit.reaction());
    }
    let source = HITS.with(|hits| {
        let mut matches=hits.get(&owner)?.iter().filter(|(_,entry)|entry.serial==serial);
        let (&raw,&source)=matches.next()?;
        matches.next().is_none().then_some((raw,source))
    });
    let Some((raw,source)) = source else { return };
    let reaction=source.reaction;
    let hunter = hit.hunter();
    let Some(member)=party::member(hunter.actor_address()).filter(|m|m.generation!=0&&m.role.controlled()&&m.current())else{return;};
    let area=ctx.character().area();let Some(life)=actual_life(member,area)else{return;};let Some(owner_generation)=crate::hde_local::owner_generation(owner)else{return;};
    PENDING.with(|slots|slots.retain(|_,launch|live(launch)));
    ACTIVE.with(|slots|slots.retain(|_,launch|launch.live()));
    let Some(provider)=crate::fhr::api() else{return};
    // Preserve the real native pending-ring identity in the existing provider.
    // Actual result, guard and action are consumed at AFTER, not spawn/overlap.
    if !unsafe{has_pending(hunter.actor_address(),serial)} {return;}
    if !native_observed{(provider.accepted)(owner,hunter.actor_address(),serial.into());}
    // The original guard test remains authoritative, including weapon
    // guard angles, Guard Up, style guards and equipment.
    let guard: unsafe extern "C" fn(u32, u32) -> u32 =
        unsafe { core::mem::transmute((forge::mem::text_addr() + 0x2f2ba0) as usize) };
    if unsafe { guard(hunter.actor_address(), u32::from(hit.incoming_yaw())) } == 1 {
        return;
    }
    match reaction {
        Reaction::Stun => {
            // GU 2F0F04 applies the pending dose through 2F42D0. Preserve
            // native immunity and let GU choose the actual stunned action.
            hit.set_reaction(1);
            hit.set_stun(hit.stun().max(50));
        }
        _ => {
            if hit.reaction() == BLOW_AWAY {
                let launch = Launch {
                    hunter: hunter.actor_address(),member,life,area,owner_generation,owner,serial,raw,hit:source,generation:0,reaction,
                    age: 0., yaw: hit.incoming_yaw().wrapping_add(0x8000), action: None,
                };
                PENDING.with(|slots| {slots.insert(launch.hunter,launch);});
            }
        }
    }
}

unsafe fn read<T: Copy>(hunter: u32, offset: u32) -> T {
    unsafe { ((hunter + offset) as *const T).read() }
}

unsafe fn write<T: Copy>(hunter: u32, offset: u32, value: T) {
    unsafe { ((hunter + offset) as *mut T).write(value) };
}

// GU 170758 writes the accepted native serial into this 20-entry ring,
// then advances the next-slot cursor. Recheck it before touching a reaction.
unsafe fn has_pending(hunter: u32, serial: u16) -> bool {
    let next = unsafe { read::<u8>(hunter, 12776) };
    unsafe { read::<u8>(hunter, 12768) != 0 && next < 20
        && read::<u16>(hunter, 12778 + 2 * u32::from((next + 19) % 20)) == serial }
}

// Confirm that normal GU damage settlement actually selected a compatible
// fall action. Guard counters, deaths or other skill responses keep their path.
fn before(e: &crate::fhr::Event) {
    let hunter = e.hunter;
    let pending = PENDING.with(|slots| slots.remove(&hunter))
        .filter(|launch| live(launch) && u32::from(launch.serial)==e.serial
            && launch.owner==e.owner && launch.raw==e.raw
            && launch.hit.row==e.row && launch.hit.hde==e.hde && launch.hit.hts==e.hts
            && e.generation!=0 && unsafe{has_pending(hunter,launch.serial)})
        .map(|mut launch|{launch.generation=e.generation;launch});
    if pending.is_some() || unsafe { ((hunter + 12768) as *const u8).read() } != 0 {
        ACTIVE.with(|slots|{slots.remove(&hunter);});
    }
    let hp_before=pending.as_ref().map(|_|unsafe{read::<i16>(hunter,5078)});
    IN_FLIGHT.with(|stack| stack.push(Settlement { hunter, serial: e.serial, launch: pending, hp_before }));
}

fn after(e: &crate::fhr::Event) {
    let hunter = e.hunter;
    let pending = IN_FLIGHT.with(|stack| {
        match stack.pop() {
            Some(last) if last.hunter == hunter && last.serial == e.serial => last.launch.zip(last.hp_before),
            _ => { stack.clear(); None }
        }
    });
    if let Some((launch,hp_before)) = pending {
        // Real guard/recoil/skill path is owned by FHR1's original settlement.
        if !live(&launch) || !unsafe{read::<i16>(hunter,5078)<hp_before} || e.flags&crate::fhr::THROWN==0 || e.flags&(crate::fhr::GUARD|crate::fhr::SKILL_WINDOW)!=0 ||
            (e.owner,e.raw,e.row,e.hde,e.hts,e.generation)!=
                (launch.owner,launch.raw,launch.hit.row,launch.hit.hde,launch.hit.hts,launch.generation) {
            return;
        }
        let current = unsafe { action::current(hunter) };
        let alive = unsafe { Hunter::from_raw(hunter).is_some_and(|hunter| hunter.is_alive()) };
        if alive && matches!(current, (64, 4 | 5 | 8 | 25 | 36 | 139))
            && unsafe { action::phase(hunter) } == 0
        {
            forge::log::prelude::info!("23605 R40 controlled hunter reaction receipt owner={:x} raw={:x} row={} serial={} gen={} result={} flags={} action={current:?}",
                e.owner,e.raw,e.row,e.serial,e.generation,e.result,e.flags);
            ACTIVE.with(|slots| {slots.insert(hunter,MotionLease::from_launch(launch,current));});
        }
    }
}

/// The only already mapped class2 source with original reaction3 is
/// expanding wave class98:44 (actual GU HDE72/HTS33, power100). WSB1/FWS1
/// supplies positive settled HP and WSA1 the genuine native action transition.
pub(super) fn world_heavy(r:&crate::world_receipt::WorldReceipt,a:&crate::world_receipt::WorldActionReceipt){
    use crate::world_receipt::WORLD_DAMAGE;
    let t=r.result.ticket;
    if t.class!=2||t.source!=2||t.source_family!=100||t.source_row!=44||t.hts_group!=33||
        r.result.outcome!=WORLD_DAMAGE||r.hp_before<=0||r.hp_after<0||r.hp_after>=r.hp_before||r.native_result==0||a.ticket!=t{return}
    let h=t.life.hunter;
    let Some(member)=party::member(h).filter(|m|actual_life(*m,t.area)==Some(t.life))else{return};
    let Some(owner_generation)=crate::hde_local::owner_generation(t.owner)else{return};
    let current=unsafe{action::current(h)};
    if (a.after.group,a.after.slot)!=current||a.after.phase!=0||unsafe{action::phase(h)}!=0||
       !matches!(current,(64,4|5|8|25|36|139)){return}
    let lease=MotionLease{hunter:h,member,life:t.life,area:t.area,owner:t.owner,owner_generation,
        reaction:Reaction::HeavyRecoil,age:0.,yaw:a.incoming_yaw.wrapping_add(0x8000),action:current};
    if !lease.live(){return}
    ACTIVE.with(|s|{s.insert(h,lease);});
    forge::log::prelude::info!("23605 R51 class2 source44 real HeavyRecoil receipt owner={:x} serial={} life={}:{} action={current:?} hp={}->{}",t.owner,t.serial,t.life.quest,t.life.actor,r.hp_before,r.hp_after);
}

#[forge::hook(offset = 0x2ba82c)]
unsafe fn fall(hunter: u32, mode: u32) -> u32 {
    let launch = ACTIVE.with(|slots| slots.get(&hunter).copied());
    let Some(mut launch) = launch else { return original!(hunter, mode) };
    let current = unsafe { action::current(hunter) };
    if !launch.live() || current != launch.action {
        ACTIVE.with(|slots|{slots.remove(&hunter);});
        return original!(hunter, mode);
    }
    let phase = unsafe { action::phase(hunter) };
    const POSITION: u32 = 64;
    const VELOCITY: u32 = 4112;
    const ACCELERATION: u32 = 4128;
    let Some(tune) = crate::hunter_reaction_data::launch_tune(launch.reaction as u16) else {
        return original!(hunter, mode);
    };
    let hold = 2. * f32::from(tune.hold_ticks);
    let recoil = launch.reaction == Reaction::HeavyRecoil;
    let gravity = tune.gravity * 0.25;
    let facing = unsafe { movement::yaw(hunter) };

    if phase == 1 {
        let previous_age = launch.age;
        let step=unsafe { movement::motion_frames(hunter) };
        if !step.is_finite()||!(0. ..=8.).contains(&step){ACTIVE.with(|slots|{slots.remove(&hunter);});return original!(hunter,mode);}
        launch.age += step;
        if hold > 0. && launch.age <= hold {
            // Vita 818052F6 keeps Y above floor+63 for sixteen ticks.
            unsafe {
                let mut position = read::<[f32; 3]>(hunter, POSITION);
                position[1] = position[1].max(read::<f32>(hunter, 4336) + 63.);
                write(hunter, POSITION, position);
                write(hunter, VELOCITY, [0f32; 3]);
                write(hunter, ACCELERATION, [0f32; 3]);
            }
        } else {
            unsafe {
                if hold > 0. && previous_age <= hold {
                    write(hunter, VELOCITY, [0f32, gravity, 0.]);
                }
                write(hunter, ACCELERATION, [0f32, gravity, 0.]);
            };
        }
    }
    let result = original!(hunter, mode);
    if !launch.live()||unsafe{action::current(hunter)}!=current {ACTIVE.with(|slots|{slots.remove(&hunter);});return result;}
    if phase == 0 && unsafe { action::phase(hunter) } == 1 {
        // Vita 8183E844 updates speed before position. GU 539F4C applies
        // the continuous term. Align positions at every full Vita tick.
        let (sin, cos) = mhgu_sdk::geometry::Angle::from_units(launch.yaw).sin_cos();
        let speed = 0.5 * tune.forward;
        let vertical = if hold > 0. { 0. } else { 0.5 * (tune.vertical + 0.5 * tune.gravity) };
        let velocity = [speed * sin, vertical, speed * cos];
        unsafe {
            write(hunter, VELOCITY, velocity);
            write(hunter, ACCELERATION, [0f32, if hold > 0. { 0. } else { gravity }, 0.]);
        }
        if !recoil {
            unsafe { movement::set_facing(hunter, launch.yaw) };
        }
    }
    if phase == 2 && unsafe { action::phase(hunter) } != 2 && tune.turn_before_recovery {
        unsafe { movement::set_facing(hunter, facing.wrapping_add(0x8000)) };
    }
    ACTIVE.with(|slots| {
        if unsafe { action::current(hunter) } == current {
            slots.insert(hunter,launch);
        } else {
            slots.remove(&hunter);
        }
    });
    result
}

pub fn install() {
    let base = forge::mem::text_addr();
    forge::install_hook!(base, fall);
}
