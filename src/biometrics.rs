//! `BiometricsFingerprint` — HIDL `IBiometricsFingerprint@2.1` server impl
//! wrapping the vendor C HAL (ANALYSIS.md §5/§8/§9).

use crate::display::DisplayFeatureCtl;
use crate::engine::{EngineMsg, FingerprintEngine, HalDevice};
use crate::fod::FodEngineCore;
use crate::hal::{FingerprintDevice, FingerprintMsg, VENDOR_SCAN_LIST};
use crate::hidl::{BinderToken, ClientCallbackSender, RpcRuntime, NO_BINDER};
use crate::mievent;
use crate::sys;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

pub const STATUS_IDLE: i32 = 0;
pub const STATUS_ENROLL: i32 = 2;
pub const STATUS_ENUMERATE: i32 = 5;
pub const STATUS_REMOVE: i32 = 6;
pub const STATUS_AUTHENTICATE: i32 = 8;

pub const ERROR_CANCELED: i32 = 5;

/// ErrorFilter (0xade4): vendor errno-style rc -> HIDL RequestStatus code.
pub fn error_filter(rc: i32) -> i32 {
    match rc {
        0 => 0,
        -110 | -28 | -22 | -16 | -14 | -13 | -12 | -11 | -5 | -4 | -2 => rc,
        _ => {
            crate::alog!(
                sys::LOG_ERROR,
                "mfp_service",
                "An unknown error returned from fingerprint vendor library: {}",
                rc
            );
            1
        }
    }
}

/// Acquired mapping: (hidlInfo, vendorCode, isVendorCode).
pub fn map_acquired(code: i32) -> (i32, i32, bool) {
    match code {
        0..=5 => (code, 0, false),
        _ if code >= 1000 => (6, code - 1000, true),
        _ => {
            crate::alog!(
                sys::LOG_ERROR,
                "mfp_service",
                "Unknown acquiredmsg from fingerprint vendor library: {}",
                code
            );
            (2, 0, false)
        }
    }
}

/// Error mapping: (hidlError, vendorCode, enterIdle).
pub fn map_error(code: i32) -> (i32, i32, bool) {
    if code < 8 && code >= 0 {
        let known = (0xde_u32 >> code) & 1 == 1; // {1,2,3,4,6,7}
        if known {
            return (code, 0, false);
        }
        if code == 5 {
            return (5, 0, true);
        }
        // code == 0 falls to the vendor/unknown path below
    }
    if code >= 1000 {
        (8, code - 1000, false)
    } else if !(0..8).contains(&code) || code == 0 {
        crate::alog!(
            sys::LOG_ERROR,
            "mfp_service",
            "Unknown error from fingerprint vendor library: {}",
            code
        );
        (2, 0, false)
    } else {
        (code, 0, code == 5)
    }
}

pub struct BiometricsFingerprint {
    pub device: Mutex<Option<HalDevice>>,
    pub engine: Arc<FingerprintEngine>,
    pub display_ctl: Arc<DisplayFeatureCtl>,
    pub fod_core: Arc<FodEngineCore>,
    status: AtomicI32,
    client_cb: Mutex<Option<BinderToken>>,
    cb_lock: Mutex<()>,
    callback_sender: Arc<dyn ClientCallbackSender>,
    runtime: Arc<dyn RpcRuntime>,
    mievent_sender: Arc<dyn crate::hidl::MiSightSender>,
}

static INSTANCE: OnceLock<Arc<BiometricsFingerprint>> = OnceLock::new();
static NOTIFY_HOLDER: Mutex<Option<Arc<BiometricsFingerprint>>> = Mutex::new(None);
static MISTOUCH_REPORTED: AtomicBool = AtomicBool::new(false);

impl BiometricsFingerprint {
    /// getInstance(): construct on first use (runs openHal in ctor).
    pub fn get_instance(runtime: Arc<dyn RpcRuntime>) -> Arc<Self> {
        INSTANCE
            .get_or_init(|| BiometricsFingerprint::construct(runtime))
            .clone()
    }

    /// For host/test paths where no runtime registration happens.
    pub fn get_instance_default() -> Arc<Self> {
        BiometricsFingerprint::get_instance(crate::default_runtime())
    }

