//! HIDL boundary.
//!
//! The original talks to five HIDL interfaces. Outbound (client) calls were
//! BpHw virtual calls at fixed vtable slots; inbound (server) calls arrived
//! through generated BnHw onTransact dispatch. In this rewrite all of that
//! lives in the thin C++ shim (`shim/hidl_shim.cpp`, raw binder transport +
//! libbinder Parcel accessors) behind the small traits below; on the host
//! side the traits are stubbed/recording so the logic is unit-testable.
//!
//! Vtable slots observed in the original binary (for reference only — the
//! shim reproduces the wire behaviour, not the C++ objects):
//!   IBiometricsFingerprintClientCallback BpHw: onEnrolled +0x68, onAcquired
//!     +0x70, onAuthenticated +0x78, onError +0x80, onRemoved +0x88,
//!     onEnumerate +0x90
//!   ITouchFeature BpHw: linkToDeath +0x30, setModeValue +0x68, unlinkToDeath +0x50
//!   ISensorManager BpHw: getSensorList +0x68, createEventQueue +0x88
//!   IEventQueue BpHw: enableSensor +0x68, disableSensor +0x70

use std::os::raw::{c_char, c_int, c_void};

/// Opaque binder token (kernel handle for remote binders, shim-local id for
/// our own callback nodes). Managed entirely by the shim.
pub type BinderToken = u64;
pub const NO_BINDER: BinderToken = 0;

// ---------------------------------------------------------------------------
// Client callback (framework) — called from BiometricsFingerprint::notify
// ---------------------------------------------------------------------------

pub trait ClientCallbackSender: Send + Sync {
    fn on_enrolled(&self, token: BinderToken, fid: u32, gid: u32, remaining: u32) -> i32;
    fn on_acquired(&self, token: BinderToken, info: i32, vendor: i32) -> i32;
    fn on_authenticated(
        &self,
        token: BinderToken,
        fid: u32,
        gid: u32,
        hat: Option<&[u8]>,
    ) -> i32;
    fn on_error(&self, token: BinderToken, error: i32, vendor: i32) -> i32;
    fn on_removed(&self, token: BinderToken, fid: u32, gid: u32, remaining: u32) -> i32;
    fn on_enumerate(&self, token: BinderToken, fid: u32, gid: u32, remaining: u32) -> i32;

    /// OPlus CallbackEx `onFingerprintCmd(cmdId, result, resultLen)` (code 2,
    /// oneway). Default: no-op (non-OPlus frameworks never register one).
    fn oplus_on_fingerprint_cmd(
        &self,
        _handle: BinderToken,
        _cmd_id: i32,
        _result: &[u8],
        _result_len: u32,
    ) -> i32 {
        0
    }

    /// OPlus CallbackEx `onEngineeringInfoUpdated(length, keys, values)`
    /// (code 1, oneway).
    fn oplus_on_engineering_info(
        &self,
        _handle: BinderToken,
        _length: u32,
        _keys: &[u32],
        _values: &[String],
    ) -> i32 {
        0
    }
}

// ---------------------------------------------------------------------------
// Xiaomi TouchFeature client
// ---------------------------------------------------------------------------

pub trait TouchFeatureService: Send + Sync {
    /// `setModeValue(mode, value)`; returns HIDL status code (0 = ok).
    fn set_mode_value(&self, mode: i32, value: i32) -> i32;
    /// `getTouchModeCurValue(mode)`; -1000 on failure/unsupported.
    fn get_mode_value(&self, mode: i32) -> i32;
    /// Register death recipient (cookie = 1 in the original). Called once
    /// when the service is first fetched.
    fn link_to_death(&self) -> i32;
    fn unlink_to_death(&self) -> i32;
}

// ---------------------------------------------------------------------------
// SensorService client
// ---------------------------------------------------------------------------

/// sensors::V1_0::Event as seen on the wire. The dispatch key is the i32 at
/// offset +12 (see ANALYSIS.md §15.3: `ldr w8,[x1,#0xc]`), lux is data[0].
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct SensorEvent {
    pub timestamp: i64,
    pub field_at_8: i32,
    pub key_at_12: i32,
    pub data: [f32; 16],
}

impl SensorEvent {
    pub fn key(&self) -> i32 {
        self.key_at_12
    }
    pub fn data0(&self) -> f32 {
        self.data[0]
    }
}

/// Raw SensorInfo fields the daemon copies/uses (element size 0x70).
#[repr(C)]
#[derive(Clone, Debug)]
pub struct SensorInfoRaw {
    pub handle: i32,
    pub name: String,
    pub vendor: String,
    pub version: i32,
    pub ty: i32,
    pub is_wakeup: bool,
}

