// OPlus charger HAL (AIDL vendor.oplus.hardware.charger.ICharger, V12)
// reimplemented for Xiaomi vermeer hardware (qcom-battery / psy sysfs).
//
// The stock OPlus service talks to the oplus_chg kernel driver
// (/sys/class/oplus_chg/**, /proc/charger/*) which does not exist on
// Xiaomi kernels, so it cannot be transplanted. This implementation
// registers the same V12 interface and maps every method onto the
// Xiaomi vermeer sysfs surface:
//   /sys/class/power_supply/{battery,usb,ac}/*
//   /sys/class/qcom-battery/* (pmic_glink FW fuel gauge / charger)
//
// Transaction codes and the interface hash were extracted from the
// V12 Java stub (vendor.oplus.hardware.charger-V12-java.jar).
// Methods without a Xiaomi equivalent (VOOC/SVOOC/UFCS handshakes,
// wireless charging — K70 has no wireless receiver, FG learning,
// ship mode, test-kit) are deliberate no-ops returning success/zero
// and are logged as such. See README.md for the full mapping table.

#include <android/binder_ibinder.h>
#include <android/binder_parcel.h>
#include <android/log.h>

#include <atomic>
#include <cerrno>
#include <chrono>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <string>

#define LOG_TAG "oplus_charger_hal"
#define LOGI(...) __android_log_print(ANDROID_LOG_INFO, LOG_TAG, __VA_ARGS__)
#define LOGE(...) __android_log_print(ANDROID_LOG_ERROR, LOG_TAG, __VA_ARGS__)
#define LOGW(...) __android_log_print(ANDROID_LOG_WARN, LOG_TAG, __VA_ARGS__)

// binder_ndk symbols not covered by the NDK headers we ship against.
extern "C" {
void ABinderProcess_startThreadPool();
binder_status_t ABinderProcess_joinThreadPool();
binder_status_t AServiceManager_addService(AIBinder* binder, const char* serviceName);
}

