//! torchd: makes the ColorOS flashlight brightness slider actually
//! change the torch brightness on this Xiaomi-vendor port.
//!
//! ColorOS SystemUI passes its slider step (1..4) straight to
//! CameraManager.turnOnTorchWithStrengthLevel(). On OPlus hardware the
//! camera HAL publishes the com.oplus.flashStrengthEnable vendor tag and
//! interprets the value as a step; here the stock Xiaomi CamX HAL has no
//! such tag and reports strengthMaximumLevel=100, so steps 1..4 are read
//! as "1..4 of 100" and land on the HAL's minimum current (13 mA measured
//! on led:torch_0) — every slider step is equally dim.
//!
//! This daemon subscribes to cameraserver's torch callbacks (the same
//! ICameraServiceListener stream SystemUI's TorchCallback uses). When a
//! lit torch sits at a slider step, it programs the PMIC torch channels
//! behind the camera LED switch with a real current for that step. The
//! HAL/cameraserver still believe the torch is at step N, so the slider
//! UI stays in sync; levels above the slider range (other apps) are left
//! to the HAL. Torch on/off remains with the HAL — the daemon never
//! writes 0 to a brightness node, as that detaches the camera driver's
//! LED trigger until reboot.

use std::collections::HashMap;
use std::ffi::{c_char, c_int, c_void, CString};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::Duration;

// ---------------------------------------------------------------------------
// Logging (logcat tag "torchd"; CLI commands also mirror to stderr)
// ---------------------------------------------------------------------------

static LOG_TO_STDERR: AtomicBool = AtomicBool::new(false);

extern "C" {
    fn __android_log_print(prio: c_int, tag: *const c_char, fmt: *const c_char, ...) -> c_int;
}

fn log_line(prio: c_int, msg: &str) {
    if let Ok(cmsg) = CString::new(msg) {
        unsafe {
            __android_log_print(prio, b"torchd\0".as_ptr() as *const c_char,
                                b"%s\0".as_ptr() as *const c_char, cmsg.as_ptr());
        }
    }
    if LOG_TO_STDERR.load(Ordering::Relaxed) {
        let _ = writeln!(std::io::stderr(), "{msg}");
    }
}

macro_rules! logd { ($($a:tt)*) => { log_line(3 /*DEBUG*/, &format!($($a)*)) } }
macro_rules! logi { ($($a:tt)*) => { log_line(4 /*INFO*/, &format!($($a)*)) } }
macro_rules! logw { ($($a:tt)*) => { log_line(5 /*WARN*/, &format!($($a)*)) } }
macro_rules! loge { ($($a:tt)*) => { log_line(6 /*ERROR*/, &format!($($a)*)) } }

// ---------------------------------------------------------------------------
// Small file helpers
// ---------------------------------------------------------------------------

fn slurp(path: &Path) -> Option<String> {
    let mut s = std::fs::read(path).ok()?;
    while matches!(s.last(), Some(b'\n' | b'\0')) {
        s.pop();
    }
    String::from_utf8(s).ok()
}

fn spew(path: &Path, value: &str) -> bool {
    let ok = std::fs::write(path, value).is_ok();
    if !ok {
        loge!("write {}: {}", path.display(), std::io::Error::last_os_error());
    }
    ok
}

// Device-tree u32 cells are big-endian.
fn read_cells_be(path: &Path) -> Vec<u32> {
    let Ok(data) = std::fs::read(path) else { return Vec::new() };
    data.chunks_exact(4)
        .map(|c| u32::from_be_bytes([c[0], c[1], c[2], c[3]]))
        .collect()
}

fn child_dirs(dir: &Path) -> Vec<PathBuf> {
    let Ok(rd) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut out: Vec<PathBuf> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir() && p.file_name().is_some_and(|n| !n.to_string_lossy().starts_with('.')))
        .collect();
    out.sort();
    out
}

// ---------------------------------------------------------------------------
// Torch LED channels (qti-flash PMIC driver)
//
// For this driver /sys/class/leds/<ch>/brightness is the channel current in
// mA and max_brightness its ceiling. The camera LED switch's device-tree
// qcom,led-mask selects which torch channels the rear strobes use. A
// Xiaomi derate table (xiaomi,currents-with-time paired with
// xiaomi,time-for-currents, 0xffffffff = no time limit) may cap the
// current the kernel allows indefinitely; without one, max is sustained.
// ---------------------------------------------------------------------------

#[derive(Clone)]
struct Channel {
    name: String,
    dir: PathBuf,
    max_ma: i32,
    sustained_ma: i32,
}

struct TorchLeds {
    channels: Vec<Channel>,
}

impl TorchLeds {
    fn discover(switch_name: &str) -> TorchLeds {
        let mut channels = Vec::new();
        for name in Self::torch_names_behind_switch(switch_name) {
            let dir = Path::new("/sys/class/leds").join(&name);
            let Some(max_text) = slurp(&dir.join("max_brightness")) else {
                logw!("skipping {name}: unreadable max_brightness");
                continue;
            };
            let max_ma: i32 = max_text.trim().parse().unwrap_or(0);
            if max_ma <= 0 {
                logw!("skipping {name}: unreadable max_brightness");
                continue;
            }
            let mut sustained_ma = max_ma;
            if let Some(s) = Self::sustained_from_derate_table(&name) {
                sustained_ma = s.min(max_ma);
            }
            logi!("torch channel {name} max={max_ma}mA sustained={sustained_ma}mA");
            channels.push(Channel { name, dir, max_ma, sustained_ma });
        }
        TorchLeds { channels }
    }

