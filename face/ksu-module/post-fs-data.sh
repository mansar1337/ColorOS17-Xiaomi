#!/system/bin/sh
MODDIR=${0%/*}

# Install the face shim at the stock HAL path with bind mounts
# (odm is read-only; stacking another directory overlay on
# /odm/bin/hw is rejected by the kernel when other modules already
# overlay it):
#   1. copy the stock binary aside as $MODDIR/face-aidl-real
#   2. bind-mount that copy at /odm/bin/hw/face-aidl-real
#   3. bind-mount the shim over the stock service path
# init's stock vendor.face-default service then starts the shim,
# which spawns face-aidl-real, takes over its IFace/default
# registration, and proxies. If a mount fails, the stock binary
# simply runs as before.
STOCK=/odm/bin/hw/android.hardware.biometrics.face-aidl-service
REAL="$MODDIR/face-aidl-real"
[ -f "$STOCK" ] && cp "$STOCK" "$REAL" 2>/dev/null
chmod 755 "$REAL" 2>/dev/null
chmod 755 "$MODDIR/android.hardware.biometrics.face-aidl-service" 2>/dev/null
# init refuses to start a service whose binary has no SELinux domain
# transition (the module files arrive labeled system_file). Relabel
# both binaries to the stock HAL exec type before bind-mounting.
chcon u:object_r:hal_face_default_exec:s0 "$REAL" 2>/dev/null
chcon u:object_r:hal_face_default_exec:s0 "$MODDIR/android.hardware.biometrics.face-aidl-service" 2>/dev/null
touch /odm/bin/hw/face-aidl-real 2>/dev/null
mount --bind "$REAL" /odm/bin/hw/face-aidl-real 2>/dev/null
mount --bind "$MODDIR/android.hardware.biometrics.face-aidl-service" "$STOCK" 2>/dev/null
exit 0
