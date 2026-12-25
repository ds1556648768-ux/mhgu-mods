use anyhow::{ensure,Result};
use mhfz_monster_port::{behavior::{Source,Program,emc_selector},Extensions};

#[allow(dead_code)]
mod hd {
    include!("../../../src/source_ai.rs");
    pub fn tables()->&'static [[[u8;32];5];51] { &SOURCE_TABLES }
}

fn prepare(src:&Source<'_>)->Result<Program>{
    let limits=src.distances(4)?;
    ensure!(limits==[800.,1500.,3000.,5000.],"HD/Vita distance mismatch {limits:?}");
    let mut program=Program::default();
    // R30 delegates four states to native A3. Keep one RNG owner. GU
    // selector slots are local to each table, never global HD macro IDs.
    program.states=vec![vec![0xa3,0x73,0xff,0xff];4];
    program.bindings.push_str("// T156-BEGIN\n");
    program.bindings.push_str(&format!("pub(crate) const LIMITS:[f32;4]={limits:?};\n"));
    for bands in hd::tables() {
        let (_,order)=emc_selector(&limits,bands)?;
        let mut expected=Vec::new();
        for &m in bands.iter().flatten() {
            ensure!(hd::plan(m).is_some(),"unknown macro {m}");
            if !expected.contains(&m){expected.push(m)}
        }
        ensure!(order==expected,"GU selector changed macro order");
    }
    program.bindings.push_str(&std::fs::read_to_string(std::env::var("T156_BINDINGS")?)?);
    program.bindings.push_str("// T156-END\n");
    Ok(program)
}
fn appearance(src:&mhfz_monster_port::appearance::Source<'_>)->Result<mhfz_monster_port::appearance::Plan>{
    use mhfz_monster_port::appearance::{BreakReward,PartBreak,Plan};
    let rows=src.break_rows(0x825838c4,5)?;
    ensure!(rows==[(0,2,1),(1,2,2),(2,1,3),(3,1,4),(5,2,5)],"unexpected em116 break table");
    let mut plan=Plan::default();
    plan.breaks=rows.into_iter().map(|(part,count,_)|PartBreak{part,count,reward:BreakReward::None}).collect();
    Ok(plan)
}
fn main()->Result<()> {
    mhfz_monster_port::run(Extensions{appearance:Some(appearance),behavior:Some(prepare),..Default::default()})
}
