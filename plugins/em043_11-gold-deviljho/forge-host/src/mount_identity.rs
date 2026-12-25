//! On-demand, read-only fingerprint of the mounted GU 1.4 enemy ARC. No hooks, no writes.
//! Call once per admitted load/lease, not from each motion frame. Keep None retryable after a real reload.
//! Build-time evidence uses exact deflate streams plus their verified plaintext SHA256. A digest
//! becomes available ONLY after this read of the corresponding live file matched every stream byte.
extern crate alloc;
use alloc::{ffi::CString,format,vec};
use core::{cell::Cell,ffi::{c_char,CStr}};
struct Expected { name:&'static [u8],kind:u32,size_flags:u32,wire:&'static [u8],raw_sha:[u8;32] }
include!("mount_identity_data.rs");
include!("mount_run13.rs");
const HEADER:usize=12;
const STRIDE:usize=80;
const PAGE_ENTRIES:usize=32;
const STREAM_CHUNK:usize=512;
const LIMIT_ENTRIES:usize=4096;
const FILE_LIMIT:u64=64*1024*1024;
const PATH:&str="/nativeNX/arc/enemy/em043_11.arc";
struct File { handle:u32,base:usize,io_failed:Cell<bool> }
macro_rules! readonly_import { ($base:expr,$off:expr,$fn:ty) => {{
    // GU 1.4 ARM32 veneers/ABI copied from upstream plugins/mhgu-sdk-runtime/src/save/fs.rs.
    unsafe{core::mem::transmute::<usize,$fn>($base+$off)}
}} }
impl File {
 fn open(path:&CStr)->Option<Self>{
  let base=forge::mem::text_addr() as usize;if base==0{return None}
  let mut handle=0u32;
  let open=readonly_import!(base,0x13f04b4,extern "C" fn(&mut u32,*const c_char,i32)->u32);
  if open(&mut handle,path.as_ptr(),1)!=0{return None} // OpenMode_Read; never call Write/SetSize
  Some(Self{handle,base,io_failed:Cell::new(false)})
 }
 fn len(&self)->Option<u64>{
  let mut n=0i64;let get=readonly_import!(self.base,0x13f043c,extern "C" fn(&mut i64,u32)->u32);
  if get(&mut n,self.handle)!=0{self.io_failed.set(true);return None}
  u64::try_from(n).ok().filter(|n|*n<=FILE_LIMIT)
 }
 fn exact(&self,off:u64,dst:&mut [u8])->Option<()>{
  let mut n:usize=0;
  let read=readonly_import!(self.base,0x13f0448,extern "C" fn(&mut usize,u32,i64,*mut u8,usize)->u32);
  let rc=read(&mut n,self.handle,i64::try_from(off).ok()?,dst.as_mut_ptr(),dst.len());
  if rc!=0{self.io_failed.set(true);return None} (n==dst.len()).then_some(())
 }
}
impl Drop for File {fn drop(&mut self){let close=readonly_import!(self.base,0x13f046c,extern "C" fn(u32));close(self.handle);}}
fn le32(b:&[u8],i:usize)->Option<u32>{Some(u32::from_le_bytes(b.get(i..i+4)?.try_into().ok()?))}
fn equivalent(a:&[u8],b:&[u8])->bool {
 a.len()==b.len() && a.iter().zip(b).all(|(&x,&y)|{
  let f=|q:u8|if q==b'/'{b'\\'}else{q.to_ascii_lowercase()}; f(x)==f(y)
 })
}
fn signed_path()->Option<CString>{
 let raw=forge::fs::romfs::mount_point();let mount=if raw.is_empty(){"app"}else{raw};
 if mount.len()>32 || !mount.bytes().all(|b|b.is_ascii_alphanumeric()||b==b'_'||b==b'-'){return None}
 CString::new(format!("{mount}:{PATH}")).ok()
}
/// Returns the *plaintext* HDE and HTS digests corresponding to the mounted, byte-identical
/// streams. Also requires the same Commands stream. An independently repacked but equivalent
/// deflate stream is conservatively not admitted; regenerate fingerprints for that package.
pub enum Probe { Unavailable, Mismatch, Verified(([u8;32],[u8;32])) }
pub fn probe()->Probe {
 if !mhgu_sdk::service::on_game_thread(){return Probe::Unavailable}
 let Some(path)=signed_path() else{return Probe::Mismatch};
 let Some(f)=File::open(&path) else{return Probe::Unavailable};
 let result=verify_open(&f);
 match result {Some(v)=>Probe::Verified(v),None if f.io_failed.get()=>Probe::Unavailable,None=>Probe::Mismatch}
}
pub fn verified()->Option<([u8;32],[u8;32])>{match probe(){Probe::Verified(v)=>Some(v),_=>None}}
fn verify_open(f:&File)->Option<([u8;32],[u8;32])>{
 let size=f.len()?;
 let mut h=[0u8;HEADER];f.exact(0,&mut h)?;
 if &h[..4]!=b"ARC\0" || u16::from_le_bytes([h[4],h[5]])!=17 {return None}
 let count=u16::from_le_bytes([h[6],h[7]]) as usize;
 if !(3..=LIMIT_ENTRIES).contains(&count){return None}
 let dir_end=(HEADER+count*STRIDE) as u64;if dir_end>size{return None}
 let mut positions=[None;3];let mut motion=None;let mut buf=vec![0u8;8192];
 for start in (0..count).step_by(PAGE_ENTRIES){
  let len=(count-start).min(PAGE_ENTRIES)*STRIDE;let page=&mut buf[..len];
  f.exact((HEADER+start*STRIDE) as u64,page)?;
  for rec in page.chunks_exact(STRIDE){
   let kind=le32(rec,64)?;let key=&rec[..rec[..64].iter().position(|v|*v==0).unwrap_or(64)];
   if kind==0x76820d81 && equivalent(key,LMT_KEY) {
       let off=u64::from(le32(rec,76)?);
       if motion.is_some()||key!=LMT_KEY||le32(rec,68)? as usize!=LMT_LEN||le32(rec,72)?!=LMT_FLAGS||
          off<dir_end||off.checked_add(LMT_LEN as u64)?>size{return None}motion=Some(off);
   }
   for (which,expected) in EXPECTED.iter().enumerate(){
    if kind!=expected.kind||!equivalent(key,expected.name){continue}
    if key!=expected.name||positions[which].is_some(){return None} // refuse aliases & duplicate IDs
    let n=le32(rec,68)? as usize;let flags=le32(rec,72)?;let off=u64::from(le32(rec,76)?);
    if n!=expected.wire.len()||flags!=expected.size_flags||off<dir_end||off.checked_add(n as u64)?>size{return None}
    positions[which]=Some(off);
   }
  }
 }
 // Do not depend on fixed record indices or original offsets in this scan.
 let mut proof=[[0u8;32];3];
 for (i,expected) in EXPECTED.iter().enumerate(){
  let off=positions[i]?;
  for (j,known) in expected.wire.chunks(STREAM_CHUNK).enumerate(){
   let observed=&mut buf[..known.len()];f.exact(off+(j*STREAM_CHUNK) as u64,observed)?;
   if &*observed!=known{return None}
  }
  proof[i]=expected.raw_sha;
 }
 let motion=motion?;for(i,&want) in BLOCKS.iter().enumerate(){
    let start=i*8192;let n=(LMT_LEN-start).min(8192);let tile=&mut buf[..n];f.exact(motion+start as u64,tile)?;
    if crc32fast::hash(tile)!=want{return None}
 }
 Some((proof[0],proof[1]))
}
