#!/system/bin/sh
MODDIR=${0%/*}
# Keep this DSU image as the default boot target (see other modules).
if [ "$(getprop ro.gsid.image_running)" = "1" ] && [ ! -f "$MODDIR/no-dsu-autoboot" ]; then
    gsi_tool enable >/dev/null 2>&1
fi

# Start the OPlus vibrator bridge from its original OPlus path
# (installed by post-fs-data.sh overlays, or directly from the
# module dir). The bridge waits for the stock Xiaomi HAL, takes
# over IVibrator/default and keeps Xiaomi's HAL as its backend.
HALBIN=/odm/bin/hw
[ -x "$HALBIN/vendor.oplus.vibrator-service" ] || HALBIN="$MODDIR"
[ -x "$HALBIN/vendor.oplus.vibrator-service" ] || chmod 755 "$HALBIN/vendor.oplus.vibrator-service" 2>/dev/null
pgrep -f vendor.oplus.vibrator-service >/dev/null 2>&1 || \
    nohup "$HALBIN/vendor.oplus.vibrator-service" \
        >/data/local/tmp/vibrator-bridge.log 2>&1 &

# system_server cached the stock Xiaomi binder for IVibrator/default
# at boot, before this late_start launch; it only picks up the
# bridge after a framework restart. Restart zygote once per boot
# (the late_start trigger does not re-fire afterwards). Once the
# bridge is integrated into the DSU image as a class-hal service
# this restart is unnecessary and the module can be removed.
sleep 3
setprop ctl.restart zygote
