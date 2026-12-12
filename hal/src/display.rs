//! `DisplayFeatureCtl` + `DisplayMonitorThread` (ANALYSIS.md §13).

use crate::fod::FodEngineCore;
use crate::hidl::RpcRuntime;
use crate::sys;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};

pub const DISP_FEATURE_PATH: &str = "/dev/mi_display/disp_feature";
/// Xiaomi panel doze-brightness node (mi_display): writing the AOD
/// level here is what lights the panel in doze/ULPS on this vendor
/// (the OPlus reference drives the equivalent via /dev/oplus_display
/// AOD ioctls instead).
pub const DOZE_BRIGHTNESS_PATH: &str = "/sys/class/mi_display/disp-DSI-0/doze_brightness";
/// mi_display sysfs parameter file; feature 9 is `local_hbm` (the small
/// fingerprint-area highlight gate for the capture HBM): the panel
/// driver stops lighting subsequent captures until it is re-written
/// per touch (learned on device: every touch ioctls mode 2, but only
/// the first one is visible while disp_param[09] stays 0).
pub const DISP_PARAM_PATH: &str = "/sys/class/mi_display/disp-DSI-0/disp_param";
/// MI_DISP ioctl REGISTER_EVENT (0x400c4407)
pub const IOCTL_REGISTER_EVENT: u64 = 0x400c_4407;
/// setLocalHBM ioctl (0x400c440e)
pub const IOCTL_SET_LOCAL_HBM: u64 = 0x400c_440e;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct RegisterEventReq {
    pub zero: u32,
    pub display_id: u32,
    pub event_id: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct SetLocalHbmReq {
    pub one: u64,
    pub mode: i32,
    pub pad: i32,
}

/// One parsed display event: `{u32 size, u32 type, u32 ?, u32 value@12}`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DisplayEvent {
    pub size: u32,
    pub ty: u32,
    pub value: u32,
}

/// Parse a read() buffer of packed display events (original walk).
pub fn parse_display_events(buf: &[u8]) -> Vec<DisplayEvent> {
    let mut out = Vec::new();
    let mut off: usize = 0;
    while off + 12 <= buf.len() {
        let size = u32::from_le_bytes(buf[off..off + 4].try_into().unwrap());
        if size < 12 || off + size as usize > buf.len() + 12 {
            // Original breaks when remaining < size; be permissive with a
            // trailing partial record.
            if off + 12 > buf.len() {
                break;
            }
        }
        let ty = u32::from_le_bytes(buf[off + 4..off + 8].try_into().unwrap());
        let value = if off + 16 <= buf.len() {
            u32::from_le_bytes(buf[off + 12..off + 16].try_into().unwrap())
        } else {
            0
        };
        out.push(DisplayEvent { size, ty, value });
        if size == 0 {
            break;
        }
        off += size as usize;
        if off > 0x3ff {
            break;
        }
    }
    out
}

pub struct DisplayFeatureCtl {
    core_wp: Mutex<Option<Weak<FodEngineCore>>>,
    fd: Mutex<i32>,
    thread: Mutex<Option<std::thread::JoinHandle<()>>>,
    brightness: Arc<AtomicU64>,
    capturing: Arc<AtomicBool>,
    saw_doze_low: AtomicBool,
    ever_normal: AtomicBool,
}

impl DisplayFeatureCtl {
    pub fn new() -> Arc<Self> {
        Arc::new(DisplayFeatureCtl {
            core_wp: Mutex::new(None),
            fd: Mutex::new(-1),
            thread: Mutex::new(None),
            brightness: Arc::new(AtomicU64::new(0)),
            capturing: Arc::new(AtomicBool::new(false)),
            saw_doze_low: AtomicBool::new(false),
            ever_normal: AtomicBool::new(false),
        })
    }

    pub fn get_instance() -> Arc<Self> {
        static INSTANCE: std::sync::OnceLock<Arc<DisplayFeatureCtl>> = std::sync::OnceLock::new();
        Arc::clone(INSTANCE.get_or_init(DisplayFeatureCtl::new))
    }

