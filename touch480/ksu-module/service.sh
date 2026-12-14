#!/system/bin/sh
MODDIR=${0%/*}
# Launch from /data/local/tmp: the default linker namespace refuses
# dlopen("/odm/lib64/hw/vendor.xiaomi.hw.touchfeature@1.0-impl.so")
# when the caller binary lives under /data/adb/modules (verified on
# device: dlopen works from /data/local/tmp, fails from module dir).
cp "$MODDIR/touch480d" /data/local/tmp/touch480d
chmod 755 /data/local/tmp/touch480d
nohup /data/local/tmp/touch480d >/data/local/tmp/touch480d.log 2>&1 &
