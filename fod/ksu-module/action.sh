#!/system/bin/sh
MODDIR=${0%/*}
# Toggle DSU autoboot (see service.sh). Disabling also disarms the
# pending DSU boot; reboot afterwards to boot the stock system.
if [ -f "$MODDIR/no-dsu-autoboot" ]; then
    rm -f "$MODDIR/no-dsu-autoboot"
    echo "DSU autoboot enabled: DSU stays the default boot target"
else
    touch "$MODDIR/no-dsu-autoboot"
    gsi_tool disable >/dev/null 2>&1
    echo "DSU autoboot disabled: next reboot boots the stock system"
fi