pub trait SensorQueue: Send + Sync {
    fn enable_sensor(&self, handle: i32, sampling_us: i32, batch_us: i64) -> i32;
    fn disable_sensor(&self, handle: i32) -> i32;
}

pub trait SensorManagerService: Send + Sync {
    /// createEventQueue with our callback node. Returns queue handle object.
    fn create_event_queue(&self) -> Result<Box<dyn SensorQueue>, i32>;
    fn get_sensor_list(&self) -> Result<Vec<SensorInfoRaw>, i32>;
}

// ---------------------------------------------------------------------------
// MiSight
// ---------------------------------------------------------------------------

pub trait MiSightSender: Send + Sync {
    fn send_event(&self, event_id: u32, vendor_error: i32, vendor_code: i32) -> i32;
}

// ---------------------------------------------------------------------------
// RPC threadpool + service registration (libhidlbase free functions in the
// original; shim functions here)
// ---------------------------------------------------------------------------

pub trait RpcRuntime: Send + Sync {
    fn configure_rpc_threadpool(&self, max_threads: usize, join: bool);
    fn join_rpc_threadpool(&self);
    /// registerAsService() equivalents (descriptor instance "default").
    fn register_biometrics_service(&self) -> i32;
    fn register_xiaomi_service(&self) -> i32;
    fn register_fx_tunnel_service(&self) -> i32;
    fn register_sensor_test_service(&self) -> i32;
    fn register_navigation_service(&self) -> i32;
    /// HAL binaries (hal project): panel HIDL stub / touch AIDL stub.
    fn register_displaypanel_service(&self) -> i32;
    fn register_touch_service(&self) -> i32;
}

// ---------------------------------------------------------------------------
// Android implementation: thin extern "C" surface into shim/hidl_shim.cpp
// ---------------------------------------------------------------------------

#[cfg(target_os = "android")]
extern "C" {
    fn mfp_shim_configure_rpc_threadpool(max_threads: usize, join: bool);
    fn mfp_shim_join_rpc_threadpool();
    fn mfp_shim_register_service(descriptor: *const c_char, instance: *const c_char) -> c_int;
    fn mfp_shim_register_oplus_touch() -> c_int;

    fn mfp_shim_cb_on_enrolled(token: BinderToken, fid: u32, gid: u32, remaining: u32) -> c_int;
    fn mfp_shim_cb_on_acquired(token: BinderToken, info: i32, vendor: i32) -> c_int;
    fn mfp_shim_cb_on_authenticated(
        token: BinderToken,
        fid: u32,
        gid: u32,
        hat: *const u8,
        hat_len: usize,
    ) -> c_int;
    fn mfp_shim_cb_on_error(token: BinderToken, error: i32, vendor: i32) -> c_int;
    fn mfp_shim_cb_on_removed(token: BinderToken, fid: u32, gid: u32, remaining: u32) -> c_int;
    fn mfp_shim_cb_on_enumerate(token: BinderToken, fid: u32, gid: u32, remaining: u32) -> c_int;
    fn mfp_shim_cb_ex_on_fingerprint_cmd(
        handle: BinderToken,
        cmd_id: i32,
        result: *const u8,
        len: usize,
        result_len: u32,
    ) -> c_int;
    fn mfp_shim_cb_ex_on_engineering_info(
        handle: BinderToken,
        length: u32,
        keys: *const u32,
        nkeys: usize,
        values: *const *const c_char,
        nvalues: usize,
    ) -> c_int;

    fn mfp_shim_touch_set_mode_value(mode: i32, value: i32) -> c_int;
    fn mfp_shim_touch_get_mode_value(mode: i32) -> c_int;
    fn mfp_shim_touch_link_to_death() -> c_int;
    fn mfp_shim_touch_unlink_to_death() -> c_int;
    #[allow(dead_code)]
    fn mfp_shim_touch_available() -> c_int;

    fn mfp_shim_sensor_create_queue() -> *mut c_void;
    fn mfp_shim_sensor_queue_enable(queue: *mut c_void, handle: i32, sampling_us: i32, batch_us: i64) -> c_int;
    fn mfp_shim_sensor_queue_disable(queue: *mut c_void, handle: i32) -> c_int;
    fn mfp_shim_sensor_queue_release(queue: *mut c_void);

    fn mfp_shim_misight_send(event_id: u32, vendor_error: i32, vendor_code: i32) -> c_int;
}

