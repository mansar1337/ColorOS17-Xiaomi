# OPlus charger HAL for Xiaomi hardware (vermeer)

AIDL service `vendor.oplus.hardware.charger.ICharger/default` **V12**,
reimplemented from scratch for the Xiaomi vermeer sysfs surface
(pmic_glink fuel gauge / charger via `/sys/class/qcom-battery/` and
`/sys/class/power_supply/`).

The stock OPlus service cannot be transplanted: it talks to the
`oplus_chg` kernel driver (`/sys/class/oplus_chg/**`, `/proc/charger/*`,
`/dev/oplus_chg`), which does not exist on Xiaomi kernels
(`qti_battery_charger.ko` + glink firmware instead). The V3 transplant
previously sitting in the vermeer odm tree is both too old for COS17
clients (V12 stub, hash mismatch) and equally oplus_chg-bound.

Transaction codes + interface hash were extracted from the V12 Java
stub (`vendor.oplus.hardware.charger-V12-java.jar`):
hash `868f0bbef40e886a9d0f2c16520c828858cc2980`, version 12,
methods 1..134, `getInterfaceVersion`=16777215, `getInterfaceHash`=16777214.

## Build

```sh
cd charger/hal && ./build.sh   # NDK r26b by default, pulls libbinder_ndk.so via adb if missing
```

## Test as a module (permissive boot is enough)

```sh
cp charger/hal/charger-hal charger/module/bin/charger-hal
cd charger/module && zip -r ../oplus-charger-hal-test.zip .
adb push ../oplus-charger-hal-test.zip /data/local/tmp/
adb shell '/data/adb/ksu/bin/ksud module install /data/local/tmp/oplus-charger-hal-test.zip'
adb reboot   # service.sh stops the V3 service and starts this one
adb shell 'service list | grep charger; service call vendor.oplus.hardware.charger.ICharger/default 16777215'
```

## Mapping (v1)

Implemented against real vermeer sysfs:

| AIDL method | Xiaomi source |
|---|---|
| getPsyBatteryLevel/Temp/Status/CC/Fcc/Rm/CurrentNow | psy `battery/{capacity,temp,status,charge_counter,charge_full,charge_now,current_now}` (uA/uAh -> mA/mAh, temp raw decidegrees, status verbatim string) |
| getPsyAcOnline/UsbOnline/PcPortOnline/WiredOtgOnline | psy `ac/online` (absent -> usb fallback), `usb/online` |
| getBatteryVoltageNow, getUsbInputCurrentNow, getPsyInputCurrent | psy `voltage_now`/`current_now` /1000 |
| getPsyBatterySN | `qcom-battery/batt_sn` |
| getBattAuthenticate | `qcom-battery/authentic` |
| getFastCharge | `qcom-battery/quick_charge_type`/`fastchg_mode` != 0 or usb_type PD/QC |
| getSmartChgMode / setSmartChgMode | `qcom-battery/smart_chg` read/write |
| getUIsohValue | `charge_full/charge_full_design*100` |
| nightstandby(int) | `qcom-battery/night_charging` write |
| setChargerControl(String) | psy `battery/charge_control_limit` write (0..100 validated) |
| getChargerControl(String) | psy `charge_control_limit` read |
| setChargerCoolDown / getChargerCoolDown | `qcom-battery/cool_mode` (absent on vermeer: no-op) |
| getPsyTypeOrientation | `qcom-battery/cc_orientation` |

Deliberate no-ops / honest zeros in v1 (logged):

- VOOC/SVOOC/UFCS (`getBattVoocChgIng`, charge tech/fastchg-type enums):
  no such handshake in Xiaomi FW. `getPsyChargeTech` currently returns 0
  and logs the raw `quick_charge_type`/`real_type`/`usb_type` nodes for
  later enum calibration.
- Wireless block: K70 has no wireless receiver; all zero/empty.
- FG learning / ship mode / cycle reset / test-kit: never forwarded to
  glink commands in v1 (return success no-op), `setShipMode` in
  particular must stay inert until semantics are verified on device.
- `setPsySlowChgEn`/`setPsyMmiChgEn`: Xiaomi equivalent
  (`battery/input_suspend`) has different semantics — no-op until the
  framework caller side is traced.
- Parcelable/String deep formats (`getBattGaugeInfo`, `getChgConfig`,
  `queryChargeInfo`, `testKitFeatureTest`): empty/default replies in v1.

## Tree integration (after on-device validation)

- Binary: `odm/bin/hw/vendor.oplus.hardware.charger-V12-service`
  (replace the V3 transplant; remove V3 rc/vintf remnants).
- rc: `files/odm/etc/init/vendor.oplus.hardware.charger-V12-service.rc`
  (seclabel `u:r:vendor_mfp-daemon:s0` — the established pattern of
  this port for transplanted OPlus HALs; no new domain).
- VINTF: `files/odm/etc/vintf/manifest/manifest_oplus_charger_aidl.xml`.
- Enforcing: add allow rules for `vendor_mfp-daemon` on
  `vendor_sysfs_qcom_battery`, psy battery/usb write nodes and
  `hal_charger_service` (service_manager add) to the zz sepolicy set,
  mirroring the `hal_micharge_default` rules of the stock vendor policy.

## TODO

- Calibrate `getPsyChargeTech`/`getPsyFastChgType` enums and the
  `getChargerControl` string format against `oplus-services.jar` callers.
- Trace `setPsySlowChgEn`/`setPsyMmiChgEn` callers before wiring
  `input_suspend`.
- Implement `getBattGaugeInfo`/`getChgConfig`/`getPowerbankInfo`
  string formats (parse the framework-side consumers).
- Replace the V3 transplant in the vermeer tree once this is validated.
