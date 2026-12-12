//! `FodEngineCore` (ANALYSIS.md §12): fingerprint-condition state machine,
//! local-HBM handling and the FOD event dispatcher.

use crate::display::DisplayFeatureCtl;
use crate::engine::HalDevice;
use crate::sensors::FodSensorMonitor;
use crate::sys;
use crate::touch::TouchFeatureCtl;
use std::sync::{mpsc, Arc, Mutex, Weak};

#[derive(Default)]
struct Inner {
    enabled: bool,
    lhbm_off_after_result: bool,
    next_power_mode: u32,
    applied_power_mode: u32,
    colorfade: bool,
    gxzw_anim: bool,
    lhbm_requested: bool,
    lhbm_active: bool,
    fp_state: u32,
    lockout_mode: u32,
    light_sensor_enable: u32,
    low_brightness_auth_enable: u32,
    lux_threshold: i32,
    brightness_threshold: i32,
    next_touch_enable: i32,
    applied_touch_enable: i32,
    inited: bool,
}

pub struct FodEngineCore {
    inner: Mutex<Inner>,
    touch_ctl: Mutex<Option<Arc<TouchFeatureCtl>>>,
    display_ctl: Mutex<Option<Arc<DisplayFeatureCtl>>>,
    sensor_monitor: Mutex<Option<Arc<FodSensorMonitor>>>,
    device: Mutex<Option<HalDevice>>,
    fdup_tx: Mutex<Option<mpsc::Sender<(i32, i32)>>>,
    /// OPlus only: invoked on finger down/up from fodEventDispatcher
    /// (installed by BiometricsFingerprint::set_hal_callback). Sends
    /// CallbackEx.onFingerprintCmd(1201/1202) so the ColorOS framework
    /// shows its UDFPS touch animation. None on HyperOS.
    oplus_touch_hook: Mutex<Option<Arc<dyn Fn(bool) + Send + Sync>>>,
}

impl FodEngineCore {
    /// getInstance() singleton (DAT_118a38 in the original).
    pub fn get_instance() -> Arc<Self> {
        static INSTANCE: std::sync::OnceLock<Arc<FodEngineCore>> = std::sync::OnceLock::new();
        Arc::clone(INSTANCE.get_or_init(FodEngineCore::new))
    }

    pub fn new() -> Arc<Self> {
        Arc::new(FodEngineCore {
            inner: Mutex::new(Inner {
                next_power_mode: 2,
                applied_power_mode: 2,
                lux_threshold: 3,
                brightness_threshold: 411,
                ..Default::default()
            }),
            touch_ctl: Mutex::new(None),
            display_ctl: Mutex::new(None),
            sensor_monitor: Mutex::new(None),
            device: Mutex::new(None),
            fdup_tx: Mutex::new(None),
            oplus_touch_hook: Mutex::new(None),
        })
    }

    pub fn set_oplus_touch_hook(&self, hook: Option<Arc<dyn Fn(bool) + Send + Sync>>) {
        *self.oplus_touch_hook.lock().unwrap() = hook;
    }

    pub fn is_enabled(&self) -> bool {
        self.inner.lock().unwrap().enabled
    }

    pub fn set_device(&self, dev: HalDevice) {
        if dev.is_null() {
            crate::alog_notag!(sys::LOG_DEBUG, "set device is nullptr");
            return;
        }
        *self.device.lock().unwrap() = Some(dev);
    }

    fn device(&self) -> Option<HalDevice> {
        self.device.lock().unwrap().clone()
    }

    /// Call vendor ext_cmd, reproducing the original's repeated
    /// null-device / null-extCmd guards (single log line each way).
    fn call_ext_cmd(&self, cmd: u32, param: u32) {
        let dev = match self.device() {
            Some(d) if !d.is_null() => d,
            _ => {
                crate::alog_notag!(sys::LOG_DEBUG, "mDevice is nullptrL,ignore this function call");
                return;
            }
        };
        match dev.ext_cmd(cmd, param) {
            Some(_) => {}
            None => {
                crate::alog_notag!(
                    sys::LOG_DEBUG,
                    "this vendor do not support extCmd,so ignore this function call"
                );
            }
        }
    }

