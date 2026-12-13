# ColorOS17-Xiaomi — vibrator (O-Haptics bridge)

> ## ⚠️ REFERENCE WORK TAKEN FROM
>
> # https://github.com/nischay12089/Oplus-vibrator-feature
>
> **The reference work for this topic was taken from the
> [nischay12089/Oplus-vibrator-feature](https://github.com/nischay12089/Oplus-vibrator-feature)
> repository** (by Nischay_12089): the O-Haptics bridge service
> (`tools/oplus_vibrator/vibrator_service.cpp` — an
> `IVibrator/default` + `IOplusVibrator` front-end translating the
> OnePlus calling convention into Xiaomi `IVibratorExt` calls on
> top of the stock `vendor.xiaomi.hardware.vibratorfeature` HAL)
> and the OnePlus waveform library (`*_RTP.bin`) originate there.
> **We do not ship our own version of the bridge: this is
> Nischay's bridge slightly modified.** The only code change on
> top of the pinned upstream is `patches/bridge-gain.patch`
> (x1.5 gains); everything else is packaging (module overlays in
> `ksu-module/`, the tree drop-in under `redmik70-os4/odm` + cos17,
> built by `build-module.sh` from the pinned upstream commit).
> All credit for the original bridge
> idea, logic and waveform library:
> **https://github.com/nischay12089/Oplus-vibrator-feature**.

OnePlus O-Haptics (touch haptics, soft/default touch style, intensity,
RichTap HE via Xiaomi's AAC engine) on the Xiaomi vermeer vibrator HAL,
for the ColorOS 17 DSU over the stock HyperOS vendor.

Pinned upstream commit: `29c10383f70ce6a786487017eb671e9491f184a5`
(see `build-module.sh`). Nothing in the framework or in Xiaomi's HAL is
patched: the bridge registers `android.hardware.vibrator.IVibrator/default`
like OnePlus' `vendor.oplus.vibrator` does, translates the OnePlus
calling convention (`setAmplitude(1 + strength/2400)` side channel,
`setAmplitude(10000/10001)` touch style) into Xiaomi's
`IVibratorExt.setAmplitudeExt`, serves `IOplusVibrator` V2 (RichTap HE
decoded into Xiaomi `IVibratorExt.play` events), and forwards
everything else to the stock `vendor.xiaomi.hardware.vibratorfeature`
HAL, which stays the motor backend (QTI hv-haptics on vermeer).

## Integration

KernelSU module (`ksu-module/`, interim delivery until the DSU image
is rebuilt from the tree):

- `post-fs-data.sh` overlays the bridge binary + rc into
  `/odm/bin/hw`/`/odm/etc/init`, the OnePlus waveform library
  (176 `*_RTP.bin`) over `/odm/firmware`, and the luxun feature flag
  (`oplus.software.vibrator_luxunvibrator`, enables power-key and
  COUI widget haptics) over `/my_product/etc/permissions`.
- `service.sh` launches the bridge and restarts zygote once (the
  framework caches the stock binder at boot; after the integrated
  rc lands in the image this restart is unnecessary).

Tree integration (already applied in `redmik70-os4` + cos17):

- `odm/bin/hw/vendor.oplus.vibrator-service` + `odm/etc/init` rc
  (`class hal`, starts alongside the Xiaomi HAL and wins
  `IVibrator/default` before system_server grabs it);
- `odm/firmware`: OnePlus waveforms replace same-id Xiaomi RTP files
  at the root (Xiaomi HAL resolves effects by numeric id prefix);
- cos17 `my_product/etc/permissions/oplus.feature.android.xml`:
  luxun feature added.

Local patch (`patches/bridge-gain.patch`, applied by the build
script on top of the pinned upstream): all gains through the
bridge are boosted x1.5 (prebaked side-channel gain, plain
amplitude, HE amplitude). The Xiaomi HAL clamps the effective
strength to 1.0, i.e. the motor ceiling.

## Build the module

```sh
vibrator/build-module.sh   # clones upstream at the pinned commit,
                           # builds the bridge with the NDK, zips
                           # vibrator/dist/oplus-vibrator-module.zip
```

Verified on device (Redmi K70 / vermeer, ColorOS 17 DSU): bridge owns
`IVibrator/default`, framework haptics arrive translated
(`setAmplitudeExt` in the Xiaomi HAL log), soft style id 1001 and
default id 1 open the OnePlus waveforms from `/odm/firmware`.
