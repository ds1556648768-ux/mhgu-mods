use crate::{ai::SourceAction, is_source, routes, with_state};
use mhgu_sdk::monster::{ActionId, context::MonsterContext,
    network::{ActionSequence, CheckedCodec, Words}};

pub static CODEC: CheckedCodec = CheckedCodec{pack,unpack,snapshot:Some(receive_checkpoint)};
const TAG:u32=0x4f00_0000;
const FOG_TAG:u32=0x46350000;

#[derive(Clone, Copy)]
pub struct Entry {
    action: ActionId,
    serial:u16,
    pub phase: u8,
    pub heading: u16,
    pub source: Option<SourceAction>,
}

#[derive(Default)]
pub struct Stream {
    order: ActionSequence,
    fog_order: ActionSequence,
    fog_sent: Option<crate::dark_glide::Checkpoint>,
    fog_elapsed:f32,
    received_phase:u8,
    entry: Option<Entry>,
    sent:Option<(ActionId,u16,u8)>,
    admitted:Option<(ActionId,u16,u8)>,
    authority: Option<(Option<u8>,bool)>,
    // roster rows are local value identities, not guessed network-member IDs.
    pub roster: Option<[Option<(u32,u32)>;4]>,
}
impl Stream {
    pub fn motion_receipt(&self,action:ActionId)->Option<(u16,u8)>{
        let (a,serial,origin)=self.admitted?;
        (a==action).then_some((serial,origin))
    }
    pub fn source_receipt(&self,action:ActionId,controller:u8)->Option<u16>{
        let (a,serial,c)=self.admitted?;
        (a==action&&c==controller).then_some(serial)
    }
    pub fn admit(&mut self,action:ActionId,controller:Option<u8>,owned:bool,entry:Option<&Entry>){
        let sent=self.sent.take();
        self.admitted=controller.and_then(|c|if owned{sent.filter(|(a,_,n)|*a==action&&*n==c)}else{entry.map(|e|(action,e.serial,c))});
    }
    pub fn take_entry(&mut self,action:ActionId)->Option<Entry>{
        self.entry.take().filter(|entry|entry.action==action)
    }
}

pub fn observe_authority(ctx:&MonsterContext<'_>)->bool{
    let authority=(ctx.network_controller(),ctx.locally_owned());
    with_state(ctx,|s|{
        let changed=s.stream.authority.replace(authority).is_some_and(|old|old!=authority);
        if changed{
            // Preserve admitted motion, phase and presentation. Only discard
            // uncommitted requests/decision cursor from the old authority.
            s.pending_source=None;
            s.pending_source_id=None;
            s.completion_pending=None;
            s.brain.interrupt();
            s.recovery_slot=None;
            s.stream.fog_sent=None;
            s.stream.fog_elapsed=0.;
        }
        // A verified checkpoint from this same spawn is a phase floor when
        // becoming local; never mutate the running peer action.
        if authority.1{s.phase=s.phase.max(s.stream.received_phase);}
        changed
    })
}

extern "C" fn pack(ctx:&MonsterContext<'_>,action:ActionId,out:&mut Words){
    if !crate::battle_actor(ctx){*out=[0;4];return;}
    with_state(ctx,|s|{
        let source=if is_source(action){
            if s.pending_source_id==Some(action){s.pending_source}
            else if ctx.current_action()==action{s.source}
            else{None}
        } else {None};
        let heading=if is_source(action) && s.pending_source_id!=Some(action) {
            s.source_heading
        } else if is_source(action){s.heading}else{None};
        // Missing native source association must never become group0 slot0.
        if is_source(action) && source.is_none(){*out=[0;4];return;}
        let (word,flags)=source.map_or((0,0),|a|(a.encode(),u32::from(a.arena_target)));
        let serial=s.stream.order.issue();
        s.stream.sent=ctx.network_controller().map(|c|(action,serial,c));
        *out=[TAG|(u32::from(serial)<<8)|u32::from(s.phase),
              u32::from(heading.unwrap_or(ctx.yaw())),word,flags];
    });
}

extern "C" fn unpack(ctx:&MonsterContext<'_>,action:ActionId,words:&Words)->bool{
    if !crate::battle_quest(){return false;}
    let [head,heading,word,flags]=*words;
    let phase=(head&0xff) as u8;
    if head&0xff00_0000!=TAG || !(1..=8).contains(&phase)
        || heading>u32::from(u16::MAX) || flags>1{return false;}
    let source=if is_source(action){
        let Some(a)=SourceAction::decode(word,flags!=0)else{return false;};
        if routes::action_steps(phase,a.group,a.slot,a.bearing).is_empty(){return false;}
        Some(a)
    }else{
        if word!=0||flags!=0{return false;}
        None
    };
    with_state(ctx,|s|{
        // Older phase commands may not re-enter a later phase with the wrong
        // route. Native spawn/controller validation precedes this callback.
        if phase<s.phase || !s.stream.order.accept(ctx,(head>>8) as u16){return false;}
        s.stream.entry=Some(Entry{action,serial:(head>>8) as u16,phase,heading:heading as u16,source});
        true
    })
}

// This snapshot uses the existing team's MRS1 transport. Its independent order
// must not reject a native action packet that was delayed behind a checkpoint.
pub fn publish_checkpoint(ctx:&MonsterContext<'_>,frames:f32) {
    if !ctx.locally_owned() || ctx.network_controller().is_none() || ctx.health().0==0{return;}
    let area=ctx.character().area();
    let pending=with_state(ctx,|s|{
        let checkpoint=s.dark_glide.checkpoint(area,s.phase);
        if frames.is_finite()&&frames>0.{s.stream.fog_elapsed+=frames;}
        let urgent=s.stream.fog_sent.is_none_or(|old|old.mode()!=checkpoint.mode());
        if !urgent && s.stream.fog_elapsed<(if s.phase==8{15.}else{60.}){return None;}
        let serial=s.stream.fog_order.issue();
        let [a,b,c]=checkpoint.encode();
        Some((checkpoint,[FOG_TAG|u32::from(serial),a,b,c]))
    });
    let Some((checkpoint,words))=pending else{return;};
    if mhgu_sdk::monster::network::send(ctx,&words){
        with_state(ctx,|s|{
            s.stream.fog_sent=Some(checkpoint);
            s.stream.fog_elapsed=0.;
        });
    }
}
extern "C" fn receive_checkpoint(ctx:&MonsterContext<'_>,words:&Words) {
    if !crate::battle_quest(){return;}
    if words[0]&0xff000000==crate::hde_events::TAG{crate::hde_events::receive(ctx,words);return;}
    if words[0]&0xff000000==crate::dynamic_flight::TAG{crate::dynamic_flight::receive(ctx,words);return;}
    if words[0]&0xff000000==crate::flight_network::TAG{crate::flight_network::receive(ctx,words);return;}
    if words[0]&0xff000000==crate::world_objects::TAG{crate::world_objects::receive(ctx,words);return;}
    if ctx.locally_owned()||ctx.health().0==0||words[0]&0xffff0000!=FOG_TAG{return;}
    let Some(checkpoint)=crate::dark_glide::Checkpoint::decode([words[1],words[2],words[3]],ctx.character().area())else{return;};
    with_state(ctx,|s|{
        if checkpoint.phase>=s.stream.received_phase && s.stream.fog_order.accept(ctx,words[0] as u16){
            // Phase is an authenticated owner observation. Do not alter an
            // in-flight peer action; use the phase floor only if we acquire AI.
            s.stream.received_phase=checkpoint.phase;
            s.dark_glide.restore(checkpoint);
        }
    });
}