    /// `init()` (0x10174). `self` must be the singleton Arc.
    pub fn init(self: &Arc<Self>) {
        {
            let mut g = self.inner.lock().unwrap();
            if g.inited {
                crate::alog_notag!(sys::LOG_DEBUG, "FodEngineCore already init!");
                return;
            }
            let ver = sys::property_get("ro.hardware.fp.fod.touch.ctl.version", "");
            if ver != "2.0" {
                crate::alog_notag!(sys::LOG_DEBUG, "FodEngineCore disable!");
                return;
            }
            crate::alog_notag!(sys::LOG_DEBUG, "FodEngineCore enable!");
            g.enabled = true;
            g.lhbm_off_after_result =
                sys::property_get_bool("persist.vendor.sys.fp.fod.lhbmoffafterresult", true);
            g.inited = true;
        }
        // Spawn the 'fdup' message thread (original ALooper on this object).
        {
            let (tx, rx) = mpsc::channel::<(i32, i32)>();
            *self.fdup_tx.lock().unwrap() = Some(tx);
            let core = Arc::clone(self);
            std::thread::Builder::new()
                .name("FodEngineCore".to_string())
                .spawn(move || {
                    while let Ok((cmd, param)) = rx.recv() {
                        // onMessageReceived('fdup'): reads cmd/param from the
                        // message and forwards them to device ext_cmd
                        // (ldp w2,w1,[sp]; blr [dev+0xd0] in the original).
                        core.call_ext_cmd(cmd as u32, param as u32);
                    }
                })
                .ok();
        }
        // TouchFeatureCtl
        crate::alog_notag!(sys::LOG_DEBUG, "TouchFeatureCtl init");
        let touch = TouchFeatureCtl::get_instance();
        *self.touch_ctl.lock().unwrap() = Some(Arc::clone(&touch));
        touch.init(Arc::downgrade(self));

        // DisplayFeatureCtl
        let display = DisplayFeatureCtl::get_instance();
        *self.display_ctl.lock().unwrap() = Some(Arc::clone(&display));
        display.init(Arc::downgrade(self), self.display_runtime());

        // FodSensorMonitor
        let monitor = FodSensorMonitor::new();
        *self.sensor_monitor.lock().unwrap() = Some(Arc::clone(&monitor));
        monitor.switch_state(false);

        let lux: i32 = sys::property_get("ro.hardware.fp.fod.lowlight.lux.threshold", "3")
            .trim()
            .parse()
            .unwrap_or(0);
        let bright: i32 =
            sys::property_get("ro.hardware.fp.fod.lowlight.brightness.threshold", "411")
                .trim()
                .parse()
                .unwrap_or(0);
        {
            let mut g = self.inner.lock().unwrap();
            g.lux_threshold = lux;
            g.brightness_threshold = bright;
        }
        crate::alog_notag!(sys::LOG_DEBUG, "mFodLowBrightnessLuxThreshold:{}", lux);
        crate::alog_notag!(
            sys::LOG_DEBUG,
            "mFodLowBrightnessBrightnessThreshold:{}",
            bright
        );
    }

    fn display_runtime(&self) -> Arc<dyn crate::hidl::RpcRuntime> {
        // Placeholder runtime used only for threadpool calls inside
        // DisplayFeatureCtl::init (none today); kept for symmetry.
        crate::default_runtime()
    }

