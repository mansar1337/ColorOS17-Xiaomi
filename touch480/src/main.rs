// touch480d — force the Goodix touch report rate to the 480 Hz tier
// on Xiaomi vermeer (Redmi K70) under the ColorOS DSU.
//
// Reverse-engineered path (see README.md):
//  1. sysfs maxima: switch_report_rate=480HZ + scan_freq_index=5
//     (driver accepts both; alone they only raise sensor scan rate,
//     evdev report stays ~240 Hz).
//  2. In-process THP: dlopen the stock TouchFeature impl,
//     touch_report_init() spawns the libtouchreport THP daemon
//     thread (loads /odm/firmware/vermeer_thp_config.ini:
//     rate_game=480), then thp_daemon_cmd_process() with
//     mode 0 (Touch_Game_Mode) = 1 and mode 9 (Touch_Report_Rate)
//     = 480. The daemon applies rate_game to the driver
//     (internal mode 1011) and must stay alive for the rate to
//     stick — measured ~470 Hz evdev report while this process
//     lives, ~238 Hz after it exits.

use std::ffi::CString;
use std::fs;
use std::os::raw::{c_char, c_int, c_void};
use std::path::Path;
use std::thread;
use std::time::Duration;

#[repr(C)]
struct CommonData {
    touch_id: u8,
    cmd: u8,
    mode: u16,
    count: u16,
    reserved: u16,
    values: [i32; 128],
}

extern "C" {
    fn dlopen(filename: *const c_char, flag: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
}

type InitFn = unsafe extern "C" fn();
type CmdFn = unsafe extern "C" fn(*mut CommonData, *mut i32) -> i32;

const SYSFS_RATE: &str = "/sys/devices/platform/goodix_ts.0/switch_report_rate";
const SYSFS_SCAN: &str = "/sys/devices/platform/goodix_ts.0/scan_freq_index";
const IMPL_LIB: &str = "/odm/lib64/hw/vendor.xiaomi.hw.touchfeature@1.0-impl.so";
const THP_LIB: &str = "/odm/lib64/libtouchreport.so";

fn set_sysfs_max() {
    for _ in 0..30 {
        if Path::new(SYSFS_RATE).exists() {
            break;
        }
        thread::sleep(Duration::from_secs(2));
    }
    let _ = fs::write(SYSFS_RATE, "480HZ\n");
    let _ = fs::write(SYSFS_SCAN, "5\n");
    eprintln!("touch480d: sysfs report rate set to 480HZ, scan_freq_index=5");
}

fn main() {
    set_sysfs_max();
    // Let the stock TouchFeature HAL finish its own THP init first;
    // applying game mode during its startup race loses (verified on
    // device: apply at boot sticks at 240 Hz, apply ~1 min after
    // boot holds ~420-470 Hz).
    thread::sleep(Duration::from_secs(45));
    unsafe {
        let impl_lib = CString::new(IMPL_LIB).unwrap();
        let h_impl = dlopen(impl_lib.as_ptr(), 2 /* RTLD_NOW */);
        if h_impl.is_null() {
            eprintln!("touch480d: dlopen impl failed");
        } else {
            let init_sym = CString::new("_Z17touch_report_initv").unwrap();
            let init_ptr = dlsym(h_impl, init_sym.as_ptr());
            if init_ptr.is_null() {
                eprintln!("touch480d: touch_report_init not found");
            } else {
                let init_fn: InitFn = std::mem::transmute(init_ptr);
                init_fn();
                eprintln!("touch480d: THP daemon init done");
                thread::sleep(Duration::from_secs(2));
                let thp_lib = CString::new(THP_LIB).unwrap();
                let h_thp = dlopen(thp_lib.as_ptr(), 2);
                if h_thp.is_null() {
                    eprintln!("touch480d: dlopen libtouchreport failed");
                } else {
                    let proc_sym = CString::new("thp_daemon_cmd_process").unwrap();
                    let proc_ptr = dlsym(h_thp, proc_sym.as_ptr());
                    if proc_ptr.is_null() {
                        eprintln!("touch480d: thp_daemon_cmd_process not found");
                    } else {
                        let proc: CmdFn = std::mem::transmute(proc_ptr);
                        // Re-apply periodically: the stock HAL's own THP
                        // daemon reapplies its normal rate (240) on its
                        // own schedule, which would otherwise win over a
                        // one-shot apply made at boot time.
                        loop {
                            for (mode, value) in [(0u16, 1i32), (9u16, 480i32)] {
                                let mut cd = CommonData {
                                    touch_id: 0,
                                    cmd: 0,
                                    mode,
                                    count: 1,
                                    reserved: 0,
                                    values: [0; 128],
                                };
                                cd.values[0] = value;
                                let mut result: i32 = -999;
                                let rc = proc(&mut cd, &mut result);
                                eprintln!(
                                    "touch480d: cmd_process mode={} val={} rc={} result={}",
                                    mode, value, rc, result
                                );
                            }
                            thread::sleep(Duration::from_secs(5));
                        }
                    }
                }
            }
        }
    }
    eprintln!("touch480d: holding THP daemon alive");
    loop {
        thread::sleep(Duration::from_secs(3600));
    }
}