    fn max_ma(&self) -> i32 {
        self.channels.iter().map(|c| c.max_ma).min().unwrap_or(0)
    }
    fn sustained_ma(&self) -> i32 {
        self.channels.iter().map(|c| c.sustained_ma).min().unwrap_or(0)
    }
    fn is_empty(&self) -> bool {
        self.channels.is_empty()
    }

    /// Program every channel with `ma` mA (clamped per channel). Never 0:
    /// writing 0 detaches the camera driver's LED trigger from the node.
    fn set_ma(&self, ma: i32) -> bool {
        let mut ok = true;
        for ch in &self.channels {
            let v = ma.clamp(1, ch.max_ma);
            ok &= spew(&ch.dir.join("brightness"), &v.to_string());
        }
        ok
    }

    fn read_ma(&self, ch: &Channel) -> i32 {
        slurp(&ch.dir.join("brightness"))
            .and_then(|s| s.trim().parse().ok())
            .unwrap_or(-1)
    }

    fn matches(&self, ma: i32) -> bool {
        self.channels
            .iter()
            .all(|ch| self.read_ma(ch) == ma.clamp(1, ch.max_ma))
    }

    fn flash_node_dir(led_name: &str) -> Option<PathBuf> {
        std::fs::canonicalize(format!("/sys/class/leds/{led_name}/device/of_node")).ok()
    }

    fn torch_names_behind_switch(switch_name: &str) -> Vec<String> {
        let Some(node) = Self::flash_node_dir(switch_name) else {
            logw!("cannot resolve device-tree node of {switch_name}");
            return Vec::new();
        };
        let children = child_dirs(&node);

        let mut mask: Option<u32> = None;
        for child in &children {
            if slurp(&child.join("qcom,led-name")).as_deref() == Some(switch_name) {
                mask = read_cells_be(&child.join("qcom,led-mask")).first().copied();
                break;
            }
        }
        let Some(mask) = mask else {
            logw!("no qcom,led-mask for {switch_name}");
            return Vec::new();
        };

        let mut names: Vec<String> = Vec::new();
        for child in &children {
            let Some(&id) = read_cells_be(&child.join("qcom,id")).first() else { continue };
            if id >= 32 || slurp(&child.join("label")).as_deref() != Some("torch") {
                continue;
            }
            if mask & (1u32 << id) != 0 {
                if let Some(name) = slurp(&child.join("qcom,led-name")) {
                    names.push(name);
                }
            }
        }
        names.sort();
        logi!("{switch_name} led-mask=0x{mask:x} -> {} torch channel(s)", names.len());
        names
    }

    /// Largest derate-table current with no time limit, if the node has one.
    fn sustained_from_derate_table(led_name: &str) -> Option<i32> {
        let node = Self::flash_node_dir(led_name)?;
        for child in child_dirs(&node) {
            if slurp(&child.join("qcom,led-name")).as_deref() != Some(led_name) {
                continue;
            }
            let currents = read_cells_be(&child.join("xiaomi,currents-with-time"));
            let times = read_cells_be(&child.join("xiaomi,time-for-currents"));
            let mut sustained = 0i32;
            for (cur, t) in currents.iter().zip(times.iter()) {
                if *t == 0xffff_ffff {
                    sustained = sustained.max(*cur as i32);
                }
            }
            return (sustained > 0).then_some(sustained);
        }
        None
    }
}

// ---------------------------------------------------------------------------
// LL-NDK binder entry points (exported by libbinder_ndk.so on-device but not
// declared in the public NDK headers), resolved at runtime with dlsym.
// ---------------------------------------------------------------------------

extern "C" {
    fn dlopen(filename: *const c_char, flags: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    fn isatty(fd: c_int) -> c_int;
}

type ServiceFn = unsafe extern "C" fn(*const c_char) -> *mut AIBinder;

struct Platform {
    wait_for_service: Option<ServiceFn>,
    check_service: Option<ServiceFn>,
    get_service: Option<ServiceFn>,
    set_pool_max: Option<unsafe extern "C" fn(u32) -> bool>,
    start_pool: Option<unsafe extern "C" fn()>,
}

fn platform() -> &'static Platform {
    static PLATFORM: OnceLock<Platform> = OnceLock::new();
    PLATFORM.get_or_init(|| {
        let lib = unsafe {
            let name = CString::new("libbinder_ndk.so").unwrap();
            dlopen(name.as_ptr(), 2 /*RTLD_NOW*/)
        };
        if lib.is_null() {
            loge!("dlopen libbinder_ndk.so failed");
        }
        let sym = |name: &str| -> *mut c_void {
            if lib.is_null() {
                return std::ptr::null_mut();
            }
            let cname = CString::new(name).unwrap();
            unsafe { dlsym(lib, cname.as_ptr()) }
        };
        let cast = |p: *mut c_void| -> Option<ServiceFn> {
            (!p.is_null()).then(|| unsafe { std::mem::transmute::<*mut c_void, ServiceFn>(p) })
        };
        Platform {
            wait_for_service: cast(sym("AServiceManager_waitForService")),
            check_service: cast(sym("AServiceManager_checkService")),
            get_service: cast(sym("AServiceManager_getService")),
            set_pool_max: (!sym("ABinderProcess_setThreadPoolMaxThreadCount").is_null())
                .then(|| unsafe {
                    std::mem::transmute::<*mut c_void, unsafe extern "C" fn(u32) -> bool>(
                        sym("ABinderProcess_setThreadPoolMaxThreadCount"),
                    )
                }),
            start_pool: (!sym("ABinderProcess_startThreadPool").is_null()).then(|| unsafe {
                std::mem::transmute::<*mut c_void, unsafe extern "C" fn()>(
                    sym("ABinderProcess_startThreadPool"),
                )
            }),
        }
    })
}

