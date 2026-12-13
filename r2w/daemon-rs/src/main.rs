//! r2w-bridged (Rust): feeder daemon for the R2W multi-HAL sub-HAL
//! (`sensors.r2wbridge.so`, see `../hal/`).
//!
//! Reads the Xiaomi/QTI hub sensors through the NDK sensor API and
//! forwards translated events to the sub-HAL over an abstract unix
//! socket, only while the framework has the matching virtual sensor
//! active:
//!
//!   xiaomi.sensor.pickup (33171036)          -> pick_up_motion (type 22):
//                                               0.0 lifted, 1.0 put down
//!   motion_detect (30) / stationary_detect (29)
//                                            -> amd_oplus (33171026):
//                                               2.0 moving, 1.0 stationary
//!
//! The pickup translation mirrors the semantics measured on this
//! sensor: the hub reports 1.0 for a lift and 2.0 for put-down.
//! Its initial report shortly after enable is dropped (300 ms
//! settle window) so locking the phone while holding it does not
//! immediately re-wake it, and repeated put-downs are deduplicated
//! (repeated lifts are kept — the hub may report a lift twice).
//!
//! Reference work for this design:
//! https://github.com/nischay12089/oplus-sensor-bridge

use std::ffi::{c_char, c_int, c_void, CString};
use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const TYPE_TILT_DETECTOR: i32 = 22;
const TYPE_STATIONARY_DETECT: i32 = 29;
const TYPE_MOTION_DETECT: i32 = 30;
const TYPE_XIAOMI_PICKUP: i32 = 33171036;

const SOCKET_NAME: &[u8] = b"r2w_sensor_bridge";
const LOOPER_IDENT: c_int = 1;
const ALOOPER_POLL_CALLBACK: c_int = -2;

// Virtual sensors (must match common/r2w_proto.h).
const VS_PICKUP: i32 = 1;
const VS_AMD: i32 = 2;
const VS_COUNT: usize = 3;

const MSG_ENABLE: i32 = 1;
const MSG_EVENT: i32 = 2;

/// Wire message; layout must match `r2w/common/r2w_proto.h` (24 bytes).
#[repr(C)]
#[derive(Clone, Copy)]
struct Msg {
    typ: i32,
    sensor: i32,
    enabled: i32,
    value: f32,
    timestamp_ns: i64,
}

// ---------------------------------------------------------------------------
// Logging (logcat tag "r2w-bridged"; mirrored to stderr on a tty)
// ---------------------------------------------------------------------------

static LOG_TO_STDERR: AtomicBool = AtomicBool::new(false);

extern "C" {
    fn __android_log_print(prio: c_int, tag: *const c_char, fmt: *const c_char, ...) -> c_int;
    fn isatty(fd: c_int) -> c_int;
}

fn log_line(prio: c_int, msg: &str) {
    if let Ok(cmsg) = CString::new(msg) {
        unsafe {
            __android_log_print(
                prio,
                b"r2w-bridged\0".as_ptr() as *const c_char,
                b"%s\0".as_ptr() as *const c_char,
                cmsg.as_ptr(),
            );
        }
    }
    if LOG_TO_STDERR.load(Ordering::Relaxed) {
        let _ = writeln!(std::io::stderr(), "{msg}");
    }
}

macro_rules! logd { ($($a:tt)*) => { log_line(3, &format!($($a)*)) } }
macro_rules! logi { ($($a:tt)*) => { log_line(4, &format!($($a)*)) } }
macro_rules! loge { ($($a:tt)*) => { log_line(6, &format!($($a)*)) } }
macro_rules! logw { ($($a:tt)*) => { log_line(5, &format!($($a)*)) } }

// ---------------------------------------------------------------------------
// NDK sensor API via libsensorndkbridge (vendor). Deliberately no
// libandroid: integrated launches run from /vendor/bin/hw, whose
// linker namespace cannot resolve libandroid.so (daemon died at
// exec). The bridge library exports its own ALooper
// implementation, so the looper stays — only the library changes.
// ---------------------------------------------------------------------------