    fn construct(runtime: Arc<dyn RpcRuntime>) -> Arc<Self> {
        #[cfg(target_os = "android")]
        let callback_sender: Arc<dyn ClientCallbackSender> =
            Arc::new(crate::hidl::AndroidCallbackSender);
        #[cfg(target_os = "android")]
        let mievent_sender: Arc<dyn crate::hidl::MiSightSender> =
            Arc::new(crate::hidl::AndroidMiSight);
        #[cfg(not(target_os = "android"))]
        let callback_sender: Arc<dyn ClientCallbackSender> =
            Arc::new(crate::hidl::HostCallbackSender);
        #[cfg(not(target_os = "android"))]
        let mievent_sender: Arc<dyn crate::hidl::MiSightSender> =
            Arc::new(crate::hidl::HostMiSight);

        let this = Arc::new(BiometricsFingerprint {
            device: Mutex::new(None),
            engine: FingerprintEngine::get_instance(),
            display_ctl: DisplayFeatureCtl::get_instance(),
            fod_core: FodEngineCore::get_instance(),
            status: AtomicI32::new(0),
            client_cb: Mutex::new(None),
            cb_lock: Mutex::new(()),
            callback_sender,
            runtime,
            mievent_sender,
        });
        // Original sets the singleton global before openHal() so HAL
        // callbacks arriving during open resolve to this object.
        *NOTIFY_HOLDER.lock().unwrap() = Some(Arc::clone(&this));
        // openHal() (also runs the dummy FX services first)
        let dev = this.open_hal();
        match dev {
            Some(device) => {
                *this.device.lock().unwrap() = Some(device.clone());
                this.engine.set_device(device.clone());
                this.engine.start();
                // FodEngineCore::init (already-init guard inside).
                this.fod_core.init();
            }
            None => {
                crate::alog!(
                    sys::LOG_ERROR,
                    "mfp_service",
                    "Can't open HAL module"
                );
            }
        }
        this
    }

    fn device_ref(&self) -> Option<HalDevice> {
        self.device.lock().unwrap().clone()
    }

    pub fn status(&self) -> i32 {
        self.status.load(Ordering::Relaxed)
    }
    fn set_status(&self, v: i32) {
        self.status.store(v, Ordering::Relaxed);
    }

    // -- openHal (0xa070) ----------------------------------------------------

    /// Runs dummy registration first, then the vendor scan/open sequence.
    /// Returns the opened device (stored by the caller).
    pub fn open_hal(&self) -> Option<HalDevice> {
        crate::alog!(2, "mfp_service", "Opening fingerprint hal library (native OpenHal)");

        // Product-specific FOD location for umi/cmi on P1/P0.1 hardware.
        let product = sys::property_get("ro.product.name", "");
        let hwlevel = sys::property_get("ro.boot.hwlevel", "");
        crate::alog!(sys::LOG_DEBUG, "mfp_service", "check product: {}", product);
        crate::alog!(sys::LOG_DEBUG, "mfp_service", "check hw_version: {}", hwlevel);
        if !product.is_empty()
            && !hwlevel.is_empty()
            && (hwlevel == "P1" || hwlevel == "P0.1")
            && (product == "umi" || product == "cmi")
        {
            sys::property_set("persist.vendor.sys.fp.fod.location.X_Y", "449,1825");
        }

        mievent::MIEVENT_ENABLED
            .store(sys::property_get_bool("ro.hardware.fp.mievent", false), Ordering::Relaxed);

        crate::alog!(sys::LOG_DEBUG, "mfp_service", "run first dummy serivce");
        crate::dummy::run_fx_dummy(&*self.runtime);
        crate::alog!(sys::LOG_DEBUG, "mfp_service", "run second dummy serivce");
        crate::dummy::run_fx_two_dummy(&*self.runtime);
        crate::alog!(sys::LOG_DEBUG, "mfp_service", "run all dummy serivce done");

        // Try the persisted vendor first (unless empty/"none").
        let persisted = sys::property_get("persist.vendor.sys.fp.vendor", "");
        if !persisted.is_empty() && persisted != "none" {
            crate::alog!(
                sys::LOG_DEBUG,
                "mfp_service",
                "get property {}={}",
                "persist.vendor.sys.fp.vendor",
                persisted
            );
            match self.try_open_vendor(&persisted) {
                OpenOutcome::Opened(dev) => return Some(dev),
                OpenOutcome::Failed(_) | OpenOutcome::NotFound => {
                    // fall through to scan
                }
            }
        }
        self.scan_vendors()
    }

