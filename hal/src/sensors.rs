//! Sensor stack (ANALYSIS.md §15): `SensorCtrlIntf` singleton with a
//! 20-entry callback table + refcounts, `SensorControl` (ISensorManager
//! client) and `FodSensorMonitor` (light/lux for low-brightness unlock).

use crate::hidl::{SensorEvent, SensorManagerService, SensorQueue};
use crate::sys;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

/// Table callback signature: (key, event, cookie).
pub type SensorRecordFn = fn(i32, &SensorEvent, *mut std::ffi::c_void);

pub const MAX_CALLBACKS: usize = 20;
pub const SENSOR_TYPE_LIGHT: i32 = 5;
pub const FOLD_SENSOR_A: i32 = 0x1fa2_689;
pub const FOLD_SENSOR_B: i32 = 0x1fa2_68f;
pub const FALLBACK_SENSOR_TYPE: i32 = 0x1fa2_6a4;
pub const FALLBACK_SENSOR_TYPE_ALT: i32 = 0x1fa2_690;

#[derive(Default)]
pub struct SensorCtrlIntf {
    // (callbacks hold opaque cookie pointers, like the original table)
    // light sensors: slots [disp]
    light_ctl: [Option<Arc<SensorControl>>; 2],
    fold_ctl: [Option<Arc<SensorControl>>; 2],
    light_inited: [bool; 2],
    fold_inited: [bool; 2],
    light_running: [bool; 2],
    fold_running: [bool; 2],
    light_user_flag: [bool; 4],
    fold_user_flag: [bool; 4],
    light_refcount: [i32; 2],
    fold_refcount: [i32; 2],
    // callback table
    callbacks: Vec<(SensorRecordFn, *mut std::ffi::c_void)>,
}

// Cookies are opaque shim/monitor pointers, only ever passed back to the
// registered callback — same trust as the original C++ table.
unsafe impl Send for SensorCtrlIntf {}
unsafe impl Sync for SensorCtrlIntf {}

impl SensorCtrlIntf {
    pub fn new() -> Self {
        crate::alog!(sys::LOG_DEBUG, "SensorControl", "FODSensorCtrl ");
        SensorCtrlIntf::default()
    }

    pub fn register_callback(&mut self, f: SensorRecordFn, cookie: *mut std::ffi::c_void) {
        if self.callbacks.len() < MAX_CALLBACKS {
            self.callbacks.push((f, cookie));
        }
    }

    /// SensorRecordCallbackFunction body (0x12c8c).
    pub fn dispatch(&self, key: i32, event: &SensorEvent) {
        if key != SENSOR_TYPE_LIGHT && key != FOLD_SENSOR_A && key != FOLD_SENSOR_B {
            crate::alog!(sys::LOG_DEBUG, "SensorControl", "no match event={}", key);
            return;
        }
        // Original re-reads the count each iteration; snapshot semantics
        // here are equivalent for the daemon's single registration site.
        let snapshot: Vec<(SensorRecordFn, *mut std::ffi::c_void)> =
            self.callbacks.iter().copied().collect();
        for (f, cookie) in snapshot {
            f(key, event, cookie);
        }
    }

