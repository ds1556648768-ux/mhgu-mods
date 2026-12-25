//! Original private deck ground attack routes and selected default 1:8 turn.
use mhgu_sdk::{
    combat::collision::Contact, geometry::Angle,
    monster::{ActionId,context::{AttackChannel,MonsterContext},world::WorldAttack},
};
use crate::{deck_charge::Charge,deck_later,landing,native,original_turn::{Delta,Turn},runtime,rd,volcano_beam::Breath};
include!("deck_ground_identity.rs");

#[derive(Clone,Copy)]
pub(super) struct Ground{
    clip:u16, expected:ActionId, serial:Option<u16>, handles:[u32;4], pub(super) battle_phase:u8,
    keys:u8, cursor:f32, scene:f32, base_yaw:u16, voice:f32, turn:Option<Turn>, fx:u32, charge:Option<Charge>, beam:Breath,
}
impl Ground{
    pub(super) const EMPTY:Self=Self{clip:0,expected:ActionId::new(0,0),serial:None,handles:[0;4],keys:0,cursor:-1.,scene:0.,base_yaw:0,voice:0.,turn:None,fx:0,charge:None,battle_phase:0,beam:Breath::EMPTY};
    pub(super) fn new(clip:u16,yaw:u16,expected:ActionId,target:Option<u16>,charge:Option<Charge>,battle_phase:u8)->Self{
        Self{clip,expected,base_yaw:yaw,turn:target.map(|t|Turn::default_deck(t,yaw)),charge,battle_phase,..Self::EMPTY}
    }
    pub(super) fn owns_voice(&self,clip:u16)->bool{self.turn.is_none()&&self.clip==clip}
    pub(super) fn expected_clip(&self)->u16{self.turn.map_or(self.clip,|t|t.clip)}
    fn embedded(&self,st:u32,owner:u32)->Option<Contact<'_>>{
        let serial=self.serial?;
        if st==0{return None}
        let a=st+2456;
        let c=unsafe{Contact::from_raw(a)}?;
        (c.enabled()&&c.owner_address()==owner&&unsafe{rd::<u16>(a+52)}==serial).then_some(c)
    }
    pub(super) fn retire(&mut self,actor:u32,st:u32){
        if let Some(mut ctx)=unsafe{MonsterContext::from_raw(actor)}{
            if st!=0&&unsafe{rd::<u32>(actor+0x1428)}==st&&self.embedded(st,actor).is_some(){
                ctx.close_attack_channel(AttackChannel::Primary);
            }
            for handle in self.handles {if handle!=0{
              #[cfg(feature="formal-original-deck")]
              if crate::stationary_world_network::attached_relinquished(&ctx,handle)||crate::stationary_world_network::stationary_relinquished(&ctx,handle){continue}
              crate::ds_sdk::world::cancel_world_attack(&ctx,handle)
            }}
            self.beam.close_deck(&ctx);
        }
        crate::volcano_fx::stop(self.fx);
        *self=Self::EMPTY;
    }
    fn emit(&mut self,ctx:&mut MonsterContext<'_>,st:u32,from:f32,next:f32,dt:f32)->bool{
        // A rejected channel allocation is a missing hit, not loss of this
        // action's ownership. Keep legacy fixture failures strict.
        let numbered=cfg!(feature="formal-original-deck")||crate::private_host::arena_mode();
        if self.clip==145 {
            const FRAME:f32=122.;
            if self.keys&1!=0||from>FRAME||next<=FRAME{return true}
            self.keys|=1;
            let age=elapsed(from,next,dt,FRAME);
            // Vita class77 #49 chooses shape0, anchored to the saved world
            // origin, then replaces scale10 with scale16 before first hit.
            // HDE holds the original fixed 2+6 scene-frame window.
            if age>=8.{return true}
            let at=ctx.simulation_position();
            let Some(handle)=crate::stationary_world_network::spawn_body(ctx,&WorldAttack{
                row:60, yaw:0, position:at, scale:16., delay:0., elapsed:age, damage_flags:0,
            })else{return numbered};
            self.handles[0]=handle;
            return true
        }
        if self.clip==82{
            let key=[120.,140.,174.];
            let owner=ctx.actor_address();
            for (i,&f) in key.iter().enumerate(){
                let flag=1<<i;
                if self.keys&flag!=0||from>f||next<=f{continue}
                self.keys|=flag;
                if i==0{
                    if unsafe{rd::<u8>(st+2461)}!=0{
                        if numbered{continue}
                        return false
                    }
                    #[cfg(not(feature="formal-original-deck"))]
                    ctx.open_attack_channel_scene_clock(AttackChannel::Primary,52,0,elapsed(from,next,dt,f));
                    #[cfg(feature="formal-original-deck")]
                    crate::primary_contact_network::open(ctx,52,elapsed(from,next,dt,f));
                    let raw=st+2456;
                    let Some(contact)=(unsafe{Contact::from_raw(raw)}).filter(|c|c.enabled()&&c.owner_address()==owner)
                    else{
                        if numbered{continue}
                        return false
                    };
                    self.serial=Some(unsafe{rd::<u16>(raw+52)});
                }else{
                    let Some(contact)=self.embedded(st,owner) else {
                        // The power/shape markers mutate only the
                        // originally accepted live lease, never a new attack.
                        // A closed or replaced channel is not a motion failure.
                        // This marker is already consumed; keep the original
                        // M82 action alive to its native end and accepted M1.
                        if numbered{continue}
                        return false
                    };
                    #[cfg(feature="formal-original-deck")]
                    if crate::native::solo().is_none(){
                        if !crate::primary_contact_network::m82_change(ctx,i as u8){
                            ctx.close_attack_channel(AttackChannel::Primary);self.serial=None;
                        }
                        continue
                    }
                    if i==1{
                        // No new serial, timer, or second damage window:
                        // FZ 81EA51C2 replaces only the live shape directory.
                        let group=contact.shape_groups().and_then(|s|s.get(M82_LATE_GROUP));
                        if !group.is_some_and(|g|contact.set_shape_group(g)){
                            if numbered{
                                // Never leave a verified original serial live
                                // under the wrong geometry after this change.
                                ctx.close_attack_channel(AttackChannel::Primary);
                                self.serial=None;
                                continue
                            }
                            return false
                        }
                    }else{
                        // Vita +6C is the active power; +6E is reaction.
                        // The original marks power20/reaction1 at authored F174.
                        ctx.set_attack_channel_hit(AttackChannel::Primary,20,1);
                    }
                }
            }
            return true
        }
        let events=crate::action_batch::ground_events(self.clip).unwrap_or(&[]);
        runtime::dispatch_hits(ctx,self.clip,next,events,|ctx,i,f,row|{
            let flag=1<<i;
            if self.keys&flag!=0||from>f{return true}
            self.keys|=flag;
            // Overlapping arm and body windows retain separate handles.
            let Some(handle)=crate::stationary_world_network::attached_spawn(ctx,row,elapsed(from,next,dt,f))else{return numbered};
            self.handles[if self.clip==85{1}else{i}]=handle;
            true
        })
    }
    pub(super) fn tick(&mut self,actor:u32,st:u32,lease:u32,live_hunter:u32)->Result<bool,()>{
        let Some(mut ctx)= (unsafe{MonsterContext::from_raw(actor)}) else{return Err(())};
        let c=ctx.character();let m=c.motion_frame();let dt=c.scene_frames();
        let looping=self.turn.is_none()&&!m.ended&&
            (self.clip==84&&m.restart==0.||self.clip==89&&m.restart==56.);
        if !scope(&ctx,lease)||!crate::native::same_driver(ctx.current_action(),self.expected)||!m.blend.is_finite()||!m.frame.is_finite()||!m.next.is_finite()||
            !dt.is_finite()||dt<0.||!m.end.is_finite()||m.frame<0.||m.frame>m.end||m.next<0.||m.next>m.end+1.0||
            !looping&&!m.ended&&(m.next<m.frame||m.frame<self.cursor){return Err(())}
        // GU owns the terminal flag. Fractional clocks need not publish identical samples.
        if m.blend>0.&&!m.ended{return Ok(false)}
        // The default GU audio adapter cannot infer this authored wrap from an allocation.
        // Use the original loop start and actual accepted animation cursor, as for contact.
        if looping&&m.frame<self.cursor{self.voice=m.frame;}
        let mut ended=m.ended;
        if let Some(turn)=&mut self.turn{
            if dt==0.{return Ok(false)}
            if turn.ready{
                // Continue the same chosen macro. Never roll again and never
                // dispatch the airborne 2:4 controller for this transition.
                self.turn=None;
                self.base_yaw=ctx.yaw();self.cursor=-1.;
                if matches!(self.clip,83|89){self.charge=Some(Charge::from_live(&ctx,live_hunter).ok_or(())?);}
                ctx.play_clip_blended(self.clip,0,0.);
                return if ctx.character().packed_motion()==self.clip{Ok(false)}else{Err(())};
            }
            self.cursor=m.frame;
            match turn.step(ctx.yaw(),m.frame,ended){
                Delta::Facing(facing)=>ctx.set_yaw(Angle::from_units(facing)),
                Delta::Play(clip)=>{
                    self.cursor=-1.;ctx.play_clip_blended(clip,0,0.);
                    if ctx.character().packed_motion()!=clip{return Err(())}
                },
                Delta::Reject=>return Err(()),
                Delta::Complete|Delta::Wait=>{},
            }
            return Ok(false);
        }
        if matches!(self.clip,133|144)&&dt>0.{
            deck_later::clamped_pose(&mut ctx,self.clip,&m,self.cursor).ok_or(())?;
        }
        if matches!(self.clip,83|84|85|89) {
            if dt==0.{return Ok(false)}
            let charge=self.charge.as_mut().ok_or(())?;
            charge.pose(&mut ctx,live_hunter,self.clip,&m,self.cursor,dt).ok_or(())?;
            let next=match self.clip{
                83 if ended=>Some(84),
                84|89 if m.ended=>return Err(()),
                84 if charge.remaining<=0.=>Some(85),
                _=>None
            };
            if self.clip==89&&charge.remaining<=0.{ended=true;}
            if let Some(k)=next{
                // Active row10 remains owned until its own expiry. Only
                // the animation cursor resets; no free move or new selection.
                self.clip=k;self.cursor=-1.;self.keys=0;self.voice=0.;
                ctx.play_clip_blended(k,0,0.);
                return if ctx.character().packed_motion()==k{Ok(false)}else{Err(())};
            }
        }
        if ended {
            // Original 3:0/2/3 call 10D22500(0,1,0); ground 0:1 starts M1.
            self.retire(actor,st);
            ctx.play_clip_blended(1,0,0.);
            return if ctx.character().packed_motion()==1{Ok(true)}else{Err(())}
        }
        if dt==0.||m.next<=m.frame{
            // A projected loop seam can publish next==0 before frame wraps.
            // Commit the consumed pose so the outgoing root is never doubled.
            if matches!(self.clip,83|84|85|89|133|144)&&dt>0.{self.cursor=m.frame;}
            return Ok(false)
        }
        // Keep the authentic authored LMT translation carrier. These source
        // handlers additionally turn in-place; do not add another root path.
        let turn=match self.clip{
            80 if m.frame<22.&&m.frame>self.cursor=>{
                let t=unsafe{rd::<[f32;3]>(live_hunter+0x40)};
                let p=ctx.simulation_position();
                self.scene+=dt*0.5;
                let increments=libm::floorf(self.scene) as i32;
                self.scene-=increments as f32;
                let toward=runtime::heading(t[0]-p[0],t[2]-p[2]);
                let current=ctx.yaw();
                let d=i32::from(toward.wrapping_sub(current) as i16);
                current.wrapping_add_signed(d.clamp(-48*increments,48*increments) as i16)
            }
            81=>self.base_yaw.wrapping_add_signed(turn(m.frame,76.,156.,32768) as i16),
            82=>self.base_yaw.wrapping_add_signed(
                (turn(m.frame,56.,96.,-16384)+turn(m.frame,196.,266.,16384)) as i16),
            _=>ctx.yaw(),
        };
        ctx.set_yaw(Angle::from_units(turn));
        crate::volcano_voice::tick(&ctx,self.clip,&m,&mut self.voice);
        if self.clip==133{self.beam.step_deck_133(&mut ctx,[m.frame,m.next,dt]);}
        if let Some(f)=match self.clip{81=>Some(192.),146=>Some(360.),_=>None}{
            if self.keys&0x80==0&&m.frame<=f&&m.next>f{
                // Class77 row83 is power6, reaction46; actual contact
                // belongs to the world_special owner. Only FX/event remains here.
                self.keys|=0x80;
                self.fx=crate::volcano_fx::deck_pair(ctx.simulation_position());
                #[cfg(feature="formal-original-deck")]
                crate::deck_propeller::from_ground_marker(&ctx,lease,self.clip);
            }
        }
        if !self.emit(&mut ctx,st,m.frame,m.next,dt){return Err(())}
        self.cursor=m.frame;Ok(false)
    }
}
fn turn(f:f32,first:f32,limit:f32,units:i32)->i32{
    // Retain the explicit FZ phase ranges/endpoints. Exact PC x87 triangle
    // and live tile/actor yaw are separate real-client acceptance checks.
    (((f-first)/(limit-first)).clamp(0.,1.)*units as f32) as i32
}
fn elapsed(from:f32,next:f32,dt:f32,at:f32)->f32{((next-at)/(next-from)).clamp(0.,1.)*dt}
pub(super) fn default_turn(ctx:&MonsterContext<'_>,source_band:u32)->bool{
      // Original 10D0F340: all four rage sectors fail eligibility when
      // A1A>1. The exact 0x83 source distance band uses 800/1500/3000/5000.
      // Close rage path does depend on the independent B64 RNG and quest
      // flag. Never substitute the current weighted roll or an air turn.
      source_band>1||!ctx.is_enraged()&&!ctx.is_native_enraged()
  }
