# ColorOS17-Xiaomi — cryptoeng (privacy password HAL)

> ## ⚠️ NOT OUR OWN WORK — TAKEN FROM
>
> # https://github.com/nischay12089/Native-cryptoeng-hal-service
>
> **This topic does not contain our own cryptoeng implementation.**
> The native `vendor.oplus.hardware.cryptoeng.ICryptoeng` service
> is taken from the
> [nischay12089/Native-cryptoeng-hal-service](https://github.com/nischay12089/Native-cryptoeng-hal-service)
> repository by Nischay_12089, and used **unmodified** (built
> from the pinned upstream commit, no local code patch). All
> credit for the HAL, the PMS store design and the contract
> tests:
> **https://github.com/nischay12089/Native-cryptoeng-hal-service**.
> Ours here is only the vermeer integration: KernelSU module
> packaging (`ksu-module/`), the tree drop-in under
> `redmik70-os4/odm` + config entries, and the Linux build
> script (`build-module.sh`, port of upstream's PowerShell build).

OnePlus `ICryptoeng` AIDL HAL for the ColorOS 17 DSU over the stock
HyperOS vendor, where the stock OnePlus service cannot load (it
needs QSEECom and a OnePlus-signed TrustZone app). This build is
TEE-free software: device-state commands at boot, the Privacy
Password (PMS 4001-4005) store for AppLock / Hide apps / Private
Safe (`/data/vendor/cryptoeng/pms_store` + seed, system-owned),
PKI family answered "not supported" (10045) so OPlus apps fall
back to their own certificate checks, everything else an explicit
hardware-root refusal. Nothing in the framework is patched.

## Integration

KernelSU module (`ksu-module/`, interim delivery):

- `post-fs-data.sh` bind-mounts the binary and rc into
  `/odm/bin/hw` / `/odm/etc/init` (single-file bind mounts: a
  third overlay on the already stacked `/odm/bin/hw` overlays of
  the aod/dt2w modules fails to mount) and overlays the VINTF
  manifest fragment; it also prepares the PMS store directory
  system-owned.
- `service.sh` launches the service as the `system` user (store
  files must stay system-owned for the integrated init service).

Tree integration (already applied in `redmik70-os4`):

- `odm/bin/hw/vendor.oplus.hardware.cryptoeng@1.0-service`,
  `odm/etc/init/*.rc` (class hal, seclabel `vendor_mfp-daemon`
  like our other HALs; store dir created on post-fs-data),
  `odm/etc/vintf/manifest/manifest_oplus_cryptoeng.xml`;
- `config/odm_file_contexts` + `odm_fs_config` entries
  (binary `vendor_file` 0755 like our other HAL binaries).

Enforcing builds additionally need the upstream sepolicy merges
in `sepolicy/` (types `hal_cryptoeng_oplus` et al. do not exist
in the Xiaomi vendor policy; this DSU runs permissive).

## Build the module

```sh
cryptoeng/build-module.sh   # clones upstream at the pinned commit,
                            # builds service + contract test with
                            # the tree NDK r26b (Linux port of
                            # tools/build-cryptoeng.ps1), zips
                            # cryptoeng/dist/cryptoeng-module.zip
```

Verified on device (Redmi K70 / vermeer, ColorOS 17 DSU):
contract test 105 passed / 0 failed; live service registers
`vendor.oplus.hardware.cryptoeng.ICryptoeng/default` as system
and answers PMS GET_INFO; store files stay system-owned across
reboots. Binary hash differs from upstream's r26d reproducible
build (built here with NDK r26b).
