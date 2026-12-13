#!/system/bin/sh
# Test launcher: stop the V3 transplant service (it owns the binder name)
# and run our V12 implementation instead.
MODDIR=${0%/*}

setprop ctl.stop oplus_charger_hal_service
sleep 1

# ksud may reset modes on install; the binary must stay executable.
chmod 755 "$MODDIR/bin/charger-hal"

(
    while true; do
        "$MODDIR/bin/charger-hal"
        log -p w -t oplus_charger_hal "charger-hal exited ($?), restarting"
        sleep 2
    done
) &
