#!/bin/sh
# Build the cryptoeng HAL from the pinned upstream source and
# package the KernelSU module. Linux port of upstream's
# tools/build-cryptoeng.ps1 (NDK clang, link-only binder/log stubs).
set -eu
cd "$(dirname "$0")"

UPSTREAM_URL="https://github.com/nischay12089/Native-cryptoeng-hal-service.git"
UPSTREAM_COMMIT="96a4f21e847e8017fcaa28d5482c7436d6d17b52"
SRC="${SRC:-/tmp/opencode/Native-cryptoeng-hal-service}"
if [ ! -d "$SRC/cryptoeng" ]; then
    rm -rf "$SRC"
    git clone -q "$UPSTREAM_URL" "$SRC"
fi
git -C "$SRC" checkout -q -f "$UPSTREAM_COMMIT"

TC="${TC:-/run/media/xendr4x/data/mio/redmik70-os4/ndk-dl/android-ndk-r26b/toolchains/llvm/prebuilt/linux-x86_64/bin}"
OUT="dist/cryptoeng-module.zip"
STAGE="dist/stage"
rm -rf "$STAGE"
mkdir -p "$STAGE" "dist" "$SRC/out/stubs"
for lib in libbinder_ndk liblog; do
    "$TC/clang" --target=aarch64-linux-android34 -shared -nostdlib \
        "-Wl,-soname,$lib.so" "-Wl,--version-script=$SRC/tools/stubs/$lib.map.txt" \
        "$SRC/tools/stubs/$lib.c" -o "$SRC/out/stubs/$lib.so"
done
FLAGS="--target=aarch64-linux-android34 -std=c++17 -O2 -Wall -Wextra -Werror -I$SRC/third_party/libbinder_ndk_cpp/include -I$SRC/ndkstubs -I$SRC/common -static-libstdc++ -fstack-protector-strong -Wl,-z,relro,-z,now -Wl,-z,max-page-size=16384"
"$TC/clang++" $FLAGS \
    "$SRC/cryptoeng/CryptoengHal.cpp" \
    "$SRC/ndkstubs/aidl/vendor/oplus/hardware/cryptoeng/ICryptoeng.cpp" \
    "$SRC/cryptoeng/service.cpp" \
    -L"$SRC/out/stubs" -lbinder_ndk -llog \
    -o "$STAGE/vendor.oplus.hardware.cryptoeng@1.0-service"
"$TC/clang++" $FLAGS \
    "$SRC/cryptoeng/CryptoengHal.cpp" \
    "$SRC/ndkstubs/aidl/vendor/oplus/hardware/cryptoeng/ICryptoeng.cpp" \
    "$SRC/cryptoeng/tests/PmsTest.cpp" \
    -L"$SRC/out/stubs" -lbinder_ndk -llog \
    -o "$STAGE/cryptoeng_contract_test"
chmod 755 "$STAGE/vendor.oplus.hardware.cryptoeng@1.0-service"

cp ksu-module/module.prop ksu-module/post-fs-data.sh ksu-module/service.sh \
   ksu-module/vendor.oplus.hardware.cryptoeng@1.0-service.rc \
   ksu-module/manifest_oplus_cryptoeng.xml "$STAGE/"
chmod 755 "$STAGE"/*.sh

rm -f "$OUT"
(cd "$STAGE" && zip -qr "../../$OUT" .)
echo "built $OUT"