    fn scan_vendors(&self) -> Option<HalDevice> {
        crate::alog!(2, "mfp_service", "scan_vendor starting....");
        sys::property_set("persist.vendor.sys.fp.vendor", "none");
        for vendor in VENDOR_SCAN_LIST {
            match self.try_open_vendor(vendor) {
                OpenOutcome::Opened(dev) => {
                    let rc = sys::property_set("persist.vendor.sys.fp.vendor", vendor);
                    if rc == 0 {
                        crate::alog!(
                            2,
                            "mfp_service",
                            "setprop[{}={}] OK",
                            "persist.vendor.sys.fp.vendor",
                            vendor
                        );
                        return Some(dev);
                    } else {
                        crate::alog!(
                            sys::LOG_ERROR,
                            "mfp_service",
                            "Failed to setprop[{}]",
                            "persist.vendor.sys.fp.vendor"
                        );
                    }
                }
                OpenOutcome::Failed(rc) => {
                    if mievent::MIEVENT_ENABLED.load(Ordering::Relaxed) {
                        mievent::send_initial(&*self.mievent_sender, rc);
                    }
                    crate::alog!(
                        sys::LOG_ERROR,
                        "mfp_service",
                        "Can't open fingerprint {} methods, error: {}",
                        vendor,
                        rc
                    );
                }
                OpenOutcome::NotFound => {
                    // hw_get_module failed: original logs the rc.
                    crate::alog!(
                        sys::LOG_ERROR,
                        "mfp_service",
                        "Can't open fingerprint HW Module, error: {}",
                        -2
                    );
                }
            }
        }
        crate::alog!(sys::LOG_ERROR, "mfp_service", "Failed to find fingerprint vendor");
        // Restart counter: original increments, saturating to "max" at >=4
        // (init stops the service at "max" — see init.mfp-daemon.rc).
        let cur = sys::property_get("vendor.fps_hal.restartimes", "");
        crate::alog!(
            sys::LOG_DEBUG,
            "mfp_service",
            "get property {}={}",
            "vendor.fps_hal.restartimes",
            cur
        );
        if cur != "max" {
            let n: i32 = cur.trim().parse().unwrap_or(0);
            let next = if n < 4 {
                (n + 1).to_string()
            } else {
                "max".to_string()
            };
            sys::property_set("vendor.fps_hal.restartimes", &next);
        }
        None
    }

    /// One vendor attempt: hw_get_module_by_vendor + methods->open +
    /// version check + set_notify + xiaomi service. Mirrors openHal inner flow.
    fn try_open_vendor(&self, vendor: &str) -> OpenOutcome {
        let module = match crate::hal::hw_get_module_by_vendor(
            crate::hal::FINGERPRINT_HARDWARE_MODULE_ID,
            vendor,
        ) {
            Ok(m) if !m.is_null() => m,
            _ => return OpenOutcome::NotFound,
        };
        let module_ref = unsafe { &*module };
        if module_ref.methods.is_null() {
            crate::alog!(sys::LOG_ERROR, "mfp_service", "No valid open method");
            return OpenOutcome::NotFound;
        }
        let methods = unsafe { &*module_ref.methods };
        let open_fn = match methods.open {
            Some(f) => f,
            None => {
                crate::alog!(sys::LOG_ERROR, "mfp_service", "No valid open method");
                return OpenOutcome::NotFound;
            }
        };
        let mut device_ptr: *mut FingerprintDevice = std::ptr::null_mut();
        let rc = unsafe { open_fn(module, std::ptr::null(), &mut device_ptr) };
        if rc != 0 || device_ptr.is_null() {
            return OpenOutcome::Failed(rc);
        }
        let device = unsafe { &*device_ptr };
        crate::alog!(
            sys::LOG_DEBUG,
            "mfp_service",
            "open fingerprint methods OK, find fingerprint vendor {}",
            vendor
        );
        if device.version() != crate::hal::FINGERPRINT_DEVICE_VERSION_2_1 {
            crate::alog!(
                sys::LOG_ERROR,
                "mfp_service",
                "Wrong fp version. Expected {}, got {}",
                crate::hal::FINGERPRINT_DEVICE_VERSION_2_1,
                device.version()
            );
            return OpenOutcome::Failed(device.version() as i32);
        }
        let hal_dev = HalDevice::from_raw(device_ptr);
        let set_notify = device.set_notify;
        match set_notify {
            Some(f) => {
                let rc = unsafe { f(device_ptr, hal_notify_trampoline) };
                if rc != 0 {
                    crate::alog!(
                        sys::LOG_ERROR,
                        "mfp_service",
                        "Can't register fingerprint module callback, error: {}",
                        rc
                    );
                    return OpenOutcome::Failed(rc);
                }
            }
            None => {
                crate::alog!(sys::LOG_ERROR, "mfp_service", "No valid open method");
                return OpenOutcome::Failed(-22);
            }
        }
        // addXiaomiFingerService
        if crate::xiaomi::add_xiaomi_finger_service(&hal_dev, &*self.runtime) != 0 {
            crate::alog!(
                sys::LOG_ERROR,
                "mfp_service",
                "Can't register mifingerprint service, error: {}",
                -1
            );
            return OpenOutcome::Failed(-1);
        }
        crate::alog!(2, "mfp_service", "mifingerprint HAL initialized successfully");
        OpenOutcome::Opened(hal_dev)
    }

