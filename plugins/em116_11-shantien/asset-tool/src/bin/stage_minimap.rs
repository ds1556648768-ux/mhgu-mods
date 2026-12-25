use std::{fs,path::PathBuf};
use anyhow::{Context, Result, ensure};
use mhfz_resource::{image,stage::read_map_txb_png};
use mhgu_resource::{arc::{self,Asset,TEXTURE},stage::{GUI_RESOURCE,retarget_fixed_ascii},tex};
fn main()->Result<()> {
 let mut cli=std::env::args_os().skip(1).map(PathBuf::from);
 let source=cli.next().context("original map.txb, --native-details or --source-overview")?;
 if source.as_os_str()=="--source-overview" {
  let txb=cli.next().context("original map.txb")?;
  let out=cli.next().context("output original overview input directory")?;
  ensure!(cli.next().is_none(),"unexpected source-overview argument");
  return preserve_overview_input(&txb,&out)
 }
 if source.as_os_str()=="--native-details" {
  let native=cli.next().context("retail nativeNX")?;
  let team=cli.next().context("existing installed team m70 nativeNX for locale/path evidence")?;
  let art=cli.next().context("original converted area-art directory")?;
  let out=cli.next().context("output input-only staging directory")?;
  ensure!(cli.next().is_none(),"unexpected native-details argument");
  return pack_native_details(&native,&team,&art,&out)
 }
 let frozen=cli.next().context("frozen volcano reference")?;
 let out=cli.next().context("new output directory, not live ROMFS")?;
 ensure!(!out.exists(),"refuse overwrite");
 let base=fs::read(frozen)?;
 let entries=arc::entries(&base)?;
 let atlas=image::decode(&read_map_txb_png(&fs::read(source)?,42)?)?;
 ensure!(atlas.width==512 && atlas.height==256,"unknown index42 dimensions");
 let half=|x:usize| -> Result<Vec<u8>> {
     let data: Vec<u8>=atlas.rgba.chunks_exact(512*4).flat_map(|r|r[x*4..(x+256)*4].iter().copied()).collect();
     tex::rgba8_unmipped(256,256,&data)
 };
 let template=entries.iter().find(|e|e.kind==TEXTURE&&e.name.contains("m71a02dn")).context("R45 TEX")?.unpack()?;
 let right=half(256)?;
 println!("frozen right tile matches exact source: {}",right==template);
 if right!=template {
  let diff=right.iter().zip(&template).filter(|(a,b)|a!=b).count();
  println!("source at variance, raw bytes differ: {} of {};",diff,template.len());
  // Verify identical visible pixels; some historical conversion simply canonicalized RGB=0 where alpha is already zero.
  let result=right.get(24..).zip(template.get(24..)).context("TEX payload length")?;
  ensure!(right[..24]==template[..24]&&result.0.len()==result.1.len(),"layout differs from frozen R45");
  let count=result.0.chunks_exact(4).zip(result.1.chunks_exact(4))
           .filter(|(a,b)|a!=b && (a[3]!=0||b[3]!=0)).count();
  ensure!(count==0,"R45 has {} visible differences; inspect conversion before authoring the left tile",count);
 }
 let left=half(0)?;
 fs::create_dir(&out)?;
 for i in [0,1,2] {
  let tag=format!("m71a{i:02}dn");
  let tex=if i==2 {&template} else {&left};
  let mut assets=Vec::new();
  for e in &entries {
    if !e.name.contains("m71a02dn") {continue} // shared icons are not duplicated and remain separate
    let data=match e.kind {
        TEXTURE=>tex.clone(),
        GUI_RESOURCE=>retarget_fixed_ascii(e.unpack()?,&[("m71a02dn",&tag)])?,
        _=>anyhow::bail!("wrong localized child type"),
    };
    assets.push(Asset{name:e.name.replace("m71a02dn",&tag),kind:e.kind,data});
  }
  ensure!(assets.len()==2,"native area-only requires own GUI and TEX");
  let b=arc::encode(&assets)?;
  let output=arc::entries(&b)?;
  ensure!(output.len()==assets.len(),"asset list length");
  for (output,expected) in output.iter().zip(&assets) {
      ensure!(output.name==expected.name&&output.kind==expected.kind&&output.unpack()?==expected.data,"area ARC roundtrip");
  }
  // The same authored internal atlas was observed under the GU JPN lookup.
  // Additional locale outer paths must be end-to-end confirmed at runtime.
  fs::write(out.join(format!("a{i:02}-SOURCE-ART-ONLY.arc")),b)?;
  println!("area {i}, native 2-entry GUI/TEX, {:?}, no shared map or GUI test",assets[0].name);
 }
 Ok(())
}
// Independent detail only. Common map HUD and m71 registration are separate.
fn pack_native_details(native:&std::path::Path,team:&std::path::Path,art:&std::path::Path,out:&std::path::Path)->Result<()> {
 ensure!(!out.exists(),"refuse overwrite");
 let eng_icon_tex=r"eng\GUI\99_texture\map\HD_map_icon_GSM_NOMIP";
 let eng_icon_gui=r"eng\GUI\01_quest\map\map_icon";
 let detail_path=|map:u8,area:u8,lang:&str|format!("{lang}/arc/stage/mapUI/m{map:02}d/a{area:02}_ui_{lang}.arc");
 let mut bundles=Vec::new();
 // Both the retail map and the installed team converter use canonical
 // English inner GUI paths under these exact three outer locales. Other
 // Western resource keys differ in this base; do not assume aliases.
 for lang in ["eng","chS","chT"] {
  let retail=fs::read(native.join(detail_path(16,0,lang)))?;
  let precedent=fs::read(team.join(detail_path(70,0,lang)))?;
  let ret=arc::entries(&retail)?;
  let old=arc::entries(&precedent)?;
  for (map,rows) in [(16,&ret),(70,&old)] {
   let expected=format!(r"eng\GUI\01_quest\map\m{map:02}\m{map:02}a00dn");
   ensure!(rows.iter().any(|e|e.name==expected&&e.kind==GUI_RESOURCE),"no matching {lang} retail/team English inner path");
  }
  let common_icons=[
   (eng_icon_tex,TEXTURE),
   (eng_icon_gui,GUI_RESOURCE)
  ].into_iter().map(|(name,kind)| {
       let asset=ret.iter().find(|e|e.name==name&&e.kind==kind).context("native minimap icons")?;
       let sample=old.iter().find(|e|e.name==name&&e.kind==kind).context("team keeps native icons")?;
       let data=asset.unpack()?;
       ensure!(data==sample.unpack()?,"installed team icon differs from native");
       Ok(Asset{name:name.to_owned(),kind,data})
   }).collect::<Result<Vec<_>>>()?;
  for area in 0..3 {
   let src=fs::read(art.join(format!("a{area:02}-SOURCE-ART-ONLY.arc")))?;
   let source=arc::entries(&src)?;
   let tex=format!(r"eng\GUI\99_texture\map\HD_m71a{area:02}dn_BM_NOMIP");
   let gui=format!(r"eng\GUI\01_quest\map\m71\m71a{area:02}dn");
   ensure!(source.len()==2,"source detail arc has a non-detail resource");
   let mut parts:Vec<Asset>=common_icons.iter().map(|e| Asset{name:e.name.clone(),kind:e.kind,data:e.data.clone()}).collect();
   for (name,kind) in [(tex.as_str(),TEXTURE),(gui.as_str(),GUI_RESOURCE)] {
    let e=source.iter().find(|e|e.name==name&&e.kind==kind).context("missing source-matched canonical detail")?;
    parts.push(Asset{name:name.into(),kind,data:e.unpack()?});
   }
   let bytes=arc::encode(&parts)?;
   let rb=arc::entries(&bytes)?;
   ensure!(rb.len()==4,"outer localized detail member count");
   for (a,b) in rb.iter().zip(&parts) {
    ensure!(a.kind==b.kind&&a.name==b.name&&a.unpack()?==b.data,"changed source texture/GUI payload");
   }
   bundles.push((detail_path(71,area,lang),bytes,gui));
  }
 }
 for (path,b,key) in bundles {
  let path=out.join(path);
  fs::create_dir_all(path.parent().context("native detail parent")?)?;
  fs::write(&path,&b)?;
  ensure!(fs::read(&path)?==b,"native detail file readback");
  println!("{} : 4 native records, {}",path.display(),key);
 }
 Ok(())
}

// The original 512x256 atlas holds two 256x256 panels. Preserve it
// before GU HUD projection is known: do not stretch, crop or bind a key.
fn preserve_overview_input(map:&std::path::Path,out:&std::path::Path)->Result<()> {
 ensure!(!out.exists(),"refuse overwrite");
 let png=read_map_txb_png(&fs::read(map)?,42)?;
 let original=image::decode(&png)?;
 ensure!((original.width,original.height)==(512,256),"unknown source overview dimensions");
 let converted=tex::rgba8_unmipped(512,256,&original.rgba)?;
 ensure!(converted.starts_with(b"TEX\0")&&converted.len()==24+512*256*4,
         "GU one-mip overview texture layout");
 fs::create_dir(&out)?;
 for (name,bytes) in [("map42-original-atlas.png",png),("map42-original-atlas.tex",converted)]{
  let path=out.join(name);
  fs::write(&path,&bytes)?;
  ensure!(fs::read(&path)?==bytes,"original overview input readback");
 }
 println!("preserved full original map.txb[42] 512x256 and its GU TEX conversion; no GU overview registration");
 Ok(())
}
