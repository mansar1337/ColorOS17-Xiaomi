#!/system/bin/sh
MODDIR=${0%/*}
# In DSU: keep the DSU image as the default boot target. The
# gsi_tool enable flag is consumed by the boot that uses it, so
# re-arm it on every DSU boot. Opt out with the module Action
# button (creates the no-autoboot flags and reboots to stock).
# In stock this does nothing (no auto-reboot loops): use the
# Action button to enable the DSU image and boot into it.
if [ "$(getprop ro.gsid.image_running)" = "1" ]; then
    if [ ! -f /data/adb/dsu-no-autoboot ] && [ ! -f "$MODDIR/no-dsu-autoboot" ]; then
        i=0
        while [ $i -lt 15 ]; do
            gsi_tool enable >/dev/null 2>&1 && break
            i=$((i + 1))
            sleep 2
        done
    fi
fi
exit 0