#[allow(non_camel_case_types)]
struct ASensorManager {
    _private: [u8; 0],
}
#[allow(non_camel_case_types)]
struct ASensor {
    _private: [u8; 0],
}
#[allow(non_camel_case_types)]
struct ASensorEventQueue {
    _private: [u8; 0],
}
#[allow(non_camel_case_types)]
struct ALooper {
    _private: [u8; 0],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct ASensorEvent {
    version: i32,
    _sensor: i32,
    sensor_type: i32,
    _reserved0: i32,
    timestamp: i64,
    data: [f32; 16],
}

type ASensorList = *const *const ASensor;

extern "C" {
    fn ALooper_prepare(allow_non_callbacks: c_int) -> *mut ALooper;
    fn ALooper_pollOnce(
        timeout_millis: c_int,
        out_fd: *mut c_int,
        out_events: *mut c_int,
        out_data: *mut *mut c_void,
    ) -> c_int;
    fn ASensorManager_getInstanceForPackage(package_name: *const c_char) -> *mut ASensorManager;
    fn ASensorManager_getSensorList(manager: *mut ASensorManager, list: *mut ASensorList) -> c_int;
    fn ASensorManager_getDefaultSensorEx(
        manager: *mut ASensorManager,
        type_: i32,
        wake_up: bool,
    ) -> *const ASensor;
    fn ASensorManager_createEventQueue(
        manager: *mut ASensorManager,
        looper: *mut ALooper,
        ident: c_int,
        callback: *mut c_void,
        data: *mut c_void,
    ) -> *mut ASensorEventQueue;
    fn ASensorEventQueue_enableSensor(queue: *mut ASensorEventQueue, sensor: *const ASensor) -> c_int;
    fn ASensorEventQueue_disableSensor(queue: *mut ASensorEventQueue, sensor: *const ASensor) -> c_int;
    fn ASensorEventQueue_getEvents(
        queue: *mut ASensorEventQueue,
        events: *mut ASensorEvent,
        count: usize,
    ) -> isize;
    fn ASensor_getType(sensor: *const ASensor) -> i32;
    fn ASensor_getName(sensor: *const ASensor) -> *const c_char;
}

// ---------------------------------------------------------------------------
// Minimal libc socket client for the abstract unix socket
// ---------------------------------------------------------------------------

#[repr(C)]
struct SockaddrUn {
    family: u16,
    path: [u8; 108],
}

extern "C" {
    fn socket(domain: c_int, ty: c_int, protocol: c_int) -> c_int;
    fn connect(fd: c_int, addr: *const SockaddrUn, len: u32) -> c_int;
    fn send(fd: c_int, buf: *const c_void, len: usize, flags: c_int) -> isize;
    fn recv(fd: c_int, buf: *mut c_void, len: usize, flags: c_int) -> isize;
    fn close(fd: c_int) -> c_int;
}

const AF_UNIX: c_int = 1;
const SOCK_SEQPACKET: c_int = 5;
const SOCK_CLOEXEC: c_int = 0o2000000;
const MSG_NOSIGNAL: c_int = 0x4000;

fn abstract_addr() -> (SockaddrUn, u32) {
    let mut addr = SockaddrUn { family: AF_UNIX as u16, path: [0; 108] };
    addr.path[0] = 0;
    addr.path[1..1 + SOCKET_NAME.len()].copy_from_slice(SOCKET_NAME);
    let len = (2 + 1 + SOCKET_NAME.len()) as u32; // family + leading NUL + name
    (addr, len)
}

fn connect_hal() -> Option<c_int> {
    let fd = unsafe { socket(AF_UNIX, SOCK_SEQPACKET | SOCK_CLOEXEC, 0) };
    if fd < 0 {
        return None;
    }
    let (addr, len) = abstract_addr();
    if unsafe { connect(fd, &addr, len) } != 0 {
        unsafe { close(fd) };
        return None;
    }
    Some(fd)
}

// ---------------------------------------------------------------------------
// Sensor helpers
// ---------------------------------------------------------------------------

fn is_wake_up_name(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    n.contains("wakeup") && !n.contains("non-wakeup") && !n.contains("non_wakeup")
}

fn find_wake_up_sensor(manager: *mut ASensorManager, type_: i32) -> *const ASensor {
    unsafe {
        let mut list: ASensorList = std::ptr::null();
        let count = ASensorManager_getSensorList(manager, &mut list);
        if count <= 0 || list.is_null() {
            return std::ptr::null();
        }
        for i in 0..count {
            let s = *list.add(i as usize);
            if ASensor_getType(s) != type_ {
                continue;
            }
            let name_ptr = ASensor_getName(s);
            let name = if name_ptr.is_null() {
                String::new()
            } else {
                std::ffi::CStr::from_ptr(name_ptr).to_string_lossy().into_owned()
            };
            if is_wake_up_name(&name) {
                return s;
            }
        }
        std::ptr::null()
    }
}

fn hold_wakelock() {
    // Keeps the AP awake long enough for an acked wake-up event to reach
    // the queue (getEvents acks the sensorservice wakelock).
    if let Ok(mut f) = std::fs::OpenOptions::new().write(true).open("/sys/power/wake_lock") {
        let _ = f.write_all(b"r2w_bridge 1000000000");
    }
}

/// Xiaomi pickup: 1.0 picked up, 2.0 put down. OnePlus convention:
/// 0.0 lifted, 1.0 put down. Returns the translated value to forward.
fn translate_pickup(xiaomi_value: f32, ms_since_enable: u64, last_sent: f32) -> Option<f32> {
    if ms_since_enable < 300 {
        return None; // hub state report right after-enable: held, not a lift
    }
    let out = if xiaomi_value == 1.0 {
        0.0
    } else if xiaomi_value == 2.0 {
        1.0
    } else {
        return None;
    };
    // Repeated lifts are kept (the hub can send 1.0 twice with no 2.0 in
    // between, each possibly a real pickup); repeated put-downs are not.
    if out == 1.0 && last_sent == 1.0 {
        return None;
    }
    Some(out)
}

// ---------------------------------------------------------------------------
// Feeder
// ---------------------------------------------------------------------------

struct State {
    wanted: [bool; VS_COUNT],
    pickup_enabled_at: Option<Instant>,
    last_pickup_sent: f32,
    fd: c_int,
}

// NDK sensor/looper handles are thread-safe by design; the feeder state
// itself is behind a mutex.
unsafe impl Send for Feeder {}
unsafe impl Sync for Feeder {}

struct Feeder {
    manager: *mut ASensorManager,
    looper: *mut ALooper,
    queue: Mutex<*mut ASensorEventQueue>,
    pickup: *const ASensor,
    motion: *const ASensor,
    stationary: *const ASensor,
    state: Arc<Mutex<State>>,
}

impl Feeder {
    fn init() -> Option<Feeder> {
        unsafe {
            let pkg = CString::new("r2w.sensorbridge").ok()?;
            let manager = ASensorManager_getInstanceForPackage(pkg.as_ptr());
            if manager.is_null() {
                return None;
            }
            let looper = ALooper_prepare(2 /* ALOOPER_PREPARE_ALLOW_NON_CALLBACKS */);
            if looper.is_null() {
                return None;
            }
            // No callback: pollOnce returns LOOPER_IDENT when data is ready
            // (or ALOOPER_POLL_CALLBACK if a callback were registered);
            // events are then drained with getEvents.
            let queue = ASensorManager_createEventQueue(
                manager,
                looper,
                LOOPER_IDENT,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            );
            if queue.is_null() {
                return None;
            }
            let pickup = find_wake_up_sensor(manager, TYPE_XIAOMI_PICKUP);
            let motion = find_wake_up_sensor(manager, TYPE_MOTION_DETECT);
            let stationary = find_wake_up_sensor(manager, TYPE_STATIONARY_DETECT);
            if pickup.is_null() {
                return None;
            }
            Some(Feeder {
                manager,
                looper,
                queue: Mutex::new(queue),
                pickup,
                motion,
                stationary,
                state: Arc::new(Mutex::new(State {
                    wanted: [false; VS_COUNT],
                    pickup_enabled_at: None,
                    last_pickup_sent: -1.0,
                    fd: -1,
                })),
            })
        }
    }

