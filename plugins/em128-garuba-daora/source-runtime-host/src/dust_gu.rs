//! Concrete GU native environmental health submitter. Use exclusively after actual local
//! source field tick + OriginalType6 admission. No fabricated FHR hit or reaction receipt.
use mhgu_sdk::hunter::Hunter;
use super::garuba_dust_field::{Field,FieldTick,FieldOutput,EnvAdmission,FIELD_DAMAGE};
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Delivery { None, Held, Submitted }
/// Application must execute on the genuine local hunter FHT clock, not once per world actor/peer.
/// Source eligibility is checked by the caller from actual source context; unknown remains held.
/// Submitted means native 2F4930 was called, NOT that a finished hit/damage receipt is available.
pub fn field_tick(field:&mut Field, mut step:FieldTick)->(FieldOutput,Delivery){
    if !mhgu_sdk::service::on_game_thread(){step.hunter_live=false;return (field.advance(step),Delivery::Held);}
    let hunter=unsafe{Hunter::local()}.filter(|h|h.is_quest()&&unsafe{h.is_alive()}&&h.actor_address()==step.id.hunter&&h.area()==step.id.area);
    if let Some(h)=hunter {step.hunter_pose=h.character().position();}else{step.hunter_live=false;}
    let output=field.advance(step);
    if output.protection_bypass && step.original_env_admission==EnvAdmission::Unknown {return (output,Delivery::Held);}
    if output.damage==FIELD_DAMAGE {
        if let Some(h)=hunter {unsafe{h.deal_environment_damage(FIELD_DAMAGE)};return (output,Delivery::Submitted);}
    }
    (output,Delivery::None)
}
