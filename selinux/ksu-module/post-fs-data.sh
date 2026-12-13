#!/system/bin/sh
MODDIR=${0%/*}

# Relabel copies of our HAL binaries to vendor_mfp-daemon_exec and
# bind-mount them over /odm/bin/hw: the image labels them
# vendor_file, and the rc seclabel (vendor_mfp-daemon) transition
# needs entrypoint on the exec type under enforcing. Copies are
# taken from the current merged view (after the aod/dt2w/cryptoeng
# overlays of their own modules have mounted ours last).
mkdir -p /data/local/tmp/zzbin 2>/dev/null
for bin in vendor.oplus.hardware.displaypanelfeature@1.0-service \
           vendor-oplus-hardware-touch-V2-service \
           torchd \
           vendor.oplus.vibrator-service; do
    # cryptoeng is excluded: its own module bind-mounts it (a copy
    # here once captured the empty touch placeholder and shadowed
    # the real binary). Skip empty sources for the same reason.
    src="/odm/bin/hw/$bin"
    [ -s "$src" ] || continue
    cp "$src" "/data/local/tmp/zzbin/$bin" 2>/dev/null || continue
    chmod 755 "/data/local/tmp/zzbin/$bin" 2>/dev/null
    chcon u:object_r:vendor_mfp-daemon_exec:s0 "/data/local/tmp/zzbin/$bin" 2>/dev/null
    touch "$src" 2>/dev/null
    mount --bind "/data/local/tmp/zzbin/$bin" "$src" 2>/dev/null
done

# User-added APKs in /my_product (Gboard, Via) carry no file_contexts
# entries in the DSU image and stay unlabeled, which enforcing
# rejects. Stage relabeled copies and bind them over the sources.
for spec in "Gboard:/my_product/app/Gboard" "Via:/my_product/del-app/Via"; do
    name=${spec%%:*}
    src=${spec#*:}
    [ -d "$src" ] || continue
    stage="/data/local/tmp/zz-myproduct/$name"
    mkdir -p /data/local/tmp/zz-myproduct 2>/dev/null
    # Skip the re-copy when the staged APKs match the sources
    # (stamp = "size mtime" of the first .apk found, recorded at
    # stage time; the copy is ~200 MB and delayed every boot).
    apk=$(ls "$src"/*.apk 2>/dev/null | head -1)
    stamp=""
    [ -n "$apk" ] && stamp=$(stat -c '%s %Y' "$apk" 2>/dev/null)
    if [ -n "$stamp" ] && [ "$(cat "$stage/.stamp" 2>/dev/null)" = "$stamp" ]; then
        mount --bind "$stage" "$src" 2>/dev/null
        continue
    fi
    rm -rf "$stage.new" 2>/dev/null
    cp -r "$src" "$stage.new" 2>/dev/null || continue
    chcon -R u:object_r:system_file:s0 "$stage.new" 2>/dev/null
    [ -n "$stamp" ] && echo "$stamp" > "$stage.new/.stamp" 2>/dev/null
    rm -rf "$stage" 2>/dev/null
    mv "$stage.new" "$stage" 2>/dev/null || continue
    mount --bind "$stage" "$src" 2>/dev/null
done

# NOTE: deliberately no setenforce here. Flipping at post-fs-data
# (before class hal) hung the boot on the Poco logo (DSU policy
# mismatches deadlock early services); service.sh flips at
# late_start instead, after every module daemon is launched.
exit 0