    fn queue(&self) -> *mut ASensorEventQueue {
        *self.queue.lock().unwrap()
    }

    /// Recreate the sensor event queue. Needed after sensorservice
    /// restarts (it lives in system_server; a zygote restart kills
    /// our queue's binder connection and enableSensor/getEvents on
    /// the stale queue fail forever — observed on device: lift
    /// wake died after a zygote restart until the daemon restarted).
    /// The old queue is intentionally leaked, not destroyed: the
    /// drain thread may be inside getEvents on it, and this path is
    /// rare (one queue per sensorservice restart).
    fn recreate_queue(&self) -> bool {
        let wanted = self.state.lock().unwrap().wanted;
        unsafe {
            let new_q = ASensorManager_createEventQueue(
                self.manager,
                self.looper,
                LOOPER_IDENT,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            );
            if new_q.is_null() {
                // The ASensorManager singleton's binder to the (restarted)
                // sensorservice is dead for this process's lifetime;
                // createEventQueue DEAD_OBJECTs forever. Exit instead:
                // the module supervisor loop / init respawns a fresh
                // daemon with a live manager.
                loge!("sensor queue recreate failed (DEAD_OBJECT); exiting for respawn");
                std::process::exit(1);
            }
            *self.queue.lock().unwrap() = new_q;
            if wanted[VS_PICKUP as usize] {
                ASensorEventQueue_enableSensor(new_q, self.pickup);
            }
            if wanted[VS_AMD as usize] && !self.motion.is_null() && !self.stationary.is_null() {
                ASensorEventQueue_enableSensor(new_q, self.motion);
            }
            logi!("sensor queue recreated (sensorservice restarted?)");
            true
        }
    }

