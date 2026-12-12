//! Vendor HAL loading and the Xiaomi/Goodix `fingerprint_device` ABI.
//!
//! Layout facts (ANALYSIS.md §5/§7), verified against BOTH this daemon's
//! call sites and `fingerprint.goodix_fod.so::open()`:
//! the common part is 0x80 bytes, close is at +0x70, methods start at +0x80.

use std::ffi::CStr;
use std::os::raw::{c_char, c_void};

pub const HARDWARE_MODULE_TAG: u32 = 0x_4d_4f_44_48; // 'H','O','M','T' LE — informational
pub const FINGERPRINT_DEVICE_VERSION_2_1: u32 = 0x201;
pub const FINGERPRINT_HARDWARE_MODULE_ID: &str = "fingerprint";

/// Candidate vendor HAL names, in scan order (ANALYSIS.md §5).
pub const VENDOR_SCAN_LIST: [&str; 5] = [
    "goodix_fod",
    "fpc_fod",
    "goodix_fod6",
    "goodix",
    "fpc",
];

/// Directory search order of `hw_module_exists` (0xd914).
pub const SEARCH_DIRS: [&str; 3] = [
    "/odm/lib64/hw",
    "/vendor/lib64/hw",
    "/system/lib64/hw",
];

#[repr(C)]
pub struct HwModuleMethods {
    /// `int (*open)(const hw_module_t*, const char* id, hw_device_t**)`
    pub open: Option<
        unsafe extern "C" fn(
            *const HwModule,
            *const c_char,
            *mut *mut FingerprintDevice,
        ) -> i32,
    >,
}

#[repr(C)]
pub struct HwModule {
    pub tag: u32,
    pub module_api_version: u16,
    pub hal_api_version: u16,
    pub id: *const c_char,
    pub name: *const c_char,
    pub author: *const c_char,
    pub methods: *const HwModuleMethods,
    pub dso: *mut c_void,
    // reserved[32-7] in the classic layout; size is not relied upon.
    pub reserved: [*mut c_void; 25],
}

impl HwModule {
    pub fn id_str(&self) -> String {
        if self.id.is_null() {
            String::new()
        } else {
            unsafe { CStr::from_ptr(self.id) }.to_string_lossy().into_owned()
        }
    }
}

/// Notification callback from the vendor HAL: `void (*)(const fingerprint_msg_t*)`.
pub type FingerprintNotify = unsafe extern "C" fn(*const FingerprintMsg);

#[repr(C)]
pub struct FingerprintDevice {
    // ---- hw_device_t common (0x00..0x80) ----
    pub tag: u32,                 // +0x00
    pub version: u32,             // +0x04, must be 0x201
    pub module: *const HwModule,  // +0x08
    pub reserved0: [u32; 12],     // +0x10..+0x40 (48 bytes)
    pub reserved1: [u64; 6],      // +0x40..+0x70 (gap observed in both binaries)
    pub close_fn: Option<unsafe extern "C" fn(*mut FingerprintDevice) -> i32>, // +0x70
    pub reserved2: u64,           // +0x78
    // ---- fingerprint methods (+0x80...) ----
    pub set_notify: Option<unsafe extern "C" fn(*mut FingerprintDevice, FingerprintNotify) -> i32>, // +0x80
    pub pre_enroll: Option<unsafe extern "C" fn(*mut FingerprintDevice) -> u64>,                     // +0x88
    pub enroll: Option<
        unsafe extern "C" fn(*mut FingerprintDevice, *const u8, u32, u32) -> i32,
    >, // +0x90
    pub post_enroll: Option<unsafe extern "C" fn(*mut FingerprintDevice) -> i32>,                    // +0x98
    pub get_authenticator_id: Option<unsafe extern "C" fn(*mut FingerprintDevice) -> u64>,          // +0xa0
    pub cancel: Option<unsafe extern "C" fn(*mut FingerprintDevice) -> i32>,                         // +0xa8
    pub enumerate: Option<unsafe extern "C" fn(*mut FingerprintDevice) -> i32>,                      // +0xb0
    pub remove: Option<unsafe extern "C" fn(*mut FingerprintDevice, u32, u32) -> i32>,               // +0xb8
    pub set_active_group:
        Option<unsafe extern "C" fn(*mut FingerprintDevice, u32, *const c_char) -> i32>, // +0xc0
    pub authenticate: Option<unsafe extern "C" fn(*mut FingerprintDevice, u64, u32) -> i32>, // +0xc8
    /// Vendor extension; may be NULL.
    pub ext_cmd: Option<unsafe extern "C" fn(*mut FingerprintDevice, u32, u32) -> i32>, // +0xd0
}

impl FingerprintDevice {
    pub fn version(&self) -> u32 {
        self.version
    }
    pub fn ext_cmd_fn(&self) -> Option<unsafe extern "C" fn(*mut FingerprintDevice, u32, u32) -> i32> {
        self.ext_cmd
    }
    /// Call vendor ext_cmd if present; None when the vendor lacks it
    /// (original logs "this vendor do not support extCmd..." in that case).
    pub fn call_ext_cmd(&self, cmd: u32, param: u32) -> Option<i32> {
        self.ext_cmd.map(|f| unsafe { f(self as *const _ as *mut _, cmd, param) })
    }
}

