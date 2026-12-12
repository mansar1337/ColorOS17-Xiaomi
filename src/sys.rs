//! Platform FFI: libc/liblog/libcutils on Android, reasonably-behaved
//! host fallbacks on Linux (so the pure logic is testable on x86_64).
//!
//! Only the pieces the original daemon used are declared:
//!   property_get / property_set / property_get_bool   (libcutils)
//!   __android_log_print                               (liblog)
//!   android_load_sphal_library                        (libvndksupport)
//!   open/read/pread/poll/ioctl/access/opendir/readdir (libc)
//!   dlopen/dlsym/dlclose/dlerror                      (libdl)

use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_int, c_uint, c_ulong, c_void};

pub type Priority = i32;
pub const LOG_DEBUG: Priority = 3;
pub const LOG_INFO: Priority = 4;
pub const LOG_WARN: Priority = 5;
pub const LOG_ERROR: Priority = 6;

/// Mirrors the original's paired log sites: `__android_log_print_ffi(prio, tag, fmt)`
/// plus the `x_log(7 - prio, tag, fmt)` file logger. See ANALYSIS.md §16.
#[macro_export]
macro_rules! alog {
    ($prio:expr, $tag:expr, $($arg:tt)*) => {{
        let msg = format!($($arg)*);
        $crate::sys::android_log_print($prio, $tag, &msg);
        $crate::xlog::x_log(7 - ($prio as u8), Some($tag), &msg);
    }};
}

/// Kernel-style log line without the tag part (some original call sites
/// pass a NULL tag to __android_log_print; x_log then omits the tag).
#[macro_export]
macro_rules! alog_notag {
    ($prio:expr, $($arg:tt)*) => {{
        let msg = format!($($arg)*);
        $crate::sys::android_log_print($prio, "", &msg);
        $crate::xlog::x_log(7 - ($prio as u8), None, &msg);
    }};
}

#[cfg(target_os = "android")]
extern "C" {
    #[link_name = "__android_log_print"]
    fn __android_log_print_ffi(prio: c_int, tag: *const c_char, fmt: *const c_char, ...) -> c_int;
    #[link_name = "property_get"]
    fn property_get_ffi(key: *const c_char, value: *mut c_char, default: *const c_char) -> u32;
    #[link_name = "property_set"]
    fn property_set_ffi(key: *const c_char, value: *const c_char) -> c_int;
    #[link_name = "property_get_bool"]
    fn property_get_bool_ffi(key: *const c_char, default_value: c_int) -> c_char;
    #[link_name = "android_load_sphal_library"]
    fn android_load_sphal_library_ffi(path: *const c_char, flags: c_int) -> *mut c_void;
}

#[repr(C)]
struct Timespec {
    tv_sec: i64,
    tv_nsec: i64,
}

extern "C" {
    #[link_name = "clock_gettime"]
    fn clock_gettime_ffi(clk: c_int, ts: *mut Timespec) -> c_int;
}

/// `SystemClock.uptimeMillis()` equivalent (CLOCK_MONOTONIC, excludes
/// suspend). Used for the OPlus onFingerprintCmd(1201) timestamp.
pub fn uptime_millis() -> u64 {
    const CLOCK_MONOTONIC: c_int = 1;
    let mut ts = Timespec { tv_sec: 0, tv_nsec: 0 };
    let rc = unsafe { clock_gettime_ffi(CLOCK_MONOTONIC, &mut ts) };
    if rc != 0 {
        return 0;
    }
    (ts.tv_sec as u64).saturating_mul(1000) + (ts.tv_nsec as u64) / 1_000_000
}

pub fn android_log_print(prio: Priority, tag: &str, msg: &str) {
    #[cfg(target_os = "android")]
    {
        if let (Ok(t), Ok(m)) = (CString::new(tag), CString::new(msg)) {
            unsafe {
                __android_log_print_ffi(prio, t.as_ptr(), b"%s\0".as_ptr() as *const c_char, m.as_ptr());
            }
        }
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (prio, tag, msg);
        if std::env::var_os("MFP_DEBUG_LOG").is_some() {
            eprintln!("[{}] {}: {}", prio, tag, msg);
        }
    }
}