    /// `sensorControlOP(dispId, op, type, user)` (0x127e4).
    pub fn sensor_control_op(
        &mut self,
        disp_id: i32,
        op: i32,
        sensor_type: i32,
        user: i32,
        mgr: &'static dyn SensorManagerService,
    ) -> i32 {
        crate::alog!(
            sys::LOG_DEBUG,
            "SensorControl",
            "op={}, type={}, dispId {}, user {}",
            op,
            sensor_type,
            disp_id,
            user
        );
        let disp = disp_id.clamp(0, 1) as usize;
        let usr = user.clamp(0, 3) as usize;
        match sensor_type {
            0 => {
                // light sensor
                if !self.light_inited[disp] {
                    let (name, ty) = if disp == 0 {
                        ("FODSENSORMONITOR0", SENSOR_TYPE_LIGHT)
                    } else {
                        ("FODSENSORMONITOR1", FOLD_SENSOR_A)
                    };
                    let ctl = SensorControl::with_manager(name, Some(ty), mgr);
                    self.light_ctl[disp] = Some(ctl);
                    self.light_inited[disp] = true;
                }
                if op == 0 {
                    if self.light_refcount[disp] > 0 && self.light_user_flag[usr] {
                        self.light_refcount[disp] -= 1;
                        self.light_user_flag[usr] = false;
                    }
                    if self.light_running[disp] && self.light_refcount[disp] == 0 {
                        if let Some(c) = self.light_ctl[disp].as_ref() {
                            c.stop();
                        }
                        self.light_running[disp] = false;
                        crate::alog!(sys::LOG_DEBUG, "SensorControl", "light sensor stop output");
                    }
                } else if op == 1 {
                    if !self.light_user_flag[usr] {
                        self.light_refcount[disp] += 1;
                        self.light_user_flag[usr] = true;
                    }
                    if !self.light_running[disp] {
                        let rc = self
                            .light_ctl[disp]
                            .as_ref()
                            .map(|c| c.start(500_000, 0, false))
                            .unwrap_or(-1);
                        if rc == 0 {
                            self.light_running[disp] = true;
                            crate::alog!(sys::LOG_DEBUG, "SensorControl", "light sensor start output");
                        } else {
                            crate::alog!(
                                sys::LOG_DEBUG,
                                "SensorControl",
                                "light sensor start output failed"
                            );
                        }
                    }
                }
                0
            }
            1 => {
                // fold sensor
                if !self.fold_inited[disp] {
                    let ctl = SensorControl::bare("DISPLAYFEATURE", mgr);
                    self.fold_ctl[disp] = Some(ctl);
                    self.fold_inited[disp] = true;
                    // set(0x1fa268f, SensorRecordCallbackFunction, this, wakeup=true)
                    let this_ptr = self as *mut SensorCtrlIntf as *mut std::ffi::c_void;
                    if let Some(c) = self.fold_ctl[disp].as_ref() {
                        c.set(FOLD_SENSOR_B, sensor_record_callback, this_ptr, true);
                    }
                }
                if op == 0 {
                    if self.fold_refcount[disp] > 0 && self.fold_user_flag[usr] {
                        self.fold_refcount[disp] -= 1;
                        self.fold_user_flag[usr] = false;
                    }
                    if self.fold_running[disp] && self.fold_refcount[disp] == 0 {
                        if let Some(c) = self.fold_ctl[disp].as_ref() {
                            c.stop();
                        }
                        self.fold_running[disp] = false;
                        crate::alog!(sys::LOG_DEBUG, "SensorControl", "fold sensor stop output");
                    }
                } else if op == 1 {
                    if !self.fold_user_flag[usr] {
                        self.fold_refcount[disp] += 1;
                        self.fold_user_flag[usr] = true;
                    }
                    if !self.fold_running[disp] {
                        if let Some(c) = self.fold_ctl[disp].as_ref() {
                            c.start(500_000, 0, false);
                        }
                        self.fold_running[disp] = true;
                        crate::alog!(sys::LOG_DEBUG, "SensorControl", "fold sensor start output");
                    }
                }
                0
            }
            _ => {
                crate::alog!(
                    sys::LOG_DEBUG,
                    "SensorControl",
                    "sensor type:{} is not supported!",
                    sensor_type
                );
                0
            }
        }
    }
}

static SENSOR_CTRL: OnceLock<Mutex<SensorCtrlIntf>> = OnceLock::new();

pub fn sensor_ctrl() -> &'static Mutex<SensorCtrlIntf> {
    SENSOR_CTRL.get_or_init(|| Mutex::new(SensorCtrlIntf::new()))
}

/// ISensorManager singleton used by SensorControl::set (injected in tests
/// via `set_sensor_manager_for_test`).
static SENSOR_MANAGER: OnceLock<&'static (dyn SensorManagerService + 'static)> =
    OnceLock::new();

#[cfg(test)]
pub fn set_sensor_manager_for_test(mgr: Box<dyn SensorManagerService>) {
    let leaked: &'static (dyn SensorManagerService + 'static) = Box::leak(mgr);
    let _ = SENSOR_MANAGER.set(leaked);
}

pub fn sensor_manager() -> &'static (dyn SensorManagerService + 'static) {
    *SENSOR_MANAGER.get_or_init(|| {
        #[cfg(target_os = "android")]
        {
            Box::leak(Box::new(crate::hidl::AndroidSensorManager)
                as Box<dyn SensorManagerService>)
        }
        #[cfg(not(target_os = "android"))]
        {
            Box::leak(Box::new(crate::hidl::HostSensorManager)
                as Box<dyn SensorManagerService>)
        }
    })
}

/// Entry from SensorCallback::onEvent (via shim). Key = event+0x0c.
pub fn dispatch_sensor_event(key: i32, event: &SensorEvent) {
    let guard = sensor_ctrl().lock().unwrap();
    guard.dispatch(key, event);
}

