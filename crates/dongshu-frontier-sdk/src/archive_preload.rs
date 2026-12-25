//! GU 1.4 game-thread archive pin and species-key readiness.
use core::{ffi::{CStr,c_char},marker::PhantomData,mem::transmute,sync::atomic::{AtomicU32,Ordering}};

#[derive(Debug,PartialEq,Eq,Copy,Clone)]
pub enum Status { Pending, Failed, NoKeys, WaitingKey(u32), FailedKey(u32), Ready }

#[must_use]
pub struct Pin {
    base:u32,
    root:u32,
    thread:PhantomData<*mut ()>,
}

/// # Safety
/// GU 1.4 text base and valid native archive path only. Request, poll and
/// drop on the game thread while the same resource managers are alive.
/// Keep the pin until the last dependent reader has finished.
pub unsafe fn request(base:u32,path:&'static CStr)->Option<Pin>{
    if base==0 || path.to_bytes().is_empty(){return None}
    let manager=unsafe{*((base+0x2126a64) as *const u32)};
    if manager==0{return None}
    let load:unsafe extern "C" fn(u32,usize,*const c_char,u32)->u32=unsafe{transmute(base+0xbcad18)};
    let root=unsafe{load(manager,(base+0x2124df0) as usize,path.as_ptr(),2)};
    if root==0{return None}
    Some(Pin{base,root,thread:PhantomData})
}

impl Pin {
    fn release(&self,r:u32){
        let release:unsafe extern "C" fn(u32)=unsafe{transmute(self.base+0x887660)};
        unsafe{release(r)}
    }

    /// # Safety
    /// Use valid registered GU resource keys for this task, outside the
    /// resource hook and registration locks. Never pass raw path hashes.
    pub unsafe fn poll(&self,keys:&[u32])->Status{
        if keys.is_empty(){return Status::NoKeys}
        let flags=|r:u32| unsafe{AtomicU32::from_ptr((r+80) as *mut u32)}.load(Ordering::Acquire)&0x51;
        match flags(self.root){0=>return Status::Pending,1=>{},_=>return Status::Failed}
        let mgr=unsafe{*((self.base+0x18571e8) as *const u32)};
        if mgr==0{return Status::Pending}
        let get:unsafe extern "C" fn(u32,u32)->u32=unsafe{transmute(self.base+0x152960)};
        for &key in keys {
            let r=unsafe{get(mgr,key)};
            if r==0{return Status::WaitingKey(key)}
            let state=flags(r);
            self.release(r);
            match state {0=>return Status::WaitingKey(key),1=>{},_=>return Status::FailedKey(key)}
        }
        Status::Ready
    }
}

impl Drop for Pin {
    fn drop(&mut self){self.release(self.root)}
}

use mhgu_sdk::monster::{MonsterKind, species::{ResourceSlot, SpeciesManager}};

/// Published row, including inherited retail keys. Never synthesize a key.
///
/// # Safety
/// GU 1.4 text base, compatible team runtime, after species registration
/// and outside any registry callback holding the definitions lock.
pub unsafe fn resource_key(base: u32, kind: MonsterKind, slot: ResourceSlot) -> Option<u32> {
    if base == 0 || slot as usize >= 51 || !SpeciesManager::current()?.is_registered(kind) {
        return None;
    }
    let index: unsafe extern "C" fn(u32) -> u32 = unsafe { transmute(base + 0x50b64) };
    let layout = unsafe { index(kind.0.into()) };
    if layout >= 255 { return None; }
    let root = unsafe { AtomicU32::from_ptr((base + 0x1839618) as *mut u32) }
        .load(Ordering::Acquire);
    if root == 0 { return None; }
    let row = unsafe { AtomicU32::from_ptr((root as *mut u32).add(layout as usize)) }
        .load(Ordering::Acquire);
    if row == 0 { return None; }
    let key = unsafe { *(row as *const u32).add(slot as usize) };
    (key != u32::MAX).then_some(key)
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum QuestError {
    InvalidRequest, Busy, WrongEpoch, Unpublished(usize), RequestFailed,
}

/// One game-thread owner per dependency. Dropping also releases the pin.
#[derive(Default)]
pub struct QuestPin(Option<(QuestKeys, Pin)>);

impl QuestPin {
    pub const fn new() -> Self { Self(None) }

    /// # Safety
    /// Same as request and resource_key. Use a fresh nonzero load generation
    /// before consumers run. Exit or cancel before manager teardown.
    pub unsafe fn begin(&mut self, epoch: u32, base: u32, path: &'static CStr,
        kind: MonsterKind, slots: &[ResourceSlot]) -> Result<(), QuestError> {
        if self.0.is_some() { return Err(QuestError::Busy); }
        if epoch == 0 || slots.is_empty() || slots.len() > 51 {
            return Err(QuestError::InvalidRequest);
        }
        let mut keys = QuestKeys { epoch, values: [0; 51], len: slots.len() };
        for (i, &slot) in slots.iter().enumerate() {
            keys.values[i] = unsafe { resource_key(base, kind, slot) }
                .ok_or(QuestError::Unpublished(i))?;
        }
        let pin = unsafe { request(base, path) }.ok_or(QuestError::RequestFailed)?;
        self.0 = Some((keys, pin));
        Ok(())
    }

    /// # Safety
    /// Same as Pin::poll. Only this generation can access its registered keys.
    pub unsafe fn poll(&self, epoch: u32) -> Result<Status, QuestError> {
        match &self.0 {
            Some((keys, pin)) if epoch == keys.epoch =>
                Ok(unsafe { pin.poll(keys.as_slice()) }),
            _ => Err(QuestError::WrongEpoch),
        }
    }

    /// Both cancellation and normal exit. Stale exits cannot release a new pin.
    pub fn end(&mut self, epoch: u32) -> bool {
        if !matches!(&self.0, Some((keys, _)) if keys.epoch == epoch) { return false; }
        self.0 = None;
        true
    }
}

struct QuestKeys {
    epoch: u32,
    values: [u32; 51],
    len: usize,
}

impl QuestKeys {
    pub fn as_slice(&self) -> &[u32] { &self.values[..self.len] }
}
