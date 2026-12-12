//! OPlus `IDisplayPanelFeature` (xiaomi2oplus): the OPlus panel-feature
//! HAL implemented on top of Xiaomi's `/dev/mi_display/disp_feature`
//! interface, served from the mfp-daemon process (see the shim's
//! `dispatch_display_panel`).
//!
//! Feature semantics were reverse-engineered from the reference OPlus
//! service (`odm/bin/hw/vendor.oplus.hardware.displaypanelfeature@1.0-service`
//! in the cos17 dump): `getDisplayPanelFeatureValue` dispatch is a jump
//! table over ids 1..248 (ids >248 return an error), each helper being
//! an `_IOW('o', nr, u32)` ioctl on `/dev/oplus_display` (e.g. FpType
//! nr=101, DPDisplaySupport nr=88, DimAlpha nr=18, DimlayHBM nr=32).
//! Xiaomi's kernel has no such node; the meaningful equivalents are:
//!   - 179 DPDisplaySupport: synthetic [1] (SystemUI calibrate gate:
//!     skips the secure color-mode forcing in colorModeControl).
//!   - 211 FpType: synthetic [272] = bit8|bit4, deliberately WITHOUT
//!     bit2. Bit8: FOD color support (SystemUI Iris gate; SF keeps its
//!     color matrix). Bit4: LocalHBM (SystemUI `isLocalHBM()`), the
//!     daemon-side equivalent of patching SystemUI to return true.
//!     Bit2 must stay clear: it claims a hardware dim layer — SF then
//!     disables its own dimming and FPPRESS stops reaching SF, which
//!     lights a white ball at the sensor (learned on device).
//!   - 12 HBM: tracked no-op. Forwarding to the SET_LOCAL_HBM ioctl
//!     lit a bright white circle whenever SF/framework asserted HBM
//!     for the icon; capture HBM is driven by FodEngineCore itself.
//!   - 13/14 DimAlpha/DimDCAlpha, 23 DimlayerBLEN: tracked state
//!     (SF's dim layer is compositor-side; no Xiaomi kernel
//!     dim-alpha node to forward to).
//!   - 22 DimlayHBM / 28 FPPRESS: tracked no-ops. They must NOT
//!     drive the disp_param local_hbm[09] toggle: SystemUI/SF send
//!     them with highlight semantics (off while the enroll UI shows
//!     its scanning status), which would kill the touch-driven
//!     highlight ~30ms after every finger down. The toggle is
//!     owned solely by the FodEngineCore dispatcher (finger
//!     down/up), matching the HyperOS framework behavior.
//!   - AOD (7/214 PanelAod, 8+30 ULPS): the reference drives these via
//!     /dev/oplus_display ioctls (AOD nr8/9, ULPS nr51/52); the Xiaomi
//!     equivalent is the mi_display doze_brightness node. GET 7/214
//!     return the tracked AOD level, GET 8/30 report ULPS [1], SET 7
//!     writes the level to doze_brightness (1 = lit in doze).
//!     SET 184 is AodArea on the reference (accepted no-op here);
//!     217 LongruiAOD targets a different panel vendor (no-op).
//!   - 184 CabcStatus / 194 DynamicTE / 201 PWMPulse / 212 CwbSupport:
//!     stateless [0] (unsupported on this panel, matching the Xiaomi
//!     DisplayFeature HAL behaviour).
//!   - everything else: ret=-1, like the reference dispatcher error path.

use std::sync::Mutex;

#[derive(Default)]
struct PanelState {
    dim_alpha: u32,
    dim_dc_alpha: u32,
    hbm: u32,
    dimlay_hbm: u32,
    dimlayer_blen: u32,
    fppress: u32,
    aod: u32,
}

static STATE: Mutex<PanelState> = Mutex::new(PanelState {
    dim_alpha: 0,
    dim_dc_alpha: 0,
    hbm: 0,
    dimlay_hbm: 0,
    dimlayer_blen: 0,
    fppress: 0,
    aod: 0,
});

/// `getDisplayPanelFeatureValue(id)` -> (ret, values).
pub fn get(id: i32) -> (i32, Vec<u32>) {
    let st = STATE.lock().unwrap();
    match id {
        179 => (0, vec![1]),
        211 => (0, vec![272]),
        13 => (0, vec![st.dim_alpha]),
        14 => (0, vec![st.dim_dc_alpha]),
        12 => (0, vec![st.hbm]),
        22 => (0, vec![st.dimlay_hbm]),
        23 => (0, vec![st.dimlayer_blen]),
        20 => (0, vec![0]), // CloseBLFlag: false
        7 | 214 => (0, vec![st.aod]), // AOD level (tracked from SET 7)
        8 | 30 => (0, vec![1]), // UltraLowPowerAOD: supported
        213 => (0, vec![0]), // FakeAOD: not fake
        217 => (0, vec![0]), // LongruiAOD: not a Longrui panel
        184 | 194 | 201 | 212 => (0, vec![0]),
        _ => (-1, vec![0]),
    }
}

