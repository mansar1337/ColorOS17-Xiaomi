//! vendor.oplus.hardware.displaypanelfeature@1.0-service (adapted):
//! serves the OPlus display-panel HIDL stub (179 calibrate, 211
//! fpType, AOD features) from its own process, with the Xiaomi
//! doze/display translation (doze_brightness node guard,
//! aod_to_normal restore on brightness_clone transitions).

use std::sync::Arc;

fn main() -> std::process::ExitCode {
    // Apply the OPlus AOD secure settings once boot completes
    // (formerly ksu-module/boot-completed.sh; waits for
    // sys.boot_completed internally).
    mfp_daemon_rs_vndk33::aod_settings::spawn_boot_thread();
    let runtime = mfp_daemon_rs_vndk33::default_runtime();
    runtime.configure_rpc_threadpool(1, true);
    // Display monitor (brightness_clone events drive the doze-exit
    // restore; FOD events dispatch to a dummy core — the real
    // fingerprint core lives in mfp-daemon).
    let core = mfp_daemon_rs_vndk33::fod::FodEngineCore::new();
    let weak = Arc::downgrade(&core);
    mfp_daemon_rs_vndk33::display::DisplayFeatureCtl::get_instance()
        .init(weak, Arc::clone(&runtime));
    let rc = runtime.register_displaypanel_service();
    if rc != 0 {
        return std::process::ExitCode::from(1);
    }
    runtime.join_rpc_threadpool();
    // Keep the dummy core alive for the monitor's Weak upgrades.
    std::mem::forget(core);
    std::process::ExitCode::SUCCESS
}