#[cfg(target_os = "android")]
pub struct AndroidRuntime;
#[cfg(target_os = "android")]
pub struct AndroidCallbackSender;
#[cfg(target_os = "android")]
pub struct AndroidTouchFeature;
#[cfg(target_os = "android")]
pub struct AndroidMiSight;

#[cfg(target_os = "android")]
impl RpcRuntime for AndroidRuntime {
    fn configure_rpc_threadpool(&self, max_threads: usize, join: bool) {
        unsafe { mfp_shim_configure_rpc_threadpool(max_threads, join) }
    }
    fn join_rpc_threadpool(&self) {
        unsafe { mfp_shim_join_rpc_threadpool() }
    }
    fn register_biometrics_service(&self) -> i32 {
        let rc = register("android.hardware.biometrics.fingerprint@2.1::IBiometricsFingerprint");
        // Best-effort: also expose the node under the OPlus ColorOS name
        // (same binder, full interface chain). hwservicemanager may deny
        // it on firmwares without an hwservice_contexts entry; the
        // ColorOS framework still reaches the node via castFrom() on the
        // android binder, so failure here is not fatal.
        let _ = register("vendor.oplus.hardware.biometrics.fingerprint@2.1::IBiometricsFingerprint");
        // Best-effort stub for the OPlus display panel feature service:
        // without it ColorOS cannot query FOD color-calibration support
        // and forces the lockscreen color mode, shifting colors. Denied
        // by hwservicemanager on firmwares without the SEPolicy entry.
        let _ = register("vendor.oplus.hardware.displaypanelfeature@1.0::IDisplayPanelFeature");
        // Best-effort AIDL stub for the OPlus touch HAL
        // (vendor.oplus.hardware.touch.IOplusTouch/default): lets the
        // ColorOS stack drive double-tap-to-wake through its normal
        // touchWriteNodeFile path, translated in Rust to Xiaomi
        // TouchFeature mode 14. Denied by servicemanager without an
        // SEPolicy entry on some firmwares; failure is not fatal.
        let _ = unsafe { mfp_shim_register_oplus_touch() };
        rc
    }
    fn register_xiaomi_service(&self) -> i32 {
        register("vendor.xiaomi.hardware.fingerprintextension@1.0::IXiaomiFingerprint")
    }
    fn register_fx_tunnel_service(&self) -> i32 {
        register("vendor.xiaomi.hardware.fx.tunnel@1.0::IMiFxTunnel")
    }
    fn register_sensor_test_service(&self) -> i32 {
        register("com.fingerprints.extension@3.0::IFingerprintSensorTest")
    }
    fn register_navigation_service(&self) -> i32 {
        register("com.fingerprints.extension@3.0::IFingerprintNavigation")
    }
    fn register_displaypanel_service(&self) -> i32 {
        register("vendor.oplus.hardware.displaypanelfeature@1.0::IDisplayPanelFeature")
    }
    fn register_touch_service(&self) -> i32 {
        unsafe { mfp_shim_register_oplus_touch() }
    }
}

#[cfg(target_os = "android")]
fn register(descriptor: &str) -> i32 {
    let d = std::ffi::CString::new(descriptor).unwrap();
    let inst = std::ffi::CString::new("default").unwrap();
    unsafe { mfp_shim_register_service(d.as_ptr(), inst.as_ptr()) }
}

#[cfg(target_os = "android")]
impl ClientCallbackSender for AndroidCallbackSender {
    fn on_enrolled(&self, t: BinderToken, fid: u32, gid: u32, rem: u32) -> i32 {
        unsafe { mfp_shim_cb_on_enrolled(t, fid, gid, rem) }
    }
    fn on_acquired(&self, t: BinderToken, info: i32, vendor: i32) -> i32 {
        unsafe { mfp_shim_cb_on_acquired(t, info, vendor) }
    }
    fn on_authenticated(&self, t: BinderToken, fid: u32, gid: u32, hat: Option<&[u8]>) -> i32 {
        match hat {
            Some(h) => unsafe { mfp_shim_cb_on_authenticated(t, fid, gid, h.as_ptr(), h.len()) },
            None => unsafe { mfp_shim_cb_on_authenticated(t, fid, gid, std::ptr::null(), 0) },
        }
    }
    fn on_error(&self, t: BinderToken, e: i32, v: i32) -> i32 {
        unsafe { mfp_shim_cb_on_error(t, e, v) }
    }
    fn on_removed(&self, t: BinderToken, fid: u32, gid: u32, rem: u32) -> i32 {
        unsafe { mfp_shim_cb_on_removed(t, fid, gid, rem) }
    }
    fn on_enumerate(&self, t: BinderToken, fid: u32, gid: u32, rem: u32) -> i32 {
        unsafe { mfp_shim_cb_on_enumerate(t, fid, gid, rem) }
    }
    fn oplus_on_fingerprint_cmd(
        &self,
        h: BinderToken,
        cmd_id: i32,
        result: &[u8],
        result_len: u32,
    ) -> i32 {
        unsafe {
            mfp_shim_cb_ex_on_fingerprint_cmd(
                h,
                cmd_id,
                result.as_ptr(),
                result.len(),
                result_len,
            )
        }
    }
    fn oplus_on_engineering_info(
        &self,
        h: BinderToken,
        length: u32,
        keys: &[u32],
        values: &[String],
    ) -> i32 {
        let cvals: Vec<std::ffi::CString> = values
            .iter()
            .map(|s| std::ffi::CString::new(s.as_str()).unwrap_or_default())
            .collect();
        let ptrs: Vec<*const c_char> = cvals.iter().map(|c| c.as_ptr()).collect();
        unsafe {
            mfp_shim_cb_ex_on_engineering_info(
                h,
                length,
                keys.as_ptr(),
                keys.len(),
                ptrs.as_ptr(),
                ptrs.len(),
            )
        }
    }
}

