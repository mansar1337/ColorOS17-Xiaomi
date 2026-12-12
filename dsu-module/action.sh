#!/system/bin/sh
MODDIR=${0%/*}
if [ "$(getprop ro.gsid.image_running)" = "1" ]; then
    # In DSU: opt out of autoboot, disable the DSU image for the
    # next boot, and reboot into stock.
    mkdir -p /data/adb 2>/dev/null
    touch /data/adb/dsu-no-autoboot "$MODDIR/no-dsu-autoboot" 2>/dev/null
    gsi_tool disable
    echo "DSU autoboot off: rebooting to stock..."
    sleep 2
    reboot
else
    # In stock: clear any opt-out, enable the DSU image as the
    # next (and, via service.sh in DSU, permanent) boot target,
    # and reboot into it.
    rm -f /data/adb/dsu-no-autoboot "$MODDIR/no-dsu-autoboot" 2>/dev/null
    gsi_tool enable
    echo "DSU enabled: rebooting into DSU..."
    sleep 2
    reboot
fi