fn get_service(name: &str, wait: bool) -> *mut AIBinder {
    let p = platform();
    let cname = CString::new(name).unwrap();
    unsafe {
        if wait {
            if let Some(f) = p.wait_for_service {
                return f(cname.as_ptr());
            }
        }
        if let Some(f) = p.check_service {
            let b = f(cname.as_ptr());
            if !b.is_null() || wait {
                return b;
            }
        }
        p.get_service.map(|f| f(cname.as_ptr())).unwrap_or(std::ptr::null_mut())
    }
}

fn start_thread_pool(max_threads: u32) {
    let p = platform();
    unsafe {
        if let Some(f) = p.set_pool_max {
            f(max_threads);
        }
        match p.start_pool {
            Some(f) => f(),
            None => loge!("ABinderProcess_startThreadPool unavailable: torch callbacks will not arrive"),
        }
    }
}

// ---------------------------------------------------------------------------
// Hand-rolled cameraserver client (android.hardware.ICameraService).
//
// The interface is not NDK-stable; transaction codes and parcel layouts
// below follow this build's framework stubs. Verified on SDK 37:
//   addListener=5, setTorchMode=16, turnOnTorchWithStrengthLevel=17,
//   getTorchStrengthLevel=18; listener onTorchStatusChanged=3,
//   onTorchStrengthLevelChanged=4 (all oneway).
// ---------------------------------------------------------------------------

#[allow(non_camel_case_types)]
type AIBinder = c_void;
#[allow(non_camel_case_types)]
type AParcel = c_void;
#[allow(non_camel_case_types)]
type AIBinder_Class = c_void;
#[allow(non_camel_case_types)]
type AIBinder_DeathRecipient = c_void;

type Status = i32;
const STATUS_OK: Status = 0;

const SERVICE_NAME: &str = "media.camera";
const SERVICE_DESCRIPTOR: &str = "android.hardware.ICameraService";
const LISTENER_DESCRIPTOR: &str = "android.hardware.ICameraServiceListener";
const TOKEN_DESCRIPTOR: &str = "torchd.TorchClient";

const TX_ADD_LISTENER: u32 = 5;
const TX_SET_TORCH_MODE: u32 = 16;
const TX_TURN_ON_TORCH_WITH_STRENGTH: u32 = 17;
const TX_GET_TORCH_STRENGTH_LEVEL: u32 = 18;

const TX_ON_TORCH_STATUS_CHANGED: u32 = 3; // (int status, String id, int deviceId)
const TX_ON_TORCH_STRENGTH_CHANGED: u32 = 4; // (String id, int level, int deviceId)
const TX_LISTENER_LAST: u32 = 8;

const TORCH_AVAILABLE_ON: i32 = 2;

type OnCreate = unsafe extern "C" fn(*mut c_void) -> *mut c_void;
type OnDestroy = unsafe extern "C" fn(*mut c_void);
type OnTransact = unsafe extern "C" fn(*mut AIBinder, u32, *const AParcel, *mut AParcel) -> Status;

extern "C" {
    fn AIBinder_Class_define(
        name: *const c_char,
        on_create: OnCreate,
        on_destroy: OnDestroy,
        on_transact: OnTransact,
    ) -> *const AIBinder_Class;
    fn AIBinder_new(cls: *const AIBinder_Class, args: *mut c_void) -> *mut AIBinder;
    fn AIBinder_associateClass(binder: *mut AIBinder, cls: *const AIBinder_Class) -> bool;
    fn AIBinder_decStrong(binder: *mut AIBinder);
    fn AIBinder_getUserData(binder: *mut AIBinder) -> *mut c_void;
    fn AIBinder_prepareTransaction(binder: *mut AIBinder, parcel: *mut *mut AParcel) -> Status;
    fn AIBinder_transact(
        binder: *mut AIBinder,
        code: u32,
        in_: *mut *mut AParcel,
        out: *mut *mut AParcel,
        flags: u32,
    ) -> Status;
    fn AIBinder_linkToDeath(
        binder: *mut AIBinder,
        recipient: *mut AIBinder_DeathRecipient,
        cookie: *mut c_void,
    ) -> Status;
    fn AIBinder_DeathRecipient_new(on_unlinked: unsafe extern "C" fn(*mut c_void)) -> *mut AIBinder_DeathRecipient;
    fn AIBinder_DeathRecipient_setOnUnlinked(
        recipient: *mut AIBinder_DeathRecipient,
        on_unlinked: unsafe extern "C" fn(*mut c_void),
    );
    fn AParcel_delete(parcel: *mut AParcel);
    fn AParcel_getDataPosition(parcel: *const AParcel) -> i32;
    fn AParcel_setDataPosition(parcel: *const AParcel, position: i32) -> Status;
    fn AParcel_writeInt32(parcel: *mut AParcel, value: i32) -> Status;
    fn AParcel_readInt32(parcel: *const AParcel, value: *mut i32) -> Status;
    fn AParcel_writeBool(parcel: *mut AParcel, value: bool) -> Status;
    fn AParcel_writeString(parcel: *mut AParcel, buffer: *const c_char, length: i32) -> Status;
    fn AParcel_readString(
        parcel: *const AParcel,
        string_data: *mut c_void,
        allocator: unsafe extern "C" fn(*mut c_void, i32, *mut *mut c_char) -> bool,
    ) -> Status;
    fn AParcel_writeStrongBinder(parcel: *mut AParcel, binder: *mut AIBinder) -> Status;
}

