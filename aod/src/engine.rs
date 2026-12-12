//! `FingerprintEngine` (ANALYSIS.md §10): looper thread owning async
//! authenticate/cancel, anti-mistouch counters and cloud-update handlers.
//!
//! ALooper/AMessage (`'AUTH'`/`'CANC'`/`'ENRL'`) become an mpsc channel
//! consumed by a dedicated thread; semantics are unchanged.

use crate::hal::FingerprintDevice;
use crate::sys;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::{mpsc, Arc, Mutex};

pub const WHAT_ENROLL: u32 = 0x454e524f; // 'ENRL'
pub const WHAT_CANCEL: u32 = 0x43414e43; // 'CANC'
pub const WHAT_AUTH: u32 = 0x41555448; // 'AUTH'

/// HAL device handle shared between binder threads, the engine looper
/// thread and the vendor callback thread (as in the original).
#[derive(Clone)]
pub struct HalDevice(pub *mut FingerprintDevice);
unsafe impl Send for HalDevice {}
unsafe impl Sync for HalDevice {}

impl HalDevice {
    pub fn from_raw(p: *mut FingerprintDevice) -> Self {
        HalDevice(p)
    }
    pub fn raw(&self) -> *mut FingerprintDevice {
        self.0
    }
    pub fn is_null(&self) -> bool {
        self.0.is_null()
    }
    pub unsafe fn as_ref(&self) -> Option<&FingerprintDevice> {
        if self.0.is_null() {
            None
        } else {
            Some(&*self.0)
        }
    }
    /// Call `ext_cmd` (+0xd0) if the vendor implements it.
    pub fn ext_cmd(&self, cmd: u32, param: u32) -> Option<i32> {
        unsafe { self.as_ref().and_then(|d| d.call_ext_cmd(cmd, param)) }
    }
}

pub enum EngineMsg {
    Enroll,
    Cancel,
    Auth { operation_id: i64, gid: u32 },
}

pub struct FingerprintEngine {
    pub valid_times_per_screenlock: AtomicI32,
    pub vendor_mistouch_code: i32,
    pub is_fod: bool,
    pub side_unlock_type: u32,
    anti_mistouch_enable: AtomicBool,
    anti_mistouch_count: AtomicI32,
    device: Mutex<Option<HalDevice>>,
    tx: Mutex<Option<mpsc::Sender<EngineMsg>>>,
}

impl FingerprintEngine {
    /// getInstance() singleton (DAT_118900 in the original).
    pub fn get_instance() -> Arc<Self> {
        static INSTANCE: std::sync::OnceLock<Arc<FingerprintEngine>> =
            std::sync::OnceLock::new();
        Arc::clone(INSTANCE.get_or_init(FingerprintEngine::new))
    }

    pub fn new() -> Arc<Self> {
        let is_fod = sys::property_get("ro.hardware.fp.fod", "false") == "true";
        let side_unlock_type = {
            let v = sys::property_get("persist.vendor.sys.fp.side_unlock_type", "0");
            (v.as_bytes().first().copied().unwrap_or(b'0') != b'0') as u32
        };
        let anti_mistouch_enable = if sys::property_get("persist.vendor.sys.fp.fp_anti_mistouch", "false") == "true" {
            is_fod || side_unlock_type == 0
        } else {
            false
        };
        let valid_times = {
            let v = sys::property_get("persist.vendor.sys.fp.valid_times_per_screenlock", "3");
            v.as_bytes().first().copied().unwrap_or(b'3') as i32 - b'0' as i32
        };
        crate::alog!(sys::LOG_ERROR, "Fingerprintengine", "FingerprintEngine");
        Arc::new(FingerprintEngine {
            valid_times_per_screenlock: AtomicI32::new(valid_times),
            vendor_mistouch_code: 1028,
            is_fod,
            side_unlock_type,
            anti_mistouch_enable: AtomicBool::new(anti_mistouch_enable),
            anti_mistouch_count: AtomicI32::new(0),
            device: Mutex::new(None),
            tx: Mutex::new(None),
        })
    }

