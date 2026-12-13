#!/system/bin/sh
MODDIR=${0%/*}

# Install the cryptoeng HAL under its original OPlus path via
# tmpfs+overlayfs (odm is read-only): /odm/bin/hw gets the service
# binary, /odm/etc/init its rc, /odm/etc/vintf/manifest the AIDL
# fragment. service.sh prepares the PMS store dir and launches
# the binary as the system user.
mkdir -p /data/local/tmp/halroot_cryptoeng
mount -t tmpfs tmpfs /data/local/tmp/halroot_cryptoeng 2>/dev/null
# Single-file bind mounts (a third overlay on the already-stacked
# /odm/bin/hw and /odm/etc/init overlay piles of the aod/dt2w
# modules fails to mount; bind mounts stack independently).
touch /odm/bin/hw/vendor.oplus.hardware.cryptoeng@1.0-service 2>/dev/null
mount --bind "$MODDIR/vendor.oplus.hardware.cryptoeng@1.0-service" \
    /odm/bin/hw/vendor.oplus.hardware.cryptoeng@1.0-service 2>/dev/null
chmod 755 /odm/bin/hw/vendor.oplus.hardware.cryptoeng@1.0-service 2>/dev/null

touch /odm/etc/init/vendor.oplus.hardware.cryptoeng@1.0-service.rc 2>/dev/null
mount --bind "$MODDIR/vendor.oplus.hardware.cryptoeng@1.0-service.rc" \
    /odm/etc/init/vendor.oplus.hardware.cryptoeng@1.0-service.rc 2>/dev/null

if [ -d /odm/etc/vintf/manifest ]; then
    mkdir -p /data/local/tmp/halroot_cryptoeng/vtf_upper /data/local/tmp/halroot_cryptoeng/vtf_work
    cp "$MODDIR/manifest_oplus_cryptoeng.xml" \
       /data/local/tmp/halroot_cryptoeng/vtf_upper/ 2>/dev/null
    mount -t overlay overlay \
        -o lowerdir=/odm/etc/vintf/manifest,upperdir=/data/local/tmp/halroot_cryptoeng/vtf_upper,workdir=/data/local/tmp/halroot_cryptoeng/vtf_work \
        /odm/etc/vintf/manifest 2>/dev/null
fi

# PMS store dir, system-owned (the service runs as system; a
# root-created store would be unusable after an image rebuild
# launches the service as system from the rc).
mkdir -p /data/vendor/cryptoeng 2>/dev/null
chown system:system /data/vendor/cryptoeng 2>/dev/null
chmod 0700 /data/vendor/cryptoeng 2>/dev/null
chown system:system /data/vendor/cryptoeng/pms_store 2>/dev/null
chmod 0600 /data/vendor/cryptoeng/pms_store 2>/dev/null
chown system:system /data/vendor/cryptoeng/pms_store.seed 2>/dev/null
chmod 0600 /data/vendor/cryptoeng/pms_store.seed 2>/dev/null
exit 0
