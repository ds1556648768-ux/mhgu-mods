use crate::{Target, ground_fire::Mode, motion_speed, particle::{Effect,SourceVisual}, port, projectile_callbacks::{self, Shell}, routes, with_state};
use mhfz_sdk::monster::target::Targeting;
use mhgu_sdk::{
    geometry::{Angle, Bearing},
    monster::{context::MonsterContext, world::{WorldAttack, WorldCapsuleSweep, WorldShellAttack}},
    particle::{Anchor, transform_offset},
};

#[derive(Clone,Copy)]
struct Fan {high:bool,odd:bool}
impl Fan {
    fn from_source(phase:u8,frame:u16)->Option<Self> {
        // 819BAD92-BDC: one bit from phase+0x56>=4, another from
        // zero-based source row ordinal parity. Generated frames 90..104 step2.
        if !(90..=104).contains(&frame)||(frame-90)%2!=0{return None;}
        Some(Self{high:phase>=5,odd:((frame-90)/2)&1!=0})
    }
    fn land_audio(self,ctx:&MonsterContext<'_>,pos:[f32;3]) {
        if !self.odd||!crate::terrain::active(ctx){return;}
        let allowed=with_state(ctx,|s|s.fan_audio.admit());
        if !allowed{return;}
        let cue=if self.high{67}else{66};
        // 81E7731E / 81E78DF2 pass sb: actual current shell XYZ before
        // floor projection, and 819A9184 private +0x6e is written to 4.
        crate::BASE.play_monster_at(ctx,cue,pos);
        forge::log::prelude::info!("23605 R39 fan-floor odd cue={cue} point={pos:?}");
    }
}
#[derive(Default)]
pub(super) struct FanAudio {last:Option<u32>,left:u8,valid:bool}
impl FanAudio {
    fn update(&mut self) {
        self.valid=false;
        let Some((id,_))=mhfz_sdk::effects::camera_relative::source_clock() else{return;};
        // 819B7DBA-7DC6 decreases the actor's shared source word once per
        // logical monster update. Both GU frames of one update consume once.
        if self.last!=Some(id){self.last=Some(id);self.left=self.left.saturating_sub(1);}
        self.valid=true;
    }
    fn admit(&mut self)->bool {
        if !self.valid||self.left!=0{return false;}
        self.left=4;
        true
    }
}

const fn shell_eight(frame: u16, pitch: u16, yaw: i16) -> Shell {
    Shell {
        frame,
        joint: port::JOINT_34 as u16,
        row: port::ATTACK_SHELL_8.0,
        pitch,
        yaw,
        speed: 120.,
        acceleration: 0.,
        lifetime: port::ATTACK_SHELL_8.1,
        effect: port::FX_132_2,
    }
}

const COMBO: &[Shell] = &[
    shell_eight(172, 0x38e4, 0),
    shell_eight(218, 0x238e, 0x1555),
    shell_eight(252, 0x238e, 0x1555),
    shell_eight(288, 0x238e, 0x1555),
    shell_eight(320, 0x238e, 0x1555),
];
const QUAKES: &[Shell] = &[
    shell_eight(172, 0x38e4, 0),
    shell_eight(218, 0x11c7, 0x1555),
    shell_eight(252, 0x11c7, 0x1555),
    shell_eight(288, 0x11c7, 0x1555),
    shell_eight(320, 0x11c7, 0x1555),
];
const HOP: &[Shell] = &[shell_eight(90, 0x2666, 0)];
const UPRIGHT_HOP: &[Shell] = &[shell_eight(90, 0x38e4, 0)];

const CLOSE_FLAME: &[Shell] = &[
    Shell { frame: 116, joint: port::JOINT_34 as u16, row: port::ATTACK_SHELL_10.0,
        pitch: 0, yaw: 0, speed: 120., acceleration: 0., lifetime: port::ATTACK_SHELL_10.1, effect: port::FX_135_0 },

];
// FZ joint126 capsule 82C7BE80 radius 15, scaled by shell+236 = 12.5
// (81E7AEF0, 81141B78..84, 8183B0B2). World endpoints are live.
const ROW106_RADIUS: f32 = 15. * 12.5;
const SWEEP_FLAME: &[Shell] = &[
    Shell { frame: 134, joint: port::JOINT_34 as u16, row: port::ATTACK_SHELL_106.0,
        pitch: 0, yaw: 0, speed: 0., acceleration: 0., lifetime: 99, effect: port::FX_135_0 },
];

