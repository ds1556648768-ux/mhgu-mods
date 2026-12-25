//! Route policy. Use native GU spawn tables for placement and stage transfer receipts for promotion.
pub struct Route {pub map:u8,pub room:u8,pub arena:u8,pub one_way:bool}
impl Route{
    pub fn matches(&self,map:u8,quest:u32,allowed:&[u32])->bool{map==self.map && allowed.contains(&quest)}
    pub fn door(&self,from:u8,to:u8)->bool{
        (from==self.room && to==self.arena) || (!self.one_way && from==self.arena && to==self.room)
    }
    pub fn respawn(&self,cart:bool,from:u8,to:u8,player:Option<u8>)->Option<u8>{
        (cart && from==self.arena && to==0 && player==Some(self.arena)).then_some(self.room)
    }
    pub fn arrival(&self,cart:bool,requested:u32,previous:u8,current:u8,next:u8)->Option<u32>{
        (cart && requested==0 && next==self.room &&
          (current==self.arena || current==self.room && previous==self.arena)).then_some(self.room as u32)
    }
}

/// Tests an XZ point against an open rectangle after shrinking all four edges.
/// Bounds are [xmin, xmax, zmin, zmax]. Y is ignored, and points on an
/// inset edge are outside. Use a nonnegative inset for inward offsets.
pub const fn inside_xz(position: [f32; 3], bounds: [f32; 4], inset: f32) -> bool {
    let [x, _, z] = position;
    let [xmin, xmax, zmin, zmax] = bounds;
    xmin + inset < x && x < xmax - inset && zmin + inset < z && z < zmax - inset
}