    /// `init(wp)` (0xf55c).
    pub fn init(self: &Arc<Self>, core: Weak<FodEngineCore>, _runtime: Arc<dyn RpcRuntime>) {
        crate::alog_notag!(sys::LOG_DEBUG, "DisplayFeatureCtl init");
        *self.core_wp.lock().unwrap() = Some(core);
        // Spawn DisplayMonitorThread ("FodEngineCore_DMThread").
        let ctl = Arc::clone(self);
        let handle = std::thread::Builder::new()
            .name("FodEngineCore_DMThread".to_string())
            .spawn(move || ctl.monitor_thread_main())
            .ok();
        if handle.is_none() {
            crate::alog_notag!(sys::LOG_ERROR, "Run DisplayMonitorThread failed!");
        }
        *self.thread.lock().unwrap() = handle;
        // Open the control fd.
        let fd = sys::open_path(DISP_FEATURE_PATH, sys::O_RDWR | sys::O_CLOEXEC);
        if fd < 0 {
            crate::alog_notag!(sys::LOG_ERROR, "could not open {}\n", DISP_FEATURE_PATH);
        }
        *self.fd.lock().unwrap() = fd;
        // AOD: arm the panel doze brightness at startup (the ColorOS
        // SF/PowerManager stack never calls the panel HAL SET7 on
        // this vendor, and its doze brightness config is 0, so
        // without this the panel stays dark in doze). The driver
        // clears the node on wake, so a guard re-arms it — but only
        // while a doze episode is active (saw_doze_low): writing 1
        // while the panel is normally on re-applies doze scaling
        // after wake (dim/low-fps), and writes during boot panel
        // init flicker. Doze-exit restore (aod_to_normal) is driven
        // by the brightness_clone event handler below.
        self.set_doze_brightness(1);
        let guard = Arc::clone(self);
        let spawned = std::thread::Builder::new()
            .name("MfpDozeGuard".to_string())
            .spawn(move || guard.doze_guard_loop())
            .is_ok();
        if !spawned {
            crate::alog_notag!(sys::LOG_ERROR, "Run MfpDozeGuard failed!");
        }
    }

    fn doze_guard_loop(&self) {
        loop {
            if self.saw_doze_low.load(Ordering::Relaxed)
                && self.read_doze_brightness().as_deref() != Some("1")
            {
                self.set_doze_brightness(1);
            }
            std::thread::sleep(std::time::Duration::from_secs(1));
        }
    }

    fn read_doze_brightness(&self) -> Option<String> {
        let fd = sys::open_path(DOZE_BRIGHTNESS_PATH, sys::O_RDONLY | sys::O_CLOEXEC);
        if fd < 0 {
            return None;
        }
        let mut buf = [0u8; 16];
        let n = sys::read_fd(fd, &mut buf);
        let _ = sys::close_fd(fd);
        if n <= 0 {
            return None;
        }
        Some(String::from_utf8_lossy(&buf[..n as usize]).trim().to_string())
    }

    fn write_disp_param(&self, id: u32, value: u32) -> i32 {
        let fd = sys::open_path(DISP_PARAM_PATH, sys::O_WRONLY | sys::O_CLOEXEC);
        if fd < 0 {
            return -1;
        }
        let buf = format!("{} {}", id, value);
        let n = sys::write_fd(fd, buf.as_bytes());
        let _ = sys::close_fd(fd);
        if n < 0 { -1 } else { 0 }
    }

    /// `setLocalHBM(mode)` (0xf7e0).
    pub fn set_local_hbm(&self, mode: i32) -> i32 {
        let fd = *self.fd.lock().unwrap();
        if (mode as u32) < 5 && fd >= 0 {
            crate::alog_notag!(sys::LOG_DEBUG, "{} set local hbm:{}", "setLocalHBM", mode);
            let mut req = SetLocalHbmReq { one: 1, mode, pad: 0 };
            let rc = sys::ioctl_ptr(
                fd,
                IOCTL_SET_LOCAL_HBM,
                &mut req as *mut _ as *mut std::ffi::c_void,
            );
            if rc != 0 {
                crate::alog_notag!(sys::LOG_ERROR, "{} ioctl failed", "setLocalHBM");
            }
            rc
        } else {
            crate::alog_notag!(sys::LOG_ERROR, "{}, invalid parameter\n", "setLocalHBM");
            -1
        }
    }

