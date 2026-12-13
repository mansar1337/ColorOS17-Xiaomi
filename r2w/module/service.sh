#!/system/bin/sh
# Starts the bridge daemon and restarts it if it ever exits.
MODDIR=${0%/*}

(
    # The daemon needs sensorservice; it also retries on its own, this just avoids log spam.
    until [ -n "$(service check sensorservice 2>/dev/null | grep -v 'not found')" ]; do
        sleep 2
    done
    # Stage a world-accessible copy: binaries inside the module dir
    # run in a linker namespace that cannot resolve
    # libsensorndkbridge.so, while /data/local/tmp can.
    STAGED=/data/local/tmp/r2w-bridged-run
    cp "$MODDIR/bin/r2w-bridged" "$STAGED" 2>/dev/null \
        && chmod 755 "$STAGED" 2>/dev/null \
        || STAGED="$MODDIR/bin/r2w-bridged"
    while true; do
        "$STAGED"
        log -p w -t R2wSensorBridged "daemon exited ($?), restarting"
        sleep 2
    done
) &
