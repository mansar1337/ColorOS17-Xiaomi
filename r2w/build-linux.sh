#!/bin/sh
# Build sensors.r2wbridge.so (Multi-HAL sub-HAL) and r2w-bridged
# (feeder daemon) for vermeer, then package the KernelSU module zip.
#
# Sources in this directory are ours; the AOSP generated headers and
# the libc++ ABI shim come from a checkout of the base project:
#   https://github.com/nischay12089/oplus-sensor-bridge
# (only its aosp/ + sysroot/libcxx_abi header trees are used).
#
# Usage: build-linux.sh [path-to-oplus-sensor-bridge-checkout]
# Env: BRIDGE_SRC (default ../oplus-sensor-bridge),
#      TREE (default /run/media/xendr4x/data/mio/redmik70-os4),
#      NDK (default $TREE/ndk-dl/android-ndk-r26b)
set -eu
cd "$(dirname "$0")"

BRIDGE_SRC="${1:-${BRIDGE_SRC:-../oplus-sensor-bridge}}"
TREE="${TREE:-/run/media/xendr4x/data/mio/redmik70-os4}"
NDK="${NDK:-$TREE/ndk-dl/android-ndk-r26b}"
CXX="$NDK/toolchains/llvm/prebuilt/linux-x86_64/bin/clang++"
OUT="$PWD/out"
mkdir -p "$OUT" "$BRIDGE_SRC/sysroot/vendor_lib64"

# Vendor libraries the sub-HAL links against, pulled from the stock
# vendor image in the tree (core libs live in its system image).
for l in android.hardware.sensors@1.0.so android.hardware.sensors@2.0.so \
         android.hardware.sensors@2.1.so android.hardware.sensors@2.0-ScopedWakelock.so; do
    [ -f "$BRIDGE_SRC/sysroot/vendor_lib64/$l" ] || \
        cp "$TREE/vendor/lib64/$l" "$BRIDGE_SRC/sysroot/vendor_lib64/$l"
done
for l in libc++.so libutils.so libhidlbase.so libcutils.so liblog.so; do
    [ -f "$BRIDGE_SRC/sysroot/vendor_lib64/$l" ] || \
        cp "$TREE/system/system/lib64/$l" "$BRIDGE_SRC/sysroot/vendor_lib64/$l"
done

AOSP="$BRIDGE_SRC/aosp"
GEN="$AOSP/v30/generated-headers"
INC="-I$PWD/common -I$AOSP/multihal/include \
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
# vendor HIDL libs.
$CXX --target=aarch64-linux-android34 -std=c++17 -O2 -fPIC -shared \
    -fno-rtti -fno-exceptions -fvisibility=hidden -Wall \
    -Wno-unused-parameter -Wno-inconsistent-missing-override \
    -isystem "$BRIDGE_SRC/sysroot/libcxx_abi" $INC \
    -nostdlib++ -L"$BRIDGE_SRC/sysroot/vendor_lib64" \
    -Wl,--allow-shlib-undefined -Wl,-soname,sensors.r2wbridge.so \
    -Wl,--no-undefined \
    "$PWD/hal/r2w_subhal.cpp" \
    -l:libc++.so -l:libutils.so -l:libhidlbase.so -l:libcutils.so \
    -l:liblog.so -l:android.hardware.sensors@1.0.so \
    -l:android.hardware.sensors@2.0.so -l:android.hardware.sensors@2.1.so \
    -l:android.hardware.sensors@2.0-ScopedWakelock.so \
    -o "$OUT/sensors.r2wbridge.so"

# Daemon: Rust feeder (NDK sensor API via libandroid).
export ANDROID_NDK_HOME="${ANDROID_NDK_HOME:-/opt/android-ndk}"
export CARGO_TARGET_DIR="$PWD/target"
cargo build --manifest-path "$PWD/daemon-rs/Cargo.toml" \
    --target aarch64-linux-android --release
cp "$CARGO_TARGET_DIR/aarch64-linux-android/release/r2w-bridged" "$OUT/r2w-bridged"

echo "built $OUT/sensors.r2wbridge.so and $OUT/r2w-bridged"
echo "concept/base: https://github.com/nischay12089/oplus-sensor-bridge"
