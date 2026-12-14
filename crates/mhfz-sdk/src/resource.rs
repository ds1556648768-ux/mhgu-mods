//! Archive routes for converted weapon resources.

use core::ffi::CStr;
use mhgu_sdk::archive::{self, Route};

pub fn bind_weapon_archive(namespace: &'static CStr, archive: &'static CStr) -> bool {
    archive::bind(Route {
        namespace,
        archive,
        dependency: Some(c"arc\\frontier\\common"),
    })
}
