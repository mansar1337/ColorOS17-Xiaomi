# ColorOS17-Xiaomi — fod

Fingerprint (FOD) fixes for running the Xiaomi mfp-daemon rewrite
(`mfp-daemon-rs-vndk33` @ f22ca58) on a ColorOS 17 DSU system image
over the stock vermeer vendor. This branch contains only the FOD
topic; see `main` for the combined tree and `aod` / `dt2w` branches
for the other topics. Shared infrastructure (machine build config,
DSU autoboot) is in the base commit.

## Fixes on this branch

- **Capture highlight re-arm per touch** (`src/display.rs`,
  `src/fod.rs`): every finger down/up writes disp_param
  `local_hbm[09]` (`9 1` / `9 0`). Without it only the first enroll
  capture is visible on the panel — the SET_LOCAL_HBM ioctl fires
  on every touch, but the driver stops lighting subsequent captures
  until the feature is re-written.
- Sensor-list load fix lives in the base commit (shim side); the
  lux monitor feeds the low-brightness capture-mode choice here.

## Build & deploy

```sh
export ANDROID_NDK_HOME=/opt/android-ndk
cargo build --target aarch64-linux-android --release
cp target/aarch64-linux-android/release/mfp-daemon ksu-module/mfp-daemon
# zip ksu-module/{module.prop,post-fs-data.sh,service.sh,action.sh,mfp-daemon} (files at zip root)
# install via KernelSU Manager or: ksud module install <zip>
```

Verified on device (Redmi K70 / vermeer, ColorOS 17 DSU): enroll
lights HBM on every touch; authenticate works.
