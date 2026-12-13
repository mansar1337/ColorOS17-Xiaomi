//! Boot-time OPlus AOD secure settings, applied by the displaypanel
//! HAL itself (formerly `ksu-module/boot-completed.sh`).
//!
//! These keys enable the OPlus AOD features that the stock DSU
//! system image leaves unset/zero (panoramic/workshop/media/
//! sub-display AOD gates). Capability keys are forced on every
//! boot (the framework derives some of them from panel-HAL feature
//! detection that cannot succeed on this vendor); preference keys
//! are only filled in when absent, so choices made in Settings
//! survive reboots. The display-mode keys (all-day / scheduled /
//! power-saving: `Setting_AodEnableImmediate`,
//! `Setting_AodUserSetTime`, `Setting_AodUserEnergySavingSet`) are
//! deliberately NOT touched — they belong to the Settings UI radio
//! group, and writing them here used to re-select "All day" on
//! every boot on top of the user's choice. The full-screen AOD
//! keys (`full_screen_aod`, `Setting_Sub_AodFullScreen`) are
//! likewise NOT touched in either direction: forcing
//! `full_screen_aod=0` every boot overrode the user's Settings
//! choice, and absent keys already default to 0 in the framework
//! readers.
//!
//! Writes go through `/system/bin/settings`. That needs a
//! root/shell caller identity: a native system-uid child has no
//! package attribution and SettingsProvider dies with an NPE in
//! its AppOps package check (verified on device) — hence
//! `user root` in the service rc, like the touchfeature HAL.

use crate::sys;
use std::process::{Command, Stdio};
use std::time::Duration;

const TAG: &str = "AodSettings";
const SETTINGS_BIN: &str = "/system/bin/settings";

enum Op {
    Force(&'static str, &'static str),
    Absent(&'static str, &'static str),
}

impl Op {
    fn key(&self) -> &'static str {
        match self {
            Op::Force(k, _) | Op::Absent(k, _) => k,
        }
    }
    fn value(&self) -> &'static str {
        match self {
            Op::Force(_, v) | Op::Absent(_, v) => v,
        }
    }
}

/// Operations in the order the former boot-completed.sh applied
/// them, minus the full-screen keys (no longer touched).
const OPS: &[Op] = &[
    // Capability gates: force every boot.
    Op::Force("Setting_AodEnable", "1"),
    Op::Force("Setting_AodSwitchEnable", "1"),
    Op::Force("Setting_AodAdditionalTime", "1"),
    Op::Force("Setting_AodAdditionalNotification", "1"),
    Op::Force("Setting_AodAdditionalBattery", "1"),
    Op::Force("Setting_AodAdditionalDate", "1"),
    Op::Force("Setting_AodAdditionalLunar", "1"),
    Op::Force("Setting_AodAdditionalUV", "1"),
    Op::Force("Setting_AodSceneInfoSwitchEnable", "1"),
    Op::Force("Setting_AodSceneMusicSwitchEnable", "1"),
    Op::Force("Setting_Sub_AodSwitchEnable", "1"),
    Op::Force("oplus_keyguard_panoramic_aod_support", "1"),
    Op::Force("oplus_keyguard_panoramic_aod_all_day_support", "1"),
    Op::Force("oplus_keyguard_workshop_aod_support", "1"),
    Op::Force("aod_media_support", "1"),
    Op::Force("sub_display_aod_on_to_doze_switch", "1"),
    // User preferences: only when absent. Panoramic AOD is off
    // by default (panoramic_aod_enable absent-default 0); the
    // user can enable it in Settings and it will stick.
    // Full-screen AOD keys are intentionally not listed here.
    Op::Absent("panoramic_aod_enable", "0"),
    Op::Absent("panoramic_aod_rate", "2000"),
    // AOD style: classic (type0) by default; keep later choices.
    Op::Absent("Setting_AodStyleInfo", "{\"type\":0,\"uuid\":\"\"}"),
];

