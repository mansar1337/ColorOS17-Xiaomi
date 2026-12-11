//! mfp-daemon — Rust rewrite of Xiaomi's mifingerprint service daemon.
//! See ANALYSIS.md for the full reverse-engineering notes on the original.

pub mod biometrics;
pub mod display;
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
fn main() -> std::process::ExitCode {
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
