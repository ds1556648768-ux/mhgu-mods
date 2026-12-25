// Machine-generated original vslot family. See stride14_source.py.
pub(crate) const WALK_FIRST:f32=0.;pub(crate) const WALK_LAST:f32=60.;pub(crate) const STEER_UNTIL:f32=60.;
pub(crate) fn profile(s:(u8,u8))->Option<(u8,f32,i8,Option<f32>)>{Some(match s{
(1,8)=>(36,1.0f32,2,None),
(1,9)=>(37,1.0f32,2,None),
(1,21)=>(34,1.0f32,4,Some(-10.0f32)),
(1,22)=>(34,1.0f32,4,Some(-18.0f32)),
(1,23)=>(34,1.0f32,4,Some(-26.0f32)),
(3,43)=>(52,1.0f32,4,None),
(3,44)=>(41,1.0f32,4,None),
(3,80)=>(52,1.0f32,4,None),
(3,81)=>(41,1.0f32,4,None),
_=>return None,})}
