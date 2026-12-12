# mfp-daemon-rs-vndk33

> ## ⚠️ BRANCH `r2w`: BASED ON — [github.com/nischay12089/oplus-sensor-bridge](https://github.com/nischay12089/oplus-sensor-bridge)
>
> **Raise-to-wake on this branch is entirely based on the
> [nischay12089/oplus-sensor-bridge](https://github.com/nischay12089/oplus-sensor-bridge) project**
> (the `sensors.oplusbridge.so` sub-HAL + the `oplus-sensor-bridged` daemon).
> This branch only adds the vermeer build and packaging; see the
> link above for the base sources and details: [`r2w/README.md`](r2w/README.md).


A from-scratch Rust reimplementation of Xiaomi's `mfp-daemon`
(`vendor/bin/hw/mfp-daemon`, Redmi K70 / vermeer, HyperOS, VNDK 33) —
the HIDL fingerprint (under-display, FOD) daemon that talks to the
Goodix HAL (`fingerprint.goodix_fod.so`).

The on-device binary keeps the original name and service identity
(`mfp-daemon`, same path, user, SELinux label and init-rc as the stock
daemon), so it is a drop-in replacement.

## What it implements

All five HIDL services of the original daemon:

- `android.hardware.biometrics.fingerprint@2.1::IBiometricsFingerprint` —
  setNotify/preEnroll/enroll/postEnroll/getAuthenticatorId/cancel/
  enumerate/remove/setActiveGroup/authenticate, plus the client
  callbacks (onEnrolled/onAcquired/onAuthenticated/onError/onRemoved/
  onEnumerate).
- `vendor.xiaomi.hardware.fingerprintextension@1.0::IXiaomiFingerprint` —
  `extCmd` forwarding and FodEngineCore condition updates
  (gxzwAnim, colorfade, powerMode, fpState, lockout, light sensor).
- `vendor.xiaomi.hardware.fx.tunnel@1.0::IMiFxTunnel` — dummy tunnel
  service (setNotify/invokeCommand stubs, as in the original).
- `IFingerprintSensorTest` and `IFingerprintNavigation` — dummy stubs.

On top of that, the full FOD stack reimplemented from the original
binary: `FingerprintEngine` (anti-mistouch, cloud commands),
`FodEngineCore` state machine (LocalHBM modes, touch-enable logic,
pre-power-mode), display/touch/sensor monitors, TouchFeature client,
MiSight events and the file logger.

## Architecture

All logic lives in Rust; a thin C++ shim
([`shim/hidl_shim.cpp`](shim/hidl_shim.cpp)) provides only the
binder/HIDL transport (raw `/dev/hwbinder` protocol, hwservicemanager
registration, transaction dispatch into Rust, outbound clients for
TouchFeature/SensorService/MiSight/framework callbacks). No generated
BnHw/BpHw classes are used — only Parcel helpers from
libbinder/libhidlbase and the kernel binder protocol.

- **[ANALYSIS.md](ANALYSIS.md)** — the full reverse-engineering report
  of the original binary (HAL loading, `fingerprint_device` /
  `fingerprint_msg` layouts, all HIDL interfaces, FodEngine, quirks),
  with concrete addresses/offsets as evidence. The report body is in
  Russian; see the English abstract at its top.
- **[src/](src/)** — daemon logic in Rust.
- **[shim/hidl_shim.cpp](shim/hidl_shim.cpp)** — C++ binder/HIDL shim.

## Building

Host tests (x86_64 Linux):

```sh
cargo test            # 19 unit tests
```

Cross-compilation for Android (a full NDK is required — by default the
repo expects an unpacked NDK r26b in the sibling directory
`../ndk-dl/android-ndk-r26b` relative to the repository root; paths
are configured in [`.cargo/config.toml`](.cargo/config.toml), adjust
them if your NDK lives elsewhere):

```sh
cargo build --target aarch64-linux-android --release
# -> target/aarch64-linux-android/release/mfp-daemon
#    PIE, ARM aarch64, Android API 33, stripped, ~530 KB
```

`build.rs` compiles the shim with the host cross-compiler
(`aarch64-linux-gnu-g++`, overridable via `CXX`) and links against the
firmware's VNDK libraries (`system/system/lib64`, `vendor/lib64`,
`odm/lib64`).

## Deployment

The vendor partition is EROFS (not remountable), so the binary is
installed as a KernelSU module ([`ksu-module/`](ksu-module/)):
`post-fs-data.sh` bind-mounts it over `/vendor/bin/hw/mfp-daemon`
(plus `remount,suid` — otherwise init denies the domain transition on
a nosuid source). The service then starts through the original init
path: same user/group, same SELinux label
(`u:r:vendor_mfp-daemon:s0`), same rc — access policy untouched.

Install on the device (the binary in `ksu-module/` is a build
artifact and is not tracked in git):

```sh
cp target/aarch64-linux-android/release/mfp-daemon ksu-module/mfp-daemon
adb shell mkdir -p /data/adb/modules/mfp_daemon_rs_vndk33
adb push ksu-module/module.prop ksu-module/post-fs-data.sh ksu-module/mfp-daemon /data/adb/modules/mfp_daemon_rs_vndk33/
adb shell chmod 755 /data/adb/modules/mfp_daemon_rs_vndk33/mfp-daemon /data/adb/modules/mfp_daemon_rs_vndk33/post-fs-data.sh
adb reboot
```

The stock binary is preserved at `/data/local/tmp/mfp-daemon.orig` on
the device (sha256
`0624f8916bc03a1426e732c677ea8c283f128a44ef86aa40afddb6c9c5895747`)
and in the firmware dump (`vendor/bin/hw/mfp-daemon`). Rollback:
remove the module and reboot
(`rm -rf /data/adb/modules/mfp_daemon_rs_vndk33`).

