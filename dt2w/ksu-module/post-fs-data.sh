#!/system/bin/sh
MODDIR=${0%/*}

# Install the touch HAL under its original OPlus path via
# tmpfs+overlayfs (odm/vendor are read-only): /odm/bin/hw gets the
# service binary, /odm/etc/init gets its init rc, and the VINTF
# manifest dir gets the AIDL touch fragment. service.sh launches
# the binary (init already parsed rc files by the time
# post-fs-data runs; the rc is kept for vendor drop-in fidelity).
mkdir -p /data/local/tmp/halroot
mount -t tmpfs tmpfs /data/local/tmp/halroot 2>/dev/null
mkdir -p /data/local/tmp/halroot/bin_upper /data/local/tmp/halroot/bin_work
cp "$MODDIR/vendor-oplus-hardware-touch-V2-service" \
   /data/local/tmp/halroot/bin_upper/ 2>/dev/null
chmod 755 /data/local/tmp/halroot/bin_upper/* 2>/dev/null
mount -t overlay overlay \
    -o lowerdir=/odm/bin/hw,upperdir=/data/local/tmp/halroot/bin_upper,workdir=/data/local/tmp/halroot/bin_work \
    /odm/bin/hw 2>/dev/null

mkdir -p /data/local/tmp/halroot/init_upper /data/local/tmp/halroot/init_work
cp "$MODDIR/vendor-oplus-hardware-touch-V2-service.rc" \
   /data/local/tmp/halroot/init_upper/ 2>/dev/null
mount -t overlay overlay \
    -o lowerdir=/odm/etc/init,upperdir=/data/local/tmp/halroot/init_upper,workdir=/data/local/tmp/halroot/init_work \
    /odm/etc/init 2>/dev/null

if [ -d /vendor/etc/vintf/manifest ]; then
    mkdir -p /data/local/tmp/vtfroot
    mount -t tmpfs tmpfs /data/local/tmp/vtfroot 2>/dev/null
    mkdir -p /data/local/tmp/vtfroot/upper /data/local/tmp/vtfroot/work
    printf '%s\n' \
        '<manifest version="1.0" type="device">' \
        '    <hal format="aidl">' \
        '        <name>vendor.oplus.hardware.touch</name>' \
        '        <version>2</version>' \
        '        <fqname>IOplusTouch/default</fqname>' \
        '    </hal>' \
        '</manifest>' \
        > /data/local/tmp/vtfroot/upper/manifest_touch_aidl.xml
    mount -t overlay overlay \
        -o lowerdir=/vendor/etc/vintf/manifest,upperdir=/data/local/tmp/vtfroot/upper,workdir=/data/local/tmp/vtfroot/work \
        /vendor/etc/vintf/manifest 2>/dev/null
fi
exit 0
