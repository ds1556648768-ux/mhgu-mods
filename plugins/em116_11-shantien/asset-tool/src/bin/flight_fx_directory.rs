use anyhow::Result;
use mhfz_resource::{effects::native::monster_emitters,pac};
use std::{env,fs};
fn n(b:&[u8])->u32{b.get(..4).map(|x|u32::from_le_bytes(x.try_into().unwrap())).unwrap_or(u32::MAX)}
fn path(b:&[u8],ids:&[usize]){
 let r=n(b);
 let mut p=String::new();
 for k in ids{p+=&format!("/{k}")}
 print!("{p} {} bytes {:02x?} ",b.len(),&b[..b.len().min(16)]);
 if let Ok(tab)=monster_emitters(b){
   let keys=tab.keys().copied().collect::<Vec<_>>();
   println!("candidate groups {} 0x411={} 0x415={} first {:02x?}",keys.len(),tab.contains_key(&0x411),tab.contains_key(&0x415),&keys[..keys.len().min(15)]);
 }else{println!()}
 if ids.len()>3||r==0||r>350||4+(r as usize)*8>b.len(){return;}
 for i in 0..r as usize{
  if let Ok(Some(child))=pac::optional_member(b,i){let mut a=ids.to_vec();a.push(i);path(&child,&a);}
 }
}
fn main()->Result<()>{
 for p in env::args().skip(1){
  println!("{p}");
  let d=pac::decode(fs::read(p)?)?;
  path(&d,&[]);
 }
 Ok(())
}