/// `fingerprint_msg_t` payload (ANALYSIS.md §8).
///
/// The union at +8 holds, per type:
/// - acquired/error: code@+8, vendor@+12
/// - enroll/remove/enumerate: gid@+8, fid@+12, remaining@+16
/// - authenticated: gid@+8, fid@+12, hat[69]@+16 (no remaining field)
#[repr(C)]
pub struct FingerprintMsg {
    pub ty: i32,            // +0x00
    pub _pad: u32,          // +0x04
    pub code_or_gid: u32,   // +0x08: acquired_info / error code / gid
    pub fid_or_vendor: u32, // +0x0c: fid / vendor_code
    pub remaining: u32,     // +0x10 (authenticated: first 4 hat bytes)
    pub hat_tail: [u8; 69], // +0x14.. (authenticated: hat[4..])
}

impl FingerprintMsg {
    pub fn acquired_code(&self) -> i32 {
        self.code_or_gid as i32
    }
    pub fn error_code(&self) -> i32 {
        self.code_or_gid as i32
    }
    pub fn gid(&self) -> u32 {
        self.code_or_gid
    }
    pub fn fid(&self) -> u32 {
        self.fid_or_vendor
    }
    /// Bytes the original forwards as the auth token: msg+0x10 .. +0x55.
    pub fn hat_bytes(&self) -> [u8; 69] {
        let base = self as *const _ as *const u8;
        let mut out = [0u8; 69];
        unsafe {
            std::ptr::copy_nonoverlapping(base.add(0x10), out.as_mut_ptr(), 69);
        }
        out
    }
}

/// `hw_module_exists` (0xd914): writes "<dir>/<id>.<vendor>.so" of the first
/// existing candidate into `out`, 0 on success, -2 (ENOENT) otherwise.
pub fn hw_module_exists(id: &str, vendor: &str, out: &mut String) -> i32 {
    for dir in SEARCH_DIRS {
        let candidate = format!("{}/{}.{}.so", dir, id, vendor);
        if crate::sys::access_path(&candidate, crate::sys::R_OK) {
            *out = candidate;
            return 0;
        }
    }
    -2
}

/// `load` (0xd9e8): dlopen (or SP-HAL loader outside /system), dlsym("HMI"),
/// verify id, stamp `module->dso`.
pub fn load_hal(id: &str, path: &str) -> Result<*const HwModule, i32> {
    let handle = if path.starts_with("/system/") {
        crate::sys::dlopen_path(path)
    } else {
        crate::sys::load_sphal_or_dlopen(path)
    };
    if handle.is_null() {
        crate::alog!(
            crate::sys::LOG_ERROR,
            "mfp_service",
            "load: module={}\n{}",
            path,
            crate::sys::dlerror_str()
        );
        return Err(-22);
    }
    let sym = crate::sys::dlsym_str(handle, "HMI");
    if sym.is_null() {
        crate::alog!(
            crate::sys::LOG_ERROR,
            "mfp_service",
            "load: couldn't find symbol HMI"
        );
        unsafe { crate::sys::dlclose(handle) };
        return Err(-22);
    }
    let module = sym as *const HwModule;
    let module_id = unsafe { (*module).id_str() };
    if module_id != id {
        crate::alog!(
            crate::sys::LOG_ERROR,
            "mfp_service",
            "load: id={} != hmi->id={}",
            id,
            module_id
        );
        unsafe { crate::sys::dlclose(handle) };
        return Err(-22);
    }
    unsafe {
        (*(module as *mut HwModule)).dso = handle;
    }
    crate::alog!(
        2,
        "mfp_service",
        "loaded HAL id={} path={} hmi={:p} handle={:p}",
        id,
        path,
        module,
        handle
    );
    Ok(module)
}

/// `hw_get_module_by_vendor` (0xdbf4).
pub fn hw_get_module_by_vendor(id: &str, vendor: &str) -> Result<*const HwModule, i32> {
    let mut path = String::new();
    if hw_module_exists(id, vendor, &mut path) == 0 {
        crate::alog!(crate::sys::LOG_DEBUG, "mfp_service", "get hal {} ", path);
        load_hal(id, &path)
    } else {
        Err(-2)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::mem::offset_of;

    #[test]
    fn device_offsets_match_both_binaries() {
        assert_eq!(offset_of!(FingerprintDevice, close_fn), 0x70);
        assert_eq!(offset_of!(FingerprintDevice, set_notify), 0x80);
        assert_eq!(offset_of!(FingerprintDevice, pre_enroll), 0x88);
        assert_eq!(offset_of!(FingerprintDevice, enroll), 0x90);
        assert_eq!(offset_of!(FingerprintDevice, post_enroll), 0x98);
        assert_eq!(offset_of!(FingerprintDevice, get_authenticator_id), 0xa0);
        assert_eq!(offset_of!(FingerprintDevice, cancel), 0xa8);
        assert_eq!(offset_of!(FingerprintDevice, enumerate), 0xb0);
        assert_eq!(offset_of!(FingerprintDevice, remove), 0xb8);
        assert_eq!(offset_of!(FingerprintDevice, set_active_group), 0xc0);
        assert_eq!(offset_of!(FingerprintDevice, authenticate), 0xc8);
        assert_eq!(offset_of!(FingerprintDevice, ext_cmd), 0xd0);
    }

    #[test]
    fn module_offsets() {
        assert_eq!(offset_of!(HwModule, id), 8);
        assert_eq!(offset_of!(HwModule, methods), 0x20);
        assert_eq!(offset_of!(HwModule, dso), 0x28);
    }

    #[test]
    fn msg_layout() {
        assert_eq!(offset_of!(FingerprintMsg, code_or_gid), 8);
        assert_eq!(offset_of!(FingerprintMsg, fid_or_vendor), 12);
        assert_eq!(offset_of!(FingerprintMsg, remaining), 16);
    }
}
