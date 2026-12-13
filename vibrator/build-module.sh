#!/bin/sh
# Build the O-Haptics bridge from the upstream source (pinned commit)
# and package the KernelSU module. Run from anywhere.
set -eu
cd "$(dirname "$0")"

UPSTREAM_URL="https://github.com/nischay12089/Oplus-vibrator-feature.git"
UPSTREAM_COMMIT="29c10383f70ce6a786487017eb671e9491f184a5"
SRC="${SRC:-/tmp/opencode/Oplus-vibrator-feature}"
if [ ! -d "$SRC/tools/oplus_vibrator" ]; then
    rm -rf "$SRC"
    git clone -q "$UPSTREAM_URL" "$SRC"
fi
git -C "$SRC" checkout -q -f "$UPSTREAM_COMMIT"
# Local patches on top of the pinned upstream bridge (gain boost).
git -C "$SRC" apply "$PWD/patches/bridge-gain.patch"

TC="${TC:-/run/media/xendr4x/data/mio/redmik70-os4/ndk-dl/android-ndk-r26b/toolchains/llvm/prebuilt/linux-x86_64/bin}"
CXX="${TC}/clang++"
OUT="dist/oplus-vibrator-module.zip"
STAGE="dist/stage"
rm -rf "$STAGE"
mkdir -p "$STAGE/firmware" "dist"
cp ksu-module/module.prop ksu-module/post-fs-data.sh ksu-module/service.sh \
   ksu-module/vendor.oplus.vibrator-service.rc "$STAGE/"
cp -r ksu-module/permissions "$STAGE/"
cp "$SRC"/out/rom/odm/firmware/*.bin "$STAGE/firmware/"

"$CXX" --target=aarch64-linux-android33 -std=c++17 -O2 -fPIE -pie \
    -Wall -Wno-unused-parameter -static-libstdc++ \
    -Wl,-z,max-page-size=16384 -Wl,--no-undefined -s \
    -o "$STAGE/vendor.oplus.vibrator-service" \
    "$SRC/tools/oplus_vibrator/vibrator_service.cpp" \
    -lbinder_ndk -llog -ldl
chmod 755 "$STAGE/vendor.oplus.vibrator-service" "$STAGE"/*.sh

rm -f "$OUT"
(cd "$STAGE" && zip -qr "../../$OUT" .)
echo "built $OUT"
