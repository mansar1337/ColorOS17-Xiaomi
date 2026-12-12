// r2w-bridged - feeder daemon for sensors.r2wbridge.so.
//
// Reads the Xiaomi/QTI hub sensors through the NDK sensor API
// (xiaomi.sensor.pickup, motion_detect, stationary_detect) and
// forwards translated events to the sub-HAL over an abstract
// unix socket, using only while the framework has the matching
// virtual sensor active:
//
//   xiaomi.sensor.pickup (33171036)         -> pick_up_motion (type 22):
//                                              0.0 lifted, 1.0 put down
//   motion_detect(30) / stationary_detect(29)
//                                           -> amd_oplus (33171026):
//                                              2.0 moving, 1.0 stationary
//
// The hub reports its current state shortly after a sensor is
// enabled; at screen-off that is "held in hand", which must not be
// mistaken for a fresh lift, so pickup events in the first 300 ms
// after (re)enable are dropped.

#include <android/looper.h>
#include <android/sensor.h>

#include <errno.h>
#include <fcntl.h>
#include <stddef.h>
#include <stdint.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/un.h>
#include <time.h>
#include <unistd.h>

#include <mutex>
#include <string>
#include <thread>

#include "r2w_proto.h"

using namespace r2wbridge;

namespace {

constexpr int kTypeXiaomiPickup = 33171036;
constexpr int kTypeStationaryDetect = 29;
constexpr int kTypeMotionDetect = 30;
constexpr int kIdent = 1;  // looper ident returned by pollOnce for our queue

int64_t bootTimeNs() {
    timespec ts;
    clock_gettime(CLOCK_BOOTTIME, &ts);
    return ts.tv_sec * 1000000000LL + ts.tv_nsec;
}

void holdWakelock() {
    int fd = open("/sys/power/wake_lock", O_WRONLY | O_CLOEXEC);
    if (fd < 0) return;
    const char kLock[] = "r2w_bridge 1000000000";  // auto-expires after 1 s
    ssize_t ignored = write(fd, kLock, sizeof(kLock) - 1);
    (void)ignored;
    close(fd);
}

// The wake-up variant is picked by name ("pickup  Wakeup",
// "motion_detect_wakeup" vs "... Non-wakeup").
bool isWakeUpName(const char* name) {
    if (!name) return false;
    std::string n(name);
    for (char& c : n) c = static_cast<char>(tolower(static_cast<unsigned char>(c)));
    return n.find("wakeup") != std::string::npos &&
           n.find("non-wakeup") == std::string::npos &&
           n.find("non_wakeup") == std::string::npos;
}

const ASensor* findWakeUpSensor(ASensorManager* mgr, int type) {
    ASensorList list = nullptr;
    int count = ASensorManager_getSensorList(mgr, &list);
    for (int i = 0; i < count; i++) {
        if (ASensor_getType(list[i]) == type && isWakeUpName(ASensor_getName(list[i]))) {
            return list[i];
        }
    }
    return nullptr;
}

// Xiaomi pickup: 1.0 = picked up, 2.0 = put down / lying flat.
// OnePlus convention: 0.0 = lifted, 1.0 = put down. Returns false
// to drop the event (enable-settle window or duplicate put-down).
bool translatePickup(float xiaomiValue, int64_t msSinceEnable, float lastSent, float* out) {
    if (msSinceEnable < 300) return false;
    if (xiaomiValue == 1.0f) {
        *out = 0.0f;
    } else if (xiaomiValue == 2.0f) {
        *out = 1.0f;
    } else {
        return false;
    }
    return !(*out == 1.0f && lastSent == 1.0f);
}

class Feeder {
  public:
    bool init() {
        mMgr = ASensorManager_getInstanceForPackage("r2w.sensorbridge");
        if (mMgr == nullptr) return false;
        mLooper = ALooper_prepare(ALOOPER_PREPARE_ALLOW_NON_CALLBACKS);
        if (mLooper == nullptr) return false;
        // No callback: pollOnce returns our ident when events are ready,
        // then getEvents drains them. (With a callback, pollOnce would
        // return ALOOPER_POLL_CALLBACK and events must still be drained.)
        mQueue = ASensorManager_createEventQueue(mMgr, mLooper, kIdent, nullptr, nullptr);
        if (mQueue == nullptr) return false;
        mPickup = findWakeUpSensor(mMgr, kTypeXiaomiPickup);
        mMotion = findWakeUpSensor(mMgr, kTypeMotionDetect);
        mStationary = findWakeUpSensor(mMgr, kTypeStationaryDetect);
        return mPickup != nullptr;
    }

    [[noreturn]] void run() {
        std::thread([this] { socketLoop(); }).detach();
        for (;;) {
            int ident = ALooper_pollOnce(-1, nullptr, nullptr, nullptr);
            if (ident == kIdent || ident == ALOOPER_POLL_CALLBACK) {
                drainSensors();
            }
        }
    }