#[cfg(target_os = "android")]
impl TouchFeatureService for AndroidTouchFeature {
    fn set_mode_value(&self, mode: i32, value: i32) -> i32 {
        unsafe { mfp_shim_touch_set_mode_value(mode, value) }
    }
    fn get_mode_value(&self, mode: i32) -> i32 {
        unsafe { mfp_shim_touch_get_mode_value(mode) }
    }
    fn link_to_death(&self) -> i32 {
        unsafe { mfp_shim_touch_link_to_death() }
    }
    fn unlink_to_death(&self) -> i32 {
        unsafe { mfp_shim_touch_unlink_to_death() }
    }
}

#[cfg(target_os = "android")]
impl MiSightSender for AndroidMiSight {
    fn send_event(&self, event_id: u32, vendor_error: i32, vendor_code: i32) -> i32 {
        unsafe { mfp_shim_misight_send(event_id, vendor_error, vendor_code) }
    }
}

#[cfg(target_os = "android")]
pub struct AndroidSensorManager;

#[cfg(target_os = "android")]
struct AndroidQueue {
    ptr: *mut c_void,
}
// The shim queue handle is only accessed through its mutex-serialised
// C API (see shim/hidl_shim.cpp), so sharing it is sound.
#[cfg(target_os = "android")]
unsafe impl Send for AndroidQueue {}
#[cfg(target_os = "android")]
unsafe impl Sync for AndroidQueue {}
#[cfg(target_os = "android")]
impl SensorQueue for AndroidQueue {
    fn enable_sensor(&self, handle: i32, sampling_us: i32, batch_us: i64) -> i32 {
        unsafe { mfp_shim_sensor_queue_enable(self.ptr, handle, sampling_us, batch_us) }
    }
    fn disable_sensor(&self, handle: i32) -> i32 {
        unsafe { mfp_shim_sensor_queue_disable(self.ptr, handle) }
    }
}
#[cfg(target_os = "android")]
impl Drop for AndroidQueue {
    fn drop(&mut self) {
        if !self.ptr.is_null() {
            unsafe { mfp_shim_sensor_queue_release(self.ptr) };
        }
    }
}

#[cfg(target_os = "android")]
impl SensorManagerService for AndroidSensorManager {
    fn create_event_queue(&self) -> Result<Box<dyn SensorQueue>, i32> {
        let p = unsafe { mfp_shim_sensor_create_queue() };
        if p.is_null() {
            Err(-1)
        } else {
            Ok(Box::new(AndroidQueue { ptr: p }))
        }
    }
    fn get_sensor_list(&self) -> Result<Vec<SensorInfoRaw>, i32> {
        // The shim exposes the parsed list via a flat C buffer; see
        // shim/hidl_shim.cpp (mfp_sensor_list_count / _get).
        extern "C" {
            fn mfp_shim_sensor_list_count() -> c_int;
            fn mfp_shim_sensor_list_get(
                idx: c_int,
                handle: *mut i32,
                ty: *mut i32,
                is_wakeup: *mut i32,
                name: *mut c_char,
                name_cap: usize,
                vendor: *mut c_char,
                vendor_cap: usize,
            ) -> c_int;
        }
        let n = unsafe { mfp_shim_sensor_list_count() };
        if n < 0 {
            return Err(n);
        }
        let mut out = Vec::new();
        for i in 0..n {
            let (mut handle, mut ty, mut wake) = (0i32, 0i32, 0i32);
            let mut name = vec![0u8; 128];
            let mut vendor = vec![0u8; 128];
            let rc = unsafe {
                mfp_shim_sensor_list_get(
                    i,
                    &mut handle,
                    &mut ty,
                    &mut wake,
                    name.as_mut_ptr() as *mut c_char,
                    name.len(),
                    vendor.as_mut_ptr() as *mut c_char,
                    vendor.len(),
                )
            };
            if rc != 0 {
                continue;
            }
            let to_string = |b: &[u8]| {
                let end = b.iter().position(|&c| c == 0).unwrap_or(b.len());
                String::from_utf8_lossy(&b[..end]).into_owned()
            };
            out.push(SensorInfoRaw {
                handle,
                name: to_string(&name),
                vendor: to_string(&vendor),
                version: 0,
                ty,
                is_wakeup: wake != 0,
            });
        }
        Ok(out)
    }
}

