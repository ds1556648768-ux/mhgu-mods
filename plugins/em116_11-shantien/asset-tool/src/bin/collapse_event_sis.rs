//! Offline native codec only. This archive cannot be a walking exit: its
//! resource belongs to the isolated, opt-in software event, not the map SIS.
use anyhow::{Context,Result,ensure};
use mhgu_resource::{arc::{self,Asset},stage::{STAGE_INFO_SET,SiAreaMove,SiSpawn,StageInfoSet}};
use std::{fs,path::PathBuf};

fn main()->Result<()>{
 let mut args=std::env::args_os().skip(1);
 let out=PathBuf::from(args.next().context("new staging output directory")?);
 ensure!(args.next().is_none()&&!out.exists(),"refusing overwrite");
 let edge=StageInfoSet{default_spawn:SiSpawn{pos:[0.;3],pad:0,angle:0},
     acts:vec![],area_moves:vec![SiAreaMove::new(2,[0.;3],1.,1.)],
     area_appears:vec![],sun_shades:vec![]};
 let data=edge.to_bytes();
 let read=StageInfoSet::from_bytes(&data)?;
 ensure!(read==edge,"source-side event resource changed in packing");
 let kind=STAGE_INFO_SET;
 let item=Asset{name:r"stage\shantien_collapse_private\event_sis".into(),kind,data};
 let raw=arc::encode(std::slice::from_ref(&item))?;
 let items=arc::entries(&raw)?;
 ensure!(items.len()==1&&items[0].name==item.name&&items[0].kind==kind&&items[0].unpack()?==item.data,
   "ARC must carry only the event-local rStageInfoSet instance");
 fs::create_dir_all(&out)?;
 fs::write(out.join("shantien_collapse_private.STAGING-ONLY.arc"),raw)?;
 fs::write(out.join("README.txt"),"This is a GU runtime transport adapter, NOT a recovered Frontier portal. Its coordinates are an inactive placeholder within its separately typed event-only object; the object is never installed as any area's ordinary SIS. Full stock request selects actual active hunter only after the authenticated original terminal. No prod mount, Ready, actor or stage asset.")?;
 Ok(())
}
