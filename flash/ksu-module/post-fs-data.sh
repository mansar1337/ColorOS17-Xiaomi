#!/system/bin/sh
MODDIR=${0%/*}

# Install torchd under /odm/bin/hw via tmpfs+overlayfs (odm is
# read-only), with its init rc alongside for vendor drop-in form.
# service.sh launches it (init already parsed rc files by the time
# post-fs-data runs).
mkdir -p /data/local/tmp/torchroot
mount -t tmpfs tmpfs /data/local/tmp/torchroot 2>/dev/null
mkdir -p /data/local/tmp/torchroot/bin_upper /data/local/tmp/torchroot/bin_work
cp "$MODDIR/torchd" /data/local/tmp/torchroot/bin_upper/ 2>/dev/null
chmod 755 /data/local/tmp/torchroot/bin_upper/* 2>/dev/null
mount -t overlay overlay \
    -o lowerdir=/odm/bin/hw,upperdir=/data/local/tmp/torchroot/bin_upper,workdir=/data/local/tmp/torchroot/bin_work \
    /odm/bin/hw 2>/dev/null

mkdir -p /data/local/tmp/torchroot/init_upper /data/local/tmp/torchroot/init_work
cp "$MODDIR/torchd.rc" /data/local/tmp/torchroot/init_upper/ 2>/dev/null
mount -t overlay overlay \
    -o lowerdir=/odm/etc/init,upperdir=/data/local/tmp/torchroot/init_upper,workdir=/data/local/tmp/torchroot/init_work \
    /odm/etc/init 2>/dev/null
exit 0
