use std::{collections::BTreeMap,fs,path::PathBuf};
use mhfz_resource::{stage::StagePac,pac};
fn main()->anyhow::Result<()> {
    let dat=PathBuf::from(std::env::args_os().nth(1).expect("Proven Frontier dat root"));
    for stage in 342..=344 {
        let raw=fs::read(dat.join(format!("stage/st{stage}.pac")))?;
        let decoded=pac::decode(raw.clone())?;
        let entries=u32::from_le_bytes(decoded[..4].try_into()?) as usize;
        let st=StagePac::parse(raw)?;
        println!("original_st={stage} count={entries}");
        for i in 0..entries {
            if let Some(b)=pac::optional_member(&decoded,i)? {
                println!("PAC {i}: {}B {:?}",b.len(),b[..b.len().min(16)].iter().map(|b|format!("{b:02x}")).collect::<Vec<_>>());
            }
        }
        for (kind,hits) in [("wall",&st.wall_hits),("floor",&st.ground_hits)] {
            let mut groups=BTreeMap::new();
            for (i,t) in hits.triangles.iter().enumerate() {
                let v=groups.entry(t.attr).or_insert(Vec::new());v.push(i);
                if t.cond_group()!=0 {
                    println!("candidate_cond {kind} i={i} attr={:08x} vert={:?}",t.attr,t.vertices);
                }
            }
            println!("{kind} flags groups {:?}",groups.into_iter().map(|(a,v)|(format!("{a:08x}"),v.len())).collect::<Vec<_>>());
        }
        if let Some(n)=st.nso_bundle {
            for p in n.placements {
                 println!("placed NSO {} coordinates {:?} flags {:?}",p.nso_id,p.pos,p.flags);
            }
        }
    }
    Ok(())
}