    // -- HIDL methods --------------------------------------------------------

    pub fn set_notify(&self, token: BinderToken) {
        let _g = self.cb_lock.lock().unwrap();
        *self.client_cb.lock().unwrap() = Some(token);
    }

    /// HIDL preEnroll() generates (uint64_t token) — verified in the
    /// generated BnHw/BpHw code of fingerprint@2.1.so.
    pub fn pre_enroll(&self) -> u64 {
        match self.device_ref() {
            Some(dev) => match unsafe { dev.as_ref() } {
                Some(d) => match d.pre_enroll {
                    Some(f) => unsafe { f(dev.raw()) },
                    None => 0,
                },
                None => 0,
            },
            None => 0,
        }
    }

    pub fn enroll(&self, hat: &[u8], gid: u32, timeout_sec: u32) -> i32 {
        crate::alog!(sys::LOG_DEBUG, "mfp_service", "enroll");
        self.set_status(STATUS_ENROLL);
        let rc = match self.device_ref() {
            Some(dev) => match unsafe { dev.as_ref() } {
                Some(d) => match d.enroll {
                    Some(f) => unsafe { f(dev.raw(), hat.as_ptr(), gid, timeout_sec) },
                    None => -1,
                },
                None => -1,
            },
            None => -1,
        };
        error_filter(rc)
    }

    pub fn post_enroll(&self) -> i32 {
        let rc = self.call_dev(|d, p| match d.post_enroll {
            Some(f) => unsafe { f(p) },
            None => -1,
        });
        error_filter(rc)
    }

    pub fn get_authenticator_id(&self) -> u64 {
        self.device_ref().and_then(|dev| {
            unsafe { dev.as_ref() }.and_then(|d| {
                d.get_authenticator_id
                    .map(|f| unsafe { f(dev.raw()) })
            })
        }).unwrap_or(0)
    }

    pub fn cancel(&self) -> i32 {
        crate::alog!(sys::LOG_DEBUG, "mfp_service", "cancel");
        crate::alog!(
            sys::LOG_DEBUG,
            "mfp_service",
            "CurrentStatus({})",
            self.status()
        );
        if self.status() == STATUS_IDLE {
            crate::alog!(sys::LOG_WARN, "mfp_service", "<IDLE> cancel");
            self.set_status(STATUS_IDLE);
            // Direct onError(CANCELED, 0) to the client (original quirk:
            // the third argument register held mDevice in decompilation;
            // the HIDL call is onError(error, vendorCode)).
            if let Some(token) = *self.client_cb.lock().unwrap() {
                let rc = self.callback_sender.on_error(token, ERROR_CANCELED, 0);
                if rc != 0 {
                    crate::alog!(
                        sys::LOG_ERROR,
                        "mfp_service",
                        "failed to invoke fingerprint onError callback"
                    );
                }
            }
            0
        } else {
            // Async through FingerprintEngine looper ('CANC').
            self.engine.post(EngineMsg::Cancel);
            0
        }
    }

    pub fn enumerate(&self) -> i32 {
        crate::alog!(sys::LOG_DEBUG, "mfp_service", "enumerate");
        self.set_status(STATUS_ENUMERATE);
        crate::alog!(
            sys::LOG_DEBUG,
            "mfp_service",
            "enumerate currentStatus({})",
            STATUS_ENUMERATE
        );
        let rc = self.call_dev(|d, p| match d.enumerate {
            Some(f) => unsafe { f(p) },
            None => -1,
        });
        error_filter(rc)
    }

    pub fn remove(&self, gid: u32, fid: u32) -> i32 {
        crate::alog!(sys::LOG_DEBUG, "mfp_service", "remove");
        self.set_status(STATUS_REMOVE);
        let rc = self.call_dev(|d, p| match d.remove {
            Some(f) => unsafe { f(p, gid, fid) },
            None => -1,
        });
        error_filter(rc)
    }