unsafe extern "C" fn pass_through(args: *mut c_void) -> *mut c_void {
    args
}
unsafe extern "C" fn destroy_nothing(_: *mut c_void) {}
unsafe extern "C" fn reject_all(
    _: *mut AIBinder,
    _: u32,
    _: *const AParcel,
    _: *mut AParcel,
) -> Status {
    -2 // STATUS_UNKNOWN_TRANSACTION
}

fn binder_class(descriptor: &str, on_transact: OnTransact) -> *const AIBinder_Class {
    let cname = CString::new(descriptor).unwrap();
    // The class name string must outlive the class: leak one copy per class.
    let leaked = Box::leak(cname.into_boxed_c_str());
    unsafe {
        AIBinder_Class_define(leaked.as_ptr(), pass_through, destroy_nothing, on_transact)
    }
}

fn service_class() -> *const AIBinder_Class {
    static CLS: OnceLock<usize> = OnceLock::new();
    *CLS.get_or_init(|| binder_class(SERVICE_DESCRIPTOR, reject_all) as usize) as _
}
fn token_class() -> *const AIBinder_Class {
    static CLS: OnceLock<usize> = OnceLock::new();
    *CLS.get_or_init(|| binder_class(TOKEN_DESCRIPTOR, reject_all) as usize) as _
}

// Process-wide attribution token referenced by every marshal below.
fn attribution_token() -> *mut AIBinder {
    static TOKEN: OnceLock<usize> = OnceLock::new();
    *TOKEN.get_or_init(|| unsafe { AIBinder_new(token_class(), std::ptr::null_mut()) as usize }) as _
}

// Marshals `in AttributionSourceState` the way the Java/C++ AIDL backends do:
// non-null marker, size-prefixed structured parcelable, calling pid/uid
// (-1 = resolve from binder), no package, token, empty next chain.
fn write_attribution_source(p: *mut AParcel) -> Status {
    unsafe {
        let st = AParcel_writeInt32(p, 1);
        if st != STATUS_OK {
            return st;
        }
        let start = AParcel_getDataPosition(p);
        let st = AParcel_writeInt32(p, 0); // size placeholder
        if st != STATUS_OK {
            return st;
        }
        for v in [-1i32, -1, 0] {
            // pid, uid, deviceId
            let st = AParcel_writeInt32(p, v);
            if st != STATUS_OK {
                return st;
            }
        }
        if AParcel_writeString(p, std::ptr::null(), -1) != STATUS_OK {
            return -1; // packageName: null
        }
        if AParcel_writeString(p, std::ptr::null(), -1) != STATUS_OK {
            return -1; // attributionTag: null
        }
        if AParcel_writeStrongBinder(p, attribution_token()) != STATUS_OK {
            return -1;
        }
        if AParcel_writeInt32(p, -1) != STATUS_OK {
            return -1; // renouncedPermissions: null
        }
        if AParcel_writeInt32(p, 0) != STATUS_OK {
            return -1; // next: empty
        }
        let end = AParcel_getDataPosition(p);
        let st = AParcel_setDataPosition(p, start);
        if st != STATUS_OK {
            return st;
        }
        let st = AParcel_writeInt32(p, end - start);
        if st != STATUS_OK {
            return st;
        }
        AParcel_setDataPosition(p, end)
    }
}

unsafe extern "C" fn parcel_string_alloc(
    data: *mut c_void,
    length: i32,
    buffer: *mut *mut c_char,
) -> bool {
    let s = &mut *(data as *mut String);
    if length < 0 {
        s.clear();
        *buffer = std::ptr::null_mut();
        return true;
    }
    // length includes the NUL terminator; binder writes string bytes + NUL.
    unsafe { s.as_mut_vec().resize(length as usize, 0) };
    *buffer = s.as_mut_ptr() as *mut c_char;
    true
}

fn read_parcel_string(p: *const AParcel, out: &mut String) -> Status {
    let st = unsafe { AParcel_readString(p, out as *mut String as *mut c_void, parcel_string_alloc) };
    if st == STATUS_OK && out.ends_with('\0') {
        out.pop();
    }
    st
}

