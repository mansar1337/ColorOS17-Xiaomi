//! TouchFeature: `TouchFeatureCtl`/`TouchFeatureHandler` +
//! `TouchMonitorThread` (ANALYSIS.md §14).

use crate::fod::FodEngineCore;
use crate::hidl::{default_touch_feature, TouchFeatureService};
use crate::sys;
use std::sync::atomic::{AtomicI32, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, Weak};

/// TouchFeature mode commands (DAT_107b78 = (10, 41)).
pub const TOUCH_MODE_CMD: i32 = 10;
pub const AUTH_STATE_CMD: i32 = 41;
/// Double-tap-to-wake gesture mode in the touch firmware.
pub const DOUBLETAP_MODE_CMD: i32 = 14;
/// Single-tap wake gesture mode in the touch firmware.
pub const SINGLETAP_MODE_CMD: i32 = 34;
/// Tracked double-tap enable state for the OPlus touch HAL stub
/// readback (touchReadNodeFile flag 1).
static DT_ENABLED: AtomicI32 = AtomicI32::new(1);

pub const FOD_PRESS_STATUS_PATH: &str = "/sys/class/touch/touch_dev/fod_press_status";

/// Input device names accepted by getTouchEventPath (exact matches,
/// decoded from the xor-constant comparisons in the original).
pub const ACCEPTED_TOUCH_NAMES: [&str; 5] = [
    "fts",
    "fts_ts",
    "goodix_ts",
    "focaltech_ts",
    "synaptics_tcm_touch",
];

pub fn is_accepted_touch_name(name: &str) -> bool {
    ACCEPTED_TOUCH_NAMES.contains(&name)
}

/// input_event layout used by the touch loop (24 bytes payload read).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct InputEvent {
    pub ty: u16,
    pub code: u16,
    pub value: i32,
}

pub fn parse_input_event(buf: &[u8]) -> Option<InputEvent> {
    if buf.len() < 24 {
        return None;
    }
    let ty = u16::from_le_bytes(buf[16..18].try_into().ok()?);
    let code = u16::from_le_bytes(buf[18..20].try_into().ok()?);
    let value = i32::from_le_bytes(buf[20..24].try_into().ok()?);
    Some(InputEvent { ty, code, value })
}

// ---------------------------------------------------------------------------
// TouchFeatureHandler
// ---------------------------------------------------------------------------

pub struct TouchFeatureHandler {
    svc: Mutex<Option<Arc<dyn TouchFeatureService>>>,
}

impl TouchFeatureHandler {
    pub fn new() -> Arc<Self> {
        Arc::new(TouchFeatureHandler {
            svc: Mutex::new(None),
        })
    }

    /// getTouchFeature(): lazy tryGetService("default", false) + linkToDeath(1).
    /// Returns None (and logs) when the service is unavailable.
    pub fn get_touch_feature(&self) -> Option<Arc<dyn TouchFeatureService>> {
        let mut slot = self.svc.lock().unwrap();
        if slot.is_none() {
            let svc = default_touch_feature();
            if svc.link_to_death() != 0 {
                crate::alog_notag!(
                    sys::LOG_ERROR,
                    "Query ITouchFeature service returned null!"
                );
                return None;
            }
            *slot = Some(Arc::from(svc));
            // Enable double-tap-to-wake in the touch firmware. On
            // HyperOS the Xiaomi framework does this (TouchFeature
            // mode 14); on the ColorOS DSU nobody calls it (the
            // OPlus IOplusTouch HAL that ColorOS expects does not
            // exist on this vendor), so do it here whenever the
            // TouchFeature handle is (re)acquired.
            if let Some(s) = slot.as_ref() {
                let rc = s.set_mode_value(DOUBLETAP_MODE_CMD, 1);
                crate::alog_notag!(
                    sys::LOG_DEBUG,
                    "enable doubletap mode14 rc={}",
                    rc
                );
                // Single-tap wake (TouchFeature mode 34): a tap
                // anywhere on the dark screen wakes/reports so the
                // FOD icon appears (ColorOS poke-to-show-AOD path).
                let rc = s.set_mode_value(SINGLETAP_MODE_CMD, 1);
                crate::alog_notag!(
                    sys::LOG_DEBUG,
                    "enable singletap mode34 rc={}",
                    rc
                );

            }
        }
        slot.clone()
    }