    pub fn set_active_group(&self, gid: u32, store_path: &str) -> i32 {
        crate::alog!(sys::LOG_DEBUG, "mfp_service", "setActiveGroup gid={} path={}", gid, store_path);
        if store_path.is_empty() || store_path.len() >= 0x1000 {
            crate::alog!(sys::LOG_ERROR, "mfp_service", "Bad path length: {}", store_path.len());
            return -22;
        }
        if !sys::access_path(store_path, sys::W_OK) {
            // Original falls into the generic error return (-22).
            return -22;
        }
        match self.device_ref() {
            Some(dev) => {
                let rc = match unsafe { dev.as_ref() } {
                    Some(d) => match d.set_active_group {
                        Some(f) => {
                            let c = std::ffi::CString::new(store_path).unwrap_or_default();
                            unsafe { f(dev.raw(), gid, c.as_ptr()) }
                        }
                        None => -22,
                    },
                    None => -22,
                };
                if rc == -22 && self.device_ref().is_none() {
                    crate::alog!(sys::LOG_ERROR, "mfp_service", "No valid device");
                }
                error_filter(rc)
            }
            None => {
                crate::alog!(sys::LOG_ERROR, "mfp_service", "No valid device");
                -22
            }
        }
    }

    pub fn authenticate(&self, operation_id: u64, gid: u32) {
        crate::alog!(sys::LOG_DEBUG, "mfp_service", "start authenticate");
        self.set_status(STATUS_AUTHENTICATE);
        self.engine.set_anti_mistouch_count(0);
        self.engine.post(EngineMsg::Auth {
            operation_id: operation_id as i64,
            gid,
        });
    }

    pub fn debug(&self, fd: i32) {
        crate::alog!(sys::LOG_ERROR, "mfp_service", "called by bugreport");
        if fd < 1 {
            crate::alog!(
                sys::LOG_ERROR,
                "mfp_service",
                "Invalid parameters passed to debug()"
            );
            return;
        }
        crate::alog!(sys::LOG_ERROR, "mfp_service", "bugreport fd = {} ", fd);
        for path in [
            "/data/vendor/fpdump/fp_local_data.txt",
            "/data/vendor/fpdump/fp_init_log.txt",
            "/data/vendor/fpdump/fp_log.txt",
            "/data/vendor/fpdump/fp_log2.txt",
        ] {
            self.copy_data_to_bugreport(fd, path);
        }
    }

    /// CopyDataToBugreport (0xb988): header + file in 1 KiB blocks + footer.
    pub fn copy_data_to_bugreport(&self, out_fd: i32, path: &str) {
        if out_fd < 1 {
            return;
        }
        let header = format!("start to dump fp log file:{} to bugreport\n\n", path);
        sys::write_fd(out_fd, header.as_bytes());
        let fd = sys::open_path(path, sys::O_RDWR);
        if fd < 0 {
            crate::alog!(
                sys::LOG_ERROR,
                "mfp_service",
                "data_fd = {} is null, maybe localdata is not supported",
                fd
            );
            return;
        }
        let size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
        let mut remaining = size as i64;
        let mut buf = [0u8; 1024];
        while remaining > 0 {
            let n = sys::read_fd(fd, &mut buf);
            if n < 1 {
                crate::alog!(sys::LOG_ERROR, "mfp_service", "read failed");
                sys::close_fd(fd);
                return;
            }
            sys::write_fd(out_fd, &buf[..n as usize]);
            remaining -= n as i64;
        }
        sys::close_fd(fd);
        let footer = format!("stop dumping fp log file:{} to bugreport\n\n\n", path);
        sys::write_fd(out_fd, footer.as_bytes());
        crate::alog!(sys::LOG_ERROR, "mfp_service", "log_fd file_size = {}", size);
    }

    fn call_dev<F: FnOnce(&FingerprintDevice, *mut FingerprintDevice) -> i32>(&self, f: F) -> i32 {
        match self.device_ref() {
            Some(dev) => match unsafe { dev.as_ref() } {
                Some(d) => f(d, dev.raw()),
                None => -1,
            },
            None => -1,
        }
    }

    // -- notify (vendor callback) -------------------------------------------

    /// Static entry used as the HAL `set_notify` callback. The original
    /// resolves the singleton lazily here.
    pub fn notify_static(msg: *const FingerprintMsg) {
        if msg.is_null() {
            return;
        }
        let holder = NOTIFY_HOLDER.lock().unwrap().clone();
        match holder {
            Some(this) => this.notify(unsafe { &*msg }),
            None => {
                let this = BiometricsFingerprint::get_instance_default();
                this.notify(unsafe { &*msg });
            }
        }
    }

