use clap::Parser;
use std::path::PathBuf;

#[derive(Parser)]
struct Cli {
    #[arg(long)]
    dat:PathBuf,
    #[arg(long)]
    romfs:PathBuf,
    #[arg(long)]
    output:PathBuf,
    /// Reuse the already converted MOD/MRL/TEX and real SIS/SBC fragments.
    /// This emits native-named archive inputs, not a registered map.
    #[arg(long,requires="common")]
    converted:Option<PathBuf>,
    #[arg(long,requires="converted")]
    common:Option<PathBuf>,
}
#[allow(dead_code)]
mod team {
    include!(concat!(env!("OUT_DIR"),"/team_stage.rs"));
    include!(concat!(env!("OUT_DIR"),"/project_stage_lighting.rs"));
    // Diagnostic world frame is unscaled original X/Z; these are the proven
    // native PC arrival rows, not portable GU exits or generated portals.
    const AREAS: [(u16,[f32;3],u16);3]=[
      (342,[7947.,0.,9243.2001953125],36772),
      (343,[7963.,0.,9630.],32782),
      (344,[8214.599609375,-16.100000381469727,10012.900390625],36800),
    ];
    fn raw_collision(pac:&StagePac,stem:&str,prefix:&str,output:&mut Vec<Asset>)->Result<()>{
     const KIND:u32=0x51fc779f;
     let include=|t:&mhfz_resource::hits::HitsTriangle|!t.is_abyss_catch()&&non_degenerate(&t.vertices);
     let mut ground=Vec::new();let mut shell_ground=Vec::new();let mut cam=Vec::new();
     for t in pac.ground_hits.triangles.iter().filter(|t|include(t)&&t.normal[1]>0.25) {
      let stage_index=match t.surface_kind(){2=>1,4=>2,6=>3,_=>0};
      let v=t.vertices;
      ground.push(StageCollisionTriangle{v,stage_index,surface_attr:GROUND_SURFACE_ATTR});
      shell_ground.push(StageCollisionTriangle{v,stage_index:0,surface_attr:GROUND_SURFACE_ATTR});
      cam.push(StageCollisionTriangle{v,stage_index:0,surface_attr:CAMERA_SURFACE_ATTR});
     }
     let wall:Vec<_>=pac.wall_hits.triangles.iter().filter(|t|include(t)).map(|t|StageCollisionTriangle{
       v:t.vertices,stage_index:0,surface_attr:WALL_SURFACE_ATTR}).collect();
     cam.extend(wall.iter().map(|t|StageCollisionTriangle{v:t.v,stage_index:0,surface_attr:CAMERA_SURFACE_ATTR}));
     ensure!(!ground.is_empty()&&!wall.is_empty(),"no native ground/wall triangles");
     // This preview intentionally does not flood-fill +/-10000 around
     // (0,0), which would clip the original unshifted ship/camp east edge.
     // Do not mistake this preview for later gameplay-ready nav or props.
     for (name,v,rows) in [
      ("g00",ground.as_slice(),&[GROUND_STAGE_STONE,GROUND_STAGE_DIRT,GROUND_STAGE_GRASS,GROUND_STAGE_WOOD][..]),
      ("w00",wall.as_slice(),&[WALL_STAGE][..]),
      ("g00-shell",shell_ground.as_slice(),&[SHELL_GROUND_STAGE][..]),
      ("w00-shell",wall.as_slice(),&[SHELL_WALL_STAGE][..]),
      ("cam",cam.as_slice(),&[CAMERA_STAGE][..]),
     ] {
       output.push(Asset{name:format!(r"{prefix}\collision\{stem}-a-{name}"),kind:KIND,data:sbc::build_sbc_multi(v,rows)?});
     }
     println!("native_hits ground={} wall={} camera={}",ground.len(),wall.len(),cam.len());
     Ok(())
    }
    pub fn pack_area_inputs(c:super::Cli,converted:&std::path::Path,common:&std::path::Path)->Result<()> {
     ensure!(!c.output.exists(),"refuse to overwrite existing candidate");
     let native=c.romfs.join("nativeNX");
     let m71="m71";
     let all_common=read_arc(common)?;
     ensure!(all_common.len()==18,"expected the three-area original placement/collision proof");
     let mut ready=Vec::new();
     for (id,(source,_,_)) in AREAS.into_iter().enumerate(){
      let stem=format!("m71a{id:02}d");
      let prefix=format!(r"stage\m71d\{stem}");
      let room=read_arc(&converted.join(format!("a{id:02}-geometry-only.arc")))?;
      // Read the current original PAC for environmental data only.
      let pac=StagePac::parse(fs::read(c.dat.join(format!("stage/st{source}.pac")))?)?;
      let area=usize::from(id!=0);
      let rig=read_arc(&native.join(format!("arc/stage/m02d/a{area:02}.arc")))?
          .into_iter().find(|a|a.kind==SCENE_DRAW_LIST&&a.name.ends_with("-f")).context("actual native actor-lighting rig")?;
      for old in room.iter().filter(|a|a.kind==0x51fc779f){
       ensure!(all_common.iter().any(|a|a.name==old.name&&a.kind==old.kind&&a.data==old.data),"different converted source collision");
      }
      let info=all_common.iter().filter(|a|a.kind==STAGE_INFO_SET&&a.name.starts_with(&prefix)).collect::<Vec<_>>();
      ensure!(info.len()==1,"one real SIS per scene");
      let placement=StageInfoSet::from_bytes(&info[0].data)?;
      ensure!(placement.area_moves.is_empty(),"ordinary door must not be inferred from collapse");
      let mut visual:Vec<_>=room.into_iter().filter(|a|matches!(a.kind,MODEL|MATERIAL|TEXTURE)).collect();
      let map_key=format!(r"{prefix}\{stem}");
      ensure!([MODEL,MATERIAL].into_iter().all(|k|visual.iter().filter(|a|a.kind==k&&a.name==map_key).count()==1),
              "expected canonical scene model/material");
      visual.push(lighting(&pac,&stem,&prefix,&rig.data,id==0)
          .with_context(||format!("source st{source} ColorFog from existing stage adapter"))?);
      ready.push((id,source,visual));
     }
     let mut parent=Vec::new();
     for mut a in read_arc(&native.join("arc/stage/m16d/m16d.arc"))?{
      // Native engine camp item model/material/texture bank, not a port of
      // facilities. No foreign room walls, ambient sound, events or BGM.
      if !a.name.contains("m16d-item"){continue}
      a.name=rename_stage_path(&a.name,71);
      if a.kind==MATERIAL{a.data=retarget_fixed_ascii(a.data,&[("m16",m71)])?}
      parent.push(a);
     }
     ensure!(!parent.is_empty(),"native stage parent item bank");
     let archive=|path:&std::path::Path,entries:&[Asset]|->Result<()>{
       write_arc(path,entries)?;
       let back=read_arc(path)?;
       ensure!(back.len()==entries.len()&&back.iter().zip(entries).all(|(a,b)|a.name==b.name&&a.kind==b.kind&&a.data==b.data),
               "native-named ARC readback {}",path.display());
       Ok(())
     };
     for (id,source,assets) in ready{
      archive(&c.output.join(format!("arc/stage/m71d/a{id:02}.arc")),&assets)?;
      println!("st{source} / GU area {id}: {} visual and native actor-lighting records",assets.len());
     }
     archive(&c.output.join("arc/stage/m71d/m71d.arc"),&parent)?;
     archive(&c.output.join("common-parts/m71-sis-sbc.arc"),&all_common)?;
     println!("canonical area and parent item archives verified; no map registration, navigation, stage interaction, or cross-scene claim");
     Ok(())
    }
    pub fn preview(c:super::Cli)->Result<()> {
     if let (Some(converted),Some(common))=(c.converted.clone(),c.common.clone()){
        return pack_area_inputs(c,&converted,&common);
     }
     ensure!(!c.output.exists(),"refuse to overwrite existing candidate");
     let native=c.romfs.join("nativeNX");
     let a=read_arc(&native.join("arc/stage/m16d/a00.arc"))?;
     let b=read_arc(&native.join("arc/stage/m02d/a00.arc"))?;
     let lit=a.iter().find(|x|x.kind==MATERIAL&&x.name.ends_with("m16a00d")).context("native GU lit MRL")?;
     let unlit=b.iter().find(|x|x.kind==MATERIAL&&x.name.ends_with("m02a00d")).context("native GU unlit MRL")?;
     let plants=[lit.data.as_slice(),unlit.data.as_slice()];
     for (area,(stage,pos,yaw)) in AREAS.into_iter().enumerate(){
      let raw=fs::read(c.dat.join(format!("stage/st{stage}.pac"))).with_context(||format!("stage/st{stage}.pac"))?;
      let pac=StagePac::parse(raw)?;
      let map=71;
      let stem=format!("m{map:02}a{area:02}d");
      let dir=format!(r"stage\m{map:02}d\{stem}");
      let floor=snap_floor_y(&pac.ground_hits,pos[0],pos[2],&stem)?;
      let mut assets=convert_stage_area_visuals(&pac,map,area as u8,[0.;3],&plants)?;
      ensure!(assets.iter().any(|x|x.kind==MODEL)&&assets.iter().any(|x|x.kind==MATERIAL),"no converted model/material {stem}");
      raw_collision(&pac,&stem,&dir,&mut assets)?;
      let file=c.output.join(format!("a{area:02}-geometry-only.arc"));
      write_arc(&file,&assets)?;
      let back=read_arc(&file)?;
      ensure!(back.len()==assets.len()&&back.iter().zip(&assets).all(|(x,y)|x.kind==y.kind&&x.name==y.name&&x.data==y.data),"ARC roundtrip {stem}");
      println!("original_st={stage} area={area} authored={pos:?} angle={yaw} open_y={floor} ARC_members={} no_SIS",assets.len());
     }
     Ok(())
    }
}
fn main()->anyhow::Result<()> {
    team::preview(Cli::parse())
}