## Verified on device (Redmi K70, vermeer, SELinux Enforcing)

- `cargo test` — 19/19; cross-build PIE aarch64 Android API 33.
- Registers all 5 HIDL interfaces in hwservicemanager (`lshal` shows
  `DM,FC Y ... pid=<ours>`, same flags as the original); the framework
  connects (`FingerprintUpdateActiveUserClient ... success: true`,
  setNotify/setActiveGroup/getAuthenticatorId/enumerate/extCmd).
- Goodix HAL (`fingerprint.goodix_fod.so`) opens and works: extCmd
  from the framework, enumerate, authenticate/cancel.
- Reboot with the module: bind-mount + suid remount, service starts
  by itself under Enforcing, framework reconnects after boot.
- Full physical cycle (2026-12-11): enrolling a new fingerprint
  completes (`onEnrollResult(..., rem=0)`); authentication with both
  enrolled fingers unlocks the screen with animation (HBM +
  gxzwAnim + `onAuthenticated`); the scheduler returns to idle,
  system_server stays stable (no FATAL in FingerprintHandler).

### Fixes only discoverable on a live device

- The callback handle from `setNotify` must be `BC_ACQUIRE`d in our
  binder proc (8-byte write-only ioctl; the previous handle gets
  `BC_RELEASE`): otherwise the driver reuses the handle number after
  the framework destroys its session adapter, callbacks go to a dead
  node, InternalCleanup hangs and the operation queue stalls
  (enrollment stuck at "checking for security issues").
- Replies to the void methods `authenticate`/`cancel` must carry the
  trailing int32 debugErrno after the Status (as BnHw writes it): the
  Java proxy reads it unconditionally; an empty reply crashes
  system_server with `HwBinder Error: (-61)`.
- The HIDL `enroll` HAT is a `hidl_array<uint8_t,69>` read via
  `readBuffer(69)`, not a `hidl_vec` (otherwise the HAT is all zeros
  and the DSP rejects enrollment with "hardware unavailable").
- `FodEngineCore::onMessageReceived('fdup')` forwards `(cmd, param)`
  from the message to `device->ext_cmd(cmd, param)`: finger down/up
  sends `extCmd(1, 1|0)`, which triggers capture in GF_HAL
  (`customizedNotifyAcquiredInfo(1002/1003)` + `EventCenter::postEvent`).
  Without it HBM lights up but no scanning happens.

## Repository structure

- `src/` — daemon logic in Rust (`biometrics`, `engine`, `fod`,
  `touch`, `display`, `sensors`, `hal`, `hidl`, `xiaomi`, `mievent`,
  `xlog`, `dummy`, `sys`, `main`).
- `shim/hidl_shim.cpp` — thin C++ HIDL/binder shim (see above).
- `build.rs` — shim build (host cross-compiler), VNDK link flags.
- `ANALYSIS.md` — full reverse-engineering report of the original
  binary (HAL loading, struct layouts, HIDL interfaces, FodEngine,
  quirks) with evidence.
- `ksu-module/` — KernelSU module for on-device installation
  (`module.prop`, `post-fs-data.sh`; the `mfp-daemon` binary is a
  build artifact copied from `target/`).
- `init/init.mfp-daemon.rc` — service init-rc (same as the original).
- OPlus/ColorOS adaptation (branch `oplus-coloros17`): the same binder
  node is also registered as
  `vendor.oplus.hardware.biometrics.fingerprint@2.1::IBiometricsFingerprint`
  with the full interface chain the ColorOS framework expects
  (oplus@2.1, android@2.3, android@2.2, android@2.1, IBase), so its
  `castFrom()` calls succeed. Implemented on top of the stock HIDL
  surface: V2_3 `isUdfps`/`onFingerDown`/`onFingerUp` (codes 11–13),
  OPlus `setHalCallback`/`sendFingerprintCmd` (codes 14–15) with the
  `IBiometricsFingerprintClientCallbackEx` (1 = engineering info,
  2 = fingerprint cmd; 1201/1202 touch down/up) notifications, screen
  state (cmd 1011) → FodEngineCore power mode, and translation of
  operation start/end into the `gxzwAnim`/`fpState` conditions the GF
  HAL needs for capture (ColorOS never sends the Xiaomi extCmd
  conditions). The daemon also fills in the
  `persist.vendor.fingerprint.optical.*` props when absent, re-applies
  the active GF group before enroll/authenticate/enumerate (GF drops
  it on cancel), and turns LocalHBM fully off at operation end.
  Verified on a ColorOS 17 (OPlus) DSU system image over the stock
  vermeer vendor: enroll (including a second fingerprint without a
  daemon restart), authenticate and the UDFPS touch animation work.
  Known cosmetic limitation: on the idle lockscreen the ColorOS
  display/IRIS highlight stack (Pixelworks feature absent on this
  panel) slightly shifts colors until the finger touches; capture
  and post-unlock colors are normal. This is in the system/display
  stack, not the fingerprint HAL.
- `tools/rawget.c` — raw-binder diagnostic client
  (get/list/enumerate/preauth/auth against a live daemon).
- `.cargo/config.toml` — cross linker and NDK sysroot (API 33).

## License

ISC — see [LICENSE](LICENSE).

## Disclaimer

Independent reimplementation for research and interoperability,
created by reverse-engineering the stock daemon binary. Not
affiliated with Xiaomi or Goodix. Stock firmware binaries are not
included in this repository.
