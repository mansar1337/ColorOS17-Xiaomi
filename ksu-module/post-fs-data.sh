#!/system/bin/sh
MODDIR=${0%/*}
mount --bind "$MODDIR/mfp-daemon" /vendor/bin/hw/mfp-daemon
mount -o remount,suid,bind /vendor/bin/hw/mfp-daemon
restorecon /vendor/bin/hw/mfp-daemon 2>/dev/null
chmod 755 /vendor/bin/hw/mfp-daemon 2>/dev/null
