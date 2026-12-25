//! Link inputs for the team GU EMC compiler. There is no alternate dispatcher.
//! Native GU call_macro (0x14) owns call/return. A partially assembled callee
//! is not a call target. This module never registers or runs a script.
include!("../build/t126-inputs/em155-true-selectors/em155-source-state3.rs");
use crate::source_meter::SOURCE_METER_QUERY;

// Exact 0x83 originally publishes its chosen zero-based band before any
// conditional action. These query IDs carry the already chosen native 0x77
// branch; using an action-time distance would change the original behavior.
pub const BAND_RECEIPT_BASE:u8=224;
pub const BAND_RECEIPT_END:u8=228;
pub const SOURCE_WORD_READY_QUERY:u8=219;
pub const STATE3_QUERY:u8=218;
const _: () = assert!(SOURCE_METER_QUERY != SOURCE_WORD_READY_QUERY
    && SOURCE_METER_QUERY != STATE3_QUERY);
pub const SOURCE_WORD_STEP_QUERY:u8=229;
/// GU conditional framing for one source 0x84. Append the next source
/// continuation inside its success block, once per opcode (including runs
/// of consecutive 0x84), then close with 6f ff. If the producing input is
/// not bound, no dependency may use a stale/native random word.
pub const SOURCE_WORD_STEP_PREFIX:[u8;6]=[0x6f,0,SOURCE_WORD_STEP_QUERY,0x6f,1,1];

fn band_prefix(band:u8)->[u8;6] {
    [0x6f,0,BAND_RECEIPT_BASE+band,0x6f,1,1]
}

#[cfg(feature="build-input")]
include!("weighted_83_receipts.rs");

#[cfg(feature="build-input")]
include!(concat!(env!("OUT_DIR"),"/state3_links.rs"));

#[cfg(feature="build-input")]
include!("state3_link.rs");

#[cfg(feature="build-input")]
pub fn linked_body(program:&mhfz_monster_port::behavior::Program,table:u16)->Option<Vec<u8>> {
    let &(_,source)=STATE3_LINKS.iter().find(|(t,_)|*t==table)?;
    relocate_selector(source, |leaf|{
        let (_,bytes)=crate::pair_inputs::LEAVES.iter().find(|v|v.0==leaf)?;
        u8::try_from(program.macros.iter().position(|code|code.as_slice()==*bytes)?).ok()
    })
}

/// Assemble into the team image only if every referenced leaf matches its
/// actual same-image bytecode. Registration has a separate live-input gate.
#[cfg(feature="build-input")]
pub fn add_state3(program: &mut mhfz_monster_port::behavior::Program) -> Option<u8> {
    use crate::pair_inputs::STATES;
    let mut entries=Vec::new();
    for (index,(table,_)) in STATE3_LINKS.iter().enumerate() {
        let state=STATES.get(index)?;
        if state.table!=*table || state.key!=0 {return None;}
        let Some(main)=state.main else {continue};
        let body=linked_body(program,*table)?;
        if program.states.get(usize::from(main))? != &body {return None;}
        entries.push((u8::try_from(index+1).ok()?,main));
    }
    link_state3(&mut program.states,&mut program.macros,&entries,SOURCE_VALID_TARGET,STATE3_QUERY)
}

include!("../build/t126-inputs/em155-true-selectors/em155-leaf-distance.rs");

include!("leaf_distance_83.rs");
