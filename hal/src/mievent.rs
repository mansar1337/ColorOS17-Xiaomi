//! MiSight event reporting (ANALYSIS.md §17).
//!
//! The three `send_mievent_*` helpers map raw vendor codes to MiSight event
//! ids and attach `vendorError`/`vendorCode` ints. All are gated by the
//! global `mieventEnabled` flag (`ro.hardware.fp.mievent`), which
//! `openHal` sets once.

use crate::hidl::MiSightSender;
use std::sync::atomic::{AtomicBool, Ordering};

pub static MIEVENT_ENABLED: AtomicBool = AtomicBool::new(false);

const EV_ACQUIRED_DEFAULT: u32 = 0x367a_9052;

fn send(sender: &dyn MiSightSender, event: u32, vendor_error: i32, vendor_code: i32) {
    if !MIEVENT_ENABLED.load(Ordering::Relaxed) {
        return;
    }
    let rc = sender.send_event(event, vendor_error, vendor_code);
    if rc < 0 {
        crate::alog!(
            crate::sys::LOG_ERROR,
            "mfp_mievent",
            "Couldn't sendEvent to MiSight! rc = {}",
            rc
        );
    }
}

/// `send_mievent_initial_message(err)` (openHal failure path).
pub fn send_initial(sender: &dyn MiSightSender, err: i32) {
    let event = match err {
        1 => 0x367a_8c69,
        1001 => 0x367a_9052,
        1002 => 0x367a_8c6a,
        _ => return,
    };
    let vendor_error = if err >= 1001 { 6 } else { err };
    let vendor_code = if err >= 1000 { err - 1000 } else { 0 };
    send(sender, event, vendor_error, vendor_code);
}

/// `send_mievent_onerror_message(raw, hidlError, vendor)`.
pub fn send_onerror(sender: &dyn MiSightSender, raw: i32, hidl_error: i32, vendor: i32) {
    let event = match raw {
        1 => 0x367a_8c69,
        1002 => 0x367a_9052,
        1094 => 0x367a_9051,
        _ => return,
    };
    send(sender, event, hidl_error, vendor);
}

/// `send_mievent_acquired_message(raw, hidlInfo, vendor)` (0x14358 switch).
pub fn acquired_event(raw: i32) -> Option<u32> {
    let e = match raw {
        1 | 2 => 0x367a_943e,
        3 | 1030 => 0x367a_943d,
        1001 | 1003 => EV_ACQUIRED_DEFAULT,
        1004 => 0x367a_9439,
        1031 => 0x367a_943b,
        1032 | 1042 | 1044 => 0x367a_943c,
        1033 | 1040 | 1045 => 0x367a_943a,
        1035 => 0x367a_9053,
        1051 | 1052 => 0x367a_943e,
        _ => return None,
    };
    Some(e)
}

pub fn send_acquired(sender: &dyn MiSightSender, raw: i32, hidl_info: i32, vendor: i32) {
    if let Some(event) = acquired_event(raw) {
        send(sender, event, hidl_info, vendor);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn acquired_mapping() {
        assert_eq!(acquired_event(1), Some(0x367a_943e));
        assert_eq!(acquired_event(2), Some(0x367a_943e));
        assert_eq!(acquired_event(3), Some(0x367a_943d));
        assert_eq!(acquired_event(1030), Some(0x367a_943d));
        assert_eq!(acquired_event(1001), Some(0x367a_9052));
        assert_eq!(acquired_event(1003), Some(0x367a_9052));
        assert_eq!(acquired_event(1004), Some(0x367a_9439));
        assert_eq!(acquired_event(1031), Some(0x367a_943b));
        assert_eq!(acquired_event(1032), Some(0x367a_943c));
        assert_eq!(acquired_event(1042), Some(0x367a_943c));
        assert_eq!(acquired_event(1033), Some(0x367a_943a));
        assert_eq!(acquired_event(1040), Some(0x367a_943a));
        assert_eq!(acquired_event(1045), Some(0x367a_943a));
        assert_eq!(acquired_event(1035), Some(0x367a_9053));
        assert_eq!(acquired_event(1051), Some(0x367a_943e));
        assert_eq!(acquired_event(1052), Some(0x367a_943e));
        // silent set
        for raw in [0, 4, 1002, 1005, 1029, 1034, 1036, 1039, 1041, 1043, 1046, 1050, 2000] {
            assert_eq!(acquired_event(raw), None, "raw={raw}");
        }
    }
}