// Consumes the AIDL Status header; STATUS_OK only for a success reply.
fn check_reply_status(reply: *const AParcel, what: &str) -> Status {
    const EX_HAS_REPLY_HEADER: i32 = -128;
    const EX_HAS_NOTED_APPOPS_HEADER: i32 = -127;
    unsafe {
        let mut ex: i32 = 0;
        let st = AParcel_readInt32(reply, &mut ex);
        if st != STATUS_OK {
            return st;
        }
        if ex == EX_HAS_REPLY_HEADER || ex == EX_HAS_NOTED_APPOPS_HEADER {
            let mut header_size: i32 = 0;
            let pos = AParcel_getDataPosition(reply);
            let st = AParcel_readInt32(reply, &mut header_size);
            if st != STATUS_OK {
                return st;
            }
            let st = AParcel_setDataPosition(reply, pos + header_size);
            if st != STATUS_OK {
                return st;
            }
            ex = 0;
        }
        if ex != 0 {
            let mut msg = String::new();
            let mut service_specific: i32 = 0;
            let _ = read_parcel_string(reply, &mut msg);
            let _ = AParcel_readInt32(reply, &mut service_specific);
            loge!("{what}: remote exception {ex} ({service_specific}) \"{msg}\"");
            return -1;
        }
        STATUS_OK
    }
}

fn camera_call(
    binder: *mut AIBinder,
    code: u32,
    what: &str,
    write_args: impl FnOnce(*mut AParcel) -> Status,
    read_reply: impl FnOnce(*const AParcel) -> Status,
) -> Status {
    unsafe {
        let mut in_parcel: *mut AParcel = std::ptr::null_mut();
        let mut st = AIBinder_prepareTransaction(binder, &mut in_parcel);
        if st != STATUS_OK {
            loge!("{what}: prepareTransaction {st}");
            return st;
        }
        st = write_args(in_parcel);
        if st != STATUS_OK {
            AParcel_delete(in_parcel);
            loge!("{what}: marshal {st}");
            return st;
        }
        let mut out_parcel: *mut AParcel = std::ptr::null_mut();
        st = AIBinder_transact(binder, code, &mut in_parcel, &mut out_parcel, 0);
        if st != STATUS_OK {
            loge!("{what}: transact {st}");
            return st;
        }
        st = check_reply_status(out_parcel, what);
        if st == STATUS_OK {
            st = read_reply(out_parcel);
        }
        AParcel_delete(out_parcel);
        st
    }
}

struct CameraService {
    binder: *mut AIBinder,
}

// Binder handles are thread-safe by design; the raw pointer is only ever
// used through the NDK binder API.
unsafe impl Send for CameraService {}
unsafe impl Sync for CameraService {}

impl Drop for CameraService {
    fn drop(&mut self) {
        unsafe { AIBinder_decStrong(self.binder) }
    }
}

impl CameraService {
    fn connect(wait: bool) -> Option<Arc<CameraService>> {
        let b = get_service(SERVICE_NAME, wait);
        if b.is_null() {
            loge!("service {SERVICE_NAME} not found");
            return None;
        }
        if !unsafe { AIBinder_associateClass(b, service_class()) } {
            loge!("{SERVICE_NAME} is not {SERVICE_DESCRIPTOR}");
            unsafe { AIBinder_decStrong(b) };
            return None;
        }
        Some(Arc::new(CameraService { binder: b }))
    }

    fn add_listener(&self, listener: *mut AIBinder) -> Status {
        camera_call(
            self.binder,
            TX_ADD_LISTENER,
            "addListener",
            |p| unsafe { AParcel_writeStrongBinder(p, listener) },
            |_| STATUS_OK,
        )
    }

    fn set_torch_mode(&self, camera_id: &str, enabled: bool, client: *mut AIBinder) -> Status {
        let id = camera_id.to_string();
        camera_call(
            self.binder,
            TX_SET_TORCH_MODE,
            "setTorchMode",
            |p| {
                unsafe {
                    let mut st = AParcel_writeString(p, id.as_ptr() as *const c_char, id.len() as i32);
                    if st == STATUS_OK {
                        st = AParcel_writeBool(p, enabled);
                    }
                    if st == STATUS_OK {
                        st = AParcel_writeStrongBinder(p, client);
                    }
                    if st == STATUS_OK {
                        st = write_attribution_source(p);
                    }
                    if st == STATUS_OK {
                        st = AParcel_writeInt32(p, 0); // device policy: default
                    }
                    st
                }
            },
            |_| STATUS_OK,
        )
    }

    fn turn_on_torch_with_strength(&self, camera_id: &str, level: i32, client: *mut AIBinder) -> Status {
        let id = camera_id.to_string();
        camera_call(
            self.binder,
            TX_TURN_ON_TORCH_WITH_STRENGTH,
            "turnOnTorchWithStrengthLevel",
            |p| {
                unsafe {
                    let mut st = AParcel_writeString(p, id.as_ptr() as *const c_char, id.len() as i32);
                    if st == STATUS_OK {
                        st = AParcel_writeInt32(p, level);
                    }
                    if st == STATUS_OK {
                        st = AParcel_writeStrongBinder(p, client);
                    }
                    if st == STATUS_OK {
                        st = write_attribution_source(p);
                    }
                    if st == STATUS_OK {
                        st = AParcel_writeInt32(p, 0); // device policy: default
                    }
                    st
                }
            },
            |_| STATUS_OK,
        )
    }

