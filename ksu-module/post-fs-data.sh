#!/system/bin/sh
MODDIR=${0%/*}
mount --bind "$MODDIR/mfp-daemon" /vendor/bin/hw/mfp-daemon
mount -o remount,suid,bind /vendor/bin/hw/mfp-daemon
restorecon /vendor/bin/hw/mfp-daemon 2>/dev/null
chmod 755 /vendor/bin/hw/mfp-daemon 2>/dev/null

# OPlus ColorOS: the daemon also serves a minimal IDisplayPanelFeature
# stub (feature 179 calibrate + 211 fpType bits 8|4). The framework
# only discovers it when the fqname is present in the device VINTF
# manifest (libhidltransport checks getTransport). Overlay a one-file
# manifest fragment over the vendor manifest dir. If hwservicemanager
# has already cached the manifest by the time this runs, the stub
# simply stays undiscoverable and harmless.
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
    mount -t overlay overlay \
        -o lowerdir=/vendor/etc/vintf/manifest,upperdir=/data/local/tmp/vtfroot/upper,workdir=/data/local/tmp/vtfroot/work \
        /vendor/etc/vintf/manifest 2>/dev/null
fi

# ColorOS SystemUI: do not force the secure FOD color mode while the
# fingerprint icon is highlighted (no panel HAL on this vendor to
# answer feature 179). Must be set before SystemUI starts.
setprop ro.oplus.display.colormode.systemui_disable_switch 1
setprop ro.oplus.display.iris_systemui_disable_switch 1
