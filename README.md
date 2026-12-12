# ColorOS17-Xiaomi — flash

Flashlight brightness-slider fix for running the ColorOS 17 DSU
system image over the stock vermeer vendor. This branch contains
only the flashlight topic; see `main` for the combined tree and
`fod` / `aod` / `dt2w` branches for the other topics. Shared
infrastructure (machine build config, DSU autoboot) is in the
base commit.

## The bug

ColorOS SystemUI's flashlight slider has 4 steps and passes the
step **unscaled** to
`CameraManager.turnOnTorchWithStrengthLevel(cameraId, step)`.
Whether the slider exists at all depends on the OPlus camera
vendor tag `com.oplus.flashStrengthEnable`; the Xiaomi CamX HAL
does not publish it, so SystemUI falls back to the AOSP
`strengthMaximumLevel` (100 on this device) and enables the
slider anyway. The HAL then reads steps 1–4 as "1–4 of 100" and
programs its minimum torch current (13 mA measured on
`led:torch_0`) for every step — all four slider positions are
equally dim.

Confirm on device:

```sh
adb shell dumpsys media.camera | grep -A1 strengthMaximumLevel
adb logcat -s CameraService   # move the slider: "changed to 1..4"
```

## The fix (`torchd/src/main.rs`)

`torchd` registers an `ICameraServiceListener` with
cameraserver over raw NDK binder — the same event stream
SystemUI's TorchCallback uses. When a lit torch sits at a slider
step (HAL level 1–4), it programs the PMIC torch channels behind
`led:switch_0` (device-tree `qcom,led-mask` selects `led:torch_0`
here; `max_brightness` = 450 mA ceiling, no Xiaomi derate table
on this kernel) with a real current per step:

| Slider step | Before | After |
|:-----------:|:------:|:-----:|
| 1 | 13 mA | **56 mA** |
| 2 | 13 mA | **113 mA** |
| 3 | 13 mA | **225 mA** |
| 4 | 13 mA | **450 mA** |

The curve halves from the sustained maximum (`450 × 2^(step−4)`),
so nothing exceeds the thermal limit. cameraserver still reports
step N, so the slider UI stays in sync. Levels 5–100 (other
apps) are left to the HAL. Torch on/off stays with the HAL; the
daemon never writes `0` to a brightness node (that detaches the
camera driver's LED trigger until reboot). It re-checks the node
briefly after writing because the HAL can land its own value a
few milliseconds late, and it re-registers if cameraserver dies.

Transaction codes (`addListener=5`, `setTorchMode=16`,
`turnOnTorchWithStrengthLevel=17`, `getTorchStrengthLevel=18`;
listener `onTorchStatusChanged=3`,
`onTorchStrengthLevelChanged=4`) are pinned to this build's
framework stubs — verified live on SDK 37.

CLI (for testing): `torchd daemon | status | set <mA> |
torch on [level] [hold_ms] | torch off | torch level`.
Logs: `logcat -s torchd`.

## Build / release

```sh
scripts/build-release.sh   # -> dist/flash-v1.1.0/ + coloros17-xiaomi-flash-odm.zip
```

Artifacts: the `torchd` binary, its init rc, and an odm
install kit (`odm/` tree with binary/rc plus `odm_file_contexts`
/ `odm_fs_config` fragments). On the Xiaomi vendor the KernelSU
module in `ksu-module/` overlays the same files into `/odm` and
`service.sh` launches the daemon (with a restart loop).

Verified on device (Redmi K70 / vermeer, ColorOS 17 DSU): channel
discovery, listener registration, and step→current writes on
synthetic torch events.
