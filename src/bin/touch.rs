//! vendor-oplus-hardware-touch-V2-service (adapted): serves the
//! OPlus IOplusTouch AIDL stub in its own process and enables the
//! Xiaomi TouchFeature doubletap/singletap firmware gestures
//! (modes 14/34) at startup.

use std::sync::Arc;

fn main() -> std::process::ExitCode {
    let runtime = mfp_daemon_rs_vndk33::default_runtime();
    runtime.configure_rpc_threadpool(1, true);
    // Acquire the TouchFeature handle (enables modes 14/34 as a
    // side effect in get_touch_feature) and keep the handler in
    // the singleton slot so the AIDL write path can reuse it.
    let ctl = mfp_daemon_rs_vndk33::touch::TouchFeatureCtl::get_instance();
    let handler = mfp_daemon_rs_vndk33::touch::TouchFeatureHandler::new();
    *ctl.handler.lock().unwrap() = Some(Arc::clone(&handler));
    handler.get_touch_feature();
    if runtime.register_touch_service() != 0 {
        return std::process::ExitCode::from(1);
    }
    runtime.join_rpc_threadpool();
    std::process::ExitCode::SUCCESS
}