namespace {

constexpr const char* kDescriptor = "vendor.oplus.hardware.charger.ICharger";
constexpr const char* kServiceName = "vendor.oplus.hardware.charger.ICharger/default";
constexpr const char* kInterfaceHash = "868f0bbef40e886a9d0f2c16520c828858cc2980";
constexpr int32_t kInterfaceVersion = 12;

// ChargerErrorCode::ERR_FILE_FAILURE_ACCESS (from the V12 stub).
constexpr int32_t kErrFileFailure = INT32_MIN;

constexpr uint32_t kGetInterfaceHashTx = 16777214;
constexpr uint32_t kGetInterfaceVersionTx = 16777215;

const char* const kPsyBattery = "/sys/class/power_supply/battery/";
const char* const kPsyUsb = "/sys/class/power_supply/usb/";
const char* const kPsyAc = "/sys/class/power_supply/ac/";
const char* const kQcomBatt = "/sys/class/qcom-battery/";

std::string readFile(const std::string& path) {
    FILE* f = fopen(path.c_str(), "r");
    if (f == nullptr) return "";
    char buf[256];
    size_t n = fread(buf, 1, sizeof(buf) - 1, f);
    fclose(f);
    buf[n] = '\0';
    std::string s(buf, n);
    while (!s.empty() && (s.back() == '\n' || s.back() == '\r' || s.back() == ' ')) s.pop_back();
    return s;
}

int32_t readInt(const std::string& path, int32_t def = 0) {
    std::string s = readFile(path);
    if (s.empty()) return def;
    char* end = nullptr;
    long v = strtol(s.c_str(), &end, 10);
    if (end == s.c_str()) return def;
    return static_cast<int32_t>(v);
}

int32_t readIntAny(std::initializer_list<std::string> paths, int32_t def = 0) {
    for (const auto& p : paths) {
        std::string s = readFile(p);
        if (s.empty()) continue;
        char* end = nullptr;
        long v = strtol(s.c_str(), &end, 10);
        if (end != s.c_str()) return static_cast<int32_t>(v);
    }
    return def;
}

std::string readStrAny(std::initializer_list<std::string> paths, const char* def = "") {
    for (const auto& p : paths) {
        std::string s = readFile(p);
        if (!s.empty()) return s;
    }
    return def;
}

bool writeStr(const std::string& path, const std::string& value) {
    FILE* f = fopen(path.c_str(), "w");
    if (f == nullptr) return false;
    bool ok = fwrite(value.c_str(), 1, value.size(), f) == value.size();
    if (fclose(f) != 0) ok = false;
    return ok;
}

std::string psy(const char* node) { return std::string(kPsyBattery) + node; }
std::string psyUsb(const char* node) { return std::string(kPsyUsb) + node; }
std::string psyAc(const char* node) { return std::string(kPsyAc) + node; }
std::string qb(const char* node) { return std::string(kQcomBatt) + node; }

bool isFastCharging() {
    if (readInt(qb("quick_charge_type"), 0) != 0) return true;
    if (readInt(qb("fastchg_mode"), 0) != 0) return true;
    // NOTE: usb_type sysfs lists ALL supported types ("Unknown [SDP]
    // DCP CDP ... PD_PPS ..."), so substring checks there are useless.
    // The *current* port type is qcom-battery/real_type ("SDP" now).
    std::string t = readFile(qb("real_type"));
    return t.find("PD") != std::string::npos || t.find("QC") != std::string::npos;
}

// Input wattage estimate from USB psy: uV * uA / 1e12 = W.
// In Mi Turbo PPS mode usb/current_now reads ~0 (verified on the
// 120W brick: 72mA then 0 while charging hard), so fall back to
// the battery side: psy battery current_now is negative while
// charging on Xiaomi; |V*I| is the power actually entering the
// pack (ramps over ~10s of seconds after the PPS flip).
int32_t inputWattage() {
    int64_t v = readInt(psyUsb("voltage_now"), 0);
    int64_t i = readInt(psyUsb("current_now"), 0);
    if (v > 0 && i > 0) return static_cast<int32_t>(v * i / 1000000000000LL);
    int64_t bv = readInt(psy("voltage_now"), 0);
    int64_t bi = readInt(psy("current_now"), 0);  // <0 = charging
    if (bv > 0 && bi < 0) return static_cast<int32_t>(bv * -bi / 1000000000000LL);
    return 0;
}

// OPlus charge-tech tiers as consumed by OplusBatteryService +
// SystemUI lockscreen tips (OplusAddBatteryStatus,
// ChargeUtils.getChargingTipByTechnology):
//   chargerTechnology broadcast extra:
//     0 = normal, 1 = fast charge, 2 = VOOC, 3 = SuperVOOC
//   (isSuperVoocCharge() is literally chargerTechnology == 3;
//    4 would fall through to the "normal" tip — avoid.)
// Framework sources for that field: JSON key "uiIconType" on the
// new interface (handleUpdataInfo case 12), getChgConfig flag 0 on
// the old one. fast_chg_type uses the same tiering on stock. One
// tier function feeds tx40/tx41, flag 0 and every JSON key so the
// answers can never disagree.
//
// Xiaomi signals: "fast" = quick_charge_type/fastchg_mode != 0 (or
// PD/QC real_type). Calibration QC/HVDCP powerbank: qct=2,
// power_max=33, fg1_fastcharge=0, ~13W draw — must stay VOOC (2).
// Mi Turbo (120W brick) is SuperVOOC when any of these holds:
//   - qcom-battery/power_max >= 100 (negotiated adapter rating, W;
//     reads exactly 33 on the calibration bank)
//   - instantaneous USB input >= 80W
//   - quick_charge_type >= 3
//   - fg1_fastcharge != 0 (FG turbo flag; 0 during plain QC)
// The tier is latched for 180s while plugged: like stock,
// SuperVOOC is a property of the negotiated adapter, not of the
// wattage after the charge curve tapers.
bool turboSignalNow() {
    if (readInt(qb("power_max"), 0) >= 100) return true;
    if (inputWattage() >= 80) return true;
    if (readInt(qb("quick_charge_type"), 0) >= 3) return true;
    if (readInt(qb("fg1_fastcharge"), 0) != 0) return true;
    return false;
}

bool isTurboTier() {
    static std::atomic<int64_t> lastSeenSec{0};
    if (readInt(psyUsb("online"), 0) == 0) {
        lastSeenSec.store(0);
        return false;
    }
    int64_t now = std::chrono::duration_cast<std::chrono::seconds>(
                      std::chrono::steady_clock::now().time_since_epoch())
                      .count();
    if (turboSignalNow()) {
        lastSeenSec.store(now);
        return true;
    }
    int64_t last = lastSeenSec.load();
    return last != 0 && now - last < 180;
}

// Single tier for every tech-shaped answer: 0 normal, 2 VOOC,
// 3 SuperVOOC. (Tier 1/fast-charge intentionally unused: any
// Xiaomi fast protocol already lands on the VOOC tip, verified
// on device with the QC bank.)
int32_t chargeTierValue() {
    if (isTurboTier()) return 3;
    if (isFastCharging() || inputWattage() >= 33) return 2;
    return 0;
}

int32_t fastChgTypeValue() { return chargeTierValue(); }
int32_t chargeTechValue() { return chargeTierValue(); }

// Wattage reported to the UI (JSON uiPower/cpaPower, flag 1, PPS
// power). Stock reports the adapter tier, so in turbo we report
// the negotiated rating (power_max = 120 on the Mi brick) rather
// than the instantaneous draw, which reads 0 on USB side in PPS
// mode and only ramps up battery-side. Outside turbo: measured.
int32_t displayWattage() {
    int32_t meas = inputWattage();
    if (!isTurboTier()) return meas;
    int32_t rated = readInt(qb("power_max"), 0);
    return meas > rated ? meas : rated;
}

// ---------------------------------------------------------------- parcel helpers

binder_status_t writeStatus(AParcel* out) {
    return AParcel_writeInt32(out, 0);  // AIDL "no exception" header
}

binder_status_t replyInt(AParcel* out, int32_t v) {
    binder_status_t s = writeStatus(out);
    if (s != STATUS_OK) return s;
    return AParcel_writeInt32(out, v);
}

binder_status_t replyString(AParcel* out, const std::string& v) {
    binder_status_t s = writeStatus(out);
    if (s != STATUS_OK) return s;
    return AParcel_writeString(out, v.c_str(), static_cast<int32_t>(v.size()));
}

bool stringAllocator(void* stringData, int32_t length, char** buffer) {
    if (length < 0) {
        *buffer = nullptr;
        if (stringData != nullptr) *reinterpret_cast<char**>(stringData) = nullptr;
        return true;
    }
    char* p = static_cast<char*>(malloc(length));
    if (p == nullptr) return false;
    *buffer = p;
    if (stringData != nullptr) *reinterpret_cast<char**>(stringData) = p;
    return true;
}

bool readArgString(const AParcel* in, std::string* out) {
    char* buffer = nullptr;
    if (AParcel_readString(in, &buffer, stringAllocator) != STATUS_OK) return false;
    if (buffer == nullptr) {
        *out = "";
        return true;  // null string on the wire
    }
    *out = buffer;
    free(buffer);
    return true;
}

bool readArgInt(const AParcel* in, int32_t* out) {
    return AParcel_readInt32(in, out) == STATUS_OK;
}

// ---------------------------------------------------------------- onTransact

binder_status_t onTransact(AIBinder* /*binder*/, transaction_code_t code, const AParcel* in,
                           AParcel* out) {
    // libbinder_ndk has already enforced the interface token before
    // calling us (AIBinder_Class_define semantics).
    if (code == kGetInterfaceVersionTx) {
        binder_status_t s = writeStatus(out);
        if (s == STATUS_OK) s = AParcel_writeInt32(out, kInterfaceVersion);
        return s;
    }
    if (code == kGetInterfaceHashTx) {
        binder_status_t s = writeStatus(out);
        if (s == STATUS_OK) {
            s = AParcel_writeString(out, kInterfaceHash,
                                    static_cast<int32_t>(strlen(kInterfaceHash)));
        }
        return s;
    }

    std::string sarg;
    int32_t iarg = 0;

    switch (code) {
        // ---- battery state (psy) ----
        case 31:  // getPsyBatteryLevel
            return replyInt(out, readInt(psy("capacity"), -1));
        case 39:  // getPsyBatteryTemp (decidegrees, like psy)
            return replyInt(out, readInt(psy("temp"), 0));
        case 38:  // getPsyBatteryStatus -> String, psy verbatim
            return replyString(out, readStrAny({psy("status")}, "Unknown"));
        case 12:  // getBatteryVoltageNow (uV -> mV)
            return replyInt(out, readInt(psy("voltage_now"), 0) / 1000);
        case 28:  // getPsyBatteryCurrentNow (uA -> mA)
            return replyInt(out, readInt(psy("current_now"), 0) / 1000);
        case 27:  // getPsyBatteryCC (uAh -> mAh)
            return replyInt(out, readInt(psy("charge_counter"), 0) / 1000);
        case 29:  // getPsyBatteryFcc
            return replyInt(out, readInt(psy("charge_full"), 0) / 1000);
        case 35:  // getPsyBatteryRm
            return replyInt(out, readInt(psy("charge_now"), 0) / 1000);
        case 125:  // getPsyBatterySN
            return replyString(out, readStrAny({qb("batt_sn"), psy("serial_number")}, ""));
        case 33:  // getPsyBatteryPchg (passed charge, mAh)
            return replyInt(out, readInt(psy("charge_counter"), 0) / 1000);
        case 34:  // getPsyBatteryPchgResetCount
            return replyInt(out, 0);
        case 26:  // getPsyAcOnline (vermeer has no ac psy; wired == usb online)
            return replyInt(out, readIntAny({psyAc("online"), psyUsb("online")}, 0));
        case 48:  // getPsyUsbOnline
            return replyInt(out, readInt(psyUsb("online"), 0));
        case 45:  // getPsyPcPortOnline (approx: usb online)
            return replyInt(out, readInt(psyUsb("online"), 0));
        case 49:  // getPsyUsbStatus -> USB HW status bitmask, NOT \"online\".
            // Framework stores it in mUsbStatus and rebroadcasts it as
            // usb_hw_status_extra; com.oplus.battery receivers treat
            // bit1 (1) as \"charge abnormal\" (disconnect-charger dialog,
            // ChargeAlertService) and bit32 (0x20) as moisture. Healthy
            // = 0. Returning usb/online (=1 when plugged) therefore
            // falsely raised the disconnect alert on every plug.
            // Xiaomi equivalent: qcom-battery/moisture_detection_status
            // (non-zero = moisture detected) -> bit32.
            return replyInt(out, readInt(qb("moisture_detection_status"), 0) ? 32 : 0);
        case 60:  // getUsbInputCurrentNow (uA -> mA)
            return replyInt(out, readInt(psyUsb("current_now"), 0) / 1000);
        case 42:  // getPsyInputCurrent
            return replyInt(out, readIntAny({psyUsb("current_now"), psy("current_now")}, 0) / 1000);
        case 62:  // getWiredOtgOnline
            return replyInt(out, readIntAny({psyUsb("otg_online"), qb("otg_ui_support")}, 0));
        case 43:  // getPsyOtgOnline
            return replyInt(out, readIntAny({psyUsb("otg_online"), qb("otg_ui_support")}, 0));
        case 44:  // getPsyOtgSwitch
            return replyInt(out, readInt(psyUsb("otg_switch"), 0));
        case 47:  // getPsyTypeOrientation
            return replyInt(out, readInt(qb("cc_orientation"), 0));
        case 61:  // getUsbPrimalType (psy usb_type is a string list; 0 = unknown v1)
            LOGI("getUsbPrimalType: usb_type='%s'", readFile(psyUsb("usb_type")).c_str());
            return replyInt(out, 0);
        case 4:  // getAcType
            return replyInt(out, readInt(psyAc("type"), 0));
        case 5:  // getBattAuthenticate
            return replyInt(out, readInt(qb("authentic"), 0));
        case 24:  // getFastCharge
            return replyInt(out, isFastCharging() ? 1 : 0);
        case 40:  // getPsyChargeTech: 0 normal, 2 VOOC, 3 SuperVOOC
            LOGI("getPsyChargeTech: qct=%d fcm=%d watt=%d pwr_max=%d fg_fast=%d tier=%d real_type='%s'",
                 readInt(qb("quick_charge_type"), 0), readInt(qb("fastchg_mode"), 0),
                 inputWattage(), readInt(qb("power_max"), 0),
                 readInt(qb("fg1_fastcharge"), 0), chargeTierValue(),
                 readFile(qb("real_type")).c_str());
            return replyInt(out, chargeTechValue());
        case 41:  // getPsyFastChgType: 0 normal, 2 VOOC, 3 SuperVOOC
            return replyInt(out, fastChgTypeValue());
        case 11:  // getBattVoocChgIng — no VOOC on Xiaomi FW
            return replyInt(out, 0);
        case 6:  // getBattPPSChgIng
            return replyInt(out, 0);
        case 7:  // getBattPPSChgPower (W; adapter rating in turbo, see displayWattage)
            return replyInt(out, displayWattage());
        case 20:  // getChargerIdVolt (mV)
            return replyInt(out, readIntAny({qb("chargerid_volt"), psyUsb("voltage_now")}, 0) /
                                     (readInt(qb("chargerid_volt"), 0) ? 1 : 1000));
        case 10:  // getBattSubCurrent (secondary FG ibat, uA -> mA)
            return replyInt(out, readIntAny({qb("fg2_ibatt"), psy("current_now")}, 0) / 1000);
        case 58:  // getUIsohValue (%)
            {
                int32_t full = readInt(psy("charge_full"), 0);
                int32_t design = readInt(psy("charge_full_design"), 0);
                if (design > 0 && full > 0) return replyInt(out, full * 100 / design);
                return replyInt(out, readInt(qb("fg1_soh"), 0));
            }
        case 57:  // getSmartChgMode
            return replyInt(out, readInt(qb("smart_chg"), 0));
        case 18:  // getChargerCoolDown
            return replyInt(out, readInt(qb("cool_mode"), 0));
        case 17:  // getChargerControl (String): charge_control_limit or ""
            return replyString(out, readStrAny({psy("charge_control_limit")}, ""));
        case 76:  // healthd_update_ui_soc_decimal (String)
            return replyString(out, std::to_string(readInt(psy("capacity"), -1)));
        case 32:  // getPsyBatteryNotify
            return replyInt(out, readInt(psy("notify_code"), 0));
        case 36:  // getPsyBatteryShortFeature (1 = present/normal)
            return replyInt(out, 1);
        case 37:  // getPsyBatteryShortStatus (1 = normal, framework default)
            return replyInt(out, readIntAny({psy("short_c_hw_status"), qb("short_c_hw_status")}, 1));
        case 9:   // getBattShortIcOtpStatus (1 = normal; framework defaults Hw/Ic status to 1)
            return replyInt(out, readIntAny({psy("short_ic_otp_status"), qb("short_ic_otp_status")}, 1));
        case 25:  // getParallelChgMosTestResult
            return replyInt(out, readInt(qb("bq2597x_chip_ok"), 0));
        case 30:  // getPsyBatteryHmac (secure-IC HMAC: unavailable on Xiaomi FW)
            return replyInt(out, -1);
        case 46:  // getPsyQGVbatDeviation
        case 54:  // getQgVbatDeviation
        case 120:  // getCpVbatDeviation
            return replyInt(out, 0);
        case 14:  // getBccExpStatus (FG learning state: not exposed)
            return replyInt(out, 0);
        case 15:  // getBmsHeatingStatus
            return replyInt(out, 0);
        case 19:  // getChargerCriticalLog
        case 21:  // getChargerLog
            return replyInt(out, 0);
        case 22:  // getCustomSelectChgMode
        case 122:  // getChargingModeInGsmCall
            return replyInt(out, 0);
        case 13:  // getBccCsvData
        case 8:   // getBattParamNoplug
            return replyString(out, "");
        case 126:  // getBattGaugeInfo (String; format TBD, empty v1)
            return replyString(out, "");
        case 16:  // getBmsHeatingRunningStatus
        case 23:  // getDevinfoFastchg
        case 55:  // getQuickModeGain
        case 56:  // getReserveSocDebug
        case 59:  // getUisohDebugParameterInfo
        case 79:  // queryChargeInfo
        case 131:  // queryRgcpHboostInfo
        case 133:  // getDeepSleepClustersSleepWake
        case 113:  // queryWlsPencilInfo
            return replyString(out, "");
        case 128:  // getChgConfig (flag, String, int) -> String
            // Flag 31 is the framework's interface-mode probe
            // (OplusBatteryService constructor stores parseInt(result)
            // in mChargerInfoUpdateSupported; getBroadcastDataFromHal
            // dispatches: ==0 -> getDataFromHalByUpdate (JSON path),
            // ==-1 -> old interface, anything else -> "unknown error"
            // and no updates at all). Correct answer: "0".
            // Flag 0 -> charger technology, flag 1 -> charge wattage
            // (both parsed with Integer.parseInt by the framework).
            if (readArgInt(in, &iarg) && iarg == 31) {
                return replyString(out, "0");
            }
            if (iarg == 0) {
                return replyString(out, std::to_string(chargeTechValue()));
            }
            if (iarg == 1) {
                return replyString(out, std::to_string(displayWattage()));
            }
            if (iarg == 30) {
                // "Update" JSON consumed by
                // OplusBatteryService.getDataFromHalByUpdate ->
                // handleUpdataInfo(key, value) switch. Keys/fields
                // mapped to Xiaomi sysfs; values are numbers (parsed
                // with Integer.parseInt(value.toString())) except
                // enableTx which is a String.
                int32_t wattMeas = inputWattage();
                int32_t watt = displayWattage();
                int32_t fct = fastChgTypeValue();
                int32_t tech = chargeTechValue();
                int32_t fast = isFastCharging() ? 1 : 0;
                int32_t usbOnline = readInt(psyUsb("online"), 0);
                int32_t battStatus = 1;  // BATTERY_STATUS_UNKNOWN
                {
                    std::string st = readStrAny({psy("status")}, "Unknown");
                    if (st == "Charging") battStatus = 2;
                    else if (st == "Discharging") battStatus = 3;
                    else if (st == "Not charging") battStatus = 4;
                    else if (st == "Full") battStatus = 5;
                }
                std::string realType = readFile(qb("real_type"));
                int32_t ppsCharging =
                    (realType.find("PPS") != std::string::npos || wattMeas >= 33) && fast ? 1 : 0;
                char buf[1024];
                snprintf(buf, sizeof(buf),
                         "{\"Update\":{"
                         "\"batteryFcc\":%d,\"batteryRm\":%d,\"chargeTimeRemaining\":%d,"
                         "\"fastCharge\":%d,\"notifyCode\":%d,\"shortCHwStatus\":1,"
                         "\"shortIcOtpStatus\":1,\"usbStatus\":%d,\"otgOnline\":0,"
                         "\"uiPower\":%d,\"uiIconType\":%d,\"ppsCharging\":%d,"
                         "\"ppsChargePower\":%d,\"cpaPower\":%d,\"isSupportSpeedCharge\":%d,"
                         "\"bypassChgStatus\":0,\"bmsStatus\":0,\"powerbankStatus\":0,"
                         "\"wlsAdapterPower\":0,\"wlsPowerbankStatus\":0,\"enableTx\":\"false\","
                         "\"level\":%d,\"temperature\":%d,\"chargervoltage\":%d,"
                         "\"batterycurrent\":%d,\"chargertechnology\":%d,"
                         "\"chargefastcharger\":%d,\"chargeplugged\":%d,\"status\":%d,"
                         "\"fast_chg_type\":%d,\"pps_chg_mode\":%d,\"chargewattage\":%d,"
                         "\"cpa_charge_wattage\":%d,\"wireless_fast_chg_type\":0,"
                         "\"wireless_reverse_chg_type\":0,\"bms_heating_status\":0,"
                         "\"is_support_speed_charge\":%d}}",
                         readInt(psy("charge_full"), 0) / 1000,
                         readInt(psy("charge_now"), 0) / 1000,
                         readInt(psy("time_to_full_now"), -1),
                         fast,
                         readInt(psy("notify_code"), 0),
                         // usbStatus = mUsbStatus HW bitmask (see tx49):
                         // moisture_detection_status -> bit32, else 0.
                         // NOT usb online: 1 would trip the abnormal
                         // disconnect-charger alert in com.oplus.battery.
                         readInt(qb("moisture_detection_status"), 0) ? 32 : 0,
                         watt,
                         fct,
                         ppsCharging,
                         watt,
                         watt,
                         fast,
                         readInt(psy("capacity"), -1),
                         readInt(psy("temp"), 0),
                         readInt(psy("voltage_now"), 0) / 1000,
                         readInt(psy("current_now"), 0) / 1000,
                         tech,
                         fast,
                         usbOnline ? 2 : 0,
                         battStatus,
                         fct,
                         ppsCharging,
                         watt,
                         watt,
                         fast);
                return replyString(out, buf);
            }
            // Other flags are also Integer.parseInt()'d by callers
            // (e.g. Settings' isWiredChargVisible, uncaught) — a
            // numeric string is the only safe generic answer.
            return replyString(out, "0");
        case 134:  // getPowerbankInfo
            return replyString(out, "");
        case 130:  // getUsbCurrentEyeDiagram
            return replyString(out, "");
        case 114:  // getChgOlcConfig
            return replyString(out, "");

        // ---- wireless (K70 has no wireless receiver: honest zeros) ----
        case 50:  // getPsyWirelessRX
        case 51:  // getPsyWirelessRxVersion
        case 52:  // getPsyWirelessTX
        case 53:  // getPsyWirelessTxVersion
        case 67:  // getWirelessDeviated
            return replyString(out, "");
        case 73:  // getWirelessTXEnable (String in V12; framework expects "true"/"false")
            return replyString(out, "false");
        case 63:  // getWirelessAdapterPower
        case 64:  // getWirelessCapacity
        case 65:  // getWirelessChargePumpEn
        case 66:  // getWirelessCurrentNow
        case 68:  // getWirelessOnline
        case 69:  // getWirelessPenPresent
        case 70:  // getWirelessPtmcId
        case 71:  // getWirelessRXEnable
        case 72:  // getWirelessRealType
        case 74:  // getWirelessUserSleepMode
        case 75:  // getWirelessVoltageNow
            return replyInt(out, 0);

        // ---- setters ----
        case 82:  // setChargerCoolDown (String)
            if (readArgString(in, &sarg)) {
                if (writeStr(qb("cool_mode"), sarg)) return replyInt(out, 0);
                LOGW("setChargerCoolDown: cool_mode node absent/no-write (arg=%s)", sarg.c_str());
            }
            return replyInt(out, 0);
        case 94:  // setSmartChgMode (String)
            if (readArgString(in, &sarg)) {
                if (writeStr(qb("smart_chg"), sarg)) return replyInt(out, 0);
                LOGW("setSmartChgMode: smart_chg write failed (arg=%s)", sarg.c_str());
                return replyInt(out, kErrFileFailure);
            }
            return replyInt(out, kErrFileFailure);
        case 81:  // setChargerControl (String): charge_control_limit percent
            if (readArgString(in, &sarg)) {
                char* end = nullptr;
                long v = strtol(sarg.c_str(), &end, 10);
                if (end != sarg.c_str() && v >= 0 && v <= 100) {
                    if (writeStr(psy("charge_control_limit"), sarg)) return replyInt(out, 0);
                    return replyInt(out, kErrFileFailure);
                }
                LOGW("setChargerControl: bad arg '%s'", sarg.c_str());
            }
            return replyInt(out, kErrFileFailure);
        case 91:  // setPsyOtgSwitch (String)
            if (readArgString(in, &sarg) && writeStr(psyUsb("otg_switch"), sarg)) {
                return replyInt(out, 0);
            }
            return replyInt(out, 0);  // no otg_switch node on vermeer psy: no-op
        case 77:  // nightstandby (int)
            if (readArgInt(in, &iarg)) {
                writeStr(qb("night_charging"), iarg ? "1" : "0");
            }
            return replyInt(out, 0);
        case 132:  // setCV (int,int) -> String
            return replyString(out, "");
        case 108:  // testKitFeatureTest (int) -> parcelable (empty result v1)
            {
                binder_status_t s = writeStatus(out);
                if (s == STATUS_OK) s = AParcel_writeInt32(out, 1);  // parcelable present
                if (s == STATUS_OK) s = AParcel_writeInt32(out, 0);  // result code
                if (s == STATUS_OK) s = AParcel_writeString(out, "", 0);
                return s;
            }
        case 109:  // testKitGetFeatureList
            return replyString(out, "");
        case 110:  // testKitGetFeatureName
            return replyString(out, "");
        case 111:  // testKitGetFeatureNum
            return replyInt(out, 0);
        case 1:    // VolDividerIcWorkModeSet (String)
        case 80:   // setChargeEMMode (String)
        case 83:   // setChargerCriticalLog (String)
        case 84:   // setChargerCycle (String) — FG reset: never forwarded v1
        case 85:   // setChargerFactoryModeTest (String)
        case 86:   // setChargerLog (String)
        case 87:   // setChgStatusToBcc (int) — FG learning: never forwarded v1
        case 88:   // setCustomSelectChgMode (int,bool)
        case 89:   // setFastchgFwUpdate (String)
        case 90:   // setPsyMmiChgEn (String) — semantics TBD, no-op v1
        case 92:   // setReserveSocDebug (String)
        case 93:   // setShipMode (String) — dangerous on glink FW: never forwarded
        case 95:   // setSmartCoolDown (int,int,String)
        case 96:   // setTbattPwrOff (String)
        case 97:   // setUisohDebugInfo (String)
        case 98:   // setUsbPrimalType (String)
        case 99:   // setWirelessChargePumpEn (String)
        case 100:  // setWirelessFtmMode (String)
        case 101:  // setWirelessIconDelay (String)
        case 102:  // setWirelessIdtAdtTest (String) [sic: IdtAdcTest]
        case 103:  // setWirelessPenSoc (String)
        case 104:  // setWirelessRXEnable (String)
        case 105:  // setWirelessTXEnable (String)
        case 106:  // setWirelessUserSleepMode (String)
        case 107:  // setWlsThirdPartitionInfo (String)
        case 112:  // updateUiSohToPartion
        case 115:  // setChgOlcConfig (String)
        case 116:  // setSuperEnduranceStatus (String)
        case 117:  // setSuperEnduranceCount (String)
        case 118:  // setBobStatus (String)
        case 119:  // setPsySlowChgEn (String) — input_suspend semantics TBD, no-op v1
        case 121:  // setBatteryLogPush (String)
        case 123:  // setChargingModeInGsmCall (String)
        case 124:  // setChgRusConfig (String)
        case 127:  // setChgConfig (int,String,int)
        case 129:  // setUsbEyeDiagram (int,String,bool)
            LOGI("charger tx %u: unimplemented (no-op OK)", code);
            return replyInt(out, 0);
        case 2:   // chgExchangeMesgInit
        case 3:   // chgExchangeSohMesgInit
        case 78:  // notifyScreenStatus (int)
            return replyInt(out, 0);
        default:
            LOGW("unknown transaction %u", code);
            return STATUS_UNKNOWN_TRANSACTION;
    }
}

void* onCreate(void* /*args*/) {
    return nullptr;  // stateless implementation, no per-instance data
}

void onDestroy(void* /*userData*/) {}

}  // namespace

int main() {
    AIBinder_Class* clazz = AIBinder_Class_define(kDescriptor, onCreate, onDestroy, onTransact);
    if (clazz == nullptr) {
        LOGE("AIBinder_Class_define failed");
        return 1;
    }
    AIBinder* binder = AIBinder_new(clazz, nullptr);
    if (binder == nullptr) {
        LOGE("AIBinder_new failed");
        return 1;
    }
    ABinderProcess_startThreadPool();
    binder_status_t status = AServiceManager_addService(binder, kServiceName);
    if (status != STATUS_OK) {
        LOGE("addService(%s) failed: %d", kServiceName, status);
        return 1;
    }
    LOGI("registered %s (V%d, managing Xiaomi qcom-battery/psy)", kServiceName, kInterfaceVersion);
    status = ABinderProcess_joinThreadPool();
    LOGE("joinThreadPool exited: %d", status);
    return 0;
}