    fn get_torch_strength_level(&self, camera_id: &str, level: &mut i32) -> Status {
        let id = camera_id.to_string();
        camera_call(
            self.binder,
            TX_GET_TORCH_STRENGTH_LEVEL,
            "getTorchStrengthLevel",
            |p| {
                unsafe {
                    let mut st = AParcel_writeString(p, id.as_ptr() as *const c_char, id.len() as i32);
                    if st == STATUS_OK {
                        st = write_attribution_source(p);
                    }
                    if st == STATUS_OK {
                        st = AParcel_writeInt32(p, 0); // device policy: default
                    }
                    st
                }
            },
            |r| unsafe { AParcel_readInt32(r, level) },
        )
    }

    fn link_to_death(&self, recipient: *mut AIBinder_DeathRecipient, cookie: *mut c_void) -> Status {
        unsafe { AIBinder_linkToDeath(self.binder, recipient, cookie) }
    }
}

// Client token for torch on/off calls: cameraserver switches the torch off
// when the process holding the token dies, so CLI commands keep it alive
// for the duration of the light.
fn new_client_token() -> *mut AIBinder {
    unsafe { AIBinder_new(token_class(), std::ptr::null_mut()) }
}

// ---------------------------------------------------------------------------
// Slider step -> channel current.
//
// Perceived brightness is roughly logarithmic, so equal-looking steps need
// equal current ratios: the top step runs at the sustained limit and each
// lower step halves it. Nothing exceeds the sustained limit, so no
// thermal derate can kick in while the torch is held at a slider step.
// ---------------------------------------------------------------------------

const SLIDER_STEPS: i32 = 4; // steps SystemUI sends as HAL levels
const TORCH_SWITCH: &str = "led:switch_0"; // rear camera torch switch
const TORCH_CAMERA_ID: &str = "0"; // CLI test commands

fn step_ma(hal_level: i32, sustained_ma: i32, max_ma: i32) -> i32 {
    if !(1..=SLIDER_STEPS).contains(&hal_level) {
        return 0;
    }
    let ma = (sustained_ma as f64) * 2f64.powi(hal_level - SLIDER_STEPS);
    (ma.round() as i32).clamp(1, max_ma)
}

// ---------------------------------------------------------------------------
// Daemon core: tracks torch state per camera and re-programs the LED
// channels whenever a lit torch sits at a slider step.
// ---------------------------------------------------------------------------

#[derive(Default, Clone, Copy)]
struct CameraState {
    on: bool,
    level: i32, // 0 = unknown
}

struct FixerInner {
    cams: HashMap<String, CameraState>,
    generation: u64,
    service: Option<Arc<CameraService>>,
}

struct TorchFixer {
    leds: Arc<TorchLeds>,
    sustained_ma: i32,
    max_ma: i32,
    inner: Mutex<FixerInner>,
    cv: Condvar,
}

impl TorchFixer {
    fn new(leds: Arc<TorchLeds>, sustained_ma: i32, max_ma: i32) -> Arc<Self> {
        Arc::new(TorchFixer {
            leds,
            sustained_ma,
            max_ma,
            inner: Mutex::new(FixerInner {
                cams: HashMap::new(),
                generation: 0,
                service: None,
            }),
            cv: Condvar::new(),
        })
    }

    fn changed(inner: &mut FixerInner) {
        inner.generation += 1;
    }

    fn set_service(&self, svc: Option<Arc<CameraService>>) {
        self.inner.lock().unwrap().service = svc;
    }

    fn on_status(&self, id: &str, status: i32) {
        let mut inner = self.inner.lock().unwrap();
        let cam = inner.cams.entry(id.to_string()).or_default();
        let on = status == TORCH_AVAILABLE_ON;
        if !on || (on && !cam.on) {
            cam.level = 0; // (re)lit: level not known yet
        }
        cam.on = on;
        logd!("torch status cam={id} status={status}");
        Self::changed(&mut inner);
        self.cv.notify_all();
    }

    fn on_strength(&self, id: &str, level: i32) {
        let mut inner = self.inner.lock().unwrap();
        inner.cams.entry(id.to_string()).or_default().level = level;
        logd!("torch strength cam={id} level={level}");
        Self::changed(&mut inner);
        self.cv.notify_all();
    }

    fn reset(&self) {
        let mut inner = self.inner.lock().unwrap();
        inner.cams.clear();
        Self::changed(&mut inner);
        self.cv.notify_all();
    }

    // Highest mapped current over lit cameras; 0 = no slider step lit.
    fn target_locked(inner: &FixerInner, sustained_ma: i32, max_ma: i32) -> i32 {
        inner
            .cams
            .values()
            .filter(|c| c.on)
            .map(|c| step_ma(c.level, sustained_ma, max_ma))
            .max()
            .unwrap_or(0)
    }