/// The (int, cookie, Event) callback registered with SensorControl sets.
/// It ignores its own cookie (the SensorCtrlIntf* this) and forwards to the
/// singleton table — exactly SensorRecordCallbackFunction.
pub fn sensor_record_callback(key: i32, event: &SensorEvent, _cookie: *mut std::ffi::c_void) {
    dispatch_sensor_event(key, event);
}

// ---------------------------------------------------------------------------
// SensorControl
// ---------------------------------------------------------------------------

pub struct SensorControl {
    #[allow(dead_code)]
    name: String,
    state: Mutex<i32>,
    queue: Mutex<Option<Box<dyn SensorQueue>>>,
    handle: Mutex<i32>,
    sensor_type: Mutex<i32>,
    mgr: &'static dyn SensorManagerService,
    // Copied SensorInfo identity (logged in the original).
    #[allow(dead_code)]
    info_name: Mutex<String>,
}

impl SensorControl {
    /// ctor(name) — bare; set() must be called explicitly (fold path).
    pub fn bare(name: &str, mgr: &'static dyn SensorManagerService) -> Arc<Self> {
        Arc::new(SensorControl {
            name: name.to_string(),
            state: Mutex::new(-1),
            queue: Mutex::new(None),
            handle: Mutex::new(0),
            sensor_type: Mutex::new(-1),
            mgr,
            info_name: Mutex::new(String::new()),
        })
    }

    /// ctor(name, type, cb, cookie) with the 0x1fa26a4 -> 0x1fa2690 fallback.
    pub fn with_manager(
        name: &str,
        ty: Option<i32>,
        mgr: &'static dyn SensorManagerService,
    ) -> Arc<Self> {
        let ctl = SensorControl::bare(name, mgr);
        if let Some(t) = ty {
            let this_ptr = sensor_ctrl() as *const _ as *mut std::ffi::c_void;
            let rc = ctl.set(t, sensor_record_callback, this_ptr, false);
            ctl.set_state(rc);
            if t == FALLBACK_SENSOR_TYPE && rc != 0 {
                let rc2 = ctl.set(FALLBACK_SENSOR_TYPE_ALT, sensor_record_callback, this_ptr, false);
                ctl.set_state(rc2);
            }
        }
        ctl
    }

    fn set_state(&self, v: i32) {
        *self.state.lock().unwrap() = v;
    }

    /// `set(type, cb, cookie, wakeup)` (0x11c00).
    ///
    /// The callback/cookie are consumed by the shim-side SensorCallback
    /// object; Rust receives events via `dispatch_sensor_event`.
    pub fn set(
        &self,
        sensor_type: i32,
        _cb: SensorRecordFn,
        _cookie: *mut std::ffi::c_void,
        wakeup: bool,
    ) -> i32 {
        let queue = match self.mgr.create_event_queue() {
            Ok(q) => q,
            Err(_) => {
                crate::alog_notag!(sys::LOG_ERROR, "{}: Failed to create sensor queue", "set");
                return -1;
            }
        };
        let list = match self.mgr.get_sensor_list() {
            Ok(l) => l,
            Err(_) => {
                crate::alog_notag!(sys::LOG_ERROR, "{}: Failed to get sensor list", "set");
                return -1;
            }
        };
        // Search from the end, as in the original do/while loop.
        let mut found: Option<usize> = None;
        let mut idx = list.len() as i64 - 1;
        while idx >= 0 {
            let s = &list[idx as usize];
            if s.ty == sensor_type && s.is_wakeup == !wakeup {
                found = Some(idx as usize);
                break;
            }
            idx -= 1;
        }
        let idx = match found {
            Some(i) => i,
            None => {
                crate::alog_notag!(sys::LOG_ERROR, "{}: NO sensor match", "set");
                return -1;
            }
        };
        let info = &list[idx];
        *self.handle.lock().unwrap() = info.handle;
        *self.sensor_type.lock().unwrap() = info.ty;
        *self.info_name.lock().unwrap() = info.name.clone();
        *self.queue.lock().unwrap() = Some(queue);
        self.set_state(0);
        0
    }

    fn is_ready(&self) -> Result<(), i32> {
        let s = *self.state.lock().unwrap();
        if s != 0 {
            crate::alog_notag!(sys::LOG_ERROR, "{}: sensor does not ready yet", "start");
            Err(s)
        } else {
            Ok(())
        }
    }

    pub fn start(&self, sampling_us: i32, batch_us: i64, _wakeup: bool) -> i32 {
        if self.is_ready().is_err() {
            return *self.state.lock().unwrap();
        }
        let handle = *self.handle.lock().unwrap();
        match self.queue.lock().unwrap().as_ref() {
            Some(q) if q.enable_sensor(handle, sampling_us, batch_us) == 0 => 0,
            _ => -1,
        }
    }

