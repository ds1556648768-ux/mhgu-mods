//! T156 virtual deck HUD. A frame from GU's actual rendered viewport is captured
//! for each shot. No monster position enters the camera, stick or shell direction.
use mhgu_sdk::monster::context::MonsterContext;
pub(crate) const WIDTH:f32=1280.; pub(crate) const HEIGHT:f32=720.;
pub(crate) const CX:f32=640.; pub(crate) const CY:f32=HEIGHT*0.5;
pub(crate) const RX:f32=8.*(WIDTH/640.); pub(crate) const RY:f32=5.*(HEIGHT/448.);
type V=[f32;3];
fn add(a:V,b:V)->V{core::array::from_fn(|i|a[i]+b[i])}
fn sub(a:V,b:V)->V{core::array::from_fn(|i|a[i]-b[i])}
fn scale(a:V,s:f32)->V{a.map(|x|x*s)}
fn dot(a:V,b:V)->f32{super::dot(a,b)}
fn cross(a:V,b:V)->V{[a[1]*b[2]-a[2]*b[1],a[2]*b[0]-a[0]*b[2],a[0]*b[1]-a[1]*b[0]]}
fn norm(a:V)->f32{libm::sqrtf(dot(a,a))}
fn finite(a:V)->bool{a.into_iter().all(f32::is_finite)}
fn unit(a:V)->Option<V>{let k=norm(a); (k.is_finite()&&k>0.00001).then(||scale(a,1./k))}
fn interp(a:V,b:V,t:f32)->V{add(a,scale(sub(b,a),t))}
fn ndc(x:f32,y:f32)->[f32;2]{[2.*x/WIDTH-1.,1.-2.*y/HEIGHT]}
const EDGE:[[f32;2];4]=[[CX,CY-RY],[CX+RX,CY],[CX,CY+RY],[CX-RX,CY]];
// MHF HD camera callback 108262D0 subtype2, selected by 10A829E0 for
// source action states 36/7A. 1135AE50 converts c6a to b96 (±10deg).
// 10826707 -> 10826900, 10004F80 then D3DXVec3TransformNormal of
// exact subtype2 row 11A4F510: eye [0,150,-50], target [0,0,-1000].
// The common 150 height is world-up, not rotated. Native normal FOV 45°.
pub(crate) const SOURCE_FOV:f32=45.;
pub(crate) fn source_pose(position:V,yaw:u16,pitch:i8)->Option<(V,V,V)>{
 if !finite(position)||!(-100..=100).contains(&pitch){return None}
 let b96=(f32::from(pitch)*0.01f32*10.0f32*65536.0f32*0.0027777778450399637f32+0.5f32)as i16;
 let p=f32::from(b96)*9.58738019107841e-05f32;
 let y=f32::from(yaw)*9.58738019107841e-05f32;
 let f=unit([libm::cosf(p)*libm::sinf(y),libm::sinf(p),libm::cosf(p)*libm::cosf(y)])?;
 let anchor=add(position,[0.,150.,0.]);
 Some((add(anchor,scale(f,50.)),add(anchor,scale(f,1000.)),f))
}
#[derive(Clone,Copy)]pub(crate) struct Sight{origin:V,f:V,ray:[V;4],planes:[V;4],clip:[[f32;4];3],size:[i32;2]}
pub(crate) fn certify(eye:V,source_forward:V,v:[f32;16],p:[f32;16],size:[i32;2])->Option<Sight>{
 if !v.into_iter().chain(p).all(f32::is_finite)||[v[3],v[7],v[11],v[15]]!=[0.,0.,0.,1.]||size.into_iter().any(|s|s<=0){return None}
 let view_eye:V=core::array::from_fn(|i|v[i]*eye[0]+v[i+4]*eye[1]+v[i+8]*eye[2]+v[i+12]);
 if !view_eye.into_iter().all(|x|x.abs()<=0.05){return None}
 let f=unit(source_forward)?;
 let camera_f:V=core::array::from_fn(|i|v[i]*f[0]+v[i+4]*f[1]+v[i+8]*f[2]);
 if camera_f[0].abs()>0.0001||camera_f[1].abs()>0.0001||camera_f[2].abs()<0.9999{return None}
 let m:[f32;16]=core::array::from_fn(|j|{let k=j%4;let c=(j/4)*4;(0..4).map(|i|p[k+4*i]*v[c+i]).sum()});
 Sight::from_wire(eye,f,[0,1,3].map(|i|[m[i],m[i+4],m[i+8],m[i+12]]),size)
}
#[derive(Clone,Copy)]struct Slice{origin:V,f:V,normals:[V;4],lo:f32,hi:f32,v:[V;8]}
impl Sight{
 pub(super) fn eye(&self)->V{self.origin}
 pub(super) fn axis(&self)->V{self.f}
 pub(super) fn wire(&self)->([[f32;4];3],[i32;2]){(self.clip,self.size)}
 pub(super) fn from_wire(origin:V,forward:V,clip:[[f32;4];3],size:[i32;2])->Option<Self>{
  if !finite(origin)||!finite(forward)||!clip.iter().flatten().all(|x|x.is_finite())||size.into_iter().any(|n|n<=0||n>65535){return None}
  let source=unit(forward)?;
  // Original view axis and physical projectile axis are distinct. Verify the
  // source camera apex and real depth direction; derive actual screen rays
  // from the rendered matrix, not from the projectile or a fabricated offset.
  let eye_clip=clip.map(|r|r[0]*origin[0]+r[1]*origin[1]+r[2]*origin[2]+r[3]);
  if !eye_clip.into_iter().all(|v|v.abs()<=0.1){return None}
  let xyz=|r:[f32;4]|[r[0],r[1],r[2]];
  let w=unit(xyz(clip[2]))?;
  if dot(w,source)<0.99999{return None}
  let raw=unit(cross(xyz(clip[0]),xyz(clip[1])))?;
  let f=if dot(raw,source)<0.{scale(raw,-1.)}else{raw};
  if dot(f,source)<=0.{return None}
  let xy=|q:V|->Option<[f32;2]>{let w=clip.map(|r|r[0]*q[0]+r[1]*q[1]+r[2]*q[2]+r[3]);if !w.into_iter().all(f32::is_finite)||w[2]<=0.{return None}Some([w[0]/w[2],w[1]/w[2]])};
  let same=|p:V,x:f32,y:f32|{let n=ndc(x,y);xy(p).is_some_and(|s|(s[0]-n[0]).abs()<=2./size[0]as f32&&(s[1]-n[1]).abs()<=2./size[1]as f32)};
  for d in [500.,2000.]{if !same(add(origin,scale(f,d)),CX,CY){return None}}
  let mut ray=[[0.;3];4];let mut planes=[[0.;3];4];
  for(i,[x,y])in EDGE.into_iter().enumerate(){let n=ndc(x,y);let a=core::array::from_fn(|j|clip[0][j]-n[0]*clip[2][j]);let b=core::array::from_fn(|j|clip[1][j]-n[1]*clip[2][j]);let axis=unit(cross(a,b))?;let denom=dot(axis,f);if !denom.is_finite()||denom.abs()<0.001{return None}ray[i]=scale(axis,1./denom);
    for d in [500.,2000.]{if !same(add(origin,scale(ray[i],d)),x,y){return None}}
  }
  for i in 0..4{let n=unit(cross(ray[i],ray[(i+1)%4]))?;planes[i]=if dot(n,f)<0.{scale(n,-1.)}else{n};}
  Some(Self{origin,f,ray,planes,clip,size})
 }
 // Exact rendered pixel predicate as a final check; no outer bounding box, padded
 // body center, nearest actor, or positive screen tolerance admits an outside hit.
 pub(super) fn contains(&self,p:V)->bool{
  let w=self.clip.map(|r|r[0]*p[0]+r[1]*p[1]+r[2]*p[2]+r[3]);
  if !w.into_iter().all(f32::is_finite)||w[2]<=0.{return false}
  let dx=(WIDTH*0.5*(1.+w[0]/w[2])-CX).abs()/RX;let dy=(HEIGHT*0.5*(1.-w[1]/w[2])-CY).abs()/RY;
  dx+dy<=1.
 }
 fn slice(self,p:V,q:V)->Option<Slice>{
  let lo=dot(sub(p,self.origin),self.f).max(0.001);let hi=dot(sub(q,self.origin),self.f);if !lo.is_finite()||!hi.is_finite()||hi<=lo{return None}
  Some(Slice{origin:self.origin,f:self.f,normals:self.planes,lo,hi,v:core::array::from_fn(|i|scale(self.ray[i%4],if i<4{lo}else{hi}))})
 }
}
const FACES:[[usize;3];12]=[[0,1,2],[0,2,3],[4,6,5],[4,7,6],[0,1,5],[0,5,4],[1,2,6],[1,6,5],[2,3,7],[2,7,6],[3,0,4],[3,4,7]];
fn point_tri(p:V,a:V,b:V,c:V)->V{
 let ab=sub(b,a);let ac=sub(c,a);let ap=sub(p,a);let d1=dot(ab,ap);let d2=dot(ac,ap);if d1<=0.&&d2<=0.{return a}
 let bp=sub(p,b);let d3=dot(ab,bp);let d4=dot(ac,bp);if d3>=0.&&d4<=d3{return b}
 let vc=d1*d4-d3*d2;if vc<=0.&&d1>=0.&&d3<=0.{return interp(a,b,d1/(d1-d3))}
 let cp=sub(p,c);let d5=dot(ab,cp);let d6=dot(ac,cp);if d6>=0.&&d5<=d6{return c}
 let vb=d5*d2-d1*d6;if vb<=0.&&d2>=0.&&d6<=0.{return interp(a,c,d2/(d2-d6))}
 let va=d3*d6-d5*d4;if va<=0.&&d4>=d3&&d5>=d6{return interp(b,c,(d4-d3)/((d4-d3)+(d5-d6)))}
 let denom=va+vb+vc;if denom==0.{return a}add(a,add(scale(ab,vb/denom),scale(ac,vc/denom)))
}
// Both segments closed. Returns closest point on body axis and on volume edge.
fn segments(a:V,b:V,c:V,d:V)->(V,V){
 let u=sub(b,a);let v=sub(d,c);let w=sub(a,c);
 let aa=dot(u,u);let e=dot(v,v);let f=dot(v,w);let mut s;let mut t;
 if aa<=1e-12{s=0.; t=if e>1e-12{(f/e).clamp(0.,1.)}else{0.};}
 else{let cc=dot(u,w);if e<=1e-12{t=0.;s=(-cc/aa).clamp(0.,1.);}
 else{let bb=dot(u,v);let dd=aa*e-bb*bb;s=if dd.abs()>1e-10*aa*e{((bb*f-cc*e)/dd).clamp(0.,1.)}else{0.};
 t=(bb*s+f)/e;if t<0.{t=0.;s=(-cc/aa).clamp(0.,1.)}else if t>1.{t=1.;s=((bb-cc)/aa).clamp(0.,1.)}}}
 (interp(a,b,s),interp(c,d,t))
}
impl Slice{
 fn distances(&self,p:V)->[f32;6]{[dot(self.normals[0],p),dot(self.normals[1],p),dot(self.normals[2],p),dot(self.normals[3],p),dot(self.f,p)-self.lo,self.hi-dot(self.f,p)]}
 fn witness(&self,a:V,b:V,r:f32,mut visible:impl FnMut(V)->bool)->Option<V>{
  let a=sub(a,self.origin);let b=sub(b,self.origin);let da=self.distances(a);let db=self.distances(b);let mut near=0f32;let mut far=1f32;let mut axis=true;
  for i in 0..6{let x=da[i];let y=db[i];if x.max(y)< -r{return None}if x<0.&&y<0.{axis=false}else if x<0.{near=near.max(x/(x-y))}else if y<0.{far=far.min(x/(x-y))}}
  let mut accept=|p:V|{let world=add(self.origin,p);
    // The witness itself is inside both the authorized screen volume and the
    // actual BDD body, not merely an off-screen primitive's projected centre.
    if finite(p)&&self.distances(p).into_iter().all(|x|x>=-0.00001)&&visible(world){Some(world)}else{None}};
  if axis&&near<=far{for t in [near,0.5*(near+far),far]{if let Some(v)=accept(interp(a,b,t)){return Some(v)}}}
  let r2=r*r;
  for t in FACES{let [p,q,u]=t.map(|i|self.v[i]);
   for x in [a,b]{let y=point_tri(x,p,q,u);let z=sub(x,y);if dot(z,z)<=r2{if let Some(v)=accept(y){return Some(v)}}}
   for (x,y) in [(p,q),(q,u),(u,p)]{let (i,j)=segments(a,b,x,y);let z=sub(i,j);if dot(z,z)<=r2{if let Some(v)=accept(j){return Some(v)}}}
  }None
 }
}
#[derive(Clone,Copy)]struct Form{index:u8,joint:u16,part:u8,kind:u8,r:f32,a:V,b:V}
include!("binder_bdd_r77.rs");
#[derive(Clone,Copy)]pub(crate) struct Contact{pub row:u8,pub part:u8,pub point:V}
#[derive(Clone,Copy,Default)]pub(crate) struct Gate{pub seen:u32,pub behind:u32,pub gated:u32,pub cinema:u32}
fn world(m:[f32;16],p:V)->V{core::array::from_fn(|i|m[12+i]+p[0]*m[i]+p[1]*m[4+i]+p[2]*m[8+i])}
pub(crate) fn contact(ctx:&MonsterContext<'_>,sight:Sight,prev:V,next:V,g:&mut Gate)->Option<Contact>{
 let actor=ctx.character();let region=actor.area();
 if region!=1||mhgu_sdk::scene::Scene::active_area()!=Some(region)||!actor.has_model()||
    !(4..=11).any(|i|actor.draw_group_visible(i))||
    unsafe{crate::rd::<u32>(crate::runtime::entry(0x21270e0))}==0{g.gated+=1;return None}
 let scl=actor.scale();if !scl.into_iter().all(|v|v.is_finite()&&v>0.)||(scl[0]-scl[1]).abs()>0.01||(scl[0]-scl[2]).abs()>0.01{g.gated+=1;return None}
 let slice=sight.slice(prev,next)?;
 let mut joint=u16::MAX;let mut transform=None;
 let mut cache=[([0f32;3],false);24];let mut saved=0usize;let mut cursor=0usize;
 for row in FORMS{
  if joint!=row.joint{joint=row.joint;transform=actor.joint_transform(joint).filter(|m|m.iter().all(|x|x.is_finite())&&m[15]>0.);}
  let Some(m)=transform else{continue};let a=world(m,row.a);let b=if row.kind==0{a}else{world(m,row.b)};
  if let Some(point)=slice.witness(a,b,row.r*scl[0],|point|{
    if !sight.contains(point){return false}
    if let Some((_,prior))=cache[..saved].iter().find(|(q,_)|*q==point){return *prior}
    g.seen+=1;
    // GU's stock actor segment query 004A2AA0 uses layers 0x10, base mask 0x40;
    // the imported deck's native floor probe (landing::floor) uses its floor layer.
    // Do not count a target on the other side of either registered surface.
    let occluded=[(0x10,0x40),(1,0x02000000)].into_iter().any(|(layer,mask)|
      mhgu_sdk::stage::trace_segment(region,sight.origin,point,layer,mask).is_some());
    if occluded{g.behind+=1}
    cache[cursor]=(point,!occluded);saved=(saved+1).min(cache.len());cursor=(cursor+1)%cache.len();!occluded
  }){return Some(Contact{row:row.index,part:row.part,point})}
 }None
}