    /// Apply one wanted[] edge to the sensor queue (no state lock held).
    fn apply_wanted(&self, sensor: i32, on: bool) {
        unsafe {
            match sensor {
                VS_PICKUP => {
                    let q = self.queue();
                    if on {
                        st_reset_pickup_guard(self);
                        // Recreate unconditionally on enable: a queue
                        // left over from a previous sensorservice
                        // incarnation (zygote restart) accepts
                        // enableSensor locally (rc=0) but never delivers
                        // events, so rc checks alone cannot detect it.
                        // Enable edges are rare (once per doze entry).
                        self.recreate_queue();
                    } else {
                        ASensorEventQueue_disableSensor(q, self.pickup);
                    }
                }
                VS_AMD => {
                    if !self.motion.is_null() && !self.stationary.is_null() {
                        let q = self.queue();
                        ASensorEventQueue_disableSensor(q, self.motion);
                        ASensorEventQueue_disableSensor(q, self.stationary);
                        if on {
                            // Motion/stationary are one-shot: arm motion first.
                            // Fresh queue (see VS_PICKUP): recreate enables
                            // motion on it via the wanted[] snapshot.
                            self.recreate_queue();
                        }
                    }
                }
                _ => {}
            }
        }
        fn st_reset_pickup_guard(f: &Feeder) {
            let mut st = f.state.lock().unwrap();
            st.pickup_enabled_at = Some(Instant::now());
            st.last_pickup_sent = -1.0;
        }
    }

    fn set_wanted(&self, sensor: i32, on: bool) {
        if sensor <= 0 || sensor as usize >= VS_COUNT {
            return;
        }
        {
            let mut st = self.state.lock().unwrap();
            if st.wanted[sensor as usize] == on {
                return;
            }
            st.wanted[sensor as usize] = on;
        }
        self.apply_wanted(sensor, on);
    }

    fn send_event(&self, sensor: i32, value: f32, ts: i64) {
        let st = self.state.lock().unwrap();
        if st.fd < 0 {
            return;
        }
        let m = Msg { typ: MSG_EVENT, sensor, enabled: 0, value, timestamp_ns: ts };
        let buf = unsafe { std::slice::from_raw_parts(&m as *const Msg as *const u8, std::mem::size_of::<Msg>()) };
        let _ = unsafe { send(st.fd, buf.as_ptr() as *const c_void, buf.len(), MSG_NOSIGNAL) };
    }

    fn socket_loop(&self) {
        loop {
            let Some(fd) = connect_hal() else {
                std::thread::sleep(Duration::from_secs(1));
                continue;
            };
            logi!("connected to sub-HAL socket");
            {
                let mut st = self.state.lock().unwrap();
                st.fd = fd;
                // Resync enables after (re)connect; the HAL also resyncs
                // from its side when the daemon connects.
                for s in 1..VS_COUNT {
                    if st.wanted[s] {
                        drop(st);
                        self.set_wanted_force(s as i32, true);
                        st = self.state.lock().unwrap();
                    }
                }
            }
            let mut buf = [0u8; std::mem::size_of::<Msg>()];
            loop {
                let n = unsafe { recv(fd, buf.as_mut_ptr() as *mut c_void, buf.len(), 0) };
                if n <= 0 {
                    break;
                }
                if n as usize != buf.len() {
                    continue;
                }
                let m = unsafe { std::ptr::read(buf.as_ptr() as *const Msg) };
                if m.typ == MSG_ENABLE && m.sensor > 0 && (m.sensor as usize) < VS_COUNT {
                    logi!("HAL enable sensor={} on={}", m.sensor, m.enabled != 0);
                    self.set_wanted(m.sensor, m.enabled != 0);
                }
            }
            {
                let mut st = self.state.lock().unwrap();
                st.fd = -1;
                for s in 1..VS_COUNT {
                    st.wanted[s] = false;
                }
            }
            unsafe { close(fd) };
        }
    }

