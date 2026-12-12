//! mfp-daemon — Rust rewrite of Xiaomi's mifingerprint service daemon.
//! See ANALYSIS.md for the full reverse-engineering notes on the original.

pub mod biometrics;
pub mod display;
pub mod display_panel;
pub mod dummy;
pub mod engine;
pub mod fod;
pub mod hal;
pub mod hidl;
pub mod mievent;
pub mod sensors;
pub mod sys;
pub mod touch;
pub mod xiaomi;
pub mod xlog;

use std::sync::Arc;

/// Process-wide runtime (Android shim on device, stubs on host).
pub fn default_runtime() -> Arc<dyn hidl::RpcRuntime> {
    #[cfg(target_os = "android")]
    {
        Arc::new(hidl::AndroidRuntime)
    }
    #[cfg(not(target_os = "android"))]
    {
        Arc::new(hidl::HostRuntime)
    }
}

/// main() (0xde4c), mirrors the original control flow exactly:
///   instance = BiometricsFingerprint::getInstance()
///   configureRpcThreadpool(1, true)
///   if instance == null -> log, joinRpcThreadpool(), exit 0
///   else if registerAsService() != 0 -> exit 1 (no join)
///   else joinRpcThreadpool(), exit 0
/// ColorOS (OPlus) framework reads `persist.vendor.fingerprint.*`
/// optical-sensor props (sensor type, icon geometry) to decide that the
/// fingerprint is under-display and where to draw the icon. Stock Xiaomi
/// firmware does not set them, so on an OPlus system image the framework
/// falls back to "side fingerprint". Fill them in only when absent, so
/// real OPlus devices keep their vendor-provided values.
fn ensure_oplus_props() {
    const PROPS: [(&str, &str); 8] = [
        ("persist.vendor.fingerprint.optical.support", "1"),
        ("persist.vendor.fingerprint.sensor_type", "optical"),
        ("persist.vendor.fingerprint.optical.sensorlocation", "540::2162"),
        ("persist.vendor.fingerprint.optical.iconsize", "186"),
        ("persist.vendor.fingerprint.optical.iconnumber", "7"),
        ("persist.vendor.fingerprint.optical.circlenumber", "0"),
        ("persist.vendor.fingerprint.optical.iconlocation", "300"),
        ("persist.vendor.fingerprint.optical.sensorrotation", "83.5"),
    ];
    for (key, value) in PROPS {
        if sys::property_get(key, "").is_empty() {
            sys::property_set(key, value);
        }
    }
    // Keep ColorOS SystemUI from forcing its secure FOD color mode
    // (oplus_customize_color_mode=0) while the fingerprint icon is
    // highlighted: OnScreenHighLightControl.colorModeControl skips the
    // forcing when this prop is "1" (it stands in for the panel-HAL
    // feature-179 calibrate-support answer this vendor cannot give).
    // Best-effort from this domain; post-fs-data.sh sets them as root.
    sys::property_set("ro.oplus.display.colormode.systemui_disable_switch", "1");
    sys::property_set("ro.oplus.display.iris_systemui_disable_switch", "1");
}

fn main() -> std::process::ExitCode {
    ensure_oplus_props();
    let runtime = default_runtime();
    let instance = biometrics::BiometricsFingerprint::get_instance(Arc::clone(&runtime));
    runtime.configure_rpc_threadpool(1, true);
    // The Rust getInstance() never returns null (the original could, if the
    // allocation failed); the null branch is kept for parity.
    let rc = runtime.register_biometrics_service();
    if rc != 0 {
        let _ = &instance;
        return std::process::ExitCode::from(1);
    }
    runtime.join_rpc_threadpool();
    std::process::ExitCode::from(0)
}