/// property_get: returns number of bytes written (strlen). `default` is
/// copied when the property is missing.
pub fn property_get(key: &str, default: &str) -> String {
    #[cfg(target_os = "android")]
    {
        let mut buf = vec![0u8; 92];
        let kc = CString::new(key).unwrap_or_default();
        let dc = CString::new(default).unwrap_or_default();
        let n = unsafe {
            property_get_ffi(kc.as_ptr(), buf.as_mut_ptr() as *mut c_char, dc.as_ptr())
        } as usize;
        let n = n.min(buf.len().saturating_sub(1));
        String::from_utf8_lossy(&buf[..n]).into_owned()
    }
    #[cfg(not(target_os = "android"))]
    {
        // Host fallback: environment variable verbatim, else default.
        std::env::var(key).unwrap_or_else(|_| default.to_string())
    }
}

pub fn property_set(key: &str, value: &str) -> i32 {
    #[cfg(target_os = "android")]
    {
        let kc = CString::new(key).unwrap_or_default();
        let vc = CString::new(value).unwrap_or_default();
        unsafe { property_set_ffi(kc.as_ptr(), vc.as_ptr()) }
    }
    #[cfg(not(target_os = "android"))]
    {
        std::env::set_var(key, value);
        0
    }
}

pub fn property_get_bool(key: &str, default: bool) -> bool {
    #[cfg(target_os = "android")]
    {
        let kc = CString::new(key).unwrap_or_default();
        unsafe { property_get_bool_ffi(kc.as_ptr(), default as c_int) != 0 }
    }
    #[cfg(not(target_os = "android"))]
    {
        match property_get(key, "").as_str() {
            "1" | "true" | "y" | "yes" | "on" => true,
            "0" | "false" | "n" | "no" | "off" => false,
            _ => default,
        }
    }
}

// ---------------------------------------------------------------- libc basics

extern "C" {
    pub fn open(path: *const c_char, flags: c_int, ...) -> c_int;
    pub fn close(fd: c_int) -> c_int;
    pub fn read(fd: c_int, buf: *mut c_void, count: usize) -> isize;
    pub fn write(fd: c_int, buf: *const c_void, count: usize) -> isize;
    pub fn pread(fd: c_int, buf: *mut c_void, count: usize, offset: i64) -> isize;
    pub fn access(path: *const c_char, mode: c_int) -> c_int;
    pub fn ioctl(fd: c_int, request: c_ulong, ...) -> c_int;
    pub fn dlopen(filename: *const c_char, flag: c_int) -> *mut c_void;
    pub fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    pub fn dlclose(handle: *mut c_void) -> c_int;
    pub fn dlerror() -> *mut c_char;
    pub fn poll(fds: *mut PollFd, nfds: c_ulong, timeout: c_int) -> c_int;
    pub fn opendir(name: *const c_char) -> *mut c_void;
    pub fn readdir(dir: *mut c_void) -> *mut Dirent;
    pub fn closedir(dir: *mut c_void) -> c_int;
    pub fn gettimeofday(tv: *mut Timeval, tz: *mut c_void) -> c_int;
    pub fn time(t: *mut i64) -> i64;
    pub fn localtime_r(timep: *const i64, result: *mut Tm) -> *mut Tm;
    pub fn strerror(errnum: c_int) -> *mut c_char;
    #[cfg(target_os = "android")]
    #[link_name = "__errno"]
    pub fn __errno_android() -> *mut c_int;
    #[cfg(not(target_os = "android"))]
    pub fn __errno_location() -> *mut c_int;
}

