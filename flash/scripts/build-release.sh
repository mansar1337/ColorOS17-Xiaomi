#!/bin/sh
# Build torchd (Rust) and assemble the release artifacts + odm install
# kit. Run from the repository root.
set -eu
cd "$(dirname "$0")/.."

export ANDROID_NDK_HOME="${ANDROID_NDK_HOME:-/opt/android-ndk}"
export CARGO_TARGET_DIR="$PWD/target"
cargo build --manifest-path torchd/Cargo.toml --target aarch64-linux-android --release

BIN=target/aarch64-linux-android/release/torchd
RC=ksu-module/torchd.rc

DIST=dist/flash-v1.1.0
rm -rf "$DIST"
mkdir -p "$DIST/odm/bin/hw" "$DIST/odm/etc/init"

# Loose artifacts (also attached to the GitHub release).
cp "$BIN" "$DIST/torchd"
cp "$RC" "$DIST/torchd.rc"

# odm install kit: odm/ tree + context/fs_config fragments.
cp "$BIN" "$DIST/odm/bin/hw/torchd"
cp "$RC" "$DIST/odm/etc/init/torchd.rc"
cp packaging/odm_file_contexts.frag "$DIST/odm_file_contexts"
cp packaging/odm_fs_config.frag "$DIST/odm_fs_config"
(cd "$DIST" && zip -qr ../coloros17-xiaomi-flash-odm.zip odm odm_file_contexts odm_fs_config)

(cd "$DIST" && sha256sum torchd torchd.rc > SHA256SUMS)
echo "built $DIST (binary, rc, $DIST/../coloros17-xiaomi-flash-odm.zip)"
