#!/system/bin/sh
MODDIR=${0%/*}
# Keep this DSU image as the default boot target (see other modules).
if [ "$(getprop ro.gsid.image_running)" = "1" ] && [ ! -f "$MODDIR/no-dsu-autoboot" ]; then
    gsi_tool enable >/dev/null 2>&1
fi

# Start the cryptoeng HAL as the system user (its store files must
# stay system-owned for the integrated init service later).
HALBIN=/odm/bin/hw/vendor.oplus.hardware.cryptoeng@1.0-service
if [ ! -s "$HALBIN" ]; then
    # Fallback: the system user cannot traverse /data/adb, so stage
    # a world-accessible copy instead of exec'ing from the module dir.
    cp "$MODDIR/vendor.oplus.hardware.cryptoeng@1.0-service" /data/local/tmp/cryptoeng-svc 2>/dev/null
    HALBIN=/data/local/tmp/cryptoeng-svc
fi
chmod 755 "$HALBIN" 2>/dev/null
pgrep -f vendor.oplus.hardware.cryptoeng@1.0-service >/dev/null 2>&1 || \
    setsid su system -c "exec $HALBIN" \
        >/data/local/tmp/cryptoeng-hal.log 2>&1 &
