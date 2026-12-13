#!/system/bin/sh
MODDIR=${0%/*}
# Keep this DSU image as the default boot target (see other modules).
if [ "$(getprop ro.gsid.image_running)" = "1" ] && [ ! -f "$MODDIR/no-dsu-autoboot" ]; then
    gsi_tool enable >/dev/null 2>&1
fi
# This module's id sorts last (zz_*), so by the time this runs every
# other module has launched its daemons (under the permissive boot
# window the kernel cmdline mandates) and sepolicy.rule is applied.
# Flip to enforcing for the rest of the boot.
setenforce 1
