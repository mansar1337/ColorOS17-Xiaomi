#!/system/bin/sh
MODDIR=${0%/*}

# Install the OPlus vibrator bridge under its original path via
# tmpfs+overlayfs (odm is read-only): /odm/bin/hw gets the bridge
# binary, /odm/etc/init its rc (kept for vendor drop-in fidelity;
# init already parsed rc files by the time post-fs-data runs, and
# service.sh launches the binary), and /odm/firmware gets the
# OnePlus waveform library merged over the Xiaomi RTP files
# (overlay upper wins on name collisions).
mkdir -p /data/local/tmp/halroot_vib
mount -t tmpfs tmpfs /data/local/tmp/halroot_vib 2>/dev/null
mkdir -p /data/local/tmp/halroot_vib/bin_upper /data/local/tmp/halroot_vib/bin_work
cp "$MODDIR/vendor.oplus.vibrator-service" \
   /data/local/tmp/halroot_vib/bin_upper/ 2>/dev/null
chmod 755 /data/local/tmp/halroot_vib/bin_upper/* 2>/dev/null
mount -t overlay overlay \
    -o lowerdir=/odm/bin/hw,upperdir=/data/local/tmp/halroot_vib/bin_upper,workdir=/data/local/tmp/halroot_vib/bin_work \
    /odm/bin/hw 2>/dev/null

mkdir -p /data/local/tmp/halroot_vib/init_upper /data/local/tmp/halroot_vib/init_work
cp "$MODDIR/vendor.oplus.vibrator-service.rc" \
   /data/local/tmp/halroot_vib/init_upper/ 2>/dev/null
mount -t overlay overlay \
    -o lowerdir=/odm/etc/init,upperdir=/data/local/tmp/halroot_vib/init_upper,workdir=/data/local/tmp/halroot_vib/init_work \
    /odm/etc/init 2>/dev/null

if [ -d /my_product/etc/permissions ]; then
    mkdir -p /data/local/tmp/halroot_vib/perm_upper /data/local/tmp/halroot_vib/perm_work
    cp "$MODDIR/permissions/oplus.feature.android.xml" \
       /data/local/tmp/halroot_vib/perm_upper/ 2>/dev/null
    mount -t overlay overlay \
        -o lowerdir=/my_product/etc/permissions,upperdir=/data/local/tmp/halroot_vib/perm_upper,workdir=/data/local/tmp/halroot_vib/perm_work \
        /my_product/etc/permissions 2>/dev/null
fi

if [ -d /odm/firmware ]; then
    mkdir -p /data/local/tmp/halroot_vib/fw_upper /data/local/tmp/halroot_vib/fw_work
    cp "$MODDIR"/firmware/*.bin /data/local/tmp/halroot_vib/fw_upper/ 2>/dev/null
    chcon -R u:object_r:vendor_firmware_file:s0 /data/local/tmp/halroot_vib/fw_upper 2>/dev/null
    mount -t overlay overlay \
        -o lowerdir=/odm/firmware,upperdir=/data/local/tmp/halroot_vib/fw_upper,workdir=/data/local/tmp/halroot_vib/fw_work \
        /odm/firmware 2>/dev/null
fi
exit 0
