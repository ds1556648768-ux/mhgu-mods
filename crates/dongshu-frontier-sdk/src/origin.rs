//! Quest weapon projectile identification for a live GU 1.4 contact only.
pub const DIRECT:u8=1;
pub const BOWGUN:u8=2;
pub const BOW:u8=3;
pub fn direct(source:u8)->bool{matches!(source,DIRECT|BOWGUN|BOW)}
/// # Safety
/// Caller supplies a roster-validated live quest hunter and live native collision record during the damage queue call.
/// Match the same inline shot offsets, owner, descriptor and equipped weapon as the skill adapter.
pub unsafe fn projectile(h:u32,hit:u32)->Option<u8>{
    if h==0 || hit==0{return None}
    let byte=|i:usize|unsafe{(hit as *const u8).add(i).read()};
    let word=|base:u32,i:usize|unsafe{(base as *const u8).add(i).cast::<u32>().read_unaligned()};
    if byte(16)!=2 || byte(110)!=0 || word(hit,112)!=h || word(hit,48)&0x8001!=1{return None}
    let source=word(hit,12);
    if source==0 || !matches!(hit.checked_sub(source)?,5032|5216){return None}
    let shot=word(source,4972);
    if shot==0 || word(shot,12)!=h{return None}
    use mhgu_sdk::weapon::{EquippedWeapon,registry::WeaponRegistry};
    let weapon=if unsafe{mhgu_sdk::hunter::local()}!=Some(h){unsafe{mhgu_sdk::hunter::equipped_weapon(h)}?}else{match WeaponRegistry::current().and_then(|r|r.equipped()){
        Some(EquippedWeapon::Native(k))=>k.gu_id(),
        Some(EquippedWeapon::Custom(_))=>return None,
        None=>unsafe{mhgu_sdk::hunter::equipped_weapon(h)}?,
    }};
    match (word(shot,4),weapon){(42,4|6)=>Some(BOWGUN),(52,10)=>Some(BOW),_=>None}
}
