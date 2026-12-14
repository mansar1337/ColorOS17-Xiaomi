# touch480 — Goodix touch 480 Hz report rate on vermeer

Forces the Goodix touch controller into its high report-rate tier
(~420–470 Hz measured evdev report rate vs ~238 Hz stock/DSU
baseline) on Xiaomi vermeer under the ColorOS DSU.

## How it works (reverse-engineered)

Stock path (Xiaomi TouchFeature HAL, `vendor.xiaomi.hw.touchfeature@1.0`):

- `TouchFeatureImpl::setModeValue(id, mode, value)` →
  `write_touch_device()` → `xiaomi_touch_ioctl()` builds a
  520-byte `common_data { u8 id, u8 cmd, u16 mode, u16 count,
  i32 values[128] }`, first offers it to the in-process THP daemon
  (`send_to_thp` → `thp_daemon_cmd_process` in `libtouchreport.so`);
  if the daemon returns *result != 0*, it falls back to
  `ioctl(/dev/xiaomi-touch, 0xC2085400, &data)` after a one-time
  registration ioctl `0x40005403` with the touch id.
- Modes (from `/dev/xiaomi-touch`): 0 = Game Mode, 9 = Report Rate,
  10 = FOD enable, 14 = DoubleTap, …
- THP daemon handles mode 0 (game): stores state and applies the
  configured `report_rate.rate_game` (480 in
  `/odm/firmware/vermeer_thp_config.ini`; code default 240) to the
  driver via internal mode 1011. Mode 9 itself is only recorded by
  the daemon (modes 2001–3000 history path); the effective driver
  write is the HAL fallback ioctl `mode 9 = value`.
- Sysfs knobs alone (`switch_report_rate=480HZ`,
  `scan_freq_index=5` — max of 0–5) accepted by the driver do NOT
  raise the evdev report rate above ~240 Hz; the THP game-mode
  apply is required. The stock HAL applies `rate_normal=240` at
  init and would override a one-shot apply made at boot, hence the
  45 s settle delay + 5 s periodic re-apply in this daemon.

This daemon replicates that path in-process: sysfs maxima, then
`touch_report_init()` (spawns the libtouchreport THP daemon
thread), then `thp_daemon_cmd_process` with mode 0 = 1 and
mode 9 = 480, re-applied every 5 s. It must stay alive — killing
it drops the report rate back to ~240 Hz (verified).

> Note: binary must be launched from `/data/local/tmp` (or another
> linker-permitted path). The default linker namespace refuses
> `dlopen("/odm/lib64/hw/vendor.xiaomi.hw.touchfeature@1.0-impl.so")`
> for executables under `/data/adb/modules/...` (verified on
> device). The KSU module service script copies the binary to
> `/data/local/tmp` before exec for exactly this reason.

## Build

```sh
export ANDROID_NDK_HOME=/opt/android-ndk
cargo build --target aarch64-linux-android --release
# binary: target/aarch64-linux-android/release/touch480d
```

`.cargo/config.toml` points the linker at the NDK r26b unpacked in
the firmware tree (same setup as the other HALs in this repo).

## Install

- DSU tree: binary → `odm/bin/hw/touch480d`,
  rc → `odm/etc/init/vendor.touch480-service.rc`
  (already placed there; seclabel reuses `vendor_mfp-daemon` like
  the neighbouring HAL ports — under enforcing SELinux an exec
  file-context for the binary may additionally be required).
- KSU module: `ksu-module/` (service.sh copies the binary to
  `/data/local/tmp` and launches it, logging to
  `/data/local/tmp/touch480d.log`).

## Verified on device

- evdev (`/dev/input/event7`, goodix_ts) SYN_REPORT intervals:
  baseline stock HyperOS and DSU both ~237–238 Hz.
- With touch480d alive: ~420–470 Hz (regression over continuous
  segments; windows ramp 420 → 473 Hz after apply).
- After killing touch480d: back to ~238 Hz.
- Persists across reboot via KSU module (daemon re-applies after
  the 45 s settle delay; measured ~456 Hz regression 75 s+ after
  boot).
