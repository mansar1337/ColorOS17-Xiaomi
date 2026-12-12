#!/system/bin/sh
MODDIR=${0%/*}
# Keep this DSU image as the default boot target: the gsi_tool enable
# flag is consumed by the boot that uses it, so re-arm it on every
# DSU boot. In the stock system this does nothing (image_running=0),
# so stock stays sticky once the user switches back.
# Opt out: create "$MODDIR/no-dsu-autoboot" (or use the module action
# in KernelSU Manager), run `gsi_tool disable`, then reboot.
if [ "$(getprop ro.gsid.image_running)" = "1" ] && [ ! -f "$MODDIR/no-dsu-autoboot" ]; then
    gsi_tool enable >/dev/null 2>&1
fi

# Start the HAL services from their original OPlus paths (installed
# by post-fs-data.sh overlays, or directly from the module dir).
HALBIN=/odm/bin/hw
[ -x "$HALBIN/vendor.oplus.hardware.displaypanelfeature@1.0-service" ] || HALBIN="$MODDIR"
pgrep -f displaypanelfeature@1.0-service >/dev/null 2>&1 || \
    nohup "$HALBIN/vendor.oplus.hardware.displaypanelfeature@1.0-service" \
        >/data/local/tmp/displaypanel-hal.log 2>&1 &
pgrep -f vendor-oplus-hardware-touch-V2-service >/dev/null 2>&1 || \
    nohup "$HALBIN/vendor-oplus-hardware-touch-V2-service" \
        >/data/local/tmp/touch-hal.log 2>&1 &
