# ColorOS17-Xiaomi — SELinux enforcing support

The stock boot image cmdline is `androidboot.selinux=permissive`, so
this DSU always boots permissive. The `zz_coloros17_selinux` module
(`ksu-module/`, id sorts last) makes the port work under **enforcing**
and flips the kernel to enforcing at late_start (service.sh,
last by module id — deliberately NOT at post-fs-data: flipping
before class hal hung the boot on the logo, DSU policy mismatches
deadlock early services):

- `sepolicy.rule` — every rule this port needed, found empirically by
  flipping enforcing on and collecting AVC denials per subsystem:
  - find/binder access to our services, which have no dedicated
    contexts in the Xiaomi vendor policy and register under the
    `default_android_service` fallback label (displaypanel HIDL,
    touch AIDL, cryptoeng AIDL, vibrator bridge);
  - binder both ways between framework clients
    (system_server / system_app / platform_app / priv_app) and our
    HAL domains (`vendor_mfp-daemon` for init-launched HALs, `ksu`
    for module-launched ones);
  - init exec transitions for our HAL binaries (rc seclabel
    `vendor_mfp-daemon`: entrypoint on `vendor_file`,
    `nosuid_transition` for the seclabel-forced transition);
  - torchd sysfs (LED channels + devicetree discovery) and its
    cameraserver binder/find;
  - r2w sensor bridge abstract socket + sub-HAL library load;
  - AOD HAL `settings` exec via a `shell_exec` domain transition;
  - vendor property reads for system domains (ColorOS system policy
    expects OPlus prop types; the Xiaomi vendor props are
    `vendor_*` — without these, RIL registration dropped right
    after the enforcing flip);
  - graphics allocator uevent socket (silences the DSU AVC flood
    that otherwise ratelimits and hides real denials).
- `post-fs-data.sh` — bind-mounts copies of our `/odm/bin/hw`
  binaries relabeled to `vendor_mfp-daemon_exec` (the stock exec
  type for the domain our rc files force via seclabel; the image
  labels them `vendor_file`), and stages user APKs dropped into
  `/my_product/app|del-app` (Gboard, Via — no file_contexts entries
  in the image, hence `unlabeled` and unreadable under enforcing)
  as `system_file` copies bound over the sources.
- `post-fs-data.sh` deliberately does **not** setenforce (the
  early flip hangs the boot; see above). The APK staging skips
  the re-copy when the source APK stamp is unchanged.
- `service.sh` — `setenforce 1` at late_start (runs last by
  module id, after every other module daemon launched).

Tree side (already applied in `redmik70-os4` + cos17, for the next
DSU image build): our `/odm/bin/hw` binaries relabeled
`vendor_mfp-daemon_exec` in `config/odm_file_contexts` (+ fs_config
entries), and `system_file` contexts for
`/system/my_product/app/Gboard(/.*)?` and
`/system/my_product/del-app/Via(/.*)?` in cos17
`config/system_file_contexts`.

Variant A (no module, in-tree) is partially applied there:
`odm/etc/init/zz-selinux.rc` flips `setenforce 1` at late_start.
The translated rules section for `vendor_sepolicy.cil` is kept
in `cil-section-removed.txt`: shipping it made DSU boot fall to
fastboot — it violates plat neverallows (notably the
`shell (process (transition))` neverallow against our
vendor_mfp-daemon -> shell transition for the AOD settings exec).
Re-add it in batches (secilc-validated, no shell transition —
use `execute_no_trans` there) once the rebuilt image is verified;
until then the rules ship via this module's `sepolicy.rule`. Kernel-cmdline enforcing was tried (patched
`vendor_boot` cmdline `androidboot.selinux=enforcing`, flashed,
boot hung on the logo, restored from backup): early-service
policy mismatches deadlock the boot long before late_start, so
the flip stays late. Keep this module installed on the first
boot of a rebuilt image until the in-tree rules are verified
there; afterwards the module (and the other topic modules whose
binaries are now in the tree) can be dropped.

Verified on device (Redmi K70 / vermeer, ColorOS 17 DSU): clean
boot into Enforcing with all HALs alive (FOD, DT2W, lift wake,
torch slider via torchd, vibrator bridge, cryptoeng PMS, AOD),
cellular registered from boot, Gboard/Via readable. Residual AVC
noise is stock DSU mismatch (urcc/communicationcenter/qspmhal
services that do not exist on Xiaomi vendor, prop reads for
unrelated subsystems) — not caused by this port's HALs.