    /// Toggle the panel `local_hbm` disp_param feature (9): written on
    /// every finger down/up so each capture actually lights (see
    /// DISP_PARAM_PATH). The ioctl capture rectangle alone lights
    /// only the first touch of an enroll session.
    pub fn set_fp_highlight(&self, on: bool) -> i32 {
        let fd = sys::open_path(DISP_PARAM_PATH, sys::O_WRONLY | sys::O_CLOEXEC);
        if fd < 0 {
            crate::alog_notag!(sys::LOG_ERROR, "open disp_param failed");
            return -1;
        }
        let val: &[u8] = if on { b"9 1" } else { b"9 0" };
        let n = sys::write_fd(fd, val);
        let _ = sys::close_fd(fd);
        if n < 0 {
            crate::alog_notag!(sys::LOG_ERROR, "write disp_param failed");
            -1
        } else {
            crate::alog_notag!(sys::LOG_DEBUG, "disp_param local_hbm:{}", on as i32);
            0
        }
    }

    /// Write the panel doze brightness level (AOD): 1 = doze lit at
    /// the default low brightness, 0 = panel off. Called from the
    /// panel-feature stub on SET_DISPLAY_PANEL_AOD.
    pub fn set_doze_brightness(&self, value: u32) -> i32 {
        let fd = sys::open_path(DOZE_BRIGHTNESS_PATH, sys::O_WRONLY | sys::O_CLOEXEC);
        if fd < 0 {
            return -1;
        }
        let buf = value.to_string();
        let n = sys::write_fd(fd, buf.as_bytes());
        let _ = sys::close_fd(fd);
        if n < 0 {
            // Driver rejects writes in some power states (e.g. panel
            // suspended); the guard retries — stay quiet here.
            -1
        } else {
            crate::alog_notag!(sys::LOG_DEBUG, "doze_brightness:{}", value);
            0
        }
    }

    pub fn get_current_brightness(&self) -> u64 {
        self.brightness.load(Ordering::Relaxed)
    }

    fn promote_core(&self) -> Option<Arc<FodEngineCore>> {
        self.core_wp.lock().unwrap().as_ref().and_then(|w| w.upgrade())
    }

    fn dispatch(&self, event: u32, param: u32) {
        if let Some(core) = self.promote_core() {
            core.fod_event_dispatcher(event, param);
        }
    }

    fn monitor_ready_to_run(&self, fd: i32) -> bool {
        // Register (display 0/1) x (event 2 "Fod", 5 "Brightness_clone").
        for (disp, evt, name) in [
            (0u32, 2u32, "Fod"),
            (0u32, 5u32, "Brightness_clone"),
            (1u32, 2u32, "Fod"),
            (1u32, 5u32, "Brightness_clone"),
        ] {
            crate::alog_notag!(
                sys::LOG_DEBUG,
                "{}, event type name: {}\n",
                "readyToRun",
                name
            );
            let mut req = RegisterEventReq { zero: 0, display_id: disp, event_id: evt };
            let rc = sys::ioctl_ptr(
                fd,
                IOCTL_REGISTER_EVENT,
                &mut req as *mut _ as *mut std::ffi::c_void,
            );
            if rc != 0 {
                crate::alog_notag!(
                    sys::LOG_ERROR,
                    "{}, ioctl MI_DISP_IOCTL_REGISTER_EVENT fail\n",
                    "readyToRun"
                );
                return false;
            }
        }
        true
    }

    fn monitor_thread_main(self: &Arc<Self>) {
        let fd = sys::open_path(DISP_FEATURE_PATH, sys::O_RDWR | sys::O_CLOEXEC);
        if fd < 0 {
            crate::alog_notag!(sys::LOG_ERROR, "open {} failed", DISP_FEATURE_PATH);
            return;
        }
        crate::alog_notag!(sys::LOG_DEBUG, "open {} success", DISP_FEATURE_PATH);
        if !self.monitor_ready_to_run(fd) {
            return;
        }
        loop {
            let mut pfd = sys::PollFd { fd, events: 0x49, revents: 0 };
            let rc = sys::poll_fds(std::slice::from_mut(&mut pfd), -1);
            if rc < 1 {
                crate::alog_notag!(sys::LOG_ERROR, "poll failed. error = {}", sys::errno_str());
                continue;
            }
            if pfd.revents as u32 & 0x49 == 0 {
                continue;
            }
            let mut buf = [0u8; 1024];
            let n = sys::read_fd(fd, &mut buf);
            if n < 0 {
                crate::alog_notag!(sys::LOG_ERROR, "read Display event failed\n");
                continue;
            }
            let n = n as usize;
            if n < 12 {
                crate::alog_notag!(
                    sys::LOG_ERROR,
                    "Invalid event size {}, expect {}\n",
                    n,
                    12
                );
                continue;
            }
            for ev in parse_display_events(&buf[..n]) {
                self.handle_display_event(ev);
            }
        }
    }