pub(super) fn ground_height(ctx:&MonsterContext<'_>,at:[f32;3])->Option<f32>{
    if crate::private_host::arena_mode(){
        ctx.character().floor_at(at).filter(|h|h.is_finite())
    }else{
        landing::floor(ctx,at)
    }
}

pub(super) fn scope(ctx:&MonsterContext<'_>,lease:u32)->bool{
    (landing::profile(ctx,lease)||crate::private_host::arena_mode())&&ctx.character().area()==1&&ctx.in_active_area()&&
    ctx.locally_owned()&&ctx.roster_slot().is_some()&&ctx.current_action().group==0&&
    native::source_identity(ctx.actor_address()).is_some_and(|(_,id,quest,desc,..)|
        id==lease&&crate::private_host::exact_armed(quest,desc))
}

#[cfg(feature="formal-original-deck")]
impl Ground{
 pub(super) fn checkpoint(self,ctx:&MonsterContext<'_>,st:u32)->Option<[u32;13]>{
  // No untracked attached collision, child FX, or issued moving beam.
  // A stale embedded serial is safe only when this native contact is no longer live.
  if st==0||self.handles.iter().any(|&id|id!=0&&!crate::stationary_world_network::approved_handle_retired(ctx,id))||self.fx!=0||!self.beam.untouched()||
      crate::flight_contact::Contact::owned_serial(ctx.actor_address(),st).is_some(){return None}
  let mut w=[0;13];
  w[0]=u32::from(self.clip)|(u32::from(self.expected.group)<<16)|(u32::from(self.expected.slot)<<24);
  w[1]=u32::from(self.keys)|(u32::from(self.battle_phase)<<8)|(u32::from(self.base_yaw)<<16);
  w[2]=self.cursor.to_bits();w[3]=self.scene.to_bits();w[4]=self.voice.to_bits();
  if let Some(t)=self.turn{w[5]=1;w[6..9].copy_from_slice(&t.ground_checkpoint()?);}
  if let Some(c)=self.charge{w[9]=1;w[10..13].copy_from_slice(&c.checkpoint(ctx)?);}
  Self::restore(ctx,w,self.battle_phase).map(|_|w)
 }
 #[inline(never)]
 fn terminal_ready(self,ctx:&MonsterContext<'_>)->bool{
  // Fixed, no-loop Ground clips; exclude independent stage/world/charge/beam
  // owners. The original runtime ends these through the same M1 admission.
  if !matches!(self.clip,80|88|132|144)||self.turn.is_some()||self.charge.is_some()||
     self.fx!=0||!self.beam.untouched(){return false}
  let Some(events)=crate::action_batch::ground_events(self.clip)else{return false};
  let m=ctx.character().motion_frame();let mask=((1u16<<events.len())-1)as u8;
  m.ended&&self.keys==mask&&events.iter().all(|(f,_)|self.cursor>=*f)&&
     self.cursor<=m.frame&&m.frame<=m.end&&m.frame.is_finite()&&m.end.is_finite()&&m.blend<=0.&&m.blend.is_finite()&&
     crate::stationary_world_network::checkpoint_idle()&&crate::primary_contact_network::checkpoint_idle()&&crate::world_special::checkpoint_idle()
 }
 pub(super) fn restore(ctx:&MonsterContext<'_>,w:[u32;13],phase:u8)->Option<Self>{
  let clip=w[0]as u16;let expected=ActionId::new((w[0]>>16)as u8,(w[0]>>24)as u8);
  let keys=w[1]as u8;let battle_phase=(w[1]>>8)as u8;let base_yaw=(w[1]>>16)as u16;
  let [cursor,scene,voice]=[w[2],w[3],w[4]].map(f32::from_bits);
  let turn=match w[5]{0 if w[6..9]==[0;3]=>None,1=>Some(Turn::ground_restore(w[6..9].try_into().ok()?)?),_=>return None};
  let charge=match w[9]{0 if w[10..13]==[0;3]=>None,1=>Some(Charge::restore(ctx,w[10..13].try_into().ok()?)?),_=>return None};
  if battle_phase!=phase||phase>2||expected.group!=0||!native::same_driver(ctx.current_action(),expected)||
    !matches!(clip,26|80..=85|88|89|132|133|144..=146)||!cursor.is_finite()||cursor< -1.||
    !scene.is_finite()||!(0. ..1.).contains(&scene)||!voice.is_finite()||voice<0.||
    turn.is_some()&&(keys!=0||charge.is_some())||turn.is_none()&&matches!(clip,83|84|85|89)!=charge.is_some(){return None}
  let v=Self{clip,expected,keys,cursor,scene,voice,turn,charge,battle_phase,base_yaw,..Self::EMPTY};
  let m=ctx.character().motion_frame();
  // Exactly the source accepted actual frame, cursor has consumed at most
  // that frame. Loop wrap is the original M84/89 only.
  if ctx.character().packed_motion()!=v.expected_clip()||!m.frame.is_finite()||!m.end.is_finite()||m.frame<0.||m.frame>m.end||
     m.blend>0.||!m.blend.is_finite()||m.ended&&!v.terminal_ready(ctx)||cursor>m.frame&&!(turn.is_none()&&matches!(clip,84|89))||voice>m.end{return None}
  Some(v)
 }
}
