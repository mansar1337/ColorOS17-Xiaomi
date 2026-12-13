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

# Start the displaypanel HAL from its original OPlus path (installed
# by post-fs-data.sh overlays, or directly from the module dir).
# The image rc may already run it as `system`; a system-uid native
# process cannot write secure settings (see src/aod_settings.rs),
# so restart it as root from here. On images whose rc already says
# `user root` this stop+relaunch is a harmless no-op identity-wise.
HALBIN=/odm/bin/hw
[ -x "$HALBIN/vendor.oplus.hardware.displaypanelfeature@1.0-service" ] || HALBIN="$MODDIR"
stop displaypanelfeature-1-0 >/dev/null 2>&1
i=0
while pgrep -f displaypanelfeature@1.0-service >/dev/null 2>&1 && [ $i -lt 10 ]; do
    sleep 1
    i=$((i + 1))
done
pgrep -f displaypanelfeature@1.0-service >/dev/null 2>&1 || \
    nohup "$HALBIN/vendor.oplus.hardware.displaypanelfeature@1.0-service" \
        >/data/local/tmp/displaypanel-hal.log 2>&1 &
