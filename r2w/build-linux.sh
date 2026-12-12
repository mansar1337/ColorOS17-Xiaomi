#!/bin/sh
# Rebuild oplus-sensor-bridge binaries for vermeer from the upstream
# sources: https://github.com/nischay12089/oplus-sensor-bridge
#
# Usage: src-build.sh [path-to-oplus-sensor-bridge-checkout]
# Defaults: BRIDGE_SRC=../oplus-sensor-bridge (sibling checkout),
# TREE=/run/media/xendr4x/data/mio/redmik70-os4 (vendor libs source),
# NDK r26b from the tree's ndk-dl.
set -eu
cd "$(dirname "$0")"

BRIDGE_SRC="${1:-${BRIDGE_SRC:-../oplus-sensor-bridge}}"
TREE="${TREE:-/run/media/xendr4x/data/mio/redmik70-os4}"
NDK="${NDK:-$TREE/ndk-dl/android-ndk-r26b}"
CXX="$NDK/toolchains/llvm/prebuilt/linux-x86_64/bin/clang++"
OUT="$PWD/out"
mkdir -p "$OUT" "$BRIDGE_SRC/sysroot/vendor_lib64"

# Vendor libraries the sub-HAL links against (not shipped in the
# upstream repo): sensors HIDL libs from the device vendor image,
# core libs from the tree's system image.
for l in android.hardware.sensors@1.0.so android.hardware.sensors@2.0.so \
         android.hardware.sensors@2.1.so android.hardware.sensors@2.0-ScopedWakelock.so; do
    [ -f "$BRIDGE_SRC/sysroot/vendor_lib64/$l" ] || \
        adb pull "/vendor/lib64/$l" "$BRIDGE_SRC/sysroot/vendor_lib64/$l" >/dev/null
done
for l in libc++.so libutils.so libhidlbase.so libcutils.so liblog.so; do
    [ -f "$BRIDGE_SRC/sysroot/vendor_lib64/$l" ] || \
        cp "$TREE/system/system/lib64/$l" "$BRIDGE_SRC/sysroot/vendor_lib64/$l"
done

AOSP="$BRIDGE_SRC/aosp"
GEN="$AOSP/v30/generated-headers"
INC="-I$BRIDGE_SRC/common -I$AOSP/multihal/include \
-I$GEN/hardware/interfaces/sensors/1.0/android.hardware.sensors@1.0_genc++_headers/gen \
-I$GEN/hardware/interfaces/sensors/2.0/android.hardware.sensors@2.0_genc++_headers/gen \
-I$GEN/hardware/interfaces/sensors/2.1/android.hardware.sensors@2.1_genc++_headers/gen \
-I$GEN/system/libhidl/transport/base/1.0/android.hidl.base@1.0_genc++_headers/gen \
-I$GEN/system/libhidl/transport/manager/1.0/android.hidl.manager@1.0_genc++_headers/gen \
-I$AOSP/v30/system/libhidl/base/include \
-I$AOSP/v30/system/libhidl/transport/include \
-I$AOSP/v30/system/libfmq/include \
-I$AOSP/v30/system/core/libutils/include \
-I$AOSP/v30/system/core/libcutils/include \
-I$AOSP/v30/system/core/liblog/include_vndk \
-I$AOSP/v30/system/core/libsystem/include \
-I$AOSP/v30/system/core/base/include"

# Sub-HAL: must match the platform C++ ABI (std::__1, no RTTI) of the
# vendor HIDL libs, same flags as upstream build.sh.
$CXX --target=aarch64-linux-android34 -std=c++17 -O2 -fPIC -shared \
    -fno-rtti -fno-exceptions -fvisibility=hidden -Wall \
    -Wno-unused-parameter -Wno-inconsistent-missing-override \
    -isystem "$BRIDGE_SRC/sysroot/libcxx_abi" $INC \
    -nostdlib++ -L"$BRIDGE_SRC/sysroot/vendor_lib64" \
    -Wl,--allow-shlib-undefined -Wl,-soname,sensors.oplusbridge.so \
    -Wl,--no-undefined \
    "$BRIDGE_SRC/hal/OplusBridgeSubHal.cpp" \
    -l:libc++.so -l:libutils.so -l:libhidlbase.so -l:libcutils.so \
    -l:liblog.so -l:android.hardware.sensors@1.0.so \
    -l:android.hardware.sensors@2.0.so -l:android.hardware.sensors@2.1.so \
    -l:android.hardware.sensors@2.0-ScopedWakelock.so \
    -o "$OUT/sensors.oplusbridge.so"

# Daemon (plain NDK flavour used on device; the .vendor panel
# flavour is upstream's BRIDGE_PANEL_FEATURE build, not needed here).
$CXX --target=aarch64-linux-android34 -std=c++17 -O2 -fPIE -pie \
    -static-libstdc++ -Wall -Wno-unused-parameter \
    -I"$BRIDGE_SRC/common" \
    "$BRIDGE_SRC/daemon/oplus_sensor_bridged.cpp" -landroid \
    -o "$OUT/oplus-sensor-bridged"

echo "built $OUT/sensors.oplusbridge.so and $OUT/oplus-sensor-bridged"
echo "base: https://github.com/nischay12089/oplus-sensor-bridge"