/// Sensor event entry point called from the shim's callback binder node.
/// Signature mirrors android::SensorCallback::onEvent -> stored fn pointer.
#[no_mangle]
pub extern "C" fn mfp_rust_sensor_event(event: *const SensorEvent) {
    if event.is_null() {
        return;
    }
    let ev = unsafe { &*event };
    crate::sensors::dispatch_sensor_event(ev.key(), ev);
}

#[cfg(not(target_os = "android"))]
mod host_stubs {
    use super::*;

    pub struct HostRuntime;
    impl RpcRuntime for HostRuntime {
        fn configure_rpc_threadpool(&self, _t: usize, _j: bool) {}
        fn join_rpc_threadpool(&self) {
            // Nothing to join on host; main returns after registration.
        }
        fn register_biometrics_service(&self) -> i32 { 0 }
        fn register_xiaomi_service(&self) -> i32 { 0 }
        fn register_fx_tunnel_service(&self) -> i32 { 0 }
        fn register_sensor_test_service(&self) -> i32 { 0 }
        fn register_navigation_service(&self) -> i32 { 0 }
        fn register_displaypanel_service(&self) -> i32 { 0 }
        fn register_touch_service(&self) -> i32 { 0 }
    }

    pub struct HostCallbackSender;
    impl ClientCallbackSender for HostCallbackSender {
        fn on_enrolled(&self, _t: BinderToken, _f: u32, _g: u32, _r: u32) -> i32 { 0 }
        fn on_acquired(&self, _t: BinderToken, _i: i32, _v: i32) -> i32 { 0 }
        fn on_authenticated(&self, _t: BinderToken, _f: u32, _g: u32, _h: Option<&[u8]>) -> i32 { 0 }
        fn on_error(&self, _t: BinderToken, _e: i32, _v: i32) -> i32 { 0 }
        fn on_removed(&self, _t: BinderToken, _f: u32, _g: u32, _r: u32) -> i32 { 0 }
        fn on_enumerate(&self, _t: BinderToken, _f: u32, _g: u32, _r: u32) -> i32 { 0 }
    }

    pub struct HostTouchFeature;
    impl TouchFeatureService for HostTouchFeature {
        fn set_mode_value(&self, _m: i32, _v: i32) -> i32 { 0 }
        fn get_mode_value(&self, _m: i32) -> i32 { -1000 }
        fn link_to_death(&self) -> i32 { 0 }
        fn unlink_to_death(&self) -> i32 { 0 }
    }

    pub struct HostMiSight;
    impl MiSightSender for HostMiSight {
        fn send_event(&self, _e: u32, _ve: i32, _vc: i32) -> i32 { 0 }
    }

    pub struct HostSensorManager;
    struct HostQueue;
    impl SensorQueue for HostQueue {
        fn enable_sensor(&self, _h: i32, _s: i32, _b: i64) -> i32 { 0 }
        fn disable_sensor(&self, _h: i32) -> i32 { 0 }
    }
    impl SensorManagerService for HostSensorManager {
        fn create_event_queue(&self) -> Result<Box<dyn SensorQueue>, i32> {
            Ok(Box::new(HostQueue))
        }
        fn get_sensor_list(&self) -> Result<Vec<SensorInfoRaw>, i32> {
            Ok(Vec::new())
        }
    }
}

#[cfg(not(target_os = "android"))]
pub use host_stubs::*;

#[cfg(target_os = "android")]
pub fn default_touch_feature() -> Box<dyn TouchFeatureService> {
    Box::new(AndroidTouchFeature)
}
#[cfg(not(target_os = "android"))]
pub fn default_touch_feature() -> Box<dyn TouchFeatureService> {
    Box::new(HostTouchFeature)
}