    pub fn stop(&self) -> i32 {
        if self.is_ready().is_err() {
            return *self.state.lock().unwrap();
        }
        let handle = *self.handle.lock().unwrap();
        match self.queue.lock().unwrap().as_ref() {
            Some(q) if q.disable_sensor(handle) == 0 => 0,
            _ => -1,
        }
    }
}

// ---------------------------------------------------------------------------
// FodSensorMonitor
// ---------------------------------------------------------------------------

pub struct FodSensorMonitor {
    lux_bits: AtomicU32,
    enabled: AtomicBool,
}

impl FodSensorMonitor {
    pub fn new() -> Arc<Self> {
        crate::alog_notag!(sys::LOG_DEBUG, "FodSensorMonitor");
        let mon = Arc::new(FodSensorMonitor {
            lux_bits: AtomicU32::new(100.0f32.to_bits()),
            enabled: AtomicBool::new(false),
        });
        let cookie = Arc::as_ptr(&mon) as *mut std::ffi::c_void;
        sensor_ctrl()
            .lock()
            .unwrap()
            .register_callback(fod_sensor_callback, cookie);
        mon
    }

    pub fn switch_state(&self, on: bool) {
        if self.enabled.load(Ordering::Relaxed) != on {
            sensor_ctrl()
                .lock()
                .unwrap()
                .sensor_control_op(0, on as i32, 0, 1, sensor_manager());
            self.enabled.store(on, Ordering::Relaxed);
        }
    }

    pub fn get_current_lux(&self) -> f32 {
        f32::from_bits(self.lux_bits.load(Ordering::Relaxed))
    }

    fn set_lux(&self, v: f32) {
        self.lux_bits.store(v.to_bits(), Ordering::Relaxed);
    }
}


/// FodSensorCallbackFunction(key, event, cookie): stores data[0] when the
/// monitor is enabled. Matches the (int, Event const&, void*) signature
/// used for table callbacks.
pub fn fod_sensor_callback(key: i32, event: &SensorEvent, cookie: *mut std::ffi::c_void) {
    if key != SENSOR_TYPE_LIGHT || cookie.is_null() {
        return;
    }
    let mon = unsafe { &*(cookie as *const FodSensorMonitor) };
    if mon.enabled.load(Ordering::Relaxed) {
        mon.set_lux(event.data0());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hidl::{SensorInfoRaw, SensorQueue};

    struct FakeQueue;
    impl SensorQueue for FakeQueue {
        fn enable_sensor(&self, _h: i32, _s: i32, _b: i64) -> i32 { 0 }
        fn disable_sensor(&self, _h: i32) -> i32 { 0 }
    }
    struct FakeMgr;
    impl SensorManagerService for FakeMgr {
        fn create_event_queue(&self) -> Result<Box<dyn SensorQueue>, i32> {
            Ok(Box::new(FakeQueue))
        }
        fn get_sensor_list(&self) -> Result<Vec<SensorInfoRaw>, i32> {
            Ok(vec![
                SensorInfoRaw { handle: 1, name: "a".into(), vendor: "v".into(), version: 1, ty: 5, is_wakeup: true },
                SensorInfoRaw { handle: 2, name: "b".into(), vendor: "v".into(), version: 1, ty: 5, is_wakeup: false },
            ])
        }
    }

    static FAKE_MGR: FakeMgr = FakeMgr;

    #[test]
    fn sensor_control_search_from_end_and_wakeup() {
        let ctl = SensorControl::bare("test", &FAKE_MGR);
        // wakeup=false -> wants is_wakeup==true entry (handle 1)
        assert_eq!(ctl.set(5, sensor_record_callback, std::ptr::null_mut(), false), 0);
        assert_eq!(*ctl.handle.lock().unwrap(), 1);
        // wakeup=true -> wants is_wakeup==false entry (handle 2)
        assert_eq!(ctl.set(5, sensor_record_callback, std::ptr::null_mut(), true), 0);
        assert_eq!(*ctl.handle.lock().unwrap(), 2);
    }

    #[test]
    fn monitor_lux_default_and_callback() {
        let mon = FodSensorMonitor::new();
        assert_eq!(mon.get_current_lux(), 100.0);
        // callback while disabled: no change
        let mut ev = SensorEvent { timestamp: 0, field_at_8: 0, key_at_12: 5, data: [0.0; 16] };
        ev.data[0] = 42.5;
        fod_sensor_callback(5, &ev, Arc::as_ptr(&mon) as *mut std::ffi::c_void);
        assert_eq!(mon.get_current_lux(), 100.0);
    }
}