    pub fn set_touch_mode(&self, mode: i32) -> i32 {
        if let Some(svc) = self.get_touch_feature() {
            if svc.set_mode_value(TOUCH_MODE_CMD, mode) != 0 {
                crate::alog_notag!(sys::LOG_ERROR, "Failed to sendMessage to TouchFeature");
            }
        }
        1
    }

    pub fn set_mode_value(&self, mode: i32, value: i32) -> i32 {
        if let Some(svc) = self.get_touch_feature() {
            return svc.set_mode_value(mode, value);
        }
        -1
    }

    pub fn set_auth_state(&self, state: i32) -> i32 {
        match self.get_touch_feature() {
            Some(svc) => {
                if svc.set_mode_value(AUTH_STATE_CMD, state) != 0 {
                    crate::alog_notag!(sys::LOG_ERROR, "failed to {}\n", "setAuthState");
                }
            }
            None => {
                crate::alog_notag!(sys::LOG_ERROR, "{} mTouchFeature is nullptr", "setAuthState");
            }
        }
        1
    }

    /// hidl_death_recipient::serviceDied: drop cached handle.
    pub fn service_died(&self) {
        let mut slot = self.svc.lock().unwrap();
        crate::alog_notag!(
            sys::LOG_WARN,
            "receive the notification, TouchFeature service die!"
        );
        if let Some(svc) = slot.take() {
            svc.unlink_to_death();
            crate::alog_notag!(sys::LOG_DEBUG, "clean TouchFeature handle!");
        }
    }
}

// ---------------------------------------------------------------------------
// TouchMonitorThread
// ---------------------------------------------------------------------------

pub struct TouchMonitorThread {
    pub center_x: AtomicU32,
    pub center_y: AtomicU32,
    ctl_wp: Mutex<Option<Weak<TouchFeatureCtl>>>,
}

impl TouchMonitorThread {
    pub fn new() -> Arc<Self> {
        Arc::new(TouchMonitorThread {
            center_x: AtomicU32::new(0),
            center_y: AtomicU32::new(0),
            ctl_wp: Mutex::new(None),
        })
    }

    /// Scan /dev/input for a touch device by EVIOCGNAME.
    pub fn get_touch_event_path() -> Option<String> {
        let dir_c = std::ffi::CString::new("/dev/input").unwrap();
        let dir = unsafe { sys::opendir(dir_c.as_ptr()) };
        if dir.is_null() {
            return None;
        }
        crate::alog_notag!(
            sys::LOG_DEBUG,
            "[{}] TP have {} default vendor",
            "getTouchEventPath",
            5
        );
        let mut found: Option<String> = None;
        loop {
            let ent = unsafe { sys::readdir(dir) };
            if ent.is_null() {
                break;
            }
            let name = unsafe { &*ent }.name();
            if name == "." || name == ".." || name.is_empty() {
                continue;
            }
            let path = format!("/dev/input/{}", name);
            let prio = if crate::sys::access_path(&path, 0) {
                sys::LOG_DEBUG
            } else {
                sys::LOG_ERROR
            };
            crate::alog_notag!(prio, "[{}] open {}", "getTouchEventPath", path);
            let fd = sys::open_path(&path, sys::O_RDWR);
            if fd < 0 {
                crate::alog_notag!(
                    sys::LOG_ERROR,
                    "[{}] open {} fail",
                    "getTouchEventPath",
                    path
                );
                continue;
            }
            let mut name_buf = [0u8; 80];
            // EVIOCGNAME(80) = 0x804f4506
            let rc = sys::ioctl_ptr(
                fd,
                0x804f_4506,
                name_buf.as_mut_ptr() as *mut std::ffi::c_void,
            );
            if rc > 0 {
                let dev_name = String::from_utf8_lossy(&name_buf)
                    .trim_end_matches('\0')
                    .to_string();
                if is_accepted_touch_name(&dev_name) {
                    found = Some(path.clone());
                    crate::alog_notag!(
                        4,
                        "[{}] touch_event_path = {}",
                        "getTouchEventPath",
                        path
                    );
                    sys::close_fd(fd);
                    break;
                }
            }
            sys::close_fd(fd);
        }
        unsafe { sys::closedir(dir) };
        found
    }