/// `setDisplayPanelFeatureValue(id, values)` -> ret.
pub fn set(id: i32, values: &[u32]) -> i32 {
    let v0 = values.first().copied().unwrap_or(0);
    match id {
        12 => {
            // Tracked no-op: never forward to SET_LOCAL_HBM (see the
            // module doc) — that lit the white circle at idle.
            STATE.lock().unwrap().hbm = v0;
            0
        }
        13 => {
            STATE.lock().unwrap().dim_alpha = v0;
            0
        }
        14 => {
            STATE.lock().unwrap().dim_dc_alpha = v0;
            0
        }
        22 => {
            // Tracked only (see module doc): driving disp_param
            // from here races the touch-driven highlight.
            STATE.lock().unwrap().dimlay_hbm = v0;
            0
        }
        23 => {
            STATE.lock().unwrap().dimlayer_blen = v0;
            0
        }
        28 => {
            STATE.lock().unwrap().fppress = v0;
            0
        }
        7 => {
            // AOD on/off level -> Xiaomi doze_brightness node. The
            // node is the panel capability gate (1 = doze lit), not
            // the AOD state itself (SF power modes drive that), so
            // never write 0 here — again, see DisplayFeatureCtl::init.
            STATE.lock().unwrap().aod = v0;
            let level = if v0 == 0 { 1 } else { v0 };
            crate::display::DisplayFeatureCtl::get_instance().set_doze_brightness(level);
            0
        }
        30 => {
            // UltraLowPowerAOD on: ensure the doze panel gate is lit.
            if v0 != 0 {
                crate::display::DisplayFeatureCtl::get_instance().set_doze_brightness(1);
            }
            0
        }
        // MaxBrightness (8), AodArea (184 in the accepted list below),
        // LongruiAOD (217), FakeAOD (213): accepted no-ops here.
        8 | 213 | 217 => 0,
        // Accepted no-ops (SF/framework call these; no Xiaomi equivalent).
        4 | 35 | 65 | 66 | 184 | 185 | 194 | 201 | 215 => 0,
        _ => -1,
    }
}

/// `getDisplayPanelInfo(id)` -> (ret, first string). The reference
/// reads panel-identification sysfs nodes that do not exist here.
/// Must be a non-empty string: an empty vec crashes the Java
/// proxy's readStringVector (SIGSEGV in system_server), and a
/// zero-length element apparently can too — return the panel name.
pub fn info(_id: i32) -> (i32, String) {
    (0, "vermeer".to_string())
}

// ---------------------------------------------------------------------------
// Shim entry points
// ---------------------------------------------------------------------------

#[no_mangle]
pub extern "C" fn mfp_rust_display_panel_get(
    id: i32,
    out_vals: *mut u32,
    out_count: *mut u32,
) -> i32 {
    let (ret, vals) = get(id);
    let n = vals.len().min(16);
    if !out_vals.is_null() && n > 0 {
        unsafe {
            std::ptr::copy_nonoverlapping(vals.as_ptr(), out_vals, n);
        }
    }
    if !out_count.is_null() {
        unsafe {
            *out_count = n as u32;
        }
    }
    ret
}

#[no_mangle]
pub extern "C" fn mfp_rust_display_panel_set(
    id: i32,
    vals: *const u32,
    count: u32,
) -> i32 {
    let slice = if vals.is_null() || count == 0 {
        &[][..]
    } else {
        unsafe { std::slice::from_raw_parts(vals, count as usize) }
    };
    set(id, slice)
}

#[no_mangle]
pub extern "C" fn mfp_rust_display_panel_info(
    id: i32,
    out_buf: *mut u8,
    cap: u32,
) -> i32 {
    let (ret, s) = info(id);
    if !out_buf.is_null() && cap > 0 {
        let bytes = s.as_bytes();
        let n = bytes.len().min((cap - 1) as usize);
        unsafe {
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), out_buf, n);
            *out_buf.add(n) = 0;
        }
    }
    ret
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gating_values() {
        assert_eq!(get(179), (0, vec![1]));
        // 272 = bit8 (FOD color) | bit4 (LocalHBM), no bit2 (HW dimlayer).
        assert_eq!(get(211), (0, vec![272]));
        assert_eq!(get(212), (0, vec![0]));
        assert_eq!(get(8), (0, vec![1]));
        assert_eq!(get(30), (0, vec![1]));
        assert_eq!(get(9999), (-1, vec![0]));
        assert_eq!(get(260), (-1, vec![0]));
    }

    #[test]
    fn tracked_state() {
        assert_eq!(set(13, &[180]), 0);
        assert_eq!(get(13), (0, vec![180]));
        assert_eq!(set(22, &[1]), 0);
        assert_eq!(get(22), (0, vec![1]));
        assert_eq!(get(217), (0, vec![0]));
        assert_eq!(set(9999, &[1]), -1);
        assert_eq!(set(28, &[1]), 0);
        // HBM from SF/framework: accepted and tracked, but must not
        // reach the panel (no SET_LOCAL_HBM forwarding).
        assert_eq!(set(12, &[3]), 0);
        assert_eq!(get(12), (0, vec![3]));
        // AOD level tracked (node write fails harmlessly on host).
        assert_eq!(set(7, &[1]), 0);
        assert_eq!(get(7), (0, vec![1]));
        assert_eq!(get(214), (0, vec![1]));
    }

    #[test]
    fn info_nonempty_string() {
        assert_eq!(info(251), (0, "vermeer".to_string()));
    }
}
