//! The actual native HD common Shantien particle banks and selectors.
use anyhow::{Context,Result,ensure};
use mhfz_resource::{effects::{mesh_bank_assets,particle_proof,half,native::{Compiler,monster_emitters}},fmod::Fmod,pac};
use mhgu_resource::arc;
use std::{fs,path::PathBuf};
fn main()->Result<()>{
 let args=std::env::args_os().skip(1).map(PathBuf::from).collect::<Vec<_>>();
 let (dat,rom,out,original_actions)=match args.as_slice(){
   [dat,rom,out]=>(dat,rom,out,false),
   [dat,rom,out,option] if option.as_os_str()=="--original-actions"=>(dat,rom,out,true),
   _=>anyhow::bail!("dat, native romfs, new isolated output [--original-actions]"),
 };
 ensure!(!out.exists(),"refusing to overwrite");
 let monster=pac::decode(fs::read(dat.join("emmodel-hd/em116-hd.pac"))?)?;
 let banks=pac::member(&monster,5)?;
 let d=pac::member(&banks,0)?;
 let n=half(&d,2)?;
 let mut m=Vec::new();
 for i in 0..n as usize{
   if half(&d,4+i*4)?==1{m.push((half(&d,6+i*4)?,i+1))}
 }
 println!("source em116 slot5 directory {m:?}");
 let player=fs::read(rom.join("nativeNX/arc/player/quest/w00.arc"))?;
 let candidate=arc::entries(&player)?;
 let ns=if original_actions{"shtn_deck_act"}else{"shantien_deck_fz"};
 let mut c=Compiler::new(&candidate,particle_proof(&candidate)?,ns)?;
 let local=pac::member(&pac::member(&monster,3)?,0)?;
 let local=Fmod::parse(&local)?;
 c.use_monster_meshes(local.objects().count());
 let items:&[(u16,&[u16])]=if original_actions{&[(0x411,&[17,18]),(0x415,&[5])]}
     else{&[(0x413,&[5]),(0x415,&[4])]};
 for &(id,variants) in items{
   let index=m.iter().find_map(|&(j,k)|(j==id).then_some(k)).context("source original bank absent")?;
   let bank=pac::member(&banks,index)?;
   let available=monster_emitters(&bank)?;
   println!("source bank {id:#x}, slot {index}, selectors {:?}",available.keys());
   for &v in variants{
      let a=available.get(&v).context("source original selector absent")?;
      c.monster_emitter(&bank,id,v,a.clone()).with_context(||format!("original {id:x}:{v}"))?;
   }
 }
 ensure!(!c.meshes.is_empty(),"empty particle mesh list");
 let mut assets=Vec::new();let local_images=pac::member(&monster,4)?;
 if c.meshes.range(..0x8000).next().is_some(){
   assets.extend(mesh_bank_assets(&local,&local_images,&mut c,ns,None,&mut String::new(),0..0x8000)?);
 }
 if c.meshes.range(0x8000..).next().is_some(){
   let common=pac::decode(fs::read(dat.join("effect.bin"))?)?;
   let geom=pac::member(&pac::member(&common,0)?,0)?;
   let images=pac::member(&common,1)?;
   assets.extend(mesh_bank_assets(&Fmod::parse(&geom)?,&images,&mut c,ns,None,&mut String::new(),0x8000..0x10000)?);
 }
 let (new_assets,routes)=c.finish();
 ensure!(routes.len()==if original_actions{12}else{8}&&routes.chunks_exact(4).all(|v|u16::from_le_bytes([v[2],v[3]])>0),"empty original effect route");
 assets.extend(new_assets);
 let packed=arc::encode(&assets)?;
 let read=arc::entries(&packed)?;
 ensure!(read.len()==assets.len());
 for (x,y) in assets.iter().zip(&read){ensure!(x.kind==y.kind&&x.name==y.name&&x.data==y.unpack()?,"effect ARC member mismatch");}
 fs::create_dir_all(out)?;
 fs::write(out.join(format!("{ns}.STAGING-ONLY.arc")),packed)?;
 fs::write(out.join("routes.bin"),&routes)?;
 println!("{ns}: routes {routes:?}, objects {}",assets.len());
 Ok(())
}
