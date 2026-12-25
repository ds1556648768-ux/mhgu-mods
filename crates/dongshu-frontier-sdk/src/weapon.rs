//! Optional Sunbreak bridges. Preserve the original per-service header order.
#[repr(C)]
#[derive(Default)]
pub struct HudSnapshot { pub visible:u32, pub ready:u32, pub capacity:u32, pub remaining:[u16;3], pub total:[u16;3] }
#[repr(C)]
pub struct Gauge {pub sample:unsafe extern "C" fn(u32,*mut HudSnapshot)->bool}
pub fn gauge()->Option<&'static Gauge>{
    unsafe {mhgu_sdk::service::find_on_game_thread(c"dongshu::WireGaugeV1",u32::from_le_bytes(*b"WBG1"))}
}
#[repr(C)]
pub struct Spend {
    pub size:u32, pub version:u32,
    pub prepare:unsafe extern "C" fn(u32,u32)->u32,
    pub commit:unsafe extern "C" fn(u32,u32)->u32,
    pub cancel:unsafe extern "C" fn(u32,u32)->u32,
}
pub fn spend()->Option<&'static Spend>{
    unsafe {super::versioned(c"dongshu::WireSpendV2",u32::from_le_bytes(*b"WBS2"),2,true)}
}
const _:()=assert!(core::mem::size_of::<HudSnapshot>()==24 && core::mem::size_of::<Spend>()==20);
macro_rules! table {
    ($get:ident,$ty:ident,$name:literal,$tag:literal,$v:literal,$size:literal,$($field:ident:$f:ty),+) => {
        #[repr(C)]
        pub struct $ty {pub version:u32,pub bytes:u32,$(pub $field:$f),+}
        const _:()=assert!(core::mem::size_of::<$ty>()==$size);
        pub fn $get()->Option<&'static $ty>{
            unsafe {super::versioned($name,u32::from_le_bytes(*$tag),$v,false)}
        }
    }
}
table!(recipes,Recipes,c"dongshu::WireSpendRecipeCapsV1",b"RCP1",1,12,supports:extern "C" fn(u32)->u32);
table!(scroll,Scroll,c"dongshu::SwitchScrollV1",b"SCR1",1,12,active_option:unsafe extern "C" fn(u32,u32,u32,u32)->u32);
table!(actions,Actions,c"dongshu::SwitchScrollV2",b"SCR2",2,12,active_action_id:unsafe extern "C" fn(u32,u32,u32,u32)->u32);
table!(swap,Swap,c"dongshu::ScrollSwapV1",b"SSW1",1,16,try_swap:unsafe extern "C" fn(u32)->u32,retire:unsafe extern "C" fn(u32));
table!(commit,Commit,c"dongshu::ScrollCommitV1",b"SCM1",1,12,apply:unsafe extern "C" fn(u32)->u32);
table!(horn_book,HornBook,c"dongshu::HornBookV1",b"HHB1",1,12,read:unsafe extern "C" fn(u32,u32)->u32);
table!(ls_air,LsAir,c"dongshu::LsAirV1",b"LSA1",1,12,accept:unsafe extern "C" fn(u32)->u32);
table!(hh_air,HhAir,c"dongshu::HhAirV1",b"HHA1",1,12,accept:unsafe extern "C" fn(u32)->u32);
table!(wire_cue,WireCue,c"dongshu::WireCueV1",b"WFX1",1,12,emit:unsafe extern "C" fn(u32,u32,&[f32;3]));
table!(signals,Signals,c"dongshu::FieldSignalsV1",b"FSG1",1,12,show:unsafe extern "C" fn(u32,u32,&[f32;3],u32));
table!(caps,Caps,c"dongshu::SwitchSkillCapsV1",b"SSC1",1,12,ready:unsafe extern "C" fn(u32,u32,u32)->u32);
table!(action_caps,ActionCaps,c"dongshu::SwitchSkillCapsV2",b"SSC2",2,12,ready_action:unsafe extern "C" fn(u32,u32,u32,u32)->u32);
