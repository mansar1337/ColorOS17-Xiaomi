# qspmhal-bridge — AIDL vendor.qti.qspmhal.IQspmhal for vermeer

ColorOS `system_server` on the DSU requests the AIDL service
`vendor.qti.qspmhal.IQspmhal/default`, but the Xiaomi vendor ships
only the HIDL `vendor.qti.qspmhal@1.0::IQspmhal/default`. Every
access attempt spams dmesg/logcat:

```
init: Control message: Could not find 'aidl/vendor.qti.qspmhal.IQspmhal/default' for ctl.interface_start
servicemanager: Tried to start aidl service vendor.qti.qspmhal.IQspmhal/default as a lazy service, but was unable to...
```

## Design

`src/qspmhal_bridge.cpp` is a small raw-binder_ndk AIDL server
(`AIBinder_Class_define`, descriptor
`vendor.qti.qspmhal.IQspmhal`) that registers
`vendor.qti.qspmhal.IQspmhal/default` and forwards each call to
the stock HIDL service via its BpHw client (dlopen of
`/vendor/lib64/vendor.qti.qspmhal@1.0.so`):

| AIDL code | Method | HIDL forward |
|---|---|---|
| 1 | `getGpuProf(long, out ProfData)` | `getGpuProf(uint32_t, callback)` |
| 2 | `getCpuProf(String, out ProfData)` | `getCpuProf(hidl_string, callback)` |
| 3 | `setAppInfoH(long, String, String)` | `setAppInfoH(uint32_t, ...)` |
| 4 | `setAppProfile(ParcelableMemory, long, String, Command)` | `setAppProfile(hidl_memory, ...)` |
| 0xffffff / 0xfffffe | `getInterfaceVersion` / `getInterfaceHash` | answered locally (1 / hash from V1 lib) |

`ProfData` replies are encoded with the V1 interface lib's own
`ProfData::writeToParcel` on a hand-built struct;
`ParcelableMemory` arguments are parsed with its
`readFromParcel`. HIDL failures degrade to an empty `ProfData`
with an error status header instead of crashing.

Gotchas found during bring-up (all fixed in the shipped source):
thread pool must be joined (not `pause()`); real 3-arg
`AParcel_readString` allocator; `AStatus_newError` does not exist
on this libbinder_ndk (use `AStatus_fromStatus`); `hidl_string`
is 16 bytes `{char*, u32, bool}`, not `std::string`; VINTF marking
must be conditional on the binary living under `/vendor` or
`/odm` (marked binder fails system-SM registration in runtime
mode, unmarked fails NDK `prepareTransaction` in vendor mode).

## Build

```sh
$NDK/aarch64-linux-android31-clang++ -O2 -o qspmhal_bridge \
    src/qspmhal_bridge.cpp -ldl -llog
```

Test client (native Bp, dlopens the V1 system_ext lib):
`test/qspmhal_client_test.cpp`, same compile command.

## Install

- Runtime (current DSU, no rebuild): KSU module in `ksu-module/`
  (`qspmhalfix.zip` built from it is installed on the test device;
  `service.sh` copies the binary to `/data/local/tmp/qspmhal_bridge`
  and launches it via nohup).
- DSU tree (already applied in the local tree, needs a rebuild):
  - `vendor/bin/vendor.qti.qspmhal-aidl-service` (this binary)
  - `vendor/etc/init/vendor.qti.qspmhal-aidl-service.rc`
    (`interface aidl vendor.qti.qspmhal.IQspmhal/default`, class hal)
  - `vendor/etc/vintf/manifest_kalama.xml`: AIDL hal entry
  - `vendor/etc/selinux/vendor_service_contexts`:
    `vendor.qti.qspmhal.IQspmhal/default -> vendor_hal_qspmhal_service`
  - `vendor/etc/selinux/vendor_file_contexts`:
    binary -> `vendor_hal_qspmhal_default_exec` (existing domain)
  - `vendor/etc/selinux/vendor_sepolicy.cil`: new
    `vendor_hal_qspmhal_service` type + client/server
    service_manager/binder allows. **The builder must recompile
    sepolicy from the edited .cil**, not reuse stale precompiled.

## Verified on device (vermeer, DSU)

- Registers `IQspmhal/default` (addService -> 0), HIDL object
  acquired, binder thread pool joined.
- Real `system_server` Java client: hundreds of `setAppInfoH`
  calls forwarded to HIDL, no crashes; lazy-start spam in
  logcat/dmesg stops after registration.
- `service call`: version -> 1, hash ->
  `d43cd1309bd4375f541a73ac5fe6b77ad29ee729`, `setAppInfoH` OK,
  `getGpuProf`/`getCpuProf` OK with HIDL callback data passed
  through (test ids return stock "no profile" statuses).
- Native Bp client in runtime mode still gets -38 in
  `prepareTransaction` (expected: that check needs the
  VINTF-stable vendor registration, which the tree build
  provides; the actual Java caller works in runtime mode).
- Survives via module across reboots; `gsi_tool enable` before
  reboot in DSU as usual.
