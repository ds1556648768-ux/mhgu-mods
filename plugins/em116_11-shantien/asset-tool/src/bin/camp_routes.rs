//! Original camp exits share a cylinder. The runtime chooses only one destination.
use anyhow::{Result,ensure};
use mhgu_resource::stage::{AreaInfo,StageInfoSet,SiAreaMove,SiAreaAppear};
use std::{fs,path::PathBuf};

// Intersect the packed GU floor at the source XZ without snapping or
// rewriting authored heights. Multiple surfaces may overlap in camp.
fn floors(mesh:&mhgu_resource::sbc::DecodedSbc, x:f32,z:f32)->Vec<f32>{
    let mut heights=Vec::new();
    for face in &mesh.faces{
        if face.normal[1]<=0.25 {continue}
        let [a,b,c]=face.vertex_indices.map(|i|mesh.vertices[i as usize]);
        let cross=|u:f32,v:f32,w:f32,t:f32|u*t-v*w;
        let det=cross(b[0]-a[0],b[2]-a[2],c[0]-a[0],c[2]-a[2]);
        if det.abs()<1e-5 {continue}
        let u=cross(x-a[0],z-a[2],c[0]-a[0],c[2]-a[2])/det;
        let v=cross(b[0]-a[0],b[2]-a[2],x-a[0],z-a[2])/det;
        if u>=0. && v>=0. && u+v<=1. {
            heights.push(a[1]+u*(b[1]-a[1])+v*(c[1]-a[1]));
        }
    }
    heights.sort_by(f32::total_cmp);
    heights.dedup();
    heights
}

fn main()->Result<()> {
    let dir=PathBuf::from(std::env::args_os().nth(1).unwrap());
    let descriptor=fs::read(dir.join("area.bin"))?;
    let map=AreaInfo::from_bytes(&descriptor)?;
    ensure!(map.areas.len()==3 && map.to_bytes()==descriptor);
    let mut original=Vec::new();
    let mut ground=Vec::new();
    for area in 0..3 {
        let data=fs::read(dir.join(format!("a{area}.sis")))?;
        let sis=StageInfoSet::from_bytes(&data)?;
        ensure!(sis.to_bytes()==data && sis.area_moves.is_empty());
        ensure!(sis.area_appears.iter().any(|a|a.from_area==255));
        ensure!(!sis.area_appears.iter().any(|a|a.from_area==0));
        let mesh=mhgu_resource::sbc::decode_sbc(&fs::read(dir.join(format!("a{area}.sbc")))?)?;
        let [x,_,z]=sis.default_spawn.pos;
        println!("default{area} {:?}",floors(&mesh,x,z));
        ground.push(mesh);
        original.push(sis);
    }
    let gates=fs::read(dir.join("23585d0.gates"))?;
    ensure!(gates.len()==104 && gates[4..36]==gates[56..88]);
    for (i,g) in gates.chunks_exact(52).enumerate(){
        let word=|n:usize|u16::from_le_bytes(g[n..n+2].try_into().unwrap());
        let num=|n:usize|f32::from_le_bytes(g[n..n+4].try_into().unwrap());
        let area=i+1;
        ensure!(word(0)==342+area as u16 && word(2)==256<<i);
        if i==0 {
            println!("trigger {:?}",floors(&ground[0],num(4),num(12)));
            println!("camp_max {}",ground[0].bbox.max[1]);
            let walls=mhgu_resource::sbc::decode_sbc(&fs::read(dir.join("a0-wall.sbc"))?)?;
            let mut heights=Vec::new();
            for [x,y,z] in walls.vertices {
                if (x-num(4)).powi(2)+(z-num(12)).powi(2)<=num(16).powi(2){
                    heights.push(y);
                }
            }
            let source=mhfz_resource::stage::StagePac::parse(fs::read(std::env::args_os().nth(2).unwrap())?)?;
            let mut attrs=std::collections::BTreeMap::new();
            let mut special=Vec::new();
            for t in &source.wall_hits.triangles{
                if t.vertices.iter().any(|[x,_,z]|(x-num(4)).powi(2)+(z-num(12)).powi(2)<=num(16).powi(2)){
                    *attrs.entry(t.attr).or_insert(0u32)+=1;
                    if t.attr==0x0902 {special.push(t.vertices);}
                }
            }
            println!("source_wall_0902 {:?}",special);
            println!("source_wall_attrs {:?}",attrs.into_iter().map(|(a,n)|[a,n]).collect::<Vec<_>>());
            let high=source.ground_hits.triangles.iter().filter(|t|!t.is_abyss_catch()&&t.normal[1]>0.25)
                .flat_map(|t|t.vertices).map(|v|v[1]).fold(f32::NEG_INFINITY,f32::max);
            println!("source_floor_max {}",high);
            heights.sort_by(f32::total_cmp);
            heights.dedup();
            println!("wall_vertex_y {:?}",heights);
        }
        println!("arrival{area} {:?}",floors(&ground[area],num(36),num(44)));
        let mut camp=original[0].clone();
        let mut target=original[area].clone();
        // HD 10B4AFD7..10B4B0A6 uses bottom Y. GU centers its capsule.
        // The task condition word is not a GU link flag.
        camp.area_moves.push(SiAreaMove::new(area as u8,[num(4),num(8)+num(20)*0.5,num(12)],num(16),num(20)));
        target.area_appears.push(SiAreaAppear::new(0,[num(36),num(40),num(44)],word(48).wrapping_add(0x4000)));
        for (slot,sis) in [(0,camp),(area,target)] {
            let bytes=sis.to_bytes();
            ensure!(StageInfoSet::from_bytes(&bytes)?==sis);
            fs::write(dir.join(format!("to{area}-a{slot}.sis")),bytes)?;
        }
    }
    Ok(())
}