  private:
    static int connectHal() {
        int fd = socket(AF_UNIX, SOCK_SEQPACKET | SOCK_CLOEXEC, 0);
        if (fd < 0) return -1;
        sockaddr_un addr{};
        addr.sun_family = AF_UNIX;
        const size_t nameLen = strlen(kSocketName);
        memcpy(addr.sun_path + 1, kSocketName, nameLen);
        socklen_t len = offsetof(sockaddr_un, sun_path) + 1 + nameLen;
        if (connect(fd, reinterpret_cast<sockaddr*>(&addr), len) != 0) {
            close(fd);
            return -1;
        }
        return fd;
    }

    [[noreturn]] void socketLoop() {
        for (;;) {
            int fd = connectHal();
            if (fd < 0) {
                sleep(1);
                continue;
            }
            {
                std::lock_guard<std::mutex> lock(mLock);
                mFd = fd;
            }
            Msg m;
            for (;;) {
                ssize_t n = recv(fd, &m, sizeof(m), 0);
                if (n < 0 && errno == EINTR) continue;
                if (n <= 0) break;
                if (n == sizeof(m) && m.type == MSG_ENABLE && m.sensor > 0 && m.sensor < VS_COUNT) {
                    std::lock_guard<std::mutex> lock(mLock);
                    setWantedLocked(m.sensor, m.enabled != 0);
                }
            }
            {
                std::lock_guard<std::mutex> lock(mLock);
                mFd = -1;
                for (int32_t s = 1; s < VS_COUNT; s++) setWantedLocked(s, false);
            }
            close(fd);
        }
    }

    void setWantedLocked(int32_t sensor, bool on) {
        if (mWanted[sensor] == on) return;
        mWanted[sensor] = on;
        if (sensor == VS_PICKUP) {
            if (on) {
                mPickupEnabledAtNs = bootTimeNs();
                mLastPickupSent = -1.0f;
                ASensorEventQueue_enableSensor(mQueue, mPickup);
            } else {
                ASensorEventQueue_disableSensor(mQueue, mPickup);
            }
        } else if (sensor == VS_AMD && mMotion && mStationary) {
            ASensorEventQueue_disableSensor(mQueue, mMotion);
            ASensorEventQueue_disableSensor(mQueue, mStationary);
            if (on) ASensorEventQueue_enableSensor(mQueue, mMotion);
        }
    }

    void drainSensors() {
        holdWakelock();  // before reading: getEvents acks the service wakelock
        ASensorEvent ev[8];
        ssize_t n;
        while ((n = ASensorEventQueue_getEvents(mQueue, ev, 8)) > 0) {
            std::lock_guard<std::mutex> lock(mLock);
            for (ssize_t i = 0; i < n; i++) handleEventLocked(ev[i]);
        }
    }

    void handleEventLocked(const ASensorEvent& e) {
        switch (e.type) {
            case kTypeXiaomiPickup: {
                if (!mWanted[VS_PICKUP]) return;
                float out;
                int64_t ms = (bootTimeNs() - mPickupEnabledAtNs) / 1000000;
                if (translatePickup(e.data[0], ms, mLastPickupSent, &out)) {
                    mLastPickupSent = out;
                    sendEventLocked(VS_PICKUP, out, e.timestamp);
                }
                break;
            }
            case kTypeMotionDetect:
                if (!mWanted[VS_AMD]) return;
                sendEventLocked(VS_AMD, 2.0f, e.timestamp);
                ASensorEventQueue_disableSensor(mQueue, mMotion);
                ASensorEventQueue_enableSensor(mQueue, mStationary);
                break;
            case kTypeStationaryDetect:
                if (!mWanted[VS_AMD]) return;
                sendEventLocked(VS_AMD, 1.0f, e.timestamp);
                ASensorEventQueue_disableSensor(mQueue, mStationary);
                ASensorEventQueue_enableSensor(mQueue, mMotion);
                break;
            default:
                break;
        }
    }

    void sendEventLocked(int32_t sensor, float value, int64_t ts) {
        if (mFd < 0) return;
        Msg m{MSG_EVENT, sensor, 0, value, ts};
        ssize_t ignored = send(mFd, &m, sizeof(m), MSG_NOSIGNAL);
        (void)ignored;
    }

    ASensorManager* mMgr = nullptr;
    ALooper* mLooper = nullptr;
    ASensorEventQueue* mQueue = nullptr;
    const ASensor* mPickup = nullptr;
    const ASensor* mMotion = nullptr;
    const ASensor* mStationary = nullptr;
    std::mutex mLock;
    int mFd = -1;
    bool mWanted[VS_COUNT] = {};
    int64_t mPickupEnabledAtNs = 0;
    float mLastPickupSent = -1.0f;
};

}  // namespace

int main() {
    Feeder feeder;
    if (!feeder.init()) return 1;
    feeder.run();
    return 0;
}
