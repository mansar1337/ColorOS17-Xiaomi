//! Dummy HIDL services (ANALYSIS.md §18):
//! - `IMiFxTunnel` (dummyFingerprint): invokeCommand always replies cb(0, empty).
//! - `IFingerprintSensorTest` / `IFingerprintNavigation`: every method is a
//!   shared success stub; callbacks are never invoked; isEnabled() == false.

use crate::hidl::RpcRuntime;
use crate::sys;

// ---------------------------------------------------------------------------
// IMiFxTunnel dummy
// ---------------------------------------------------------------------------

pub struct DummyFingerprint {
    callback: std::sync::Mutex<Option<crate::hidl::BinderToken>>,
}

impl DummyFingerprint {
    pub fn new() -> Self {
        DummyFingerprint {
            callback: std::sync::Mutex::new(None),
        }
    }

    pub fn set_notify(&self, token: crate::hidl::BinderToken) {
        *self.callback.lock().unwrap() = Some(token);
    }

    /// invokeCommand(cmd, data, cb): cb(0, empty vec). Empty cb throws
    /// std::bad_function_call in the original (process abort); we panic,
    /// which under panic=abort has the same effect on device.
    pub fn invoke_command(
        &self,
        _cmd: i32,
        _data: &[i8],
        cb: Option<&mut dyn FnMut(i32, &[i8])>,
    ) {
        match cb {
            Some(f) => f(0, &[]),
            None => panic!("std::__throw_bad_function_call"),
        }
    }
}

pub fn get_dummy() -> &'static DummyFingerprint {
    static DUMMY: std::sync::OnceLock<DummyFingerprint> = std::sync::OnceLock::new();
    DUMMY.get_or_init(DummyFingerprint::new)
}

/// run_fx_dummy() (0xefa0 posteriori): returns 0 on success, 1 on failure.
/// (The caller in openHal ignores the result.)
pub fn run_fx_dummy(runtime: &dyn RpcRuntime) -> i32 {
    let _dummy = get_dummy();
    if runtime.register_fx_tunnel_service() == 0 {
        crate::alog!(
            sys::LOG_DEBUG,
            "vendor.xiaomi.hardware.fx.tunnel@1.0-service",
            "instance of mi FX dummy be created"
        );
        0
    } else {
        crate::alog!(
            sys::LOG_ERROR,
            "vendor.xiaomi.hardware.fx.tunnel@1.0-service",
            "Can't create instance of mi FX dummy, nullptr"
        );
        1
    }
}

// ---------------------------------------------------------------------------
// FingerprintSensorTest / FingerprintNavigation stubs (shared 0xe730 stub)
// ---------------------------------------------------------------------------

pub struct FingerprintSensorTest;
pub struct FingerprintNavigation;

impl FingerprintSensorTest {
    pub fn instantiate(runtime: &dyn RpcRuntime) {
        if runtime.register_sensor_test_service() == 0 {
            crate::alog_notag!(sys::LOG_ERROR, "Success to register FingerprintSensorTest");
        } else {
            crate::alog_notag!(sys::LOG_ERROR, "Failed to register FingerprintSensorTest");
        }
    }
    // All of these are the single 20-byte success stub in the original:
    // they return Void/status-ok and never invoke any callback.
    pub fn capture(&self) {}
    pub fn cancel_capture(&self) {}
    pub fn get_sensor_info(&self) {}
    pub fn get_sensor_tests(&self) {}
    pub fn run_sensor_test(&self) {}
    pub fn cancel_sensor_test(&self) {}
}

impl FingerprintNavigation {
    pub fn instantiate(runtime: &dyn RpcRuntime) {
        if runtime.register_navigation_service() != 0 {
            crate::alog_notag!(sys::LOG_ERROR, "Failed to register FingerprintNavigation");
        }
    }
    pub fn set_navigation(&self, _enabled: bool) {}
    pub fn get_navigation_config(&self) {}
    pub fn set_navigation_config(&self) {}
    pub fn is_enabled(&self) -> bool {
        false
    }
}

/// run_fx_two_dummy() (0xea54).
pub fn run_fx_two_dummy(runtime: &dyn RpcRuntime) {
    crate::alog!(sys::LOG_ERROR, "vendor.xiaomi.hardware.fx.tunnel@3.0-service", "add_dummy_sensortest_service");
    FingerprintSensorTest::instantiate(runtime);
    crate::alog!(sys::LOG_ERROR, "vendor.xiaomi.hardware.fx.tunnel@3.0-service", "add_dummy_navigation_service");
    FingerprintNavigation::instantiate(runtime);
    crate::alog!(sys::LOG_DEBUG, "vendor.xiaomi.hardware.fx.tunnel@3.0-service", "instance of mi FX dummy be created");
}

#[no_mangle]
pub extern "C" fn mfp_rust_tunnel_set_notify(callback_handle: u64) {
    get_dummy().set_notify(callback_handle);
}

#[no_mangle]
pub extern "C" fn mfp_rust_tunnel_invoke_command(
    cmd: i32,
    data: *const i8,
    len: usize,
) -> i32 {
    let slice = if data.is_null() || len == 0 {
        &[][..]
    } else {
        unsafe { std::slice::from_raw_parts(data, len) }
    };
    let mut result: i32 = 0;
    {
        let mut cb = |code: i32, _data: &[i8]| {
            result = code;
        };
        get_dummy().invoke_command(cmd, slice, Some(&mut cb));
    }
    result
}

#[no_mangle]
pub extern "C" fn mfp_rust_sensortest_stub(_method_code: u32) {}

#[no_mangle]
pub extern "C" fn mfp_rust_navigation_stub(_method_code: u32) {}

#[no_mangle]
pub extern "C" fn mfp_rust_navigation_is_enabled() -> bool {
    FingerprintNavigation.is_enabled()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invoke_command_replies_zero_empty() {
        let d = DummyFingerprint::new();
        let seen = std::sync::Mutex::new(Vec::new());
        let mut cb = |code: i32, data: &[i8]| {
            seen.lock().unwrap().push((code, data.to_vec()));
        };
        d.invoke_command(7, &[1, 2, 3], Some(&mut cb));
        assert_eq!(*seen.lock().unwrap(), vec![(0, Vec::<i8>::new())]);
    }

    #[test]
    #[should_panic(expected = "bad_function_call")]
    fn invoke_command_empty_cb_panics() {
        let d = DummyFingerprint::new();
        d.invoke_command(1, &[], None);
    }

    #[test]
    fn navigation_is_disabled() {
        assert!(!FingerprintNavigation.is_enabled());
    }
}