    fn handle_display_event(&self, ev: DisplayEvent) {
        if ev.ty == 5 {
            // Brightness_clone
            if ev.size & !1u32 == 12 {
                crate::alog_notag!(sys::LOG_ERROR, "Invalid Backlight value\n");
            } else {
                self.brightness.store(ev.value as i64 as u64, Ordering::Relaxed);
                // Doze-exit restore: brightness_clone drops to doze
                // levels (or 0 at suspend) while dozing; on return
                // to normal levels (once per doze episode) tell the
                // panel to leave aod mode (aod_to_normal[16]=1,
                // doze_state[26]=0) — verified on device to restore
                // normal brightness/fps after deep-doze wake.
                // ever_normal gates out the boot-time init sequence.
                if ev.value <= 500 {
                    if self.ever_normal.load(Ordering::Relaxed) {
                        self.saw_doze_low.store(true, Ordering::Relaxed);
                    }
                } else {
                    self.ever_normal.store(true, Ordering::Relaxed);
                    if self.saw_doze_low.swap(false, Ordering::Relaxed) {
                        crate::alog_notag!(
                            sys::LOG_DEBUG,
                            "aod exit (brightness {}), writing aod_to_normal+doze_state0",
                            ev.value
                        );
                        self.write_disp_param(16, 1);
                        self.write_disp_param(26, 0);
                    }
                }
            }
            return;
        }
        if ev.ty != 2 {
            return;
        }
        let v = ev.value;
        crate::alog_notag!(sys::LOG_DEBUG, "MI_DISP_EVENT_Display:{}\n", v as i32);
        let capturing = self.capturing.load(Ordering::Relaxed);
        if v & 3 == 3 {
            crate::alog_notag!(sys::LOG_DEBUG, "fod capture start");
            if v >> 2 & 1 == 0 {
                crate::alog_notag!(sys::LOG_DEBUG, "fod high brightness capture start");
                self.dispatch(10, 1);
            } else {
                crate::alog_notag!(sys::LOG_DEBUG, "fod low brightness capture start");
                self.dispatch(10, 6);
            }
            self.capturing.store(true, Ordering::Relaxed);
        } else if v >> 3 & 1 == 0 {
            if capturing {
                crate::alog_notag!(sys::LOG_DEBUG, "fod capture stop");
                self.dispatch(10, 0);
                self.capturing.store(false, Ordering::Relaxed);
            }
        } else {
            if v >> 2 & 1 == 0 {
                crate::alog_notag!(sys::LOG_DEBUG, "fod high brightness capture start");
                self.dispatch(10, 1);
            } else {
                crate::alog_notag!(sys::LOG_DEBUG, "fod low brightness capture start");
                self.dispatch(10, 6);
            }
            self.capturing.store(true, Ordering::Relaxed);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_events() {
        let mut buf = Vec::new();
        // event1 size16 type5 value=300
        buf.extend_from_slice(&16u32.to_le_bytes());
        buf.extend_from_slice(&5u32.to_le_bytes());
        buf.extend_from_slice(&0u32.to_le_bytes());
        buf.extend_from_slice(&300u32.to_le_bytes());
        // event2 size16 type2 value=3
        buf.extend_from_slice(&16u32.to_le_bytes());
        buf.extend_from_slice(&2u32.to_le_bytes());
        buf.extend_from_slice(&0u32.to_le_bytes());
        buf.extend_from_slice(&3u32.to_le_bytes());
        let evs = parse_display_events(&buf);
        assert_eq!(evs.len(), 2);
        assert_eq!(evs[0].ty, 5);
        assert_eq!(evs[0].value, 300);
        assert_eq!(evs[1].ty, 2);
        assert_eq!(evs[1].value, 3);
    }
}
