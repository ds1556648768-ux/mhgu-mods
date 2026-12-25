//! GU 1.4 nn::fs imports. FileHandle is one ARM word. File offsets are aligned i64s.
use alloc::{format, string::String, vec, vec::Vec};
use core::ffi::{CStr, c_char};

pub(super) type Result<T> = core::result::Result<T, String>;
const PATH_NOT_FOUND: u32 = 0x202;
const RESULT_MASK: u32 = 0x3fffff;

macro_rules! import {
    ($offset:expr, $signature:ty) => {
        core::mem::transmute::<usize, $signature>(forge::mem::text_addr() as usize + $offset)
    };
}

fn check(code: u32, operation: &str, path: &CStr) -> Result<()> {
    if code == 0 {
        Ok(())
    } else {
        Err(format!("{operation} {path:?} rc={code:#010x}"))
    }
}

struct File(u32);

impl File {
    fn open(path: &CStr, mode: i32) -> Result<Option<Self>> {
        let mut handle = 0;
        let code = unsafe {
            import!(
                0x13f04b4,
                extern "C" fn(&mut u32, *const c_char, i32) -> u32
            )(&mut handle, path.as_ptr(), mode)
        };
        if code & RESULT_MASK == PATH_NOT_FOUND {
            return Ok(None);
        }
        check(code, "open", path)?;
        Ok(Some(Self(handle)))
    }
}

impl Drop for File {
    fn drop(&mut self) {
        unsafe { import!(0x13f046c, extern "C" fn(u32))(self.0) };
    }
}

pub(crate) fn read(path: &CStr, limit: usize) -> Result<Option<Vec<u8>>> {
    let Some(file) = File::open(path, 1)? else {
        return Ok(None);
    };
    let mut size = 0i64;
    let code =
        unsafe { import!(0x13f043c, extern "C" fn(&mut i64, u32) -> u32)(&mut size, file.0) };
    check(code, "size", path)?;
    if !(0..=limit as i64).contains(&size) {
        return Err(format!("size {path:?} bytes={size} limit={limit}"));
    }
    let mut bytes = vec![0; size as usize];
    let mut count = 0;
    let code = unsafe {
        import!(
            0x13f0448,
            extern "C" fn(&mut usize, u32, i64, *mut u8, usize) -> u32
        )(&mut count, file.0, 0, bytes.as_mut_ptr(), bytes.len())
    };
    check(code, "read", path)?;
    if count != bytes.len() {
        return Err(format!("read {path:?} bytes={count} expected={size}"));
    }
    Ok(Some(bytes))
}

pub(super) fn remove(path: &CStr) -> Result<()> {
    let code = unsafe { import!(0x13f0424, extern "C" fn(*const c_char) -> u32)(path.as_ptr()) };
    if code & RESULT_MASK == PATH_NOT_FOUND {
        return Ok(());
    }
    check(code, "delete", path)
}

pub(super) fn write_in_place(path: &CStr, bytes: &[u8]) -> Result<()> {
    let file = match File::open(path, 2)? {
        Some(file) => {
            let code = unsafe {
                import!(0x13f04c0, extern "C" fn(u32, i64) -> u32)(file.0, bytes.len() as i64)
            };
            check(code, "set_size", path)?;
            file
        }
        None => {
            let code = unsafe {
                import!(0x13f04a8, extern "C" fn(*const c_char, i64) -> u32)(
                    path.as_ptr(),
                    bytes.len() as i64,
                )
            };
            check(code, "create", path)?;
            File::open(path, 2)?.ok_or_else(|| format!("open created {path:?} missing"))?
        }
    };
    // nn::fs::WriteOption::Flush. The result includes flushing the written bytes.
    let code = unsafe {
        import!(
            0x13f0454,
            extern "C" fn(u32, i64, *const u8, usize, &u32) -> u32
        )(file.0, 0, bytes.as_ptr(), bytes.len(), &1)
    };
    check(code, "write+flush", path)
}

pub(crate) fn commit(mount: &CStr) -> Result<()> {
    let code = unsafe { import!(0x13f0db4, extern "C" fn(*const c_char) -> u32)(mount.as_ptr()) };
    if code != 0 && (code & 0x1ff) == 2 {
        let desc = (code >> 9) & 0x1fff;
        // Horizon OS FS ResultMountNameNotFound (6001) or ResultUnsupportedOperation (6300..=6399):
        // redirected/plain mounts do not require CommitSaveData.
        if desc == 6001 || (6300..=6399).contains(&desc) {
            return Ok(());
        }
    }
    check(code, "commit", mount)
}


pub(crate) fn supported() -> bool {
    let b=forge::mem::text_addr();
    [(0x13f0424,0xe5bcfe24),(0x13f04b4,0xe5bcfdc4),(0x13f046c,0xe5bcfdf4),(0x13f043c,0xe5bcfe14),
     (0x13f0448,0xe5bcfe0c),(0x13f04c0,0xe5bcfdbc),(0x13f04a8,0xe5bcfdcc),
     (0x13f0454,0xe5bcfe04),(0x13f0db4,0xe5bcf7c4)].into_iter().all(|(o,t)|
        unsafe{((b+o) as *const [u32;3]).read_volatile()}==[0xe28fc604,0xe28cca47,t])
}
