//! Original st344 local effect, using the team compiler and source PAC members.
//! This archive is optional and never owns damage, particles never set Ready.
use anyhow::{Context,Result,ensure};
use mhfz_resource::{effects::{mesh_bank_assets,particle_proof,half,native::{Compiler,monster_emitters}},fmod::Fmod,pac};
use mhgu_resource::arc;
use std::{fs,path::PathBuf};
fn main()->Result<()> {
 let args=std::env::args_os().skip(1).map(PathBuf::from).collect::<Vec<_>>();
 let [dat,rom,out]=args.as_slice() else{anyhow::bail!("dat, native romfs, new isolated output")};
 ensure!(!out.exists(),"refusing to overwrite");
 let stage=pac::decode(fs::read(dat.join("stage/st344.pac"))?)?;
 let scene=pac::member(&stage,31)?;
 let local=pac::member(&scene,5)?;
 let stage_geo=pac::member(&local,1)?;
 let stage_geo=Fmod::parse(&stage_geo)?;
 let stage_images=pac::member(&local,3)?;
 let packs=pac::member(&local,5)?;
 let directory=pac::member(&packs,0)?;
 ensure!(half(&directory,0)?==1&&half(&directory,2)?==3&&half(&directory,4)?==1&&half(&directory,6)?==0x42f);
 ensure!(half(&directory,12)?==1&&half(&directory,14)?==0x13a9);
 let player=fs::read(rom.join("nativeNX/arc/player/quest/w00.arc"))?;
 let candidate=arc::entries(&player)?;
 let ns="shantien_st344_fz";
 let mut c=Compiler::new(&candidate,particle_proof(&candidate)?,ns)?;
 c.use_monster_meshes(stage_geo.objects().count());
 for (idx,id,s) in [(1,0x42f,7),(3,0x13a9,6)] {
   let raw=pac::member(&packs,idx)?;
   let available=monster_emitters(&raw)?;
   c.monster_emitter(&raw,id,s,available.get(&s).with_context(||format!("original {id:#x}:{s}"))?.clone())?;
 }

 let mut assets=mesh_bank_assets(&stage_geo,&stage_images,&mut c,ns,None,&mut String::new(),0..0x8000)?;
 if c.meshes.range(0x8000..).next().is_some(){
   let common=pac::decode(fs::read(dat.join("effect.bin"))?)?;
   let geo=pac::member(&pac::member(&common,0)?,0)?;
   let images=pac::member(&common,1)?;
   assets.extend(mesh_bank_assets(&Fmod::parse(&geo)?,&images,&mut c,ns,None,&mut String::new(),0x8000..0x10000)?);
 }
 let (more,routes)=c.finish();
 ensure!(routes.len()==8&&routes.chunks_exact(4).all(|p|u16::from_le_bytes(p[2..].try_into().unwrap())>0),"no original emitter");
 assets.extend(more);
 let encoded=arc::encode(&assets)?;
 let read=arc::entries(&encoded)?;
 ensure!(read.len()==assets.len());
 for (a,b) in assets.iter().zip(&read){ensure!(a.name==b.name&&a.kind==b.kind&&a.data==b.unpack()?);}
 fs::create_dir_all(out)?;
 fs::write(out.join("shantien_st344_fz.STAGING-ONLY.arc"),&encoded)?;
 fs::write(out.join("routes.bin"),&routes)?;
 eprintln!("st344 31/5/5/{{1,3}}, 0x42f:7 + 0x13a9:6: {routes:?}, {} ARC members",read.len());
 Ok(())
}
