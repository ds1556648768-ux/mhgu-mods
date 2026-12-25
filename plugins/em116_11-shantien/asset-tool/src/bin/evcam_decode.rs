use std::{fs,path::PathBuf};
use anyhow::{Context,Result,ensure};
fn main()->Result<()>{
 let mut a=std::env::args_os().skip(1);
 let p=PathBuf::from(a.next().context("original evcam")?);
 let out=PathBuf::from(a.next().context("staged decoded bytes")?);
 let raw=fs::read(p)?;
 let b=mhfz_resource::pac::decode(raw)?;
 ensure!(b.len()==95204 && !out.exists(),"unexpected evcam0008 original data/overwriting");
 fs::write(out,b)?;
 Ok(())
}
