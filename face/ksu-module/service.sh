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
# No process to launch here: init starts the shim through the stock
# vendor.face-default service (the overlay in post-fs-data.sh puts
# the shim binary at the stock HAL path, next to face-aidl-real,
# the stock binary copied aside by the same script).
exit 0
