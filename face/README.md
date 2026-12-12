# ColorOS17-Xiaomi — face

Face-enrollment fixes for running the stock Xiaomi miface HAL
under the ColorOS 17 Settings app on a DSU system image over the
stock vermeer vendor. This branch contains only the face topic;
see `main` for the combined tree and `fod` / `aod` / `dt2w` /
`flash` branches for the other topics. Shared infrastructure
(machine build config, DSU autoboot) is in the base commit.

## The bugs

The stock mifaced AIDL HAL starts fine under ColorOS, but its
enroll-time event stream does not match what ColorOS Settings
expects:

1. **Spurious strikes.** Positioning is reported as
   `FACE_ACQUIRED_VENDOR` (23 in this HAL's AIDL enum — the
   framework checks for 22, so every event also lands in its
   generic-error path) with Xiaomi sub-codes. Settings
   maps unknown codes to a blank hint but still counts every
   event toward its 5-strike auto-cancel, and replays the
   vibration hint per event — enrollments die mid-scan or buzz
   continuously. Includes codes worth showing properly:
   1003 (too close), 1014/1030 (dark).
2. **Progress shape.** The HAL reports progress as a single
   `remaining=0`. Settings only completes when remaining reaches
   0 *and* its progress-ring animation (121 frames @ 60 fps,
   started by the `remaining==4` message) has caught up; updates
   arriving mid-animation are dropped without retry. The face is
   saved by system_server, but the UI never shows success.

## The fix (`faced/faced.cpp`)

A native proxy shim installed at the stock HAL path
(`/odm/bin/hw/android.hardware.biometrics.face-aidl-service`):

- spawns the stock binary (module copies it aside as
  `face-aidl-real`), waits for its `IFace/default` registration,
  then replaces that registration with its own proxy;
- forwards IFace/ISession calls raw over NDK binder, wrapping
  only the session callback created in `createSession`;
- on `onEnrollmentFrame`: remaps vendor codes 3→too-close,
  5→no-face, 14/30→dark, drops other vendor acquire events (no
  strikes, no hint buzz); standard codes forward unchanged;
- on `onEnrollmentProgress(0)`: replays a synthetic
  4,3,2,1,0 sequence spaced around the ring animation
  (0/0.8/1.6/2.4/3.4 s) so the stock completion path fires.

Transaction codes follow this build's generated V2-ndk backend
(`createSession=2`, `enroll=4`, `close=14`;
`onEnrollmentFrame=4`, `onError=5`, `onEnrollmentProgress=6`).

Known limitation: the preview is green. The preview handle
passed to the HAL carries zero file descriptors — frames go
through the HAL's secure camera pipeline and SurfaceFlinger
composites them as a secure layer, which renders green under
this DSU. There is no producer for a HAL-side shim to clear or
disconnect, and hiding the layer is a Settings/SurfaceFlinger
concern, so the green overlay stays (the enrollment itself
completes and face unlock works).

Logs: `logcat -s faced`.

## Build / release

```sh
scripts/build-release.sh   # -> dist/face-v1.0.0/ + coloros17-xiaomi-face-odm.zip
```

Artifacts: the shim binary (named like the stock HAL) and an odm
kit (`odm/bin/hw/` tree plus `odm_file_contexts` / `odm_fs_config`
with the stock `hal_face_default_exec` label). For a true odm
install, the stock HAL binary must also be placed next to the
shim as `face-aidl-real`; the KernelSU module in `ksu-module/`
does this copy automatically at boot and overlays the shim over
the stock path (init's stock `vendor.face-default` service then
starts the shim). If the overlay fails, the stock binary runs
unchanged.

Verified on device (Redmi K70 / vermeer, ColorOS 17 DSU):
registration takeover, session/callback proxying, acquire-code
filtering and synthetic progress during enrollment.
