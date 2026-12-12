//! `XiaomiFingerprint` (IXiaomiFingerprint.extCmd routing) (ANALYSIS.md §11).

use crate::engine::{FingerprintEngine, HalDevice};
use crate::fod::FodEngineCore;
use crate::hidl::RpcRuntime;
use crate::sys;
use std::sync::{Arc, Mutex, OnceLock};

pub struct XiaomiFingerprint {
    device: Mutex<Option<HalDevice>>,
    pub fod_core: Arc<FodEngineCore>,
    pub engine: Arc<FingerprintEngine>,
    is_factory_build: bool,
}

impl XiaomiFingerprint {
    pub fn new(fod_core: Arc<FodEngineCore>, engine: Arc<FingerprintEngine>) -> Arc<Self> {
        crate::alog!(
            sys::LOG_DEBUG,
            "vendor.xiaomi.hardware.fingerprintextension@1.0",
            "XiaomiFingerprint"
        );
        fod_core.init();
        let factory = sys::property_get("ro.boot.factorybuild", "0")
            .as_bytes()
            .first()
            .copied()
            == Some(b'1');
        if factory {
            crate::alog!(
                sys::LOG_DEBUG,
                "vendor.xiaomi.hardware.fingerprintextension@1.0",
                "FactoryBuild!"
            );
        }
        Arc::new(XiaomiFingerprint {
            device: Mutex::new(None),
            fod_core,
            engine,
            is_factory_build: factory,
        })
    }

    pub fn get_instance() -> Arc<Self> {
        static INSTANCE: OnceLock<Arc<XiaomiFingerprint>> = OnceLock::new();
        Arc::clone(INSTANCE.get_or_init(|| {
            XiaomiFingerprint::new(
                FodEngineCore::get_instance(),
                FingerprintEngine::get_instance(),
            )
        }))
    }

    pub fn set_device(&self, dev: HalDevice) {
        if dev.is_null() {
            crate::alog!(
                sys::LOG_DEBUG,
                "vendor.xiaomi.hardware.fingerprintextension@1.0",
                "set device is nullptr"
            );
            return;
        }
        *self.device.lock().unwrap() = Some(dev.clone());
        self.fod_core.set_device(dev);
    }

    fn device(&self) -> Option<HalDevice> {
        self.device.lock().unwrap().clone()
    }

    /// Forward to device ext_cmd (shared tail of the original switch).
    fn forward(&self, cmd: u32, param: u32) -> i32 {
        match self.device() {
            None => {
                crate::alog!(
                    sys::LOG_DEBUG,
                    "vendor.xiaomi.hardware.fingerprintextension@1.0",
                    "mDevice is nullptrL,ignore this function call"
                );
                0
            }
            Some(dev) => match dev.ext_cmd(cmd, param) {
                Some(rc) => {
                    crate::alog!(
                        4,
                        "vendor.xiaomi.hardware.fingerprintextension@1.0",
                        "extCmd: cmd={}, param={}",
                        cmd,
                        param
                    );
                    rc
                }
                None => {
                    crate::alog!(
                        sys::LOG_DEBUG,
                        "vendor.xiaomi.hardware.fingerprintextension@1.0",
                        "this vendor do not support extCmd,so ignore this function call"
                    );
                    0
                }
            },
        }
    }

    /// IXiaomiFingerprint::extCmd(cmd, param) -> i32
    pub fn ext_cmd(&self, cmd: u32, param: u32) -> i32 {
        match cmd {
            1..=7 => {
                if self.fod_core.is_enabled() {
                    self.fod_core.fingerprint_condition_update(cmd, param);
                } else {
                    crate::alog!(
                        sys::LOG_DEBUG,
                        "vendor.xiaomi.hardware.fingerprintextension@1.0",
                        "mFodEngineCore is nullptr or it's disabled"
                    );
                }
                0
            }
            10 => {
                if self.is_factory_build || !self.fod_core.is_enabled() {
                    self.forward(cmd, param)
                } else {
                    crate::alog!(
                        sys::LOG_DEBUG,
                        "vendor.xiaomi.hardware.fingerprintextension@1.0",
                        "Ignore FOD_UI_READY_CMD as FodEngine Enabled"
                    );
                    0
                }
            }
            11 => {
                self.engine
                    .handler_cloud_update_ocp_control(cmd, param as i32);
                0
            }
            12 => self.forward(cmd, param),
            14 => {
                self.engine
                    .handler_cloud_update_anti_mistouch(cmd, param as i32);
                0
            }
            15 => {
                self.engine.handler_cloud_update_low_brightness_auth();
                0
            }
            _ => {
                crate::alog!(
                    sys::LOG_DEBUG,
                    "vendor.xiaomi.hardware.fingerprintextension@1.0",
                    "unknown cmd"
                );
                0
            }
        }
    }
}

/// addXiaomiFingerService(device) (0xdcd4).
pub fn add_xiaomi_finger_service(device: &HalDevice, runtime: &dyn RpcRuntime) -> i32 {
    let svc = XiaomiFingerprint::get_instance();
    svc.set_device(device.clone());
    if runtime.register_xiaomi_service() == 0 {
        crate::alog!(
            sys::LOG_DEBUG,
            "mfp_service",
            "register XiaomiFingerprint hwbinder service successfully"
        );
        0
    } else {
        crate::alog!(
            sys::LOG_ERROR,
            "mfp_service",
            "Couldn't register XiaomiFingerprint hwbinder service!"
        );
        -1
    }
}

#[no_mangle]
pub extern "C" fn mfp_rust_xiaomi_ext_cmd(cmd: u32, param: u32) -> i32 {
    XiaomiFingerprint::get_instance().ext_cmd(cmd, param)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_and_forward_paths() {
        let x = XiaomiFingerprint::new(FodEngineCore::new(), FingerprintEngine::new());
        // No device registered: unknown cmd and conditional cmds return 0.
        std::env::remove_var("ro.hardware.fp.fod.touch.ctl.version");
        assert_eq!(x.ext_cmd(99, 1), 0);
        assert_eq!(x.ext_cmd(12, 7), 0); // forward, no device -> logged, 0
        assert_eq!(x.ext_cmd(1, 1), 0); // condition update disabled (no fod init/version)
    }
}
