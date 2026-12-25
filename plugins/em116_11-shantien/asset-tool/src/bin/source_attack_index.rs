use std::{fs,path::Path};
use anyhow::{Context,Result};
use mhfz_resource::{motion::MotionArchive,pac};
fn main()->Result<()> {
 let p=std::env::args().nth(1).context("source")?;
 let m=pac::decode(fs::read(Path::new(&p))?)?;
 let n=u32::from_le_bytes(m[..4].try_into()?) as usize;
 for k in 0..n {
  let Some(mem)=pac::optional_member(&m,k)? else{continue};
  println!("PAC {k} {} {:02x?}",mem.len(),&mem[..mem.len().min(30)]);
  if k==6 { if let Some(dest)=std::env::args().nth(2) {fs::write(dest,&mem)?;} }
  if k==2 {
   let a=MotionArchive::from_directory(&mem)?;
   for slot in [13,26,36,55,57,58,63,64,80,81,82,83,84,85,87,88,89,101,103,105,106,107,111,112,113,114,115,136,151,152,155,165,166,171,203,226,303,305,306,307,311,312,313,314,315,351] {
    let Some(m)=a.motion_by_native_id(slot)? else {continue};
    let end=m.tracks.iter().flat_map(|t|t.channels.iter()).flat_map(|c|(0..c.native_key_count()).map(|i|c.key(i.into()).map(|p|p.frame()))).collect::<Result<Vec<_>,_>>()?.into_iter().fold(0f32,f32::max);
    println!("MOT {slot} offset={:x} size={} meta={:x}/{:x} end={end} tracks={}",m.offset,m.as_bytes().len(),m.metadata_present,m.metadata,m.tracks.len());
   }
  }
 }
 Ok(())
}