fn events(ctx: &MonsterContext<'_>, clip: u16) -> &'static [Shell] {
    let (phase, source) = with_state(ctx, |state| (state.phase, state.source));
    let (group, slot) = source.map_or((0, 0), |source| (source.group, source.slot));
    match clip {
        52 if source.is_some_and(|source| routes::action_shell52(phase, group, slot, source.bearing)) => {
            if phase >= 6 { UPRIGHT_HOP } else { HOP }
        }
        100 if group == 3 && slot == 54 || phase == 8 => {
            if group == 3 && slot == 79 { QUAKES } else { COMBO }
        }
        116 if phase >= 6 => &[], // 819B8382/838C/8396: placed 147/149, no flight shell.
        109 | 110 => CLOSE_FLAME,
        180 => SWEEP_FLAME,
        _ => projectile_callbacks::shells(clip, phase, group, slot),
    }
}

pub fn first_event(ctx: &MonsterContext<'_>, clip: u16, start: u32) -> usize {
    let sky = projectile_callbacks::sky_shells(clip);
    let rows=events(ctx,clip);
    if !rows.is_empty() || !sky.is_empty() {
        let action=with_state(ctx,|s|s.source.map(|a|(a.group,a.slot)));
        forge::log::prelude::info!("23605 R12 schedule {action:?} clip={clip} start={start} shots={} sky={}",rows.len(),sky.len());
    }
    if !sky.is_empty() {
        sky.partition_point(|event| u32::from(event.frame) < start)
    } else {
        events(ctx, clip).partition_point(|event| u32::from(event.frame) < start)
    }
}

pub fn first_ground_event(clip: u16, start: u32) -> usize {
    projectile_callbacks::ground_shells(clip)
        .partition_point(|event| u32::from(event.frame) < start)
}

#[derive(Clone, Copy)]
pub(crate) struct SweepContact {
    pub id: u32,
    pub delay: f32,
    power: u16,
    amount: u16,
    status: u32,
    source_hde:u16,
    hts_group:u16,
    receiver:Option<crate::fhr::Life>,controller:Option<u8>,owned:bool,
}

impl SweepContact {
    pub fn spawn(ctx: &MonsterContext<'_>, source_row: u16,key:Option<crate::world_ledger::SourceKey>) -> Option<Self> {
        if key.is_some_and(|key|((key.0[2]>>8)&255)!=u32::from(ctx.network_controller().unwrap_or(255)))||key.is_none()&&crate::hde_local::multiplayer(){return None}
        let receiver=if ctx.locally_owned(){None}else{Some(crate::hde_local::eligible_origin(ctx,key?)?)};
        let controller=ctx.network_controller();
        let actor = ctx.actor_address();
        let index = u32::from(source_row);
        let base = forge::mem::text_addr();
        let lookup_hde: unsafe extern "C" fn(u32, u32) -> u32 =
            unsafe { core::mem::transmute((base + 0x70ffc) as usize) };
        let lookup_hts: unsafe extern "C" fn(u32, u32) -> u32 =
            unsafe { core::mem::transmute((base + 0x7105c) as usize) };
        let (hde, hts) = unsafe { (lookup_hde(actor, index), lookup_hts(actor, index)) };
        if hde == 0 || hts == 0 {
            return None;
        }
        let hde = unsafe { &*(hde as *const [u8; 32]) };
        // GU 168BE8 and 168E98 share the offsets of these attack fields.
        let mut row = [0; 56];
        row[..30].copy_from_slice(&hde[..30]);
        row[30..32].fill(255);
        row[32] = hde[30];
        row[40..44].copy_from_slice(&1f32.to_le_bytes());
        row[44] = hde[31];
        let id = unsafe { ctx.spawn_world_shell_attack(&WorldShellAttack {
            row, hts, group: hde[25], targets: 23, monster_reaction: 255,
        }) }?;
        if !crate::world_receipt::observe_shell(ctx,id,source_row,u16::from(hde[25])){cancel_world_contact(ctx,id);return None}
        Some(Self {
            id,source_hde:source_row,hts_group:u16::from(hde[25]),receiver,controller,owned:ctx.locally_owned(),
            delay: f32::from(u16::from_le_bytes([hde[0], hde[1]])),
            power: u16::from_le_bytes([hde[4], hde[5]]),
            amount: u16::from(hde[24]),
            status: u32::from_le_bytes([hde[16], hde[17], hde[18], hde[19]]),
        })
    }

    pub fn submit(self, ctx: &MonsterContext<'_>, previous: [f32; 3], current: [f32; 3], radius: f32) -> bool {
        if ctx.network_controller()!=self.controller||ctx.locally_owned()!=self.owned||self.receiver.is_some_and(|l|crate::hde_local::life(ctx)!=Some(l))||!crate::world_receipt::observe_shell(ctx,self.id,self.source_hde,self.hts_group){return false}
        // GU 169548 returns 1 for monster-owned type-2 shells.
        let power = (f32::from(self.power) * ctx.attack_rate()).clamp(0., i16::MAX as f32) as u16;
        ctx.sweep_world_attack(self.id, &WorldCapsuleSweep {
            previous, current, radius, duration: 1., power, amount: self.amount, status_flags: self.status,
        })
    }
}

#[derive(Clone, Copy)]
struct Impact {
    row: u16,
    fx: usize,
    pitch: u16,
    scale: f32,
    extra_fx: Option<usize>,
}

#[derive(Clone, Copy)]
enum Path {
    Linear,
    Mouth { clip: u16, joint: u16, offset: [f32; 3], long: bool, source_ticks: u32 },
    Sweep { joint: u16 },
}

pub struct Projectile {
    network_id:Option<crate::world_objects::Identity>,
    source_key:Option<crate::world_ledger::SourceKey>,
    network_row:u16,
    visual_position:[f32;3],
    impact: Option<Impact>,
    fan: Option<Fan>,
    path: Path,
    mouth: Option<SweepContact>,
    floor_pending: Option<[f32;3]>,
    impact_mode: Mode,
    fireball: bool,
    visual_only: bool,
    near: Option<SweepContact>,
    near_visual: Option<SourceVisual>,
    visual_age: f32,
    effect_route: usize,
    beam: Option<SourceVisual>,
    beam_clock_started:bool,
    beam_last_status:Option<(u32,u32,u32)>,
    ground_fx_played: bool,
    sweep_impact_fx_played: bool,
    sweep_contact_attempted: bool,
    previous:[f32;3],
    speed: f32,
    acceleration: f32,
    lifetime: u32,
    contact: u32,
    origin: [f32; 3],
    direction: [f32; 3],
    angles: [u16; 3],
    age: f32,
    effect: Option<Effect>,
}

// Original row106 (81E7B030..81E7B154): probe above the terminal point,
 // then back-project along the authored pitched/yawed ray onto the chosen floor.
fn row106_fx_point(terminal:[f32;3], floor:f32, pitch:u16, yaw:u16)->Option<[f32;3]> {
    if !floor.is_finite() || floor < terminal[1] { return None; }
    let (sp,cp)=Angle::from_units(pitch).sin_cos();
    let (sy,cy)=Angle::from_units(yaw).sin_cos();
    let distance=if sp==0. { 0. } else {(terminal[1]-floor)/sp};
    let point=[terminal[0]+sy*cp*distance,floor,terminal[2]+cy*cp*distance];
    point.iter().all(|v| v.is_finite()).then_some(point)
}

impl Projectile {
    fn position(&self) -> [f32; 3] {
        let ticks = self.age * 0.5;
        let distance = if matches!(self.path, Path::Sweep { .. }) {
            // 81E7AE96 waits for the authored delay before stepping by two.
            let t = ((self.age - 4.).max(0.) * 0.5) as u32 * 2;
            if t < 8 { 80. * t as f32 } else { 480. + (t - 6) as f32 * 400. }
        } else {
            ticks * (self.speed + 0.5 * self.acceleration * (ticks - 1.).max(0.))
        };
        core::array::from_fn(|i| self.origin[i] + self.direction[i] * distance)
    }

    fn launch(ctx: &mut MonsterContext<'_>, clip: u16, shell: &'static Shell, elapsed: f32,key:Option<crate::world_ledger::SourceKey>) -> Option<Self> {
        let mut origin = ctx.character().joint_position(shell.joint)?;
        let mut pitch = shell.pitch;
        let path = match clip {
            109 | 110 => {
                let long = shell.speed > 0.;
                let offset = if long { [0., -80., 80.] } else { [0., -90., 90.] };
                let matrix = ctx.character().joint_transform(shell.joint)?;
                origin = transform_offset(&matrix, offset);
                let phase = with_state(ctx, |state| state.phase);
                let source_rate = motion_speed(ctx, phase, clip);
                // 819BB906 / 819BB878 pass the integer 36/67 divided by
                // the launch actor's B20 rate to both row 10 and row 19.
                let source_ticks = ((if clip == 109 { 36. } else { 67. }) / source_rate) as u32;
                Path::Mouth { clip, joint: shell.joint, offset, long, source_ticks }
            }
            180 => {
                let live = Target::motion_target(ctx);
                let target = live.or_else(|| crate::ai::cached_target(ctx))
                    .or_else(||ctx.airborne_hunters().into_iter().flatten().next())
                    .or_else(||ctx.primary_target_position())?;
                let xz = Bearing::between_xz((origin[0], origin[2]), (target[0], target[2]));
                let correction = if live.is_some() { 450. * ctx.character().scale()[1] } else { 0. };
                let height = origin[1] - target[1] - correction;
                pitch = Bearing::between_xz((0., 0.), (height, xz.distance)).yaw.units().clamp(0x0aab, 0x1c72);
                Path::Sweep { joint: shell.joint }
            }
            152 | 153 => {
                // Legacy class66 row11 normalises both fan phases from the
                // actor's cached floor (source +0x708), not a new terrain ray.
                let ground = ctx.ground_height();
                if !ground.is_finite() { return None; }
                origin[1] = ground + 400.;
                Path::Linear
            }
            _ => Path::Linear,
        };
        let profile = Shell {
            frame: shell.frame, joint: shell.joint, row: shell.row, pitch, yaw: shell.yaw,
            speed: shell.speed, acceleration: shell.acceleration,
            lifetime: shell.lifetime,
            effect: shell.effect,
        };
        let visual_only=clip==116 && with_state(ctx,|s|s.phase>=6);
        let mut shot = Self::spawn(ctx, origin, &profile, elapsed, path, None,visual_only,key)?;
        if shot.fireball { forge::log::prelude::info!("23605 R12 fire source clip={clip} frame={} visual_only={visual_only} core={}",shell.frame,shot.effect.is_some()); }
        // Match the original constructor mode, not the apparent pitch.
        let phase=with_state(ctx,|s|s.phase);
        // Original constructor flag bit0 selects the floor child and particles.
        // Latch per shell at launch; a later stage change cannot recolor it.
        if matches!(clip,152|153) {
            shot.fan=Fan::from_source(phase,shell.frame);
        }
        shot.impact_mode=match (clip,phase) {
            (139,_)=>Mode::Radial,
            (52,6..=8)=>Mode::Steep,
            _=>Mode::Normal,
        };
        Some(shot)
    }

    fn spawn(ctx: &mut MonsterContext<'_>, origin: [f32; 3], shell: &Shell, elapsed: f32, path: Path, impact: Option<Impact>, visual_only:bool,key:Option<crate::world_ledger::SourceKey>) -> Option<Self> {
        crate::hde_local::remember_origin(ctx,key);
        let yaw = ctx.yaw().wrapping_add_signed(shell.yaw);
        let (sin_pitch, cos_pitch) = Angle::from_units(shell.pitch).sin_cos();
        let (sin_yaw, cos_yaw) = Angle::from_units(yaw).sin_cos();
        let mut shot = Self {
            network_id:None,
            source_key:key,
            network_row:shell.row,
            visual_position:origin,
            impact,
            fan: None,
            path,
            mouth: None,
            floor_pending: None,
            impact_mode: Mode::Normal,
            visual_age: 0.,
            effect_route: shell.effect,
            visual_only: false,
            near: None,
            near_visual: None,
            fireball: shell.row == port::ATTACK_SHELL_8.0 && shell.effect == port::FX_132_2,
            beam: None,
            beam_clock_started:false,
            beam_last_status:None,
            ground_fx_played: false,
            sweep_impact_fx_played: false,
            sweep_contact_attempted: false,
            previous:origin,
            speed: shell.speed,
            acceleration: shell.acceleration,
            lifetime: shell.lifetime,
            contact: 0,
            origin,
            direction: [sin_yaw * cos_pitch, -sin_pitch, cos_yaw * cos_pitch],
            angles: [shell.pitch, yaw, 0],
            age: elapsed,
            effect: None,
        };
        shot.visual_only=visual_only;
        if matches!(path,Path::Mouth{..}|Path::Sweep{..}){
            shot.beam=Some(SourceVisual::new(port::FX_133_0,elapsed));
        }
        if let Path::Mouth { .. } = path {
            shot.near_visual=Some(SourceVisual::new(port::FX_133_4,elapsed));
            shot.mouth = SweepContact::spawn(ctx, shell.row,key);
            shot.contact = shot.mouth.map_or(0, |mouth| mouth.id);
            shot.near=SweepContact::spawn(ctx,port::ATTACK_SHELL_19.0,key);
            return Some(shot);
        }
        let position = shot.position();
        shot.visual_position=position;
        // Native HDS for the moving sphere. No concurrent HDE when it is accepted.
        if shot.fireball && !visual_only {
            if let Some(hit)=SweepContact::spawn(ctx,shell.row,key) {
                if hit.submit(ctx,origin,position,120.) {
                    shot.contact=hit.id;
                    shot.mouth=Some(hit);
                    shot.previous=origin;
                } else { cancel_world_contact(ctx,hit.id); }
            }
        }
        if shot.contact==0 && !visual_only && !matches!(path,Path::Sweep{..}) {
        shot.contact = crate::world_ledger::spawn(ctx,&WorldAttack {
            row: shell.row,
            yaw,
            position,
            scale: 1.,
            delay: 0.,
            elapsed,
            damage_flags: 0,
        }, shell.pitch,key).unwrap_or(0);
        }
        if shot.fireball {forge::log::prelude::info!("23605 R12 fire launch origin={origin:?} dir={:?} age={elapsed} handle={} capsule={}",shot.direction,shot.contact,shot.mouth.is_some());}
        if matches!(path,Path::Linear) {
            shot.effect = Effect::new(shell.effect, shot.anchor(position,shot.angles));
            if shot.fireball && crate::battle_visible(ctx) {
                // Source class66 row8 init 81E81836 emits 132:7 once at
                // the birth point with constructor pitch/yaw and unit scale.
                // It is not a child of the travelling 132:2 emitter.
                unsafe {
                    crate::particle::burst(port::FX_132_7, Anchor::RotatedWorld(origin, shot.angles));
                }
            }
        }
        if matches!(shot.path,Path::Linear) && (shot.contact!=0 || shot.effect.as_ref().is_some_and(Effect::live)){
            shot.network_id=crate::world_objects::born(ctx);
        }
        Some(shot)
    }

    pub fn network_record(&self,ctx:&MonsterContext,controller:u8)->Option<crate::world_objects::Record>{
        let id=self.network_id.filter(|i|i.controller==controller)?;
        if !matches!(self.path,Path::Linear)||self.contact==0&&!self.effect.as_ref().is_some_and(Effect::live){return None;}
        let receipt=self.source_key.and_then(|key|crate::hde_local::host_sample(ctx,key,self.network_row,self.contact));
        let native_serial=receipt.map(|(s,_,_)|(s,self.source_key.and_then(|k|crate::world_ledger::native_contact(ctx.actor_address(),k,self.network_row)).filter(|(n,_)|*n==s).map_or(0,|(_,g)|g)));
        Some(crate::world_objects::Record{identity:id,ground:false,route:self.effect_route,row:self.network_row,source:self.source_key,native_serial,
            origin:self.origin,position:receipt.map_or(self.visual_position,|(_,p,_)|p),native_left:receipt.map_or(0.,|(_,_,l)|l),angles:self.angles,
            left:2.*self.lifetime as f32-self.age,aux:self.age,pulse:0})
    }

    fn anchor(&self,position:[f32;3],angles:[u16;3])->Anchor{
        // Row8's attached 132:2 uses the authored effect scale. Pitch
        // changes orientation, not a separately invented size multiplier.
        Anchor::RotatedWorld(position,angles)
    }
    // Only visuals along the live segment. The original contact remains the sole hit source.
    fn draw_beam(&mut self, base: [f32;3], tip: [f32;3], angles: [u16;3], body_scale: f32, scale: f32, frames: f32) -> bool {
        // Original 133:0 stays on the muzzle under its own particle clock.
        // The row10 ground probe changes the contact endpoint, not the
        // constructor pitch or the visual's nominal length. No respawn on
        // terrain or current sweep length; the EFL owns its growth envelope.
        let at=Anchor::ScaledWorld{position:base,angles,scale:body_scale};
        let child=Anchor::ScaledWorld{position:tip,angles,scale:scale.min(1.5)};
        let Some(beam)=&mut self.beam else{return false};
        beam.tick(self.age,Some(at),Some(child));beam.status().1!=0
    }

    fn consume_missing_pose(&mut self){
        if let Some(beam)=&mut self.beam{beam.tick(self.age,None,None);}
        if let Some(near)=&mut self.near_visual{near.tick(self.age,None,None);}
    }

    fn submit_mouth(&mut self, ctx: &MonsterContext<'_>, frames: f32) -> Option<()> {
        let Path::Mouth { clip, joint, offset, long, source_ticks } = self.path else { return None };
        let delay = self.mouth.map_or(0., |mouth| mouth.delay);
        let pose = ctx.character().joint_transform(joint)?;
        let base = transform_offset(&pose, offset);
        let yaw = Bearing::between_xz((0., 0.), (pose[8], pose[10])).yaw;
        let (sin, cos) = yaw.sin_cos();
        let phase = with_state(ctx, |state| state.phase);
        let pitch = if clip == 110 { 0x016c } else { 0 };
        let (sy, cy) = Angle::from_units(pitch).sin_cos();
        let source_age = (self.age * 0.5) as u32;
        let tail = ((source_ticks.saturating_sub(source_age)) as f32 / 8.).min(1.);
        let scale = match phase {
            1..=3 => 1.,
            4 => 2.,
            _ => 3.,
        };
        let (length, radius) = if long {
            let length = if phase <= 3 { 2000. } else if phase == 4 { 4000. } else { 5000. };
            let blend = ((source_age as f32 - 6.) / 8.).clamp(0., 1.);
            (length, 90. * (0.1 + (scale - 0.1) * blend) * tail)
        } else {
            (scale, 140. * scale)
        };
        let mut tip = [base[0] + length * sin * cy, base[1] - length * sy, base[2] + length * cos * cy];
        if long
            && let Some(floor) = ctx.character().floor_at(tip)
        {
            tip[1] = tip[1].max(floor);
        }

        // 81E73C64 leaves row10 constructor pitch unchanged in mode 0.
        // Keep the visual aimed along that ray; collision clamping is separate.
        // Core meshes are 300 units, with a nominal authored Z scale of 10.
        self.draw_beam(base,tip,[pitch,yaw.units(),0],length / 3000.,scale,frames);
        let local=transform_offset(&pose,[0.,-90.,90.]);
        let near_angles=[pitch,yaw.units(),0];
        if let Some(effect)=&mut self.near_visual{
            let at=Anchor::ScaledWorld{position:local,angles:near_angles,scale};
            effect.tick(self.age,Some(at),Some(at));
        }
        if !self.beam_clock_started {
            self.beam_clock_started=true;
            forge::log::prelude::info!("23605 R12 beam tick main={} near={:?} base={base:?} tip={tip:?}",self.contact,self.near.map(|n|n.id));
        }
        if let Some(mouth)=self.mouth && self.age>=delay && radius > 0. && !mouth.submit(ctx,base,tip,radius) {
            cancel_world_contact(ctx,mouth.id);
            self.mouth=None;
            self.contact=0;
            forge::log::prelude::info!("23605 R12 beam contact rejected {}",mouth.id);
        }
        if let Some(near)=self.near && self.age>=near.delay && tail > 0. {
            if !near.submit(ctx,local,[local[0]+scale*sin*cy,local[1]-scale*sy,local[2]+scale*cos*cy],140.*scale*tail) {
                cancel_world_contact(ctx,near.id);
                self.near=None;
                forge::log::prelude::info!("23605 R12 near refused id={}",near.id);
            }
        }
        Some(())
    }

    fn trace_beam_status(&mut self,ctx:&MonsterContext<'_>,clip:u16,sample:f32,active:bool) {
        let status=self.beam.as_ref().map(SourceVisual::status).unwrap_or((0,0,0));
        if !active || self.beam_last_status!=Some(status) {
            let action=with_state(ctx,|s|s.source.map(|a|(a.group,a.slot)));
            forge::log::prelude::info!("23605 R32 beam window action={action:?} clip={clip} sample={sample:.2} age={:.2} active={active} owner={} live={:02x} pending={:02x} main_contact={}",self.age,status.0,status.1,status.2,self.contact);
            self.beam_last_status=Some(status);
        }
    }

    fn cancel(&self, ctx: &MonsterContext<'_>) {
        if let Some(n)=self.near {cancel_world_contact(ctx,n.id);}
        if self.contact != 0 {
            cancel_world_contact(ctx,self.contact);
        }
    }

    fn update_emitter(&mut self, position: [f32; 3], angles: [u16; 3], frames: f32) {
        self.visual_position=position;
        self.visual_age += frames;
        if let Some(effect) = &mut self.effect {
            effect.follow(position, angles, frames);
        }
        let replace = self.effect.as_ref().is_none_or(|effect| !effect.live())
            || self.effect_route==port::FX_132_2 && self.visual_age >= port::CHILD_132_2.life as f32;
        if replace && (self.visual_age >= 2. || self.effect_route==port::FX_132_2) && let Some(effect) =
            Effect::new(self.effect_route, self.anchor(position,angles)) {
            self.effect = Some(effect);
            self.visual_age = 0.;
        }
    }

    fn update(&mut self, ctx: &mut MonsterContext<'_>, clip: Option<u16>, sample: f32, frames: f32) -> bool {
        self.age += frames;
        if let Path::Mouth { clip: parent, source_ticks, .. } = self.path {
            // Native class66 advances integer age at 30 Hz against
            // the constructor byte. Do not use an unrelated sound cue.
            let age = (self.age * 0.5) as u32;
            let active = clip == Some(parent) && sample.is_finite()
                && age <= source_ticks && !ctx.character().motion_ended();
            if active {
                // A missing pose skips submissions for this tick; it does not end the action.
                if self.submit_mouth(ctx,frames).is_none(){self.consume_missing_pose();}
            }
            if !active && matches!(self.path,Path::Mouth{long:true,..}) {
                forge::log::prelude::info!("23605 R12 beam stop parent={parent} clip={clip:?} sample={sample} age={} source_ticks={source_ticks}",self.age);
            }
            self.trace_beam_status(ctx,parent,sample,active);
            if !active {
                self.cancel(ctx);
            }
            return active;
        }
        let joint_position = match self.path {
            Path::Linear => Some(self.origin),
            Path::Sweep { joint } if clip == Some(180) && (134. ..162.).contains(&sample) => {
                ctx.character().joint_position(joint)
            }
            _ => None,
        };
        let Some(origin) = joint_position else {
            if matches!(self.path,Path::Sweep{..})&&clip==Some(180)&&(134. ..162.).contains(&sample){
                // The real authored row106 window is still alive; a missing
                // joint pose skips this tick, not the remaining source owner.
                self.consume_missing_pose();
                return true
            }
            if matches!(self.path,Path::Sweep{..}) {
                forge::log::prelude::info!("23605 R12 sweep end clip={clip:?} sample={sample} age={}",self.age);
                self.trace_beam_status(ctx,180,sample,false);
            }
            self.cancel(ctx);
            return false;
        };
        self.origin = origin;
        let mut position = self.position();
        if matches!(self.path,Path::Sweep{..}) {
            // Keep the barrel attached to the moving muzzle. Do not restart the
            // renderer at each change of travel distance, or run below the tower.
            let (sin,cos)=Angle::from_units(self.angles[0]).sin_cos();
            let yaw=ctx.yaw();
            let (sy,cy)=Angle::from_units(yaw).sin_cos();
            self.angles[1]=yaw;
            self.direction=[sy*cos,-sin,cy*cos];
            position=self.position();
        }
        // Mi-Ru and Shah Dalamadur: 255 means the completed scan hit nobody.
        let scan=if matches!(self.path, Path::Linear) && self.contact!=0 {
            ctx.world_attack_contact(self.contact)
        } else { None };
        if self.impact_mode == Mode::Radial && self.floor_pending.is_some() {
            // Raw last-result byte for manual correlation; not a new receipt and
            // not a hit-vs-guard classification.
            forge::log::prelude::info!(
                "23605 R31 M139 floor_read id={} last_scan={scan:?} path=source_floor anchor={:?}",
                self.contact,self.floor_pending
            );
        }
        // FZ class66 row8 mode1 continues its movement/floor pass even
        // from its contact state 3. The GU last-scan byte is not a stop
        // result (nor a real disposition) for that source controller.
        if self.impact_mode != Mode::Radial && scan.is_some_and(|id| id != 255) {
            if self.fireball {
                forge::log::prelude::info!("23605 R12 row8 actor contact scan={scan:?} age={}",self.age);
            }
            self.cancel(ctx);
            return false;
        }
        if let Some(point)=self.floor_pending.take(){
            // Only the independently detected floor can schedule the
            // radial children. This runs after the last submit opportunity,
            // without turning an unavailable or stale scan into a decision.
            self.cancel(ctx);
            if !self.visual_only { crate::ground_fire::ignite(ctx,point,self.angles[1],self.impact_mode,self.source_key); }
            return false;
        }
        let expired = self.age >= 2. * self.lifetime as f32;
        // Resolve the movement segment before retiring this tick's world handle.
        let sweep=matches!(self.path,Path::Sweep{..});
        let mut landing=None;
        let mut row8_floor=None;
        if !self.ground_fx_played && self.fireball {
            // Source 81E764FE..6552 uses the updated projectile coordinates
            // and sets only Y to floor. A deep step (>160) instead uses the
            // unprojected pose minus four source-tick velocities (81E766B6).
            if let Some(floor)=crate::flight::surface(ctx,position) && position[1]<=floor {
                let v=self.speed+self.acceleration*(self.age*0.5-1.).max(0.);
                let anchor=if floor-position[1]>160. {
                    core::array::from_fn(|i| position[i]-4.*v*self.direction[i])
                }else{[position[0],floor,position[2]]};
                if anchor.iter().all(|v|v.is_finite()) {
                    row8_floor=Some(anchor);
                    let prev=self.previous;
                    let dy=prev[1]-position[1];
                    let t=if dy>0.001 {((prev[1]-floor)/dy).clamp(0.,1.)}else{0.};
                    // Clip the submitted contact segment to the floor. The
                    // source child anchor above is not a collision endpoint.
                    landing=Some(core::array::from_fn(|i|prev[i]+(position[i]-prev[i])*t));
                }
            }
        } else if !self.ground_fx_played {
            let prev=if sweep {origin} else {self.previous};
            // Cross the floor with the flight path, not the actor damage radius.
            if let Some(floor)=crate::flight::surface(ctx,position)
                && position[1]<=floor && prev[1]>=floor && position[1]<prev[1] {
                let dy=prev[1]-position[1];
                let t=if dy>0.001 {((prev[1]-floor)/dy).clamp(0.,1.)} else {1.};
                let x=prev[0]+(position[0]-prev[0])*t;
                let z=prev[2]+(position[2]-prev[2])*t;
                if let Some(h)=crate::flight::surface(ctx,[x,floor,z]) {
                    landing=Some([x,h,z]);
                }
            }
        }
        if self.fireball && self.age-frames<1. {
            forge::log::prelude::info!("23605 R12 first step scan={scan:?} pos={position:?} landing={landing:?}");
        }
        if self.fireball && (!expired || landing.is_some()) {
            let end=landing.unwrap_or(position);
            let accepted=if self.visual_only {true} else if let Some(hit)=self.mouth {
                hit.submit(ctx,self.previous,end,120.)
            } else {
                self.contact!=0 && ctx.sustain_world_attack_swept(self.contact,end)
            };
            if !accepted {
                if self.mouth.is_none() && self.contact!=0 {
                    ctx.sustain_world_attack(self.contact,end);
                }
                forge::log::prelude::info!("23605 R12 flight sweep refused id={} fallback={}",self.contact,self.mouth.is_none() && self.contact!=0);
            }
            if self.impact_mode == Mode::Radial && let Some(point) = landing {
                forge::log::prelude::info!(
                    "23605 R31 M139 floor_submit id={} queued={accepted} hds={} prior={:?} end={point:?}",
                    self.contact, self.mouth.is_some(), self.previous
                );
            }
            self.previous=end;
            self.update_emitter(end,self.angles,frames);
            self.floor_pending=row8_floor;
            return true;
        }
        self.previous=position;
        if landing.is_some() { self.ground_fx_played=true; }
        // FX133:9 uses its own source gate. Keep the existing hull/renderer
        // clipping above untouched; neither its synthetic fallback nor a second
        // floor probe at the corrected XZ owns this visual event.
        if sweep && self.age>=4. && !self.sweep_impact_fx_played {
            let [x,y,z]=position;
            if let Some(floor)=ctx.character().floor_at([x,y+5000.,z])
                && let Some(point)=row106_fx_point(position,floor,self.angles[0],self.angles[1])
            {
                self.sweep_impact_fx_played=true;
                unsafe { crate::particle::burst(port::FX_133_9,Anchor::World(point,self.angles[1])) };
                forge::log::prelude::info!("23605 R16 row106 terrain FX terminal={position:?} floor={floor} point={point:?}");
            }
        }
        if matches!(self.path,Path::Linear) && let Some(fan)=self.fan
            && let Some(floor)=crate::flight::surface(ctx,position) && position[1]<=floor
        {
            // Source 81E76546 copies current XYZ, sets Y to actual floor; row11
            // branch 81E7725E skips floor child on penetration>160 only for
            // source species100 with quest form13. Six raw 23605 task records
            // independently prove this identity; the native 23605 port is form13.
            // Do not generalize this skip to unverified quest registrations.
            let high=fan.high;
            let anchor=[position[0],floor,position[2]];
            let penetration=floor-position[1];
            if !expired && penetration<=160. && !self.visual_only {
                let row=if high {port::ATTACK_CLASS1_ROW160.0} else {port::ATTACK_CLASS1_ROW159.0};
                let id=crate::hde_events::spawn(ctx,&WorldAttack {
                    row,yaw:self.angles[1],position:anchor,scale:1.,
                    delay:0.,elapsed:0.,damage_flags:0,
                },self.source_key,0x10000|u32::from(row));
                if let Some(id)=id {
                    if high {
                        // 81DBFD56: row160 continues across motion changes.
                        // Native finite HDE expires at 248; retain identity for area/death cleanup.
                        with_state(ctx,|state| state.fan_ground.push((id,248.)));
                    } else {
                        // Row159 uses 81DBFBC4: expires if actor motion changes.
                        with_state(ctx,|state| state.motion_world.push(id));
                    }
                }
                unsafe {
                    crate::particle::burst(port::FX_135_0,Anchor::World(anchor,0));
                    crate::particle::burst(if high {port::FX_135_11} else {port::FX_135_2},
                        Anchor::RotatedWorld(anchor,self.angles));
                }
                fan.land_audio(ctx,position);
                forge::log::prelude::info!("23605 R39 fan-floor high={high} pos={anchor:?} native={id:?}");
            } else if !expired && penetration>160. && crate::terrain::active(ctx) {
                forge::log::prelude::info!("23605 R39 fan-floor form13 original deep skip penetration={penetration}");
            }
            self.cancel(ctx);
            return false;
        }
        if matches!(self.path,Path::Linear) && let Some(point)=landing {
            if self.impact.is_some() {forge::log::prelude::info!("23605 R12 sky landed {point:?}");}
            position=point;
            let floor=point[1];
            if let Some(impact) = self.impact && !expired {
                position[1] = floor;
                let yaw = self.angles[1];
                crate::hde_events::spawn(ctx,&WorldAttack {
                    row: impact.row,
                    yaw,
                    position,
                    scale: impact.scale,
                    delay: 0.,
                    elapsed: 0.,
                    damage_flags: 0,
                },self.source_key,0x10000|u32::from(impact.row));
                unsafe {
                    crate::particle::burst(impact.fx, Anchor::RotatedWorld(position, [impact.pitch, yaw, 0]));
                    if let Some(extra) = impact.extra_fx {
                        crate::particle::burst(extra, Anchor::World(position, yaw));
                    }
                }
            }
            self.cancel(ctx);
            return false;
        }
        if expired {
            if self.fireball {forge::log::prelude::info!("23605 R12 fire end age={} pos={position:?} scan={scan:?} expired={expired}",self.age);}
            self.cancel(ctx);
            return false;
        }
        if sweep {
            let visual_tip=landing.unwrap_or(position);
            self.draw_beam(origin,visual_tip,self.angles,1.,1.5,frames);
            // FZ joint126 binds raw terminal (+56) and muzzle (+68).
            // The FX floor probe does not change either contact endpoint.
            // Do not use HDE movement: keep(origin) clears all sweep history,
            // and one ensuing keep_swept(terminal) submits only a sphere.
            if !self.sweep_contact_attempted {
                self.sweep_contact_attempted=true;
                self.mouth=SweepContact::spawn(ctx,port::ATTACK_SHELL_106.0,self.source_key);
                self.contact=self.mouth.map_or(0,|hit| hit.id);
                forge::log::prelude::info!("23605 R19 row106 capsule id={} radius={ROW106_RADIUS} muzzle={origin:?} terminal={position:?}",self.contact);
            }
            if let Some(hit)=self.mouth && self.age>=hit.delay
                && !hit.submit(ctx,origin,position,ROW106_RADIUS)
            {
                self.cancel(ctx);
                self.mouth=None;
                self.contact=0;
                forge::log::prelude::info!("23605 R19 row106 capsule submit refused id={}",hit.id);
            }
            self.trace_beam_status(ctx,180,sample,true);
            return true;
        }
        if self.contact != 0 && !ctx.sustain_world_attack_swept(self.contact, position) {
            ctx.sustain_world_attack(self.contact, position);
        }
        // Only renew the emitter. Never regenerate the damage handle, reset
        // projectile age, or duplicate the single impact that creates ground fire.
        self.update_emitter(position, self.angles, frames);
        true
    }
}

pub fn clear(ctx: &MonsterContext<'_>) {
    crate::ground_fire::clear(ctx);
    let ground=with_state(ctx,|state|core::mem::take(&mut state.fan_ground));
    for (id,_) in ground {cancel_world_contact(ctx,id);}
    let active = with_state(ctx, |state| core::mem::take(&mut state.projectiles));
    for projectile in active {
        projectile.cancel(ctx);
    }
}

fn due<T: 'static>(ctx: &MonsterContext<'_>, schedule: &'static [T], sample: f32, frame: impl Fn(&T) -> u16) -> (usize,&'static [T]) {
    with_state(ctx, |state| {
        let start = state.projectile_cursor.min(schedule.len());
        state.projectile_cursor = start + schedule[start..]
            .partition_point(|event| f32::from(frame(event)) <= sample);
        (start,&schedule[start..state.projectile_cursor])
    })
}

