#!/system/bin/sh
# Starts the bridge daemon and restarts it if it ever exits.
MODDIR=${0%/*}

(
    # The daemon needs sensorservice; it also retries on its own, this just avoids log spam.
    until [ -n "$(service check sensorservice 2>/dev/null | grep -v 'not found')" ]; do
        sleep 2
    done
    while true; do
        "$MODDIR/bin/r2w-bridged"
        log -p w -t R2wSensorBridged "daemon exited ($?), restarting"
        sleep 2
    done
) &