    /// `fingerprintConditionUpdate(stateIndex, value)` (0x105f0).
    pub fn fingerprint_condition_update(&self, state_index: u32, value: u32) {
        crate::alog_notag!(
            sys::LOG_DEBUG,
            "FodEngineCore  fingerprintConditionUpdate stateIndex:{} value:{}",
            state_index,
            value
        );
        enum After {
            Check,
            Skip,
        }
        let after = {
            let mut g = self.inner.lock().unwrap();
            match state_index {
                1 => {
                    g.gxzw_anim = value != 0;
                    After::Check
                }
                2 => {
                    g.colorfade = value != 0;
                    After::Check
                }
                3 => {
                    g.next_power_mode = value;
                    // checkFodTouchStatusPrePowerMode runs inside the lock,
                    // before appliedPowerMode is updated (original quirk).
                    drop(g);
                    self.check_fod_touch_status_pre_power_mode();
                    let mut g = self.inner.lock().unwrap();
                    g.applied_power_mode = value;
                    return;
                }
                4 => {
                    if g.lhbm_active {
                        if (value | 2) == 3 {
                            if g.lhbm_off_after_result {
                                let mode = 0;
                                drop(g);
                                self.set_local_hbm(mode);
                                let mut g = self.inner.lock().unwrap();
                                g.lhbm_active = false;
                                g.fp_state = value;
                                drop(g);
                                self.check_fod_touch_status();
                                return;
                            }
                            // lhbmOffAfterResult == false: skip clearing
                            // lhbmActive entirely (original quirk).
                        } else {
                            let mode = 1;
                            drop(g);
                            self.set_local_hbm(mode);
                            let mut g = self.inner.lock().unwrap();
                            g.lhbm_active = false;
                            g.fp_state = value;
                            drop(g);
                            self.check_fod_touch_status();
                            return;
                        }
                    }
                    g.fp_state = value;
                    After::Check
                }
                5 => {
                    g.lockout_mode = value;
                    After::Check
                }
                6 => {
                    g.light_sensor_enable = value;
                    After::Skip
                }
                7 => {
                    g.low_brightness_auth_enable = value;
                    After::Skip
                }
                _ => {
                    crate::alog_notag!(
                        sys::LOG_ERROR,
                        "unknown state:{} value:{}",
                        state_index,
                        value
                    );
                    After::Skip
                }
            }
        };
        if state_index == 6 {
            let on = value != 0;
            if let Some(m) = self.sensor_monitor.lock().unwrap().as_ref() {
                m.switch_state(on);
            }
        }
        if let After::Check = after {
            self.check_fod_touch_status();
        }
    }

    /// `checkFodTouchStatus()` (0x10818).
    pub fn check_fod_touch_status(&self) {
        let (next, applied_powermode) = {
            let mut g = self.inner.lock().unwrap();
            let next: i32 = if !g.gxzw_anim {
                g.next_touch_enable = 0;
                0
            } else if g.applied_power_mode == 2 {
                if !g.colorfade {
                    let fp = g.fp_state;
                    let masked = fp <= 5 && ((0x2a_u32 >> fp) & 1) == 1;
                    let v = if g.lockout_mode == 0 && !masked {
                        g.next_touch_enable = 0;
                        0
                    } else {
                        g.next_touch_enable = 1;
                        1
                    };
                    v
                } else {
                    g.next_touch_enable = g.applied_touch_enable;
                    g.next_touch_enable
                }
            } else {
                g.next_touch_enable = 1;
                1
            };
            (next, g.applied_power_mode)
        };
        let (fp, gx, cf, lockout, applied) = {
            let g = self.inner.lock().unwrap();
            (
                g.fp_state,
                g.gxzw_anim,
                g.colorfade,
                g.lockout_mode,
                g.applied_touch_enable,
            )
        };
        crate::alog_notag!(
            sys::LOG_DEBUG,
            "checkFodTouchStatus FP:{} gxzwAnim:{} colorfade:{} lockoutmode:{} powermode:{} TouchEnable:{}",
            fp,
            gx as i32,
            cf as i32,
            lockout,
            applied_powermode,
            next
        );
        if applied == next {
            return;
        }
        {
            let mut g = self.inner.lock().unwrap();
            g.applied_touch_enable = next;
        }
        self.touch_set_mode(next);
    }