    fn run(self: Arc<Self>) {
        let mut inner = self.inner.lock().unwrap();
        let mut seen: u64 = 0;
        loop {
            while inner.generation == seen {
                inner = self.cv.wait(inner).unwrap();
            }
            seen = inner.generation;

            // Torch lit without a strength callback (plain setTorchMode):
            // ask cameraserver for the level it settled on. One query per
            // pass; state may have changed while unlocked.
            let query: Option<(String, Arc<CameraService>)> = inner
                .cams
                .iter()
                .find(|(_, cam)| cam.on && cam.level == 0)
                .and_then(|(id, _)| inner.service.clone().map(|svc| (id.clone(), svc)));
            if let Some((cam_id, svc)) = query {
                drop(inner);
                let mut level: i32 = 0;
                let ok = svc.get_torch_strength_level(&cam_id, &mut level) == STATUS_OK;
                inner = self.inner.lock().unwrap();
                if ok {
                    if let Some(cam) = inner.cams.get_mut(&cam_id) {
                        if cam.on && cam.level == 0 {
                            cam.level = level;
                        }
                    }
                }
            }

            let target = Self::target_locked(&inner, self.sustained_ma, self.max_ma);
            if target <= 0 {
                continue;
            }

            drop(inner);
            let already = self.leds.matches(target);
            if !already {
                self.leds.set_ma(target);
            }
            inner = self.inner.lock().unwrap();
            if !already {
                logi!("torch step -> {target} mA");
            }

            // cameraserver delivers status+strength back to back, and the HAL
            // can land its own minimum current a few ms after we are notified.
            // Re-assert briefly while the state stays unchanged.
            for delay_ms in [30u64, 80, 200, 500] {
                let (guard, timeout) =
                    self.cv.wait_timeout(inner, Duration::from_millis(delay_ms)).unwrap();
                inner = guard;
                if timeout.timed_out() && inner.generation == seen {
                    drop(inner);
                    let held = self.leds.matches(target);
                    if !held {
                        self.leds.set_ma(target);
                    }
                    inner = self.inner.lock().unwrap();
                    if !held {
                        logi!("re-applied {target} mA after HAL overwrite");
                    }
                } else {
                    break;
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// ICameraServiceListener binder object (callbacks into TorchFixer)
// ---------------------------------------------------------------------------

unsafe extern "C" fn listener_create(args: *mut c_void) -> *mut c_void {
    args
}

unsafe extern "C" fn listener_destroy(args: *mut c_void) {
    if !args.is_null() {
        drop(Arc::from_raw(args as *const TorchFixer));
    }
}

unsafe extern "C" fn listener_transact(
    binder: *mut AIBinder,
    code: u32,
    in_parcel: *const AParcel,
    _reply: *mut AParcel,
) -> Status {
    let fixer = &*(AIBinder_getUserData(binder) as *const TorchFixer);
    let mut id = String::new();
    let mut a: i32 = 0;
    let mut device_id: i32 = 0;
    match code {
        TX_ON_TORCH_STATUS_CHANGED => {
            if AParcel_readInt32(in_parcel, &mut a) != STATUS_OK
                || read_parcel_string(in_parcel, &mut id) != STATUS_OK
                || AParcel_readInt32(in_parcel, &mut device_id) != STATUS_OK
            {
                return -1; // STATUS_BAD_VALUE
            }
            fixer.on_status(&id, a);
            STATUS_OK
        }
        TX_ON_TORCH_STRENGTH_CHANGED => {
            if read_parcel_string(in_parcel, &mut id) != STATUS_OK
                || AParcel_readInt32(in_parcel, &mut a) != STATUS_OK
                || AParcel_readInt32(in_parcel, &mut device_id) != STATUS_OK
            {
                return -1; // STATUS_BAD_VALUE
            }
            fixer.on_strength(&id, a);
            STATUS_OK
        }
        _ => {
            // Camera availability/open/close callbacks: accept and ignore.
            if (1..=TX_LISTENER_LAST).contains(&code) {
                STATUS_OK
            } else {
                -2 // STATUS_UNKNOWN_TRANSACTION
            }
        }
    }
}

fn new_torch_listener(fixer: &Arc<TorchFixer>) -> *mut AIBinder {
    static CLS: OnceLock<usize> = OnceLock::new();
    let cls = *CLS.get_or_init(|| {
        let cname = CString::new(LISTENER_DESCRIPTOR).unwrap();
        let leaked = Box::leak(cname.into_boxed_c_str());
        unsafe {
            AIBinder_Class_define(
                leaked.as_ptr(),
                listener_create,
                listener_destroy,
                listener_transact,
            ) as usize
        }
    }) as *const AIBinder_Class;
    // One strong reference is handed to the binder object and released by
    // listener_destroy when cameraserver drops its last reference.
    let raw = Arc::into_raw(Arc::clone(fixer)) as *mut c_void;
    unsafe { AIBinder_new(cls, raw) }
}

// ---------------------------------------------------------------------------
// Daemon entry
// ---------------------------------------------------------------------------

struct DeathWatch {
    died: Mutex<bool>,
    cv: Condvar,
}

unsafe extern "C" fn on_binder_died(cookie: *mut c_void) {
    let watch = &*(cookie as *const DeathWatch);
    *watch.died.lock().unwrap() = true;
    watch.cv.notify_all();
}

unsafe extern "C" fn death_unlinked_noop(_: *mut c_void) {}

fn setup_leds() -> Option<TorchLeds> {
    let leds = TorchLeds::discover(TORCH_SWITCH);
    if leds.is_empty() {
        loge!("no torch LED channels found (switch={TORCH_SWITCH})");
        None
    } else {
        Some(leds)
    }
}

fn run_daemon() -> i32 {
    let Some(leds) = setup_leds() else { return 1 };
    let sustained = leds.sustained_ma();
    let max_ma = leds.max_ma();
    for s in 1..=SLIDER_STEPS {
        logi!("step {s} -> {} mA", step_ma(s, sustained, max_ma));
    }

    start_thread_pool(2);

    let fixer = TorchFixer::new(Arc::new(leds), sustained, max_ma);
    {
        let fixer = Arc::clone(&fixer);
        std::thread::spawn(move || fixer.run());
    }

    let listener = new_torch_listener(&fixer);

    let watch = Arc::new(DeathWatch { died: Mutex::new(false), cv: Condvar::new() });
    let recipient = unsafe { AIBinder_DeathRecipient_new(on_binder_died) };
    unsafe { AIBinder_DeathRecipient_setOnUnlinked(recipient, death_unlinked_noop) };
    // `watch` outlives every link registration below, so cookies never dangle.
    let cookie = Arc::as_ptr(&watch) as *mut c_void;

    loop {
        let Some(svc) = CameraService::connect(true) else {
            std::thread::sleep(Duration::from_secs(2));
            continue;
        };
        *watch.died.lock().unwrap() = false;
        if svc.link_to_death(recipient, cookie) != STATUS_OK
            || svc.add_listener(listener) != STATUS_OK
        {
            loge!("could not register with cameraserver, retrying");
            std::thread::sleep(Duration::from_secs(2));
            continue;
        }
        fixer.set_service(Some(Arc::clone(&svc)));
        logi!("listening for torch events");

        let mut died = watch.died.lock().unwrap();
        while !*died {
            died = watch.cv.wait(died).unwrap();
        }
        drop(died);

        logw!("cameraserver died, re-registering");
        fixer.set_service(None);
        fixer.reset();
    }
}

// ---------------------------------------------------------------------------
// CLI helpers
// ---------------------------------------------------------------------------

fn cmd_status() -> i32 {
    let Some(leds) = setup_leds() else { return 1 };
    for ch in &leds.channels {
        println!(
            "{:<14} {:>4} mA  (max {}, sustained {})",
            ch.name,
            leds.read_ma(ch),
            ch.max_ma,
            ch.sustained_ma
        );
    }
    let sustained = leds.sustained_ma();
    let max_ma = leds.max_ma();
    for s in 1..=SLIDER_STEPS {
        println!("step {s} -> {} mA", step_ma(s, sustained, max_ma));
    }
    if let Some(svc) = CameraService::connect(false) {
        let mut level: i32 = -1;
        if svc.get_torch_strength_level(TORCH_CAMERA_ID, &mut level) == STATUS_OK {
            println!("camera {TORCH_CAMERA_ID} torch strength level: {level}");
        }
    }
    0
}

fn cmd_set(ma: i32) -> i32 {
    let Some(leds) = setup_leds() else { return 1 };
    if leds.set_ma(ma) { 0 } else { 1 }
}

// Drives the torch through cameraserver exactly like SystemUI does, for testing.
fn cmd_torch(args: &[String]) -> i32 {
    let Some(svc) = CameraService::connect(false) else { return 1 };
    let token = new_client_token();
    let what = args.first().map(String::as_str).unwrap_or("");
    let rc = match what {
        "off" => {
            if svc.set_torch_mode(TORCH_CAMERA_ID, false, token) == STATUS_OK { 0 } else { 1 }
        }
        "level" => {
            let mut level: i32 = -1;
            let ok = svc.get_torch_strength_level(TORCH_CAMERA_ID, &mut level) == STATUS_OK;
            if ok {
                println!("{level}");
                0
            } else {
                1
            }
        }
        "on" => {
            // Keep the process (and its client token) alive for the hold:
            // cameraserver turns the torch off when the token dies.
            let level: i32 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(0);
            let hold_ms: u64 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(3000);
            let st = if level > 0 {
                svc.turn_on_torch_with_strength(TORCH_CAMERA_ID, level, token)
            } else {
                svc.set_torch_mode(TORCH_CAMERA_ID, true, token)
            };
            if st == STATUS_OK {
                println!("torch on (level {level}) for {hold_ms} ms");
                let _ = std::io::stdout().flush();
                std::thread::sleep(Duration::from_millis(hold_ms));
                svc.set_torch_mode(TORCH_CAMERA_ID, false, token);
                0
            } else {
                1
            }
        }
        _ => {
            eprintln!("torch on [level] [hold_ms] | off | level");
            1
        }
    };
    unsafe { AIBinder_decStrong(token) };
    rc
}

fn usage() {
    eprint!(
        "usage: torchd <command>\n\
         \x20 daemon                      run the torch-intensity fixer in the foreground\n\
         \x20 status                      torch channels, step table, HAL level\n\
         \x20 set <mA>                    write a current to the torch channels (debug)\n\
         \x20 torch on [level] [hold_ms]  light the torch via cameraserver (test)\n\
         \x20 torch off | torch level\n"
    );
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 2 {
        usage();
        std::process::exit(2);
    }
    let cmd = args[1].as_str();
    let to_stderr = cmd != "daemon" || unsafe { isatty(2) } == 1;
    LOG_TO_STDERR.store(to_stderr, Ordering::Relaxed);

    let code = match cmd {
        "daemon" => run_daemon(),
        "status" | "set" | "torch" => {
            // One binder thread for the CLI; thread-pool start must precede
            // any client-token use so the token stays reachable.
            start_thread_pool(1);
            match cmd {
                "status" => cmd_status(),
                "set" => match args.get(2).and_then(|s| s.parse().ok()) {
                    Some(ma) => cmd_set(ma),
                    None => {
                        usage();
                        2
                    }
                },
                _ => cmd_torch(&args[2..]),
            }
        }
        _ => {
            usage();
            2
        }
    };
    std::process::exit(code);
}
