# ColorOS17-Xiaomi — dt2w

Double-tap-to-wake fixes for running the Xiaomi mfp-daemon rewrite
(`mfp-daemon-rs-vndk33` @ f22ca58) on a ColorOS 17 DSU system image
over the stock vermeer vendor. This branch contains only the DT2W
topic; see `main` for the combined tree and `fod` / `aod` branches
for the other topics. Shared infrastructure (machine build config,
DSU autoboot) is in the base commit.

## Fixes on this branch

- **TouchFeature mode 14 (DOUBLETAP) + mode 34 (single-tap)**
  enabled in the daemon whenever the TouchFeature handle is
  (re)acquired (`src/touch.rs`). On HyperOS the Xiaomi framework
  does this; on the ColorOS DSU nobody calls the Xiaomi
  TouchFeature HAL for it, so the touch firmware never entered
  gesture-wake mode.
- **IOplusTouch AIDL stub** (`shim/hidl_shim.cpp`,
  `vendor.oplus.hardware.touch.IOplusTouch/default` via
  libbinder_ndk): the ColorOS stack's
  `touchWriteNodeFile(flag=1)` enables mode 14 through the daemon;
  `isTouchNodeSupport` answers positive; other flags accepted.
- `boot-completed.sh`: `double_tap_to_wake=1` when absent.

Note: single tap *anywhere* while suspended does not wake on this
panel (touch firmware lacks single-click gesture; mode 34 is a
no-op here). Double-tap wakes; FOD-area touch shows the icon.

Verified on device (Redmi K70 / vermeer, ColorOS 17 DSU):
double-tap wakes, framework touch-node writes succeed through
the stub.