    /// `checkFodTouchStatusPrePowerMode()` (0x10750).
    pub fn check_fod_touch_status_pre_power_mode(&self) {
        let do_it = {
            let g = self.inner.lock().unwrap();
            g.next_power_mode == 0 && (g.fp_state == 3 || g.gxzw_anim) && g.applied_touch_enable == 0
        };
        if !do_it {
            return;
        }
        {
            let mut g = self.inner.lock().unwrap();
            g.next_touch_enable = 1;
            g.applied_touch_enable = 1;
            crate::alog_notag!(
                sys::LOG_DEBUG,
                "checkFodTouchStatusPrePowerMode FP:{} gxzwAnim:{} colorfade:{} powermode:{} TouchEnable:{}",
                g.fp_state,
                g.gxzw_anim as i32,
                g.colorfade as i32,
                0,
                1
            );
        }
        self.touch_set_mode(3);
    }

    fn touch_set_mode(&self, mode: i32) {
        match self.touch_ctl.lock().unwrap().as_ref() {
            Some(ctl) => {
                crate::alog_notag!(sys::LOG_DEBUG, "HandleFodTouchCtl:{}", mode);
                ctl.set_touch_mode(mode);
            }
            None => {
                crate::alog_notag!(sys::LOG_ERROR, "mTouchFeatureCtl is NULL!");
            }
        }
    }

    /// Unconditionally turn LocalHBM off (OPlus teardown: the
    /// fpState=4 transition leaves mode 1 active, which tints the
    /// ColorOS lockscreen until the next touch).
    pub fn force_local_hbm_off(&self) {
        let _ = self.set_local_hbm(0);
        self.inner.lock().unwrap().lhbm_active = false;
    }

    fn set_local_hbm(&self, mode: i32) -> i32 {
        match self.display_ctl.lock().unwrap().as_ref() {
            Some(d) => d.set_local_hbm(mode),
            None => -1,
        }
    }

    /// `HandleLocalHBMSet(param)` (0x10a44). Returns status.
    pub fn handle_local_hbm_set(&self, param: u32) -> i32 {
        if param != 1 {
            let was_active = {
                let mut g = self.inner.lock().unwrap();
                g.lhbm_requested = false;
                let was = g.lhbm_active;
                was
            };
            if was_active {
                let rc = self.set_local_hbm(0);
                self.inner.lock().unwrap().lhbm_active = false;
                return rc;
            }
            return 0;
        }
        let fp_state = {
            let mut g = self.inner.lock().unwrap();
            g.lhbm_requested = true;
            g.fp_state
        };
        let mode: Option<i32> = match fp_state {
            1 => Some(2),
            3 => {
                let bright = self
                    .display_ctl
                    .lock()
                    .unwrap()
                    .as_ref()
                    .map(|d| d.get_current_brightness())
                    .unwrap_or(0);
                let lux = self
                    .sensor_monitor
                    .lock()
                    .unwrap()
                    .as_ref()
                    .map(|m| m.get_current_lux())
                    .unwrap_or(100.0);
                let (light_en, low_en, lux_thr, bright_thr, applied_pm) = {
                    let g = self.inner.lock().unwrap();
                    (
                        g.light_sensor_enable,
                        g.low_brightness_auth_enable,
                        g.lux_threshold,
                        g.brightness_threshold,
                        g.applied_power_mode,
                    )
                };
                if light_en == 0 || low_en == 0 {
                    Some(2)
                } else {
                    crate::alog_notag!(
                        sys::LOG_DEBUG,
                        "shouldLowBrightnessUnlock: currentBrightness:{}, currentLux:{:9.4}",
                        bright,
                        lux
                    );
                    if applied_pm == 2 {
                        if (lux_thr as f32) < lux || (bright_thr as u64) < bright {
                            Some(2)
                        } else {
                            Some(3)
                        }
                    } else if (lux_thr as f32) < lux {
                        Some(2)
                    } else {
                        Some(3)
                    }
                }
            }
            5 => Some(4),
            _ => {
                crate::alog_notag!(sys::LOG_DEBUG, "skip enable lhbm as fingerprint is idle");
                None
            }
        };
        match mode {
            Some(m) => {
                let rc = self.set_local_hbm(m);
                self.inner.lock().unwrap().lhbm_active = true;
                rc
            }
            None => 0,
        }
    }

