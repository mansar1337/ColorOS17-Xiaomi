#!/system/bin/sh
MODDIR=${0%/*}

# Install the HAL binaries under their original OPlus paths via
# tmpfs+overlayfs (odm/vendor are read-only): /odm/bin/hw gets the
# two service binaries, /odm/etc/init gets their init rc files.
# service.sh launches them (init already parsed rc files by the
# time post-fs-data runs, so the rc files are for form/vendor
# drop-in fidelity; the processes are started the same way below
# via service.sh).
mkdir -p /data/local/tmp/halroot
mount -t tmpfs tmpfs /data/local/tmp/halroot 2>/dev/null
mkdir -p /data/local/tmp/halroot/bin_upper /data/local/tmp/halroot/bin_work
cp "$MODDIR/vendor.oplus.hardware.displaypanelfeature@1.0-service" \
   "$MODDIR/vendor-oplus-hardware-touch-V2-service" \
   /data/local/tmp/halroot/bin_upper/ 2>/dev/null
chmod 755 /data/local/tmp/halroot/bin_upper/* 2>/dev/null
mount -t overlay overlay \
    -o lowerdir=/odm/bin/hw,upperdir=/data/local/tmp/halroot/bin_upper,workdir=/data/local/tmp/halroot/bin_work \
    /odm/bin/hw 2>/dev/null

mkdir -p /data/local/tmp/halroot/init_upper /data/local/tmp/halroot/init_work
cp "$MODDIR/vendor.oplus.hardware.displaypanelfeature@1.0-service.rc" \
   "$MODDIR/vendor-oplus-hardware-touch-V2-service.rc" \
   /data/local/tmp/halroot/init_upper/ 2>/dev/null
mount -t overlay overlay \
    -o lowerdir=/odm/etc/init,upperdir=/data/local/tmp/halroot/init_upper,workdir=/data/local/tmp/halroot/init_work \
    /odm/etc/init 2>/dev/null

# VINTF manifest fragments so SF/framework discover both HALs
# (HIDL displaypanelfeature fqname; AIDL touch service).
if [ -d /vendor/etc/vintf/manifest ]; then
    mkdir -p /data/local/tmp/vtfroot
    mount -t tmpfs tmpfs /data/local/tmp/vtfroot 2>/dev/null
    mkdir -p /data/local/tmp/vtfroot/upper /data/local/tmp/vtfroot/work
    printf '%s\n' \
        '<manifest version="1.0" type="device">' \
        '    <hal format="hidl">' \
        '        <name>vendor.oplus.hardware.displaypanelfeature</name>' \
        '        <version>1.0</version>' \
        '        <interface>' \
        '            <name>IDisplayPanelFeature</name>' \
        '            <instance>default</instance>' \
        '        </interface>' \
        '        <transport>hwbinder</transport>' \
        '    </hal>' \
        '</manifest>' \
        > /data/local/tmp/vtfroot/upper/vendor.oplus.hardware.displaypanelfeature.xml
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

# Keep the ColorOS keyguard from forcing its FOD color mode on this
# panel (secure setting is left untouched; see README).
setprop ro.oplus.display.colormode.systemui_disable_switch 1
setprop ro.oplus.display.iris_systemui_disable_switch 1
