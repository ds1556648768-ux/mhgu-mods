use std::{fs,path::Path};
use anyhow::{Context,Result};
use mhfz_resource::{motion::{MotionArchive,Track},pac,rig::Rig};
fn main()->Result<()> {
    let argv=std::env::args().nth(1).context("original PAC file")?;
    let m=pac::decode(fs::read(Path::new(&argv))?)?;
    let motion=pac::member(&m,2)?;
    let shape=Rig::parse(&pac::member(&pac::member(&m,0)?,1)?)?;
    let a=MotionArchive::from_directory(&motion)?;
    println!("FZ mouth 55 -> rig joint {:?}",shape.by_id.get(&55));
    let root=shape.roots[0];
    let carrier=shape.joints[root].child.context("native carrier")?;
    let old=[49,50,56,151,152,153,160,165,166,171,249,250,256,351,352,353,360,365,366,371];
    let requested=std::env::args().skip(2).map(|s|s.parse::<usize>()).collect::<Result<Vec<_>,_>>()?;
    for slot in if requested.is_empty(){old.to_vec()}else{requested} {
       let Some(m)=a.motion_by_native_id(slot)? else {println!("{slot} empty");continue};
       let group=slot/200;
       let anchors=shape.motion_nodes(root,Some(shape.joints[root].tag)).collect::<Vec<_>>();
       let end=m.tracks.iter().flat_map(|t|t.channels.iter())
         .flat_map(|c| (0..c.native_key_count()).map(|i|c.key(i.into()).map(|p|p.frame())))
         .collect::<Result<Vec<_>,_>>()?.into_iter().fold(0f32,f32::max);
       println!("MOT {slot} channel={group} offset={:x} bytes={} kind={:x} meta={:x}/{:x} max_pose_key={end}",
         m.offset,m.as_bytes().len(),m.header.kind,m.metadata_present,m.metadata);
       if group==0{
          let n=anchors.iter().position(|&i|i==carrier).context("native root order")?;
          profile(&m.tracks[n])?;
       }
    }
    Ok(())
}
fn profile(t:&Track<'_>)->Result<()> {
    for c in &t.channels{
        let Some(axis @ 6..=8)=c.target_slot() else{continue};
        let count=usize::from(c.native_key_count());
        let tail=(0..count).map(|i|c.key(i)).collect::<Result<Vec<_>,_>>()?;
        println!("  carrier axis={axis} encoding={:?} count={count} last={tail:?}",c.encoding());
    }
    Ok(())
}
