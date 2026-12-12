#!/system/bin/sh
MODDIR=${0%/*}

# Magic-mount overlaying is not applied by this KSU build in DSU,
# so install the bridge sub-HAL explicitly: generated hals.conf
# (bridge first) bind-mounted over the stock one, and the sub-HAL
# .so via a tmpfs overlay on /vendor/lib64. The rfsa/adsp submount
# that the overlay would hide is re-mounted on top afterwards.
mount --bind "$MODDIR/system/vendor/etc/sensors/hals.conf" \
    /vendor/etc/sensors/hals.conf 2>/dev/null
restorecon /vendor/etc/sensors/hals.conf 2>/dev/null

mkdir -p /data/local/tmp/r2w-root
mount -t tmpfs tmpfs /data/local/tmp/r2w-root 2>/dev/null
mkdir -p /data/local/tmp/r2w-root/upper /data/local/tmp/r2w-root/work
cp "$MODDIR/system/vendor/lib64/sensors.r2wbridge.so" \
   /data/local/tmp/r2w-root/upper/ 2>/dev/null
chmod 0644 /data/local/tmp/r2w-root/upper/sensors.r2wbridge.so 2>/dev/null
mount -t overlay overlay \
    -o lowerdir=/vendor/lib64,upperdir=/data/local/tmp/r2w-root/upper,workdir=/data/local/tmp/r2w-root/work \
    /vendor/lib64 2>/dev/null
restorecon /vendor/lib64/sensors.r2wbridge.so 2>/dev/null

# Restore the rfsa/adsp submount hidden by the library overlay
# (same lowerdirs the platform mount used).
mkdir -p /vendor/lib64/rfsa/adsp 2>/dev/null
mount -t overlay overlay \
    -o lowerdir=/odm/mount/camera/lib/rfsa/adsp/:/vendor/lib64/rfsa/adsp \
    /vendor/lib64/rfsa/adsp 2>/dev/null
exit 0
