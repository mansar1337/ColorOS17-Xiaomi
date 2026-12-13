# ColorOS17-Xiaomi — aod

AOD / lockscreen-color fixes for running the Xiaomi mfp-daemon
rewrite (`mfp-daemon-rs-vndk33` @ f22ca58) on a ColorOS 17 DSU
system image over the stock vermeer vendor. This branch contains
only the AOD topic; see `main` for the combined tree and `fod` /
`dt2w` branches for the other topics. Shared infrastructure
(machine build config, DSU autoboot) is in the base commit.

## Fixes on this branch

- **Minimal display-panel stub** (`src/display_panel.rs`, shim
  dispatch, VINTF fragment overlay in `post-fs-data.sh`):
  179→[1] calibrate support, 211 fpType→[272] (bit8 FOD color |
  bit4 LocalHBM, deliberately **no bit2** — bit2 claims a hardware
  dim layer and lights a white ball at the sensor), AOD features
  7/8/30/214/217 answered, SET 12 tracked no-op (never forwarded
  to SET_LOCAL_HBM).
- **Panel doze brightness**: SET 7 writes the Xiaomi
  `doze_brightness` node; armed at daemon startup and kept armed
  by a guard thread gated to doze episodes (the driver clears it
  on transitions; periodic writes while the panel is on caused
  boot flicker).
- **Doze-exit restore**: on brightness_clone transition
  doze→normal (once per episode, `ever_normal`-gated so boot
  init never triggers it) writes `aod_to_normal[16]=1` +
  `doze_state[26]=0`, restoring normal brightness/FPS after
  deep-doze wake.
- **Boot-time AOD secure settings in the HAL itself**
  (`src/aod_settings.rs`, spawned from the service main): a
  thread waits for `sys.boot_completed`, then applies the OPlus
  AOD secure settings via `/system/bin/settings` — capability
  gates forced every boot, preferences only when absent, and
  the full-screen keys plus display-mode keys (all-day /
  scheduled / power-saving) not touched at all.
  (Replaces the former `ksu-module/boot-completed.sh`.)

Verified on device (Redmi K70 / vermeer, ColorOS 17 DSU): AOD lit
in doze, no boot flicker, correct brightness/FPS after deep-doze
wake, lockscreen colors not forced.

## Build / release (HAL binary)

This branch builds a standalone HAL binary named like the
original: `vendor.oplus.hardware.displaypanelfeature@1.0-service`.

```sh
scripts/build-release.sh   # -> dist/aod-v1.0.0/ + coloros17-xiaomi-aod-odm.zip
```

Artifacts: the binary, its init rc, the VINTF manifest fragment,
and an odm install kit (`odm/` tree with binary/rc/manifest plus
`odm_file_contexts` / `odm_fs_config` fragments with the original
OPlus labels — for true odm installs; on the Xiaomi vendor the
KernelSU module in `ksu-module/` overlays the same files and
starts the service with the `vendor_mfp-daemon` seclabel).