    /// readyToRun + threadLoop combined (returns Err if ready fails,
    /// mirroring Thread::run() startup failure logging in the Ctl).
    pub fn run(self: &Arc<Self>) -> Result<(), ()> {
        crate::alog_notag!(sys::LOG_DEBUG, "TouchMonitorThread readyToRun");
        let fd_press = sys::open_path(FOD_PRESS_STATUS_PATH, sys::O_NONBLOCK);
        if fd_press < 0 {
            crate::alog_notag!(sys::LOG_ERROR, "open {} failed", FOD_PRESS_STATUS_PATH);
            return Err(());
        }
        crate::alog_notag!(sys::LOG_DEBUG, "open {} success", FOD_PRESS_STATUS_PATH);
        let touch_path = match TouchMonitorThread::get_touch_event_path() {
            Some(p) => p,
            None => {
                crate::alog_notag!(sys::LOG_ERROR, "getTouchEventPath failed");
                return Err(());
            }
        };
        crate::alog_notag!(
            sys::LOG_DEBUG,
            "getTouchEventPath {} success",
            touch_path
        );
        let fd_touch = sys::open_path(&touch_path, sys::O_NONBLOCK);
        if fd_touch < 0 {
            crate::alog_notag!(
                sys::LOG_DEBUG,
                "[{}] open {} error is {}\n",
                "readyToRun",
                touch_path,
                sys::errno_str()
            );
            return Err(());
        }
        crate::alog_notag!(sys::LOG_DEBUG, "open {} success", touch_path);
        self.thread_loop(fd_press, fd_touch);
        Ok(())
    }

    fn thread_loop(&self, fd_press: i32, fd_touch: i32) {
        loop {
            let mut fds = [
                sys::PollFd { fd: fd_press, events: 10, revents: 0 },
                sys::PollFd { fd: fd_touch, events: 11, revents: 0 },
            ];
            let rc = sys::poll_fds(&mut fds, -1);
            if rc < 1 {
                crate::alog_notag!(
                    sys::LOG_ERROR,
                    "poll failed. error = {}",
                    sys::errno_str()
                );
                continue;
            }
            if fds[0].revents as u32 & 3 != 0 {
                let mut c = [0u8; 1];
                if sys::pread_fd(fd_press, &mut c, 0) > 0 {
                    match c[0] {
                        b'0' => {
                            self.center_x.store(0, Ordering::Relaxed);
                            self.center_y.store(0, Ordering::Relaxed);
                            crate::alog_notag!(
                                sys::LOG_DEBUG,
                                "[{}] SYS_NODE_EVENT_FINGER_UP",
                                "threadLoop"
                            );
                            self.dispatch_fod(1, 0);
                        }
                        b'1' => {
                            crate::alog_notag!(
                                sys::LOG_DEBUG,
                                "[{}] SYS_NODE_EVENT_FINGER_DOWN",
                                "threadLoop"
                            );
                            self.dispatch_fod(1, 1);
                            if let Some(handler) = self.handler() {
                                handler.set_auth_state(0);
                            } else {
                                crate::alog_notag!(
                                    sys::LOG_ERROR,
                                    "{} mTouchFeatureHandler is nullptr",
                                    "setAuthState"
                                );
                            }
                        }
                        _ => {}
                    }
                }
            }
            while fds[1].revents as u32 & 3 != 0 {
                let mut buf = [0u8; 24];
                let n = sys::read_fd(fd_touch, &mut buf);
                if n <= 0 {
                    break;
                }
                if let Some(ev) = parse_input_event(&buf[..n as usize]) {
                    if ev.ty == 3 && ev.code == 0x35 && ev.value != 0 {
                        self.center_x
                            .store((ev.value / 10) as u32, Ordering::Relaxed);
                    } else if ev.ty == 3 && ev.code == 0x36 && ev.value != 0 {
                        self.center_y
                            .store((ev.value / 10) as u32, Ordering::Relaxed);
                    }
                }
                break_after_read(&mut fds[1]);
            }
        }
    }

