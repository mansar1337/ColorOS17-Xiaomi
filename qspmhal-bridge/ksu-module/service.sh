#!/system/bin/sh
MODDIR=${0%/*}
# Launch from /data/local/tmp (same pattern as touch480/rilstk modules):
# the bridge must be outside the module dir for dlopen of the vendor
# HIDL iface + system_ext V1 lib to resolve in the right namespaces.
cp "$MODDIR/qspmhal_bridge" /data/local/tmp/qspmhal_bridge 2>/dev/null
chmod 755 /data/local/tmp/qspmhal_bridge 2>/dev/null
# Replace any previous instance (manual test launches use the same path).
OLD=$(pidof qspmhal_bridge 2>/dev/null)
[ -n "$OLD" ] && kill $OLD 2>/dev/null && sleep 1
nohup /data/local/tmp/qspmhal_bridge >/data/local/tmp/qspmbr.log 2>&1 &