    /// `fodEventDispatcher(event, param)` (0x10bac).
    pub fn fod_event_dispatcher(&self, event: u32, param: u32) {
        let (mut x, mut y) = (0u32, 0u32);
        if let Some(ctl) = self.touch_ctl.lock().unwrap().as_ref() {
            ctl.get_fod_touch_center_xy(&mut x, &mut y);
        }
        match event {
            1 => {
                self.call_ext_cmd(2, x);
                self.call_ext_cmd(3, y);
                // Post 'fdup' message to own looper thread, then HBM handling.
                if let Some(tx) = self.fdup_tx.lock().unwrap().as_ref() {
                    let _ = tx.send((event as i32, param as i32));
                }
                // Re-arm the panel small-area highlight gate on every
                // touch (disp_param local_hbm[09]); without it only
                // the first enroll capture is visible on the panel.
                let _ = match self.display_ctl.lock().unwrap().as_ref() {
                    Some(d) => d.set_fp_highlight(param != 0),
                    None => -1,
                };
                self.handle_local_hbm_set(param);
                if let Some(hook) = self.oplus_touch_hook.lock().unwrap().as_ref() {
                    hook(param != 0);
                }
            }
            10 => {
                self.call_ext_cmd(2, x);
                self.call_ext_cmd(3, y);
                self.call_ext_cmd(10, param);
            }
            _ => {}
        }
    }

    /// Current FOD touch center (0,0 when the touch monitor is absent).
    pub fn touch_center(&self) -> (u32, u32) {
        let (mut x, mut y) = (0u32, 0u32);
        if let Some(ctl) = self.touch_ctl.lock().unwrap().as_ref() {
            ctl.get_fod_touch_center_xy(&mut x, &mut y);
        }
        (x, y)
    }

    /// OPlus path: set the touch center from framework pointer coords.
    pub fn set_touch_center(&self, x: u32, y: u32) {
        if let Some(ctl) = self.touch_ctl.lock().unwrap().as_ref() {
            ctl.set_fod_touch_center_xy(x, y);
        }
    }

    /// `setFodAuthState(state)` (0x1057c).
    pub fn set_fod_auth_state(&self, state: i32) -> i32 {
        match self.touch_ctl.lock().unwrap().as_ref() {
            Some(ctl) => {
                crate::alog_notag!(sys::LOG_DEBUG, "setFodAuthState:{}", state);
                ctl.set_auth_state(state);
                0
            }
            None => {
                crate::alog_notag!(sys::LOG_ERROR, "mTouchFeatureCtl is NULL!");
                -1
            }
        }
    }

    /// Weak promotion helper for monitor threads (mirrors wp->promote).
    pub fn weak_self(this: &Arc<Self>) -> Weak<FodEngineCore> {
        Arc::downgrade(this)
    }
}

impl Default for FodEngineCore {
    fn default() -> Self {
        // Not used by the singleton path; kept for tests.
        FodEngineCore {
            inner: Mutex::new(Inner::default()),
            touch_ctl: Mutex::new(None),
            display_ctl: Mutex::new(None),
            sensor_monitor: Mutex::new(None),
            device: Mutex::new(None),
            fdup_tx: Mutex::new(None),
            oplus_touch_hook: Mutex::new(None),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn condition_defaults() {
        let c = FodEngineCore::new();
        let g = c.inner.lock().unwrap();
        assert_eq!(g.next_power_mode, 2);
        assert_eq!(g.applied_power_mode, 2);
        assert_eq!(g.lux_threshold, 3);
        assert_eq!(g.brightness_threshold, 411);
        assert!(!g.enabled);
    }
}