fn ground_events(ctx: &mut MonsterContext<'_>, clip: u16, sample: f32, speed: f32, phase: u8) {
    let schedule = projectile_callbacks::ground_shells(clip);
    let (start,due, source) = with_state(ctx, |state| {
        let start = state.ground_shell_cursor.min(schedule.len());
        state.ground_shell_cursor = start + schedule[start..]
            .partition_point(|event| f32::from(event.frame) <= sample);
        (start,&schedule[start..state.ground_shell_cursor], state.source)
    });
    if clip == 156 && !source.is_some_and(|source| routes::is_slot_77(phase, source.group, source.slot, clip)) {
        return;
    }
    let yaw = ctx.yaw();
    let (sin, cos) = Angle::from_units(yaw).sin_cos();
    for (i,shell) in due.iter().enumerate() {
        let key=crate::world_ledger::marker_key(ctx,clip,shell.row);let window=0x03000000|(u32::from(shell.frame)<<8)|((start+i)as u32&255);
        let elapsed = (sample - f32::from(shell.frame)) / speed;
        if shell.attached {
            if let Some(id)=crate::hde_local::attached(ctx,shell.row,elapsed,key,window){with_state(ctx,|s|s.attached.push(id));}
            continue;
        }
        let mut position = if shell.joint < 0 {
            ctx.simulation_position()
        } else {
            let Some(position) = ctx.character().joint_position(shell.joint as u16) else { continue };
            position
        };
        let [x, y, z] = shell.offset;
        position[0] += x * cos + z * sin;
        position[1] += y;
        position[2] += -x * sin + z * cos;
        if shell.floor {
            let Some(floor) = crate::flight::surface(ctx,position) else { continue };
            position[1] = floor;
        }
        crate::hde_events::spawn(ctx,&WorldAttack {
            row: shell.row,
            yaw,
            position,
            scale: 1.,
            delay: 0.,
            elapsed,
            damage_flags: 0,
        },key,window);
    }
}

