# MiuiCamera on ColorOS 17 DSU (Xiaomi vermeer)

Ported MiuiCamera (raebaexxx stable set) brought up on the Xiaomi
vermeer camera HAL under the ColorOS framework. This branch contains
the smali patches that make photo, video (incl. 60fps / 4K / 8K) and
the front camera work in the DSU. The built APK itself (~183 MB) is
not in git; build it from the base below and drop it into the tree.

## Base APK

- `MiuiCamera-stable.apk` (raebaexxx stable set, patches 0009-0030),
  MiuiCamera 6.4.000430.0
- sha256 `a4d40bff8baa0149b157f451cb878e4c972102d8794edf00ab79242a6140de81`
- Signature in the DSU tree build: test key (see Build). The DSU
  `/data` must have been installed with the same signature, or the
  app data must be wiped after changing the signing key.

## Build

```sh
apktool d --no-res -o miui-dec MiuiCamera-stable.apk
cd miui-dec
for p in ../patches/004*.patch; do patch -p1 < "$p"; done
cd ..
apktool b miui-dec -o MiuiCamera-patched-unsigned.apk
zipalign -p -f 4 MiuiCamera-patched-unsigned.apk MiuiCamera-patched-aligned.apk
apksigner sign --ks test.keystore --ks-pass pass:android \
  --key-pass pass:android --ks-key-alias test \
  --v1-signing-enabled true --v2-signing-enabled true \
  --out MiuiCamera-patched.apk MiuiCamera-patched-aligned.apk
```

Install into the DSU tree at
`cos17/product/priv-app/MiuiCamera/MiuiCamera.apk`
(after a bind-mount experiment, restore mode 0644 in the tree;
on-device bind mounts must use mode 0444 or ART refuses the dex
with "Writable dex file is not allowed").

## Patches

- **0040-video-opmode-8004** (`c1/a.smali`): normal video selects
  vendor operation mode `0x800D`. vermeer ChiUseCase has no usecase
  for it: every request failed with `Invalid logical camera id`,
  0 frames produced, dead preview. Use `0x8004`
  (SESSION_OPERATION_MODE_VIDEO) like the other video branches.
- **0041-recorder-nullcap-fallback** (`video/x.smali`, `F3/b.smali`):
  on ColorOS the Xiaomi capabilities object is null, so
  `RecorderController.q()/r()` bailed out and `prepare()` failed.
  Fall back to CamcorderProfile parameters; cache the capabilities
  lookup in `F3/b`.
- **0042-video-quality-gates** (`b0/j0.smali`, `b0/d1$a.smali`,
  `video/C.smali`): force-open the video-spec gates so the quality
  cycle contains 720p30 / 1080p30 / 1080p60 / 4K24 / 4K30 / 4K60 /
  8K24 / 8K30 on this hardware: `k()` -> true,
  `checkValueValid()` -> true, `r()` -> identity,
  `y(w,h)` -> true, `o6()`/`hasProfile()`/4K `contains()` results
  forced true in `j()`, `d1$a.b()` (quality mutex) -> true, and
  `UserRecordSetting.f` takes the component fps (A) instead of the
  CamcorderProfile fps (30).
- **0043-camcorderprofile-fallback** (`data/data/h.smali` `f()`):
  `CamcorderProfile.get(id, 8|13|3001)` throws on ColorOS (no
  profiles for the logical camera), crashing the app when a 4K/8K
  quality is selected. Catch it and return the 1080p30 profile with
  width/height/bitrate rewritten for the requested quality.
- **0044-front-beautifier-arcsoft** (`odm/etc/camera/camxoverridesettings.txt`):
  front camera crashed the provider (SIGSEGV in
  `libTrueSight.so` `XRealityPreview::LoadEffectConfig` via the TS
  skin-beautifier node). Switch the beauty manufacturer to ArcSoft
  (`isBeautyManufactorAlgo=0`); front preview and capture then work.

## Verified on device (vermeer, DSU)

- Photo (rear + front): full-size JPEGs, provider stable.
- Video 1080p30 / 1080p60: H.264, ~60.0 fps at 1080p60.
- Video 4K60: H.264 3840x2160 @ ~60 fps, ~56 Mbit/s.
- Video 8K24: HEVC 7680x4320 @ 24 fps, ~99 Mbit/s.
- Front camera photo: works after 0044 (no provider tombstone).

## Known limitations

- Video HDR at 60 fps: the HAL tag `com.xiaomi.capabilities.videoHdr.quality`
  lists no 60 fps pairs, so the app auto-disables Video HDR when
  switching to a 60 fps spec and shows the "HDR does not support
  1080/60" tip. SDR 60 fps recording is unaffected.
- Front video specs (2K/3.2K from the base patch set) and Pro video
  branches were not retested after these patches.