    pub fn notify(&self, msg: &FingerprintMsg) {
        let _g = self.cb_lock.lock().unwrap();
        let token = match *self.client_cb.lock().unwrap() {
            Some(t) if t != NO_BINDER => t,
            _ => {
                crate::alog!(
                    sys::LOG_ERROR,
                    "mfp_service",
                    "Receiving callbacks before the client callback is registered."
                );
                return;
            }
        };
        let ty = msg.ty;
        if !(-1..=6).contains(&ty) {
            return;
        }
        let sender = &self.callback_sender;
        match ty {
            1 => {
                // ACQUIRED
                let raw = msg.acquired_code();
                let (info, vendor, is_vendor) = map_acquired(raw);
                crate::alog!(sys::LOG_WARN, "mfp_service", "onAcquired({}) ({})", info, vendor);
                let mistouch = is_vendor
                    && vendor == self.engine.vendor_mistouch_code - 1000
                    && self.engine.get_anti_mistouch_enable()
                    && self.engine.get_anti_mistouch_count()
                        < self.engine.valid_times_per_screenlock.load(Ordering::Relaxed);
                if mistouch {
                    crate::alog!(
                        sys::LOG_WARN,
                        "mfp_service",
                        "onAcquired({}) ({}), anti mistouch ennabled, report mistouch !",
                        6, vendor
                    );
                    self.display_ctl.set_local_hbm(1);
                    let rc = sender.on_acquired(token, 6, vendor);
                    if rc != 0 {
                        crate::alog!(
                            sys::LOG_ERROR,
                            "mfp_service",
                            "failed to invoke fingerprint onAcquired callback"
                        );
                    }
                    MISTOUCH_REPORTED.store(true, Ordering::Relaxed);
                    self.engine
                        .set_anti_mistouch_count(self.engine.get_anti_mistouch_count() + 1);
                    crate::alog!(
                        sys::LOG_DEBUG,
                        "mfp_service",
                        "mistouch count is add up to = {}",
                        self.engine.get_anti_mistouch_count()
                    );
                } else {
                    let rc = sender.on_acquired(token, info, vendor);
                    if rc != 0 {
                        crate::alog!(
                            sys::LOG_ERROR,
                            "mfp_service",
                            "failed to invoke fingerprint onAcquired callback"
                        );
                    }
                }
                if mievent::MIEVENT_ENABLED.load(Ordering::Relaxed) {
                    mievent::send_acquired(&*self.mievent_sender, raw, info, vendor);
                }
            }
            3 => {
                // ENROLL_RESULT
                let (fid, gid, rem) = (msg.fid(), msg.gid(), msg.remaining);
                if self.status() == STATUS_IDLE {
                    crate::alog!(
                        sys::LOG_WARN,
                        "mfp_service",
                        "<IDLE STATUS>,onEnrollResult(fid={}, gid={}, rem={})",
                        fid, gid, rem
                    );
                    return;
                }
                crate::alog!(
                    sys::LOG_DEBUG,
                    "mfp_service",
                    "onEnrollResult(fid={}, gid={}, rem={})",
                    fid, gid, rem
                );
                let rc = sender.on_enrolled(token, fid, gid, rem);
                if rc != 0 {
                    crate::alog!(
                        sys::LOG_ERROR,
                        "mfp_service",
                        "failed to invoke fingerprint onEnrollResult callback"
                    );
                }
                if rem == 0 {
                    crate::alog!(sys::LOG_DEBUG, "mfp_service", "enroll:enter idle status");
                    self.set_status(STATUS_IDLE);
                }
            }
            4 => {
                // REMOVED: callback fires even in IDLE (original asymmetry).
                let (fid, gid, rem) = (msg.fid(), msg.gid(), msg.remaining);
                if self.status() == STATUS_IDLE {
                    crate::alog!(
                        sys::LOG_WARN,
                        "mfp_service",
                        "<IDLE STATUS>, onRemove(fid={}, gid={}, rem={})",
                        fid, gid, rem
                    );
                }
                crate::alog!(
                    sys::LOG_DEBUG,
                    "mfp_service",
                    "onRemove(fid={}, gid={}, rem={})",
                    fid, gid, rem
                );
                let rc = sender.on_removed(token, fid, gid, rem);
                if rc != 0 {
                    crate::alog!(
                        sys::LOG_ERROR,
                        "mfp_service",
                        "failed to invoke fingerprint onRemoved callback"
                    );
                }
                if rem == 0 {
                    crate::alog!(sys::LOG_DEBUG, "mfp_service", "rm:enter idle status");
                    self.set_status(STATUS_IDLE);
                }
            }
            5 => {
                // AUTHENTICATED
                let (fid, gid) = (msg.fid(), msg.gid());
                if self.status() == STATUS_IDLE {
                    crate::alog!(
                        sys::LOG_WARN,
                        "mfp_service",
                        "<IDLE STATUS>,onAuthenticated(fid={}, gid={})",
                        fid, gid
                    );
                    return;
                }
                crate::alog!(
                    sys::LOG_WARN,
                    "mfp_service",
                    "onAuthenticated(fid={}, gid={})",
                    fid, gid
                );
                if fid == 0 {
                    if !MISTOUCH_REPORTED.load(Ordering::Relaxed) {
                        let rc = sender.on_authenticated(token, 0, gid, None);
                        if rc != 0 {
                            crate::alog!(
                                sys::LOG_ERROR,
                                "mfp_service",
                                "failed to invoke fingerprint onAuthenticated callback"
                            );
                        }
                        self.fod_core.set_fod_auth_state(1);
                    }
                    MISTOUCH_REPORTED.store(false, Ordering::Relaxed);
                } else {
                    self.engine.set_anti_mistouch_count(0);
                    let hat = msg.hat_bytes();
                    let rc = sender.on_authenticated(token, fid, gid, Some(&hat[..]));
                    if rc != 0 {
                        crate::alog!(
                            sys::LOG_ERROR,
                            "mfp_service",
                            "failed to invoke fingerprint onAuthenticated callback"
                        );
                    }
                    self.fod_core.set_fod_auth_state(0);
                    crate::alog!(sys::LOG_DEBUG, "mfp_service", "auth:enter idle status");
                    self.set_status(STATUS_IDLE);
                    MISTOUCH_REPORTED.store(false, Ordering::Relaxed);
                }
            }
            6 => {
                // ENUMERATED: callback fires even in IDLE (original asymmetry).
                let (fid, gid, rem) = (msg.fid(), msg.gid(), msg.remaining);
                if self.status() == STATUS_IDLE {
                    crate::alog!(
                        sys::LOG_WARN,
                        "mfp_service",
                        "<IDLE STATUS>,onEnumerate(fid={}, gid={}, rem={})",
                        fid, gid, rem
                    );
                }
                crate::alog!(
                    sys::LOG_DEBUG,
                    "mfp_service",
                    "onEnumerate(fid={}, gid={}, rem={})",
                    fid, gid, rem
                );
                let rc = sender.on_enumerate(token, fid, gid, rem);
                if rc != 0 {
                    crate::alog!(
                        sys::LOG_ERROR,
                        "mfp_service",
                        "failed to invoke fingerprint onEnumerate callback"
                    );
                }
                if rem == 0 {
                    crate::alog!(sys::LOG_DEBUG, "mfp_service", "enum:enter idle status");
                    self.set_status(STATUS_IDLE);
                }
            }
            -1 => {
                // ERROR
                let raw = msg.error_code();
                let (error, vendor, enter_idle) = map_error(raw);
                crate::alog!(sys::LOG_WARN, "mfp_service", "onError({})", error);
                if enter_idle {
                    crate::alog!(
                        sys::LOG_DEBUG,
                        "mfp_service",
                        "On Error Canceled,enter idle status"
                    );
                    self.set_status(STATUS_IDLE);
                }
                let rc = sender.on_error(token, error, vendor);
                if rc != 0 {
                    crate::alog!(
                        sys::LOG_ERROR,
                        "mfp_service",
                        "failed to invoke fingerprint onError callback"
                    );
                }
                if mievent::MIEVENT_ENABLED.load(Ordering::Relaxed) {
                    mievent::send_onerror(&*self.mievent_sender, raw, error, vendor);
                }
            }
            _ => {}
        }
    }

