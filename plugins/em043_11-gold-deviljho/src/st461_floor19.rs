// Read original MHFCN st461 Entry[2].member1 HITS only. Collision tags are neither texture nor GU surface IDs.
// Common source floor: upward native HITS planes, including slopes and equal
// boundary witnesses. Accept only when every geometrically possible surface
// has the same proven source tag and height and one actual containment exists.
// Conditional/ambiguous layers and a disagreeing mounted GU floor stay unknown.
use super::*;
include!("st461_ground19_data.rs");
#[inline] fn u16le(n:usize)->Option<usize>{Some(u16::from_le_bytes(HITS.get(n..n+2)?.try_into().ok()?) as usize)}
#[inline] fn u32le(n:usize)->Option<u32>{Some(u32::from_le_bytes(HITS.get(n..n+4)?.try_into().ok()?))}
#[inline] fn float(n:usize)->Option<f32>{Some(f32::from_bits(u32le(n)?))}
#[inline(never)]
fn facet(x:f32,z:f32)->Option<(u16,f32)>{
 if !((8.0..20_032.).contains(&x)&&(8.0..20_032.).contains(&z)){return None}
 let cell=((x/501.) as usize)*40+(z/501.) as usize;
 let start=u32le(20+4*cell)? as usize;let end=u32le(24+4*cell)? as usize;
 if start>end || end>10_579{return None}
 const IDS:usize=20+4*1601;const TRI:usize=(IDS+2*10_579+3)&!3;
 let mut found=None;let mut exact=false;
 for j in start..end {
    let id=u16le(IDS+2*j)?;if id>=2611{return None}
    let m=TRI+44*id;let ny=float(m+32)?;if ny<=0.{continue}
    let p=[(float(m+4)?,float(m+8)?),(float(m+12)?,float(m+16)?),(float(m+20)?,float(m+24)?)];
    let mut pos=false;let mut neg=false;let mut strict_pos=false;let mut strict_neg=false;
    for k in 0..3{let (ax,az)=p[k];let(bx,bz)=p[(k+1)%3];let(dx,dz)=(bx-ax,bz-az);
       let signed=dx*(z-az)-dz*(x-ax);
       let fuzz=0.004*(libm::fabsf(dx)+libm::fabsf(dz)+1.);
       if !signed.is_finite()||!fuzz.is_finite(){return None}
       if signed>fuzz{pos=true}else if signed< -fuzz{neg=true}
       if signed>0.{strict_pos=true}else if signed<0.{strict_neg=true}
    }
    if pos&&neg{continue}
    let attr=u32le(m)?;
    // Original HITS plane is stored after (x,z)*3: nx=28, ny=32,
    // nz=36, plane=40. We do not replace it with a GU material ID.
    let (nx,ny,nz,d)=(float(m+28)?,float(m+32)?,float(m+36)?,float(m+40)?);
    if !matches!(attr,0|0x10100|0x10200|0x10400)||![nx,ny,nz,d].iter().all(|f|f.is_finite())||!(ny>0.){return None}
    let y= -(nz*z+nx*x+d)/ny;if !y.is_finite(){return None}
    let tag=(attr>>16) as u16;
    if let Some((prev_tag,prev_y))=found {
       // Equal shared edges/slope junctions have one original tag and one
       // geometric plane height. Distinct elevations never guess a floor.
       if tag!=prev_tag||libm::fabsf(y-prev_y)>0.004{return None}
    }else{found=Some((tag,y));}
    if !(strict_pos&&strict_neg){exact=true;}
 }
 if exact{found}else{None}
}
#[inline(never)]
pub(super) fn classified(c:&MonsterContext<'_>,at:[f32;3])->Option<(u16,f32)>{
 if !at.iter().all(|v|v.is_finite()) || !c.locally_owned() || c.character().area()!=1 || c.health().0==0{return None}
 let t=crate::pair_spawn_host::admitted_attempt(c)?;
 if crate::fan55917::form11_ordinary(c,t)!=Some(true){return None}
 let (tag,y)=facet(at[0]+8044.,at[2]+8600.)?;
 // Source tags come only from HITS. A matching height returned by GU is a second check, never the source tag.
 let yn=c.character().floor_at([at[0],at[1].max(y)+16.,at[2]])?;
 (yn.is_finite() && libm::fabsf(yn-y)<=0.125).then_some((tag,y))
}
// Ordinary motion and ground FX require the prior positive material domain.
// Corpse v688 may also consume an independently proven zero tag, as a real
// negative source predicate. Do not expose that negative as a material.
pub(super) fn surface(c:&MonsterContext<'_>,at:[f32;3])->Option<(u16,f32)>{classified(c,at).filter(|(tag,_)|*tag!=0)}
#[inline(never)]
pub(super) fn at_takeoff(c:&MonsterContext<'_>,at:[f32;3])->Option<(u16,f32)>{
 let (tag,y)=surface(c,at)?;
 (tag==1 && libm::fabsf(at[1]-y)<=0.125).then_some((tag,y))
}