    fn promote_ctl(&self) -> Option<Arc<TouchFeatureCtl>> {
        self.ctl_wp.lock().unwrap().as_ref().and_then(|w| w.upgrade())
    }

    fn handler(&self) -> Option<Arc<TouchFeatureHandler>> {
        self.promote_ctl()
            .and_then(|c| c.handler.lock().unwrap().clone())
    }

    fn dispatch_fod(&self, event: u32, param: u32) {
        if let Some(ctl) = self.promote_ctl() {
            if let Some(core) = ctl.promote_core() {
                core.fod_event_dispatcher(event, param);
            }
        }
    }
}

fn break_after_read(_pfd: &mut sys::PollFd) {
    // Original loops while revents stay set; read() drains one event per
    // call. Loop continues in caller on next poll cycle if no progress.
}

// ---------------------------------------------------------------------------
// TouchFeatureCtl
// ---------------------------------------------------------------------------

pub struct TouchFeatureCtl {
    core_wp: Mutex<Option<Weak<FodEngineCore>>>,
    pub handler: Mutex<Option<Arc<TouchFeatureHandler>>>,
    monitor: Mutex<Option<Arc<TouchMonitorThread>>>,
}

impl TouchFeatureCtl {
    pub fn new() -> Arc<Self> {
        Arc::new(TouchFeatureCtl {
            core_wp: Mutex::new(None),
            handler: Mutex::new(None),
            monitor: Mutex::new(None),
        })
    }

    pub fn get_instance() -> Arc<Self> {
        static INSTANCE: std::sync::OnceLock<Arc<TouchFeatureCtl>> =
            std::sync::OnceLock::new();
        Arc::clone(INSTANCE.get_or_init(TouchFeatureCtl::new))
    }

    pub fn init(self: &Arc<Self>, core: Weak<FodEngineCore>) {
        *self.core_wp.lock().unwrap() = Some(core);
        let handler = TouchFeatureHandler::new();
        // Eagerly fetch the service so doubletap/singletap gesture
        // modes are armed at startup, not only at first FOD use.
        handler.get_touch_feature();
        let monitor = TouchMonitorThread::new();
        *monitor.ctl_wp.lock().unwrap() = Some(Arc::downgrade(self));
        *self.handler.lock().unwrap() = Some(handler);
        *self.monitor.lock().unwrap() = Some(Arc::clone(&monitor));
        crate::alog_notag!(sys::LOG_DEBUG, "TouchFeatureCtl::init");
        let mon = Arc::clone(&monitor);
        let spawned = std::thread::Builder::new()
            .name("FodEngineCore_TMThread".to_string())
            .spawn(move || {
                let _ = mon.run();
            })
            .is_ok();
        if !spawned {
            crate::alog_notag!(sys::LOG_ERROR, "Run TouchMonitorThread failed!");
        }
    }

    pub fn promote_core(&self) -> Option<Arc<FodEngineCore>> {
        self.core_wp.lock().unwrap().as_ref().and_then(|w| w.upgrade())
    }

    pub fn set_touch_mode(&self, mode: i32) {
        if let Some(h) = self.handler.lock().unwrap().as_ref() {
            h.set_touch_mode(mode);
        }
    }

    pub fn set_mode_value(&self, mode: i32, value: i32) -> i32 {
        if let Some(h) = self.handler.lock().unwrap().as_ref() {
            return h.set_mode_value(mode, value);
        }
        -1
    }

    pub fn set_auth_state(&self, state: i32) {
        match self.handler.lock().unwrap().as_ref() {
            Some(h) => {
                h.set_auth_state(state);
            }
            None => {
                crate::alog_notag!(
                    sys::LOG_ERROR,
                    "{} mTouchFeatureHandler is nullptr",
                    "setAuthState"
                );
            }
        }
    }

