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

# Start torchd from its /odm/bin/hw path (installed by
# post-fs-data.sh overlays, or directly from the module dir). The
# restart loop covers a daemon exit; a second instance is blocked
# by the pgrep guard.
HALBIN=/odm/bin/hw
[ -x "$HALBIN/torchd" ] || HALBIN="$MODDIR"
pgrep -f "torchd daemon" >/dev/null 2>&1 || \
    nohup sh -c 'while true; do "$0" daemon; sleep 5; done' "$HALBIN/torchd" \
        >/data/local/tmp/torchd.log 2>&1 &
