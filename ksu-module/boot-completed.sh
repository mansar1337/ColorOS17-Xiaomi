#!/system/bin/sh
# Double-tap-to-wake for the ColorOS system image on this (Xiaomi)
# vendor: the framework setting defaults on; the actual gesture is
# enabled in the touch firmware by the daemon (TouchFeature mode 14
# plus the IOplusTouch AIDL stub for the framework write path).
i=0
while [ $i -lt 15 ]; do
    settings get secure double_tap_to_wake >/dev/null 2>&1 && break
    i=$((i + 1))
    sleep 2
done
v=$(settings get secure double_tap_to_wake 2>/dev/null)
if [ -z "$v" ] || [ "$v" = "null" ]; then
    settings put secure double_tap_to_wake 1
fi
