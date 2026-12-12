#!/system/bin/sh
# AOD modes for the ColorOS system image on this (Xiaomi) vendor:
# enable the OPlus AOD secure settings that the stock DSU leaves
# unset/zero (panoramic/workshop/media/sub-display AOD gates).
# Capability keys are forced every boot (the framework derives some
# of them from panel-HAL feature detection that cannot succeed on
# this vendor); preference keys are only filled in when absent so
# choices made in Settings survive reboots.

put_force() { settings put secure "$1" "$2"; }
put_absent() {
    v=$(settings get secure "$1" 2>/dev/null)
    if [ -z "$v" ] || [ "$v" = "null" ]; then
        settings put secure "$1" "$2"
    fi
}

# SettingsProvider should be up by boot-completed; retry briefly anyway.
i=0
while [ $i -lt 15 ]; do
    settings get secure Setting_AodEnable >/dev/null 2>&1 && break
    i=$((i + 1))
    sleep 2
done

# Capability gates: force every boot.
put_force Setting_AodEnable 1
put_force Setting_AodSwitchEnable 1
put_force Setting_AodAdditionalTime 1
put_force Setting_AodAdditionalNotification 1
put_force Setting_AodAdditionalBattery 1
put_force Setting_AodAdditionalDate 1
put_force Setting_AodAdditionalLunar 1
put_force Setting_AodAdditionalUV 1
put_force Setting_AodSceneInfoSwitchEnable 1
put_force Setting_AodSceneMusicSwitchEnable 1
put_force Setting_Sub_AodSwitchEnable 1
put_force oplus_keyguard_panoramic_aod_support 1
put_force oplus_keyguard_panoramic_aod_all_day_support 1
put_force oplus_keyguard_workshop_aod_support 1
put_force aod_media_support 1
put_force sub_display_aod_on_to_doze_switch 1

# User preferences: only when absent. Full-screen/panoramic AOD is
# off by default (panoramic_aod_enable absent-default 0); the user
# can enable it in Settings and it will stick.
#
# The display-mode keys (all-day / scheduled / power-saving) are
# NOT touched at all: Setting_AodEnableImmediate (all-day),
# Setting_AodUserSetTime (scheduled) and
# Setting_AodUserEnergySavingSet (power-saving) belong to the
# Settings UI radio group. Writing them here made the module
# re-select "All day" on every boot on top of the user's choice
# (both options appeared enabled). Absent keys already default
# to 0 in the framework readers.
put_absent Setting_Sub_AodFullScreen 0
put_force full_screen_aod 0
put_absent panoramic_aod_enable 0
put_absent panoramic_aod_rate 2000

# AOD style: classic (type0) by default; keep later user choices.
put_absent Setting_AodStyleInfo '{"type":0,"uuid":""}'
