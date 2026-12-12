#!/bin/sh
# Build the face proxy shim and assemble the release artifacts + odm
# install kit. Run from the repository root.
set -eu
cd "$(dirname "$0")/.."

NDK="${ANDROID_NDK_HOME:-/run/media/xendr4x/data/mio/redmik70-os4/ndk-dl/android-ndk-r26b}"
CLANG="$NDK/toolchains/llvm/prebuilt/linux-x86_64/bin/clang++"
"$CLANG" --version >/dev/null 2>&1 || {
    NDK=/run/media/xendr4x/data/mio/redmik70-os4/ndk-dl/android-ndk-r26b
    CLANG="$NDK/toolchains/llvm/prebuilt/linux-x86_64/bin/clang++"
}

SVC=android.hardware.biometrics.face-aidl-service
DIST=dist/face-v1.0.0
rm -rf "$DIST"
mkdir -p "$DIST/odm/bin/hw"

"$CLANG" --target=aarch64-linux-android33 \
    -std=c++20 -O2 -Wall -Wextra -Werror -fPIE -pie -fno-exceptions \
    -ffunction-sections -fdata-sections -static-libstdc++ \
    -Wl,--gc-sections -s \
    faced/faced.cpp -lbinder_ndk -llog -ldl -o "$DIST/$SVC"

# odm install kit. NOTE: for a true odm install the stock HAL binary
# must also be present as face-aidl-real next to the shim (the
# KernelSU module copies it aside automatically at boot).
cp "$DIST/$SVC" "$DIST/odm/bin/hw/$SVC"
cp packaging/odm_file_contexts.frag "$DIST/odm_file_contexts"
cp packaging/odm_fs_config.frag "$DIST/odm_fs_config"
(cd "$DIST" && zip -qr ../coloros17-xiaomi-face-odm.zip odm odm_file_contexts odm_fs_config)

(cd "$DIST" && sha256sum "$SVC" > SHA256SUMS)
echo "built $DIST (shim binary, $DIST/../coloros17-xiaomi-face-odm.zip)"
