#!/bin/sh
# Build the OPlus charger HAL (AIDL V12 server for Xiaomi vermeer hardware).
# Requires an NDK with binder_ndk headers (r26b known good) and
# libbinder_ndk.so (pulled from a device if not present in hal/lib/).
set -e
cd "$(dirname "$0")"

NDK="${ANDROID_NDK_HOME:-/run/media/xendr4x/data/mio/redmik70-os4/ndk-dl/android-ndk-r26b}"
CXX="$NDK/toolchains/llvm/prebuilt/linux-x86_64/bin/clang++"
SYSROOT="$NDK/toolchains/llvm/prebuilt/linux-x86_64/sysroot"

mkdir -p lib
if [ ! -f lib/libbinder_ndk.so ]; then
    if command -v adb >/dev/null 2>&1; then
        adb pull /system/lib64/libbinder_ndk.so lib/libbinder_ndk.so
    else
        echo "lib/libbinder_ndk.so missing and adb unavailable" >&2
        exit 1
    fi
fi

"$CXX" --target=aarch64-linux-android33 --sysroot="$SYSROOT" \
    -O2 -fPIE -pie -Wall -Wextra \
    -o charger-hal main.cpp \
    -Llib -lbinder_ndk -llog

echo "built: charger-hal"