fn settings_get(key: &str) -> Option<String> {
    let out = Command::new(SETTINGS_BIN)
        .args(["get", "secure", key])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

fn settings_put(key: &str, value: &str) -> Result<(), String> {
    let out = Command::new(SETTINGS_BIN)
        .args(["put", "secure", key, value])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| format!("spawn {SETTINGS_BIN}: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        let err = String::from_utf8_lossy(&out.stderr);
        let err = err.trim();
        Err(if err.is_empty() {
            format!("exit {}", out.status)
        } else {
            // First line(s) carry the exception; keep the log single-line-ish.
            let one_line: String = err.chars().take(300).collect();
            one_line.replace('\n', " | ")
        })
    }
}

/// `settings get` prints `null` for an absent key; a failed get
/// (provider not up yet) also counts as absent, like the shell
/// script's empty-string case.
fn is_absent(v: Option<&str>) -> bool {
    match v {
        None => true,
        Some(s) => s.is_empty() || s == "null",
    }
}

fn wait_boot_completed() {
    // The HAL starts at `class hal`, long before boot completes;
    // KernelSU's boot-completed.sh used to provide this timing.
    while sys::property_get("sys.boot_completed", "") != "1" {
        std::thread::sleep(Duration::from_secs(2));
    }
}

fn wait_settings_ready() {
    // SettingsProvider should be up by boot-completed; retry
    // briefly anyway (15 tries x 2 s, as in the script).
    for _ in 0..15 {
        if settings_get("Setting_AodEnable").is_some() {
            return;
        }
        std::thread::sleep(Duration::from_secs(2));
    }
    crate::alog!(
        sys::LOG_WARN,
        TAG,
        "SettingsProvider still unreachable after retries; applying anyway"
    );
}

/// One apply pass over all ops. Returns the number of failed puts
/// and the first failure's error text (for the round log line).
fn apply_round() -> (usize, Option<String>) {
    let mut failed = 0usize;
    let mut first_err: Option<String> = None;
    let mut note_fail = |key: &str, value: &str, kind: &str, err: String| {
        crate::alog!(sys::LOG_WARN, TAG, "FAILED put secure {key} {value} ({kind}): {err}");
        failed += 1;
        if first_err.is_none() {
            first_err = Some(err);
        }
    };
    for op in OPS {
        let (key, value) = (op.key(), op.value());
        match op {
            Op::Force(..) => match settings_put(key, value) {
                Ok(()) => crate::alog!(sys::LOG_DEBUG, TAG, "put secure {key} {value} (forced)"),
                Err(e) => note_fail(key, value, "forced", e),
            },
            Op::Absent(..) => {
                let cur = settings_get(key);
                if is_absent(cur.as_deref()) {
                    match settings_put(key, value) {
                        Ok(()) => crate::alog!(sys::LOG_DEBUG, TAG, "put secure {key} {value} (absent)"),
                        Err(e) => note_fail(key, value, "absent", e),
                    }
                } else {
                    crate::alog!(
                        sys::LOG_DEBUG,
                        TAG,
                        "keep secure {key} = {} (user preference)",
                        cur.as_deref().unwrap_or_default()
                    );
                }
            }
        }
    }
    (failed, first_err)
}

fn run() {
    crate::alog!(sys::LOG_INFO, TAG, "boot settings thread: waiting for boot_completed");
    wait_boot_completed();
    wait_settings_ready();
    // Right after boot_completed the settings provider still
    // rejects writes for a while (verified on device: every put
    // failed in the first seconds, manual puts succeed later).
    // KernelSU's boot-completed.sh ran noticeably later than
    // sys.boot_completed flips. Retry whole rounds until a round
    // applies cleanly (puts are idempotent; absent keys are only
    // filled while still absent).
    const MAX_ROUNDS: usize = 60;
    for round in 1..=MAX_ROUNDS {
        let (failed, first_err) = apply_round();
        if failed == 0 {
            crate::alog!(sys::LOG_INFO, TAG, "boot settings applied (round {round})");
            return;
        }
        crate::alog!(
            sys::LOG_WARN,
            TAG,
            "round {round}/{MAX_ROUNDS}: {failed} put(s) failed, first: {}",
            first_err.as_deref().unwrap_or_default()
        );
        if round < MAX_ROUNDS {
            std::thread::sleep(Duration::from_secs(5));
        }
    }
    crate::alog!(sys::LOG_ERROR, TAG, "boot settings: giving up after {MAX_ROUNDS} rounds");
}

/// Spawn the boot-settings thread (detached). Called once from the
/// displaypanel service main, before the HIDL service registers.
pub fn spawn_boot_thread() {
    let spawned = std::thread::Builder::new()
        .name("AodSettingsBoot".to_string())
        .spawn(run)
        .is_ok();
    if !spawned {
        crate::alog!(sys::LOG_ERROR, TAG, "failed to spawn boot-settings thread");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn absent_semantics() {
        assert!(is_absent(None));
        assert!(is_absent(Some("")));
        assert!(is_absent(Some("null")));
        assert!(!is_absent(Some("0")));
        assert!(!is_absent(Some("1")));
        assert!(!is_absent(Some("{\"type\":1}")));
    }

    #[test]
    fn display_mode_keys_untouched() {
        for op in OPS {
            assert_ne!(op.key(), "Setting_AodEnableImmediate");
            assert_ne!(op.key(), "Setting_AodUserSetTime");
            assert_ne!(op.key(), "Setting_AodUserEnergySavingSet");
        }
    }

    #[test]
    fn full_screen_keys_untouched() {
        for op in OPS {
            assert_ne!(op.key(), "full_screen_aod");
            assert_ne!(op.key(), "Setting_Sub_AodFullScreen");
        }
    }

    #[test]
    fn ops_match_former_script_minus_full_screen() {
        let keys: Vec<&str> = OPS.iter().map(|op| op.key()).collect();
        assert_eq!(keys.len(), 19);
        assert_eq!(keys[0], "Setting_AodEnable");
        assert_eq!(keys[16], "panoramic_aod_enable");
        assert_eq!(keys[18], "Setting_AodStyleInfo");
    }
}