pub fn update(ctx: &mut MonsterContext<'_>, clip: Option<u16>, sample: f32, frames: f32) {
    with_state(ctx,|s|s.fan_audio.update());
    if ctx.health().0 == 0 || !crate::battle_execute(ctx) {
        clear(ctx);
        // A guest outside the actual arena consumes source launch cursors but
        // may not create new local attacks or replay overdue visual births.
        if let Some(clip)=clip.filter(|_|sample.is_finite()) {
            let sky=projectile_callbacks::sky_shells(clip);
            let (a,b)=if sky.is_empty(){(events(ctx,clip).partition_point(|e|f32::from(e.frame)<=sample),projectile_callbacks::ground_shells(clip).partition_point(|e|f32::from(e.frame)<=sample))}else{(sky.partition_point(|e|f32::from(e.frame)<=sample),projectile_callbacks::ground_shells(clip).partition_point(|e|f32::from(e.frame)<=sample))};
            with_state(ctx,|s|{s.projectile_cursor=s.projectile_cursor.max(a);s.ground_shell_cursor=s.ground_shell_cursor.max(b);});
        }
        return;
    }
    crate::ground_fire::tick(ctx, clip, sample, frames);
    with_state(ctx,|state| state.fan_ground.retain_mut(|(_,left)| {*left-=frames;*left>0.}));
    let mut active = with_state(ctx, |state| core::mem::take(&mut state.projectiles));
    active.retain_mut(|shot| shot.update(ctx, clip, sample, frames));
    if let Some(clip) = clip && sample.is_finite() {
        let phase = with_state(ctx, |state| state.phase);
        let speed = motion_speed(ctx, phase, clip);
        ground_events(ctx, clip, sample, speed, phase);
        let sky = projectile_callbacks::sky_shells(clip);
        if !sky.is_empty() {
            let (start,rows)=due(ctx,sky,sample,|shell|shell.frame);
            for (i,shell) in rows.iter().enumerate() {
                let key=crate::world_ledger::key(ctx,clip,start+i);
                let point = ctx.simulation_position();
                let [x, mut y, z] = shell.offset;
                if let Some(joint) = shell.joint_y {
                    let Some(joint) = ctx.character().joint_position(joint) else { continue };
                    y += joint[1] - point[1]; // joint_position already includes actor elevation
                }
                let (sin, cos) = Angle::from_units(ctx.yaw()).sin_cos();
                let origin = [point[0] + x * cos + z * sin, point[1] + y, point[2] - x * sin + z * cos];
                let trajectory = Shell {
                    frame: shell.frame,
                    joint: 0,
                    row: shell.row,
                    pitch: shell.pitch,
                    yaw: shell.yaw,
                    speed: shell.speed,
                    acceleration: 0.,
                    lifetime: shell.lifetime,
                    effect: shell.effect,
                };
                forge::log::prelude::info!("23605 R12 sky clip={clip} frame={} source={} at={origin:?}",shell.frame,shell.effect);
                let impact = Impact {
                    row: shell.impact_row,
                    fx: shell.impact_fx,
                    pitch: shell.impact_pitch,
                    scale: shell.impact_scale,
                    extra_fx: shell.impact_extra_fx,
                };
                let elapsed = (sample - f32::from(shell.frame)) / speed;
                if let Some(projectile) = Projectile::spawn(ctx, origin, &trajectory, elapsed, Path::Linear, Some(impact),false,key) {
                    active.push(projectile);
                }
            }
        } else {
            let (start,rows)=due(ctx,events(ctx,clip),sample,|shell|shell.frame);
            for (i,shell) in rows.iter().enumerate() {
                let key=crate::world_ledger::key(ctx,clip,start+i);
                let elapsed = (sample - f32::from(shell.frame)) / speed;
                if let Some(projectile) = Projectile::launch(ctx, clip, shell, elapsed,key) {
                    active.push(projectile);
                }
            }
        }
    }
    with_state(ctx, |state| state.projectiles = active);
}