    /// Death-recipient entry (called from the shim's binder loop on
    /// BR_DEAD_BINDER for the TouchFeature death token).
    pub fn notify_service_died(&self) {
        if let Some(h) = self.handler.lock().unwrap().as_ref() {
            h.service_died();
        }
    }

    pub fn get_fod_touch_center_xy(&self, x: &mut u32, y: &mut u32) {
        if let Some(m) = self.monitor.lock().unwrap().as_ref() {
            *x = m.center_x.load(Ordering::Relaxed);
            *y = m.center_y.load(Ordering::Relaxed);
        }
    }

    /// OPlus path: the framework supplies pointer coordinates via
    /// onFingerDown (display pixels), bypassing the input-event feed.
    pub fn set_fod_touch_center_xy(&self, x: u32, y: u32) {
        if let Some(m) = self.monitor.lock().unwrap().as_ref() {
            m.center_x.store(x, Ordering::Relaxed);
            m.center_y.store(y, Ordering::Relaxed);
        }
    }
}

#[no_mangle]
pub extern "C" fn mfp_rust_touch_service_died() {
    TouchFeatureCtl::get_instance().notify_service_died();
}

/// OPlus `IOplusTouch.touchWriteNodeFile` (served by the shim AIDL
/// stub): nodeFlag 1 is the double-tap enable node — translate to
/// Xiaomi TouchFeature mode 14. Other flags: accepted no-ops.
#[no_mangle]
pub extern "C" fn mfp_rust_touch_write_node(
    device_id: i32,
    node_flag: i32,
    info: *const std::ffi::c_char,
) -> i32 {
    let info_str = if info.is_null() {
        String::new()
    } else {
        unsafe { std::ffi::CStr::from_ptr(info) }
            .to_string_lossy()
            .into_owned()
    };
    crate::alog_notag!(
        sys::LOG_DEBUG,
        "touchWriteNodeFile dId={} flag={} info={}",
        device_id,
        node_flag,
        info_str
    );
    if node_flag == 1 {
        let v = if info_str.trim() == "1" { 1 } else { 0 };
        DT_ENABLED.store(v, Ordering::Relaxed);
        return TouchFeatureCtl::get_instance().set_mode_value(DOUBLETAP_MODE_CMD, v);
    }
    0
}

/// OPlus `IOplusTouch.touchReadNodeFile`: flag 1 reads back the
/// tracked double-tap enable state; everything else reads "0".
#[no_mangle]
pub extern "C" fn mfp_rust_touch_read_node(
    _device_id: i32,
    node_flag: i32,
    buf: *mut std::ffi::c_char,
    cap: u32,
) -> i32 {
    let v = if node_flag == 1 {
        DT_ENABLED.load(Ordering::Relaxed)
    } else {
        0
    };
    let text = v.to_string();
    let bytes = text.as_bytes();
    if buf.is_null() || cap == 0 {
        return bytes.len() as i32;
    }
    let n = bytes.len().min((cap - 1) as usize);
    unsafe {
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), buf as *mut u8, n);
        *buf.add(n) = 0;
    }
    n as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepted_names() {
        for n in ACCEPTED_TOUCH_NAMES {
            assert!(is_accepted_touch_name(n));
        }
        assert!(!is_accepted_touch_name("goodix_ts2"));
        assert!(!is_accepted_touch_name("fts_ts_extra"));
        assert!(!is_accepted_touch_name(""));
    }

    #[test]
    fn input_event_parse() {
        let mut buf = [0u8; 24];
        buf[16..18].copy_from_slice(&3u16.to_le_bytes());
        buf[18..20].copy_from_slice(&0x35u16.to_le_bytes());
        buf[20..24].copy_from_slice(&4490i32.to_le_bytes());
        let ev = parse_input_event(&buf).unwrap();
        assert_eq!(ev.ty, 3);
        assert_eq!(ev.code, 0x35);
        assert_eq!(ev.value, 4490);
        assert_eq!(ev.value / 10, 449);
    }
}
