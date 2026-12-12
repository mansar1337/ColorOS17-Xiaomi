#!/bin/sh
# Build the displaypanel HAL binary and assemble the release
# artifacts + odm install kit. Run from the repository root.
set -eu
cd "$(dirname "$0")/.."

export ANDROID_NDK_HOME="${ANDROID_NDK_HOME:-/opt/android-ndk}"
cargo build --target aarch64-linux-android --release

BIN=target/aarch64-linux-android/release/displaypanel-service
SVC=vendor.oplus.hardware.displaypanelfeature@1.0-service
RC=ksu-module/vendor.oplus.hardware.displaypanelfeature@1.0-service.rc
MANIFEST=packaging/manifest_oplus_displaypanelfeature.xml

DIST=dist/aod-v1.0.0
rm -rf "$DIST"
mkdir -p "$DIST/odm/bin/hw" "$DIST/odm/etc/init" "$DIST/odm/etc/vintf/manifest"

# Loose artifacts (also attached to the GitHub release).
cp "$BIN" "$DIST/$SVC"
cp "$RC" "$DIST/$SVC.rc"
cp "$MANIFEST" "$DIST/"

# odm install kit: odm/ tree + context/fs_config fragments.
cp "$BIN" "$DIST/odm/bin/hw/$SVC"
cp "$RC" "$DIST/odm/etc/init/$SVC.rc"
cp "$MANIFEST" "$DIST/odm/etc/vintf/manifest/"
cp packaging/odm_file_contexts.frag "$DIST/odm_file_contexts"
cp packaging/odm_fs_config.frag "$DIST/odm_fs_config"
(cd "$DIST" && zip -qr ../coloros17-xiaomi-aod-odm.zip odm odm_file_contexts odm_fs_config)

(cd "$DIST" && sha256sum "$SVC" "$SVC.rc" manifest_oplus_displaypanelfeature.xml > SHA256SUMS)
echo "built $DIST (binary, rc, manifest, $DIST/../coloros17-xiaomi-aod-odm.zip)"