#[repr(C)]
pub struct PollFd {
    pub fd: c_int,
    pub events: i16,
    pub revents: i16,
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
pub struct Timeval {
    pub tv_sec: i64,
    pub tv_usec: i64,
}

#[repr(C)]
#[derive(Default)]
pub struct Tm {
    pub tm_sec: c_int,
    pub tm_min: c_int,
    pub tm_hour: c_int,
    pub tm_mday: c_int,
    pub tm_mon: c_int,
    pub tm_year: c_int,
    pub tm_wday: c_int,
    pub tm_yday: c_int,
    pub tm_isdst: c_int,
    pub tm_gmtoff: i64,
    pub tm_zone: *const c_char,
}

/// `struct dirent` prefix used by the original (only d_name is accessed).
#[repr(C)]
pub struct Dirent {
    pub d_ino: u64,
    pub d_off: i64,
    pub d_reclen: u16,
    pub d_type: u8,
    pub d_name: [c_char; 256],
}

impl Dirent {
    pub fn name(&self) -> String {
        let cstr = unsafe { CStr::from_ptr(self.d_name.as_ptr()) };
        cstr.to_string_lossy().into_owned()
    }
}

pub const O_RDONLY: c_int = 0;
pub const O_WRONLY: c_int = 1;
pub const O_RDWR: c_int = 2;
pub const O_NONBLOCK: c_int = 0o4000;
pub const O_CLOEXEC: c_int = 0o2000000;
pub const F_OK: c_int = 0;
pub const R_OK: c_int = 4;
pub const W_OK: c_int = 2;
pub const RTLD_NOW: c_int = 2;

pub fn open_path(path: &str, flags: c_int) -> i32 {
    let c = CString::new(path).unwrap_or_default();
    unsafe { open(c.as_ptr(), flags) }
}

pub fn read_fd(fd: i32, buf: &mut [u8]) -> isize {
    unsafe { read(fd, buf.as_mut_ptr() as *mut c_void, buf.len()) }
}

pub fn write_fd(fd: i32, buf: &[u8]) -> isize {
    unsafe { write(fd, buf.as_ptr() as *const c_void, buf.len()) }
}

pub fn pread_fd(fd: i32, buf: &mut [u8], offset: i64) -> isize {
    unsafe { pread(fd, buf.as_mut_ptr() as *mut c_void, buf.len(), offset) }
}

pub fn close_fd(fd: i32) -> i32 {
    unsafe { close(fd) }
}

pub fn access_path(path: &str, mode: c_int) -> bool {
    let c = CString::new(path).unwrap_or_default();
    unsafe { access(c.as_ptr(), mode) == 0 }
}

pub fn ioctl_ptr(fd: i32, request: c_ulong, arg: *mut c_void) -> i32 {
    unsafe { ioctl(fd, request, arg) }
}

pub fn poll_fds(fds: &mut [PollFd], timeout_ms: i32) -> i32 {
    unsafe { poll(fds.as_mut_ptr(), fds.len() as c_ulong, timeout_ms) }
}

pub fn errno_str() -> String {
    unsafe {
        #[cfg(target_os = "android")]
        let e = *__errno_android();
        #[cfg(not(target_os = "android"))]
        let e = *__errno_location();
        let p = strerror(e);
        if p.is_null() {
            return format!("errno {}", e);
        }
        CStr::from_ptr(p).to_string_lossy().into_owned()
    }
}

pub fn dlopen_path(path: &str) -> *mut c_void {
    let c = CString::new(path).unwrap_or_default();
    unsafe { dlopen(c.as_ptr(), RTLD_NOW) }
}

pub fn dlsym_str(handle: *mut c_void, symbol: &str) -> *mut c_void {
    let c = CString::new(symbol).unwrap_or_default();
    unsafe { dlsym(handle, c.as_ptr()) }
}

pub fn dlerror_str() -> String {
    unsafe {
        let p = dlerror();
        if p.is_null() {
            "unknown".to_string()
        } else {
            CStr::from_ptr(p).to_string_lossy().into_owned()
        }
    }
}

/// Load an SP-HAL library on Android; plain dlopen elsewhere.
pub fn load_sphal_or_dlopen(path: &str) -> *mut c_void {
    #[cfg(target_os = "android")]
    {
        let c = CString::new(path).unwrap_or_default();
        let h = unsafe { android_load_sphal_library_ffi(c.as_ptr(), RTLD_NOW) };
        if !h.is_null() {
            return h;
        }
    }
    dlopen_path(path)
}

pub fn now_local() -> (i32, i32, i32, i32, i32, i32, i64) {
    unsafe {
        let mut tv = Timeval::default();
        gettimeofday(&mut tv, std::ptr::null_mut());
        let mut tm = Tm::default();
        let t = tv.tv_sec;
        localtime_r(&t, &mut tm);
        (
            tm.tm_year + 1900,
            tm.tm_mon + 1,
            tm.tm_mday,
            tm.tm_hour,
            tm.tm_min,
            tm.tm_sec,
            tv.tv_usec,
        )
    }
}

/// Zeroed buffer helper mirroring `memset(buf,0,N)` call sites.
pub fn zeroed<const N: usize>() -> [u8; N] {
    [0u8; N]
}

pub fn c_uint_to_string(v: c_uint) -> String {
    v.to_string()
}
