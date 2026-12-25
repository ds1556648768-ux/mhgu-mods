//! Private data only, no scene request. Compose proved stage collision and
//! original placement contracts via the team's ARC and SIS codecs.
use anyhow::{Context,Result,ensure};
use mhgu_resource::{arc::{self,Asset},stage::{STAGE_INFO_SET,SiAreaAppear,SiSpawn,StageInfoSet}};
use std::{collections::BTreeSet,fs,path::PathBuf};

const MAP:u8=71; // existing diagnostic namespace only, never a team allocation
const COLLISION:u32=0x51fc779f;
const COORDS:[([f32;3],u16);3]=[
 ([7947.,0.,9243.2001953125],36772),
 ([7963.,0.,9630.],32782),
 ([8214.599609375,-16.100000381469727,10012.900390625],36800),
];
fn path(area:u8,suffix:&str)->String {
 let n=format!("m{MAP:02}a{area:02}d");
 format!(r"stage\m{MAP:02}d\{n}\{n}{suffix}")
}
fn main()->Result<()>{
 let mut a=std::env::args_os().skip(1);
 let geo=PathBuf::from(a.next().context("three isolated converted geometry ARCs")?);
 let out=PathBuf::from(a.next().context("output folder in separate staging")?);
 ensure!(a.next().is_none()&&!out.exists(),"refusing to overwrite");
 let mut files=Vec::new();
 for i in 0..3 {
   let b=fs::read(geo.join(format!("a{i:02}-geometry-only.arc")))?;
   let names=[r"-a-g00",r"-a-w00",r"-a-g00-shell",r"-a-w00-shell",r"-a-cam"];
   let mut got=BTreeSet::new();
   for e in arc::entries(&b)?.into_iter().filter(|e|e.kind==COLLISION){
      ensure!(names.iter().any(|s|e.name.ends_with(s))&&got.insert(e.name),"mislabelled original collision");
      let v=e.unpack()?;
      ensure!(v.starts_with(b"SBC\xff"),"bad SBC version");
      files.push(Asset{name:e.name.into(),kind:COLLISION,data:v});
   }
   ensure!(got.len()==5,"five collision groups required");

   let (pos,angle)=COORDS[i];
   let mut enters=vec![SiAreaAppear::new(255,pos,angle)];
   // Only the deck key of the real reciprocal volcano placement is
   // established (R42 / GU 500230). No ordinary storm-to-volcano door is
   // manufactured, and cold starts cannot self-arm the scene transition.
   if i==2 {enters.push(SiAreaAppear::new(1,pos,angle));}
   let sis=StageInfoSet{default_spawn:SiSpawn{pos,pad:0,angle},
      acts:vec![],area_moves:vec![],area_appears:enters,sun_shades:vec![]};
   let b=sis.to_bytes();
   let back=StageInfoSet::from_bytes(&b)?;
   ensure!(back.area_moves.is_empty()&&back.default_spawn==sis.default_spawn&&
      back.area_appears==sis.area_appears,"native SIS v6 placement mismatch");
   files.push(Asset{name:path(i as u8,"-info"),kind:STAGE_INFO_SET,data:b});
 }
 let arc=arc::encode(&files)?;
 let re=arc::entries(&arc)?;
 ensure!(re.len()==18,"the projection/queue/parent assets are not in this fragment");
 for (v,b) in files.iter().zip(re){ensure!(v.name==b.name&&v.kind==b.kind&&v.data==b.unpack()?,"archive readback");}
 fs::create_dir_all(&out)?;
 fs::write(out.join("m71-ORIGINAL-PLACEMENTS-AND-COLLISION-STAGING-ONLY.arc"),arc)?;
 let report="3x original place/angle, 3x five collisions. Final only has reciprocal incoming area 1 and default 255. No outgoing SI moves, no parent scene record or UI, no Ready, no registration. Data derived from static PC rows 1186C6C8 / 1186C6F0 / 1186C718 and original GU R46 route.";
 fs::write(out.join("README.txt"),report)?;
 println!("{report}");
 Ok(())
}