    /// Destructor equivalent: close the HAL device (+0x70).
    pub fn close_device(&self) {
        crate::alog!(2, "mfp_service", "~BiometricsFingerprint()");
        let taken = self.device.lock().unwrap().take();
        match taken {
            Some(dev) => {
                if let Some(d) = unsafe { dev.as_ref() } {
                    if let Some(f) = d.close_fn {
                        let rc = unsafe { f(dev.raw()) };
                        if rc != 0 {
                            crate::alog!(
                                sys::LOG_ERROR,
                                "mfp_service",
                                "Can't close fingerprint module, error: {}",
                                rc
                            );
                            *self.device.lock().unwrap() = Some(dev);
                            return;
                        }
                    }
                }
            }
            None => {
                crate::alog!(sys::LOG_ERROR, "mfp_service", "No valid device");
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Shim entry points (called from hidl_shim.cpp dispatch threads)
// ---------------------------------------------------------------------------

#[no_mangle]
pub extern "C" fn mfp_rust_biometrics_set_notify(callback_handle: u64) -> u64 {
    let this = BiometricsFingerprint::get_instance_default();
    this.set_notify(callback_handle);
    // Token returned to the framework is the device pointer cast to u64
    // (matches the original generated-code behaviour).
    match this.device_ref() {
        Some(dev) => dev.raw() as u64,
        None => 0,
    }
}

#[no_mangle]
pub extern "C" fn mfp_rust_biometrics_pre_enroll() -> u64 {
    BiometricsFingerprint::get_instance_default().pre_enroll()
}

#[no_mangle]
pub extern "C" fn mfp_rust_biometrics_enroll(
    hat: *const u8,
    gid: u32,
    timeout_sec: u32,
) -> i32 {
    let this = BiometricsFingerprint::get_instance_default();
    let hat_slice = if hat.is_null() {
        &[][..]
    } else {
        unsafe { std::slice::from_raw_parts(hat, 69) }
    };
    this.enroll(hat_slice, gid, timeout_sec)
}

#[no_mangle]
pub extern "C" fn mfp_rust_biometrics_post_enroll() -> i32 {
    BiometricsFingerprint::get_instance_default().post_enroll()
}

#[no_mangle]
pub extern "C" fn mfp_rust_biometrics_get_authenticator_id() -> u64 {
    BiometricsFingerprint::get_instance_default().get_authenticator_id()
}

#[no_mangle]
pub extern "C" fn mfp_rust_biometrics_cancel() {
    let _ = BiometricsFingerprint::get_instance_default().cancel();
}

#[no_mangle]
pub extern "C" fn mfp_rust_biometrics_enumerate() -> i32 {
    BiometricsFingerprint::get_instance_default().enumerate()
}

#[no_mangle]
pub extern "C" fn mfp_rust_biometrics_remove(gid: u32, fid: u32) -> i32 {
    BiometricsFingerprint::get_instance_default().remove(gid, fid)
}

#[no_mangle]
pub extern "C" fn mfp_rust_biometrics_set_active_group(
    gid: u32,
    store_path: *const std::os::raw::c_char,
) -> i32 {
    let path: std::borrow::Cow<'_, str> = if store_path.is_null() {
        std::borrow::Cow::Borrowed("")
    } else {
        unsafe { std::ffi::CStr::from_ptr(store_path) }.to_string_lossy()
    };
    BiometricsFingerprint::get_instance_default().set_active_group(gid, &path)
}

#[no_mangle]
pub extern "C" fn mfp_rust_biometrics_authenticate(operation_id: u64, gid: u32) {
    BiometricsFingerprint::get_instance_default().authenticate(operation_id, gid);
}

#[no_mangle]
pub extern "C" fn mfp_rust_biometrics_debug(fd: i32, _num_options: u32) {
    BiometricsFingerprint::get_instance_default().debug(fd);
}

enum OpenOutcome {
    Opened(HalDevice),
    Failed(i32),
    NotFound,
}

extern "C" fn hal_notify_trampoline(msg: *const FingerprintMsg) {
    BiometricsFingerprint::notify_static(msg);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_filter_mapping() {
        assert_eq!(error_filter(0), 0);
        assert_eq!(error_filter(-22), -22);
        assert_eq!(error_filter(-110), -110);
        assert_eq!(error_filter(-2), -2);
        assert_eq!(error_filter(-999), 1);
        assert_eq!(error_filter(7), 1);
    }

    #[test]
    fn acquired_mapping() {
        assert_eq!(map_acquired(0), (0, 0, false));
        assert_eq!(map_acquired(5), (5, 0, false));
        assert_eq!(map_acquired(1028), (6, 28, true));
        assert_eq!(map_acquired(42), (2, 0, false));
    }

    #[test]
    fn error_mapping() {
        assert_eq!(map_error(1), (1, 0, false));
        assert_eq!(map_error(5), (5, 0, true));
        assert_eq!(map_error(7), (7, 0, false));
        assert_eq!(map_error(1005), (8, 5, false));
        assert_eq!(map_error(0), (2, 0, false));
        assert_eq!(map_error(42), (2, 0, false));
    }
}