    /// `start()`: spawn the looper thread once.
    pub fn start(self: &Arc<Self>) {
        crate::alog!(sys::LOG_ERROR, "Fingerprintengine", "FingerprintEngine start");
        let mut slot = self.tx.lock().unwrap();
        if slot.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel::<EngineMsg>();
        *slot = Some(tx);
        let engine = Arc::clone(self);
        std::thread::Builder::new()
            .name("FingerprintEngine".to_string())
            .spawn(move || {
                while let Ok(msg) = rx.recv() {
                    match msg {
                        EngineMsg::Enroll => {
                            crate::alog!(sys::LOG_ERROR, "Fingerprintengine", "async Enroll");
                        }
                        EngineMsg::Cancel => {
                            crate::alog!(sys::LOG_ERROR, "Fingerprintengine", "async Cancel");
                            let dev = engine.device.lock().unwrap().clone();
                            if let Some(dev) = dev {
                                if let Some(d) = unsafe { dev.as_ref() } {
                                    if let Some(f) = d.cancel {
                                        unsafe { f(dev.raw()) };
                                    }
                                }
                            }
                        }
                        EngineMsg::Auth { operation_id, gid } => {
                            crate::alog!(
                                sys::LOG_DEBUG,
                                "Fingerprintengine",
                                "async Auth,operationId:{},gid:{}",
                                operation_id,
                                gid
                            );
                            let dev = engine.device.lock().unwrap().clone();
                            if let Some(dev) = dev {
                                if let Some(d) = unsafe { dev.as_ref() } {
                                    if let Some(f) = d.authenticate {
                                        unsafe { f(dev.raw(), operation_id as u64, gid) };
                                    }
                                }
                            }
                        }
                    }
                }
            })
            .ok();
    }

    pub fn set_device(&self, dev: HalDevice) {
        // Original also caches *(device+0xd0) into a global fn pointer;
        // the Rust equivalent is simply reading ext_cmd at call time.
        *self.device.lock().unwrap() = Some(dev);
    }

    pub fn device(&self) -> Option<HalDevice> {
        self.device.lock().unwrap().clone()
    }

    pub fn post(&self, msg: EngineMsg) -> bool {
        match self.tx.lock().unwrap().as_ref() {
            Some(tx) => tx.send(msg).is_ok(),
            None => false,
        }
    }

    pub fn set_anti_mistouch_count(&self, v: i32) {
        self.anti_mistouch_count.store(v, Ordering::Relaxed);
    }
    pub fn get_anti_mistouch_count(&self) -> i32 {
        self.anti_mistouch_count.load(Ordering::Relaxed)
    }
    pub fn get_anti_mistouch_enable(&self) -> bool {
        self.anti_mistouch_enable.load(Ordering::Relaxed)
    }
    fn set_anti_mistouch_enable(&self, v: bool) {
        self.anti_mistouch_enable.store(v, Ordering::Relaxed);
    }

    /// Cloud cmd 14 (Xiaomi extCmd).
    pub fn handler_cloud_update_anti_mistouch(&self, cmd: u32, param: i32) {
        crate::alog!(sys::LOG_DEBUG, "Fingerprintengine", "handlerCloudUpdateAntiMistouch");
        if (param | 0x10) == 0x10 {
            let enable = param == 0x10;
            sys::property_set(
                "persist.vendor.sys.fp.fp_anti_mistouch",
                if enable { "true" } else { "false" },
            );
            let new_enable = enable && (self.is_fod || self.side_unlock_type == 0);
            // Original: enable = isFod ? (param==16) : (sideType==0 && param==16)
            self.set_anti_mistouch_enable(new_enable);
            if let Some(dev) = self.device() {
                let _ = dev.ext_cmd(cmd, enable as u32);
            }
        }
        if param & 1 != 0 {
            let valid = (param >> 4) & 0xf;
            self.valid_times_per_screenlock.store(valid, Ordering::Relaxed);
            sys::property_set(
                "persist.vendor.sys.fp.valid_times_per_screenlock",
                &valid.to_string(),
            );
        }
    }

    /// Cloud cmd 11.
    pub fn handler_cloud_update_ocp_control(&self, cmd: u32, param: i32) {
        crate::alog!(sys::LOG_DEBUG, "Fingerprintengine", "handlerCloudUpdateOcpControl");
        if (param | 0x10) == 0x10 {
            let on = param == 0x10;
            crate::alog!(sys::LOG_DEBUG, "Fingerprintengine", "ocp control function is {}", on as i32);
            sys::property_set(
                "persist.vendor.sys.fp.fp_ocp_control",
                if on { "true" } else { "false" },
            );
            if let Some(dev) = self.device() {
                let _ = dev.ext_cmd(cmd, on as u32);
            }
        }
    }

    /// Cloud cmd 15: original is an empty stub (log only).
    pub fn handler_cloud_update_low_brightness_auth(&self) {
        crate::alog!(sys::LOG_DEBUG, "Fingerprintengine", "handlerCloudUpdateLowBrightnessAuth");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ctor_defaults_from_props() {
        // Host fallback reads env; ensure keys absent -> defaults
        std::env::remove_var("persist.vendor.sys.fp.valid_times_per_screenlock");
        let e = FingerprintEngine::new();
        assert_eq!(e.valid_times_per_screenlock.load(Ordering::Relaxed), 3);
        assert_eq!(e.vendor_mistouch_code, 1028);
        assert!(!e.get_anti_mistouch_enable());
    }
}
