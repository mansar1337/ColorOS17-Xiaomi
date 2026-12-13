//! Shared library for the ColorOS17-Xiaomi HAL binaries
//! (displaypanel + touch services). The fingerprint daemon proper
//! lives in the `fod` project; this crate only carries the panel /
//! touch HAL logic and its shim bindings.

pub mod aod_settings;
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