/// World shell teardown: remove content binding before real native cancellation.
pub(super) fn cancel_world_contact(ctx:&MonsterContext<'_>,id:u32){
    crate::world_ledger::release(ctx,id);
    crate::hde_local::retire(ctx,id);
    crate::world_receipt::unbind(ctx.actor_address(),id);
}


pub(super) fn retire_collision(ctx:&MonsterContext<'_>){
    crate::ground_fire::retire_collision(ctx);
    let ground=with_state(ctx,|state|core::mem::take(&mut state.fan_ground));
    for (id,_) in ground{cancel_world_contact(ctx,id);}
    let mut projectiles=with_state(ctx,|state|core::mem::take(&mut state.projectiles));
    for shot in &mut projectiles{
        let mouth=shot.mouth.take().map(|m|m.id);let near=shot.near.take().map(|m|m.id);
        for id in [mouth,near].into_iter().flatten(){cancel_world_contact(ctx,id);}
        if shot.contact!=0&&mouth!=Some(shot.contact)&&near!=Some(shot.contact){cancel_world_contact(ctx,shot.contact);}
        shot.contact=0;shot.network_id=None;shot.sweep_contact_attempted=true;shot.visual_only=true;
    }
    with_state(ctx,|state|state.projectiles=projectiles);
}
