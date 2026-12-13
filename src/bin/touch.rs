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
    // This process can start before the Xiaomi touchfeature
    // service registers; the first lookup then fails (rc=-1) and
    // nothing re-arms the gestures until ColorOS happens to write
    // the double-tap node. Retry until both modes stick (the shim
    // re-looks-up the service while it is absent).
    let arm_handler = Arc::clone(&handler);
    let spawned = std::thread::Builder::new()
        .name("TouchGestureArm".to_string())
        .spawn(move || {
            for attempt in 1..=90 {
                let rc14 = arm_handler.set_mode_value(
                    mfp_daemon_rs_vndk33::touch::DOUBLETAP_MODE_CMD,
                    1,
                );
                let rc34 = arm_handler.set_mode_value(
                    mfp_daemon_rs_vndk33::touch::SINGLETAP_MODE_CMD,
                    1,
                );
                if rc14 == 0 && rc34 == 0 {
                    mfp_daemon_rs_vndk33::alog_notag!(
                        mfp_daemon_rs_vndk33::sys::LOG_INFO,
                        "touch gestures armed (modes 14/34, attempt {attempt})"
                    );
                    return;
                }
                std::thread::sleep(std::time::Duration::from_secs(2));
            }
            mfp_daemon_rs_vndk33::alog_notag!(
                mfp_daemon_rs_vndk33::sys::LOG_ERROR,
                "touch gestures not armed after retries (modes 14/34)"
            );
        })
        .is_ok();
    if !spawned {
        mfp_daemon_rs_vndk33::alog_notag!(
            mfp_daemon_rs_vndk33::sys::LOG_ERROR,
            "failed to spawn TouchGestureArm thread"
        );
    }
    if runtime.register_touch_service() != 0 {
        return std::process::ExitCode::from(1);
    }
    runtime.join_rpc_threadpool();
    std::process::ExitCode::SUCCESS
}
