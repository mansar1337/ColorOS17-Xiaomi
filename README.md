# ColorOS17-Xiaomi

> ## ⚠️ BRANCH `r2w`: OWN HAL — REFERENCE WORK TAKEN FROM [github.com/nischay12089/oplus-sensor-bridge](https://github.com/nischay12089/oplus-sensor-bridge)
>
> **Raise-to-wake on this branch is our own HAL implementation**
> (Multi-HAL sub-HAL `sensors.r2wbridge.so` + `r2w-bridged` daemon
> in [`r2w/`](r2w/README.md)), written for this repository.
> The reference work it follows — the sensor-bridge architecture
> and the OnePlus `pick_up_motion` value conventions — was taken
> from [nischay12089/oplus-sensor-bridge](https://github.com/nischay12089/oplus-sensor-bridge).

Port fixes for running the Xiaomi `mfp-daemon` rewrite
(`mfp-daemon-rs-vndk33` @ f22ca58, the ColorOS 17 adaptation via
the vendor.oplus fingerprint extension) over the stock vermeer
vendor on a ColorOS 17 DSU system image — split by topic.

## Layout

| Path / branch | Topic |
|---|---|
| `fod/` (branch `fod`) | Fingerprint capture: disp_param `local_hbm[09]` highlight re-armed per touch so every enroll capture lights; sensor-list load fix (base) |
| `aod/` (branch `aod`) | AOD & lockscreen colors as a standalone HAL binary (`vendor.oplus.hardware.displaypanelfeature@1.0-service`): minimal display-panel stub (179 calibrate, 211 fpType=272 bits 8\|4, no bit2), doze_brightness node armed at startup + doze-episode guard, `aod_to_normal` restore on wake, AOD secure settings via `boot-completed.sh`, full-screen AOD off by default |
| `dt2w/` (branch `dt2w`) | Double-tap-to-wake as a standalone HAL binary (`vendor-oplus-hardware-touch-V2-service`): TouchFeature mode 14 (double) / 34 (single) enables + `IOplusTouch` AIDL stub translating `touchWriteNodeFile(flag=1)` to mode 14 |
| `flash/` (branch `flash`) | Flashlight brightness slider: `torchd` daemon listens to cameraserver torch callbacks and programs the PMIC torch channel with a real current per QS step (56/113/225/450 mA), instead of the HAL's 13 mA floor for every step |
| `dsu-module/` | DSU toggle KernelSU module (shared infra, installed in stock or DSU): re-arms `gsi_tool enable` on every DSU boot; Action button switches DSU <-> stock with reboot |
| `r2w/` (branch `r2w` only) | Raise-to-wake via our own Multi-HAL sub-HAL (`sensors.r2wbridge.so`) + feeder daemon: exposes OnePlus `pick_up_motion` (type 22) fed from `xiaomi.sensor.pickup` (reference work: [oplus-sensor-bridge](https://github.com/nischay12089/oplus-sensor-bridge)) |

Each topic also lives on its own branch (`fod`, `aod`, `dt2w`, `flash`, `r2w`)
containing only that topic's changes on top of the shared base
commit (machine build config in `.cargo/config.toml`, DSU
autoboot scripts, shim sensor-list fix). Folders on `main` are
full snapshots of those branches for convenient browsing; build
from a branch checkout or from a folder — both work the same.

## Known limitation

Single tap anywhere while suspended does not wake the icon on
this panel (touch firmware lacks single-click gesture). Double
tap and FOD-area touch wake as usual.

## Build

See the README in each folder / branch. In short (this machine):

```sh
export ANDROID_NDK_HOME=/opt/android-ndk
cargo build --target aarch64-linux-android --release
```

`.cargo/config.toml` carries the absolute NDK r26b and firmware
library paths for this machine, including the warning about
`ANDROID_NDK_HOME` (must point at the /opt NDK so the shim build
does not pick up the r26b sysroot's static libc.a).

## Runtime notes

- The KernelSU module in each project binds the daemon over
  `/vendor/bin/hw/mfp-daemon` from `post-fs-data.sh`.
- `service.sh` keeps the DSU image as the default boot target
  (re-arms `gsi_tool` on every DSU boot); the module Action button
  (`action.sh`) toggles the opt-out flag to switch back to stock.
- Verified on device: Redmi K70 (vermeer), ColorOS 17 DSU over
  stock HyperOS vendor, SELinux Enforcing.