    fn set_wanted_force(&self, sensor: i32, on: bool) {
        // Re-assert enable on the sensor queue after a HAL reconnect
        // without going through the wanted[] edge detection.
        unsafe {
            match sensor {
                VS_PICKUP => {
                    let rc = ASensorEventQueue_enableSensor(self.queue(), self.pickup);
                    if rc != 0 {
                        logw!("enableSensor(pickup) on resync rc={rc}; recreating queue");
                        self.recreate_queue();
                    }
                }
                VS_AMD => {
                    if !self.motion.is_null() && !self.stationary.is_null() {
                        let rc = ASensorEventQueue_enableSensor(self.queue(), self.motion);
                        if rc != 0 {
                            logw!("enableSensor(motion) on resync rc={rc}; recreating queue");
                            self.recreate_queue();
                        }
                    }
                }
                _ => {}
            }
        }
        let _ = on;
    }

    fn drain_sensors(&self) {
        hold_wakelock();
        let mut events = [ASensorEvent {
            version: 0,
            _sensor: 0,
            sensor_type: 0,
            _reserved0: 0,
            timestamp: 0,
            data: [0.0; 16],
        }; 8];
        loop {
            let n = unsafe {
                ASensorEventQueue_getEvents(self.queue(), events.as_mut_ptr(), events.len())
            };
            if n <= 0 {
                break;
            }
            for ev in events.iter().take(n as usize) {
                self.handle_event(ev);
            }
        }
    }

    fn handle_event(&self, ev: &ASensorEvent) {
        logd!("sensor event type={} value={}", ev.sensor_type, ev.data[0]);
        match ev.sensor_type {
            TYPE_XIAOMI_PICKUP => {
                let out = {
                    let mut st = self.state.lock().unwrap();
                    if !st.wanted[VS_PICKUP as usize] {
                        return;
                    }
                    let ms = st
                        .pickup_enabled_at
                        .map(|t| t.elapsed().as_millis() as u64)
                        .unwrap_or(0);
                    match translate_pickup(ev.data[0], ms, st.last_pickup_sent) {
                        Some(v) => {
                            st.last_pickup_sent = v;
                            v
                        }
                        None => return,
                    }
                };
                self.send_event(VS_PICKUP, out, ev.timestamp);
            }
            TYPE_MOTION_DETECT => {
                {
                    let st = self.state.lock().unwrap();
                    if !st.wanted[VS_AMD as usize] {
                        return;
                    }
                }
                self.send_event(VS_AMD, 2.0, ev.timestamp);
                unsafe {
                    let q = self.queue();
                    ASensorEventQueue_disableSensor(q, self.motion);
                    ASensorEventQueue_enableSensor(q, self.stationary);
                }
            }
            TYPE_STATIONARY_DETECT => {
                {
                    let st = self.state.lock().unwrap();
                    if !st.wanted[VS_AMD as usize] {
                        return;
                    }
                }
                self.send_event(VS_AMD, 1.0, ev.timestamp);
                unsafe {
                    let q = self.queue();
                    ASensorEventQueue_disableSensor(q, self.stationary);
                    ASensorEventQueue_enableSensor(q, self.motion);
                }
            }
            _ => {}
        }
    }

    fn run(&self) {
        let feeder = unsafe { std::mem::transmute::<&Feeder, &'static Feeder>(self) };
        std::thread::spawn(move || feeder.socket_loop());
        logi!("listening for pickup/motion events");
        let mut tick = 0u32;
        loop {
            // Drain unconditionally after every poll cycle: with the NDK
            // queue the poll may report timeout/other conditions while
            // events are already buffered, and gating the drain on a
            // specific ident can starve the queue indefinitely.
            let _ident = unsafe {
                ALooper_pollOnce(500, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut())
            };
            self.drain_sensors();
            // Sensorservice lives in system_server: a zygote restart
            // silently kills our queue's binder connection (enable
            // edges then fail). Re-check pickup enable ~every 5 s and
            // recreate the queue when it went stale.
            tick += 1;
            if tick % 10 == 0 {
                let wanted = self.state.lock().unwrap().wanted;
                if wanted[VS_PICKUP as usize] {
                    let rc = unsafe { ASensorEventQueue_enableSensor(self.queue(), self.pickup) };
                    if rc != 0 {
                        logw!("periodic enableSensor(pickup) rc={rc}; recreating queue");
                        self.recreate_queue();
                    }
                }
            }
        }
    }
}

fn main() {
    LOG_TO_STDERR.store(unsafe { isatty(2) } == 1, Ordering::Relaxed);
    let Some(feeder) = Feeder::init() else {
        loge!("init failed (sensor manager/queue/pickup sensor unavailable)");
        std::process::exit(1);
    };
    feeder.run();
}
