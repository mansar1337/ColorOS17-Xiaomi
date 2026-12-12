// faced: proxy shim in front of the stock Xiaomi face AIDL HAL
// (android.hardware.biometrics.face.IFace/default), installed at the
// stock service path. It spawns the real HAL binary (copied next to it
// as face-aidl-real by the module), takes over the IFace/default
// registration, and forwards every call. Three enroll-time mismatches
// between the Xiaomi HAL and the ColorOS Settings UI are fixed in the
// ISessionCallback stream on the way to the framework:
//
//  1. Acquire-info noise. The Xiaomi HAL reports positioning through
//     FACE_ACQUIRED_VENDOR (22) sub-codes that ColorOS Settings does not
//     know; every such event is counted there as a failed attempt (5
//     strikes cancel the enroll) and replays vibration hints per frame.
//     Known sub-codes are remapped to the standard acquire info they
//     mean (3 -> too close, 5 -> no face, 14/30 -> dark); unknown vendor events
//     are dropped instead of being forwarded as strikes.
//  2. Progress shape. This HAL reports enroll progress as a single
//     remaining=0 signal. ColorOS Settings only completes when the
//     remaining count reaches 0 AND its progress-ring animation (121
//     frames @ 60 fps, started by the remaining==4 message) has caught
//     up, and it drops updates that arrive mid-animation. The shim
//     replays a synthetic 4,3,2,1,0 sequence spaced around that ring
//     animation so the stock completion path fires on its own.
//
// Everything else (auth, errors, session lifecycle) is forwarded raw.
// The preview surface is passed through untouched; hiding the frozen
// preview frame on the Settings success/fail screens is a Settings-UI
// concern (SurfaceView visibility) and cannot be done from the HAL.

#include <android/binder_ibinder.h>
#include <android/binder_parcel.h>
#include <android/binder_status.h>
#include <android/log.h>
#include <dlfcn.h>
#include <fcntl.h>
#include <signal.h>
#include <sys/wait.h>
#include <unistd.h>

#include <atomic>
#include <chrono>
#include <cstdarg>
#include <cstdio>
#include <functional>
#include <cstdlib>
#include <cstring>
#include <map>
#include <memory>
#include <mutex>
#include <string>
#include <thread>
#include <vector>

namespace {

using namespace std::chrono_literals;

std::mutex gLogMu;
FILE* gLogFile = nullptr;
void logLine(int prio, const char* fmt, ...) {
    char buf[1024];
    va_list ap;
    va_start(ap, fmt);
    vsnprintf(buf, sizeof(buf), fmt, ap);
    va_end(ap);
    __android_log_print(prio, "faced", "%s", buf);
    std::lock_guard lk(gLogMu);
    if (gLogFile) {
        std::fprintf(gLogFile, "%s\n", buf);
        std::fflush(gLogFile);
    }
}
#define LOGD(...) logLine(ANDROID_LOG_DEBUG, __VA_ARGS__)
#define LOGI(...) logLine(ANDROID_LOG_INFO, __VA_ARGS__)
#define LOGW(...) logLine(ANDROID_LOG_WARN, __VA_ARGS__)
#define LOGE(...) logLine(ANDROID_LOG_ERROR, __VA_ARGS__)

constexpr char kIfaceDescriptor[] = "android.hardware.biometrics.face.IFace";
constexpr char kSessionDescriptor[] = "android.hardware.biometrics.face.ISession";
constexpr char kCallbackDescriptor[] = "android.hardware.biometrics.face.ISessionCallback";
constexpr char kRealBinary[] = "/odm/bin/hw/face-aidl-real";

// Transaction codes (generated V2-ndk backend numbering).
constexpr transaction_code_t kTxIfaceCreateSession = 2;
constexpr transaction_code_t kTxSessionEnroll = 4;
constexpr transaction_code_t kTxSessionClose = 14;
constexpr transaction_code_t kTxCbOnEnrollmentFrame = 4;
constexpr transaction_code_t kTxCbOnEnrollmentProgress = 6;

constexpr int32_t kAcquiredVendor = 23;  // FACE_ACQUIRED_VENDOR in this HAL's AIDL enum

// Vendor acquire sub-codes (observed from this HAL) -> standard acquire info.
const std::map<int32_t, int32_t> kVendorCodeRemap{{3, 4}, {5, 101}, {14, 3}, {30, 3}};

// ---------------------------------------------------------------------------
// LL-NDK entry points resolved via dlsym (not in public NDK headers).
// ---------------------------------------------------------------------------

void* binderLib() {
    static void* handle = [] {
        void* h = dlopen("libbinder_ndk.so", RTLD_NOW);
        if (!h) LOGE("dlopen libbinder_ndk.so: %s", dlerror());
        return h;
    }();
    return handle;
}

template <typename Fn>
Fn binderSym(const char* name) {
    void* h = binderLib();
    return h ? reinterpret_cast<Fn>(dlsym(h, name)) : nullptr;
}

AIBinder* waitForIface() {
    using Fn = AIBinder* (*)(const char*);
    static const auto waitFor = binderSym<Fn>("AServiceManager_waitForService");
    static const auto get = binderSym<Fn>("AServiceManager_getService");
    if (waitFor) return waitFor("android.hardware.biometrics.face.IFace/default");
    return get ? get("android.hardware.biometrics.face.IFace/default") : nullptr;
}

// Binders handed to the vendor HAL (our callback proxy) must be marked
// vendor-stable, or the HAL's BpBinder refuses to transact on them
// ("user transaction on a system stability binder in a vendor context").
void markVendorStable(AIBinder* binder) {
    using Fn = bool (*)(AIBinder*);
    static const auto mark = binderSym<Fn>("AIBinder_markVendorStability");
    static const auto downgrade = binderSym<Fn>("AIBinder_forceDowngradeToVendorStability");
    bool ok = mark ? mark(binder) : false;
    if (!ok && downgrade) ok = downgrade(binder);
    LOGI("markVendorStable -> %d (mark=%p downgrade=%p)", (int)ok, (void*)mark, (void*)downgrade);
}

binder_status_t addIfaceService(AIBinder* binder) {
    using Fn = binder_status_t (*)(AIBinder*, const char*);
    static const auto add = binderSym<Fn>("AServiceManager_addService");
    return add ? add(binder, "android.hardware.biometrics.face.IFace/default") : STATUS_BAD_VALUE;
}

void startBinderPool(uint32_t threads) {
    using SetMax = bool (*)(uint32_t);
    using Start = void (*)();
    static const auto setMax = binderSym<SetMax>("ABinderProcess_setThreadPoolMaxThreadCount");
    static const auto start = binderSym<Start>("ABinderProcess_startThreadPool");
    if (setMax) setMax(threads);
    if (start) start();
}

[[noreturn]] void joinBinderPool() {
    using Join = void (*)();
    static const auto join = binderSym<Join>("ABinderProcess_joinThreadPool");
    if (join) join();
    for (;;) pause();
}

// ---------------------------------------------------------------------------
// Binder class plumbing
// ---------------------------------------------------------------------------

void* passThrough(void* p) { return p; }
void destroyNothing(void*) {}
const AIBinder_Class* makeClass(const char* descriptor, AIBinder_Class_onTransact onTransact) {
    // The class name must outlive the class; descriptor args are literals.
    return AIBinder_Class_define(descriptor, passThrough, destroyNothing, onTransact);
}

const AIBinder_Class* ifaceClass();
const AIBinder_Class* sessionClass();
const AIBinder_Class* callbackClass();

// Forward declaration of the three onTransact handlers.
binder_status_t onIfaceTransact(AIBinder*, transaction_code_t, const AParcel*, AParcel*);
binder_status_t onSessionTransact(AIBinder*, transaction_code_t, const AParcel*, AParcel*);
binder_status_t onCallbackTransact(AIBinder*, transaction_code_t, const AParcel*, AParcel*);

const AIBinder_Class* ifaceClass() {
    static const AIBinder_Class* c = makeClass(kIfaceDescriptor, onIfaceTransact);
    return c;
}
const AIBinder_Class* sessionClass() {
    static const AIBinder_Class* c = makeClass(kSessionDescriptor, onSessionTransact);
    return c;
}
const AIBinder_Class* callbackClass() {
    static const AIBinder_Class* c = makeClass(kCallbackDescriptor, onCallbackTransact);
    return c;
}

// ---------------------------------------------------------------------------
// Raw forwarding helpers (parcel segments copied with AParcel_appendFrom,
// which preserves binder/file-descriptor objects).
// ---------------------------------------------------------------------------

// Reads the AIDL status header; on success the parcel is positioned at the
// payload. Returns the exception code (0 = ok).
int32_t readReplyHeader(const AParcel* reply) {
    int32_t ex = 0;
    if (AParcel_readInt32(reply, &ex) != STATUS_OK) return -1;
    if (ex == -128 || ex == -127) {  // has reply header / noted appops header
        int32_t headerSize = 0;
        const int32_t pos = AParcel_getDataPosition(reply);
        if (AParcel_readInt32(reply, &headerSize) != STATUS_OK) return -1;
        AParcel_setDataPosition(reply, pos + headerSize);
        ex = 0;
    }
    return ex;
}

// Forwards one call to `real` and copies the whole reply (status header and
// payload, binder objects included) into the caller's reply parcel.
binder_status_t forwardRaw(AIBinder* real, transaction_code_t code, const AParcel* data,
                           int32_t argsStart, AParcel* reply, uint32_t flags,
                           const std::function<void(AParcel*, int32_t)>& patchOut = nullptr) {
    AParcel* out = nullptr;
    binder_status_t st = AIBinder_prepareTransaction(real, &out);
    if (st != STATUS_OK) {
        LOGI("forwardRaw prepareTransaction code=%u st=%d", (unsigned)code, (int)st);
        return st;
    }
    const int32_t argsStartInOut = AParcel_getDataPosition(out);
    const int32_t size = AParcel_getDataSize(data);
    if (size > argsStart) {
        st = AParcel_appendFrom(data, out, argsStart, size - argsStart);
        if (st != STATUS_OK) {
            LOGI("forwardRaw appendFrom code=%u st=%d (start=%d size=%d)", (unsigned)code, (int)st,
                 argsStart, size);
            AParcel_delete(out);
            return st;
        }
    }
    if (patchOut) {
        patchOut(out, argsStartInOut - argsStart);
    }
    AParcel* realReply = nullptr;
    st = AIBinder_transact(real, code, &out, &realReply, flags);
    if (st != STATUS_OK) {
        LOGI("forwardRaw transact code=%u st=%d", (unsigned)code, (int)st);
        return st;
    }
    if (realReply) {
        if (reply) {
            const int32_t rsize = AParcel_getDataSize(realReply);
            if (rsize > 0) st = AParcel_appendFrom(realReply, reply, 0, rsize);
        }
        AParcel_delete(realReply);
    }
    return st;
}

// One-way callback into the framework's ISessionCallback binder.
binder_status_t sendToFramework(AIBinder* frameworkCallback, transaction_code_t code,
                                const std::function<binder_status_t(AParcel*)>& writeArgs) {
    AParcel* out = nullptr;
    binder_status_t st = AIBinder_prepareTransaction(frameworkCallback, &out);
    if (st != STATUS_OK) return st;
    st = writeArgs(out);
    if (st != STATUS_OK) {
        AParcel_delete(out);
        return st;
    }
    return AIBinder_transact(frameworkCallback, code, &out, nullptr, FLAG_ONEWAY);
}

// ---------------------------------------------------------------------------
// Proxy state (objects are intentionally leaked: sessions are short-lived
// and binders handed to the framework must outlive every reference to them).
// ---------------------------------------------------------------------------

struct SessionProxy {
    AIBinder* realSession = nullptr;
    AIBinder* frameworkCallback = nullptr;  // framework's ISessionCallback
    AIBinder* callbackProxy = nullptr;      // our wrapper given to the HAL
    AIBinder* sessionProxy = nullptr;       // our wrapper given to the framework
    std::vector<int> previewFds;            // dup'd preview handle fds (logged)
    std::mutex synthMu;
    bool synthStarted = false;
    std::atomic<int> frameLogBudget{40};
    std::atomic<int> dropLogBudget{20};
};

struct FaceProxy {
    AIBinder* realIface = nullptr;
};

SessionProxy* sessionOf(AIBinder* binder) {
    return static_cast<SessionProxy*>(AIBinder_getUserData(binder));
}

// ---------------------------------------------------------------------------
// ISessionCallback proxy: progress synthesis + acquire-code filtering.
// ---------------------------------------------------------------------------

binder_status_t sendProgress(AIBinder* frameworkCallback, int32_t remaining, int32_t second) {
    return sendToFramework(frameworkCallback, kTxCbOnEnrollmentProgress, [&](AParcel* p) {
        binder_status_t st = AParcel_writeInt32(p, remaining);
        if (st == STATUS_OK) st = AParcel_writeInt32(p, second);
        return st;
    });
}

bool parseEnrollmentFrame(const AParcel* data, int32_t* infoPosOut, int32_t* vendorPosOut,
                          int32_t* acquiredInfoOut, int32_t* vendorCodeOut) {
    // EnrollmentFrame { optional<Cell> cell; byte ??; optional<BaseFrame> base }
    // BaseFrame { AcquiredInfo acquiredInfo; byte ??; int vendorCode; float x3; bool }
    // (field layout from the generated V2-ndk reader for this build).
    auto rd = [&](int32_t* v) { return AParcel_readInt32(data, v) == STATUS_OK; };
    int32_t presence = 0, size = 0, hasCell = 0;
    if (!rd(&presence) || presence == 0) return false;
    if (!rd(&size)) return false;
    if (!rd(&hasCell)) return false;
    if (hasCell != 0) {
        int32_t cellSize = 0, cellField = 0;
        if (!rd(&cellSize)) return false;
        for (int i = 0; i < 3; ++i) {
            if (!rd(&cellField)) return false;
        }
    }
    int32_t byteSlot = 0;
    if (!rd(&byteSlot)) return false;
    int32_t hasBase = 0;
    if (!rd(&hasBase) || hasBase == 0) return false;
    int32_t baseSize = 0;
    if (!rd(&baseSize)) return false;
    *infoPosOut = AParcel_getDataPosition(data);
    int32_t info = 0;
    if (!rd(&info)) return false;
    *vendorPosOut = AParcel_getDataPosition(data);
    int32_t vendor = 0;
    if (!rd(&vendor)) return false;
    // Sanity bounds: a misparse must fall back to verbatim forwarding.
    if (info < 0 || info > 60) return false;
    if (vendor < -100000 || vendor > 100000) return false;
    *acquiredInfoOut = info;
    *vendorCodeOut = vendor;
    return true;
}

binder_status_t onCallbackTransact(AIBinder* binder, transaction_code_t code, const AParcel* data,
                                   AParcel* /*reply*/) {
    SessionProxy* sp = sessionOf(binder);
    const int32_t argsStart = AParcel_getDataPosition(data);

    if (code == kTxCbOnEnrollmentProgress) {
        int32_t remaining = 0, second = 0;
        if (AParcel_readInt32(data, &remaining) != STATUS_OK ||
            AParcel_readInt32(data, &second) != STATUS_OK) {
            return STATUS_BAD_VALUE;
        }
        if (remaining != 0) {
            return forwardRaw(sp->frameworkCallback, code, const_cast<AParcel*>(data), argsStart,
                              nullptr, FLAG_ONEWAY);
        }
        bool already = false;
        {
            std::lock_guard lk(sp->synthMu);
            already = sp->synthStarted;
            sp->synthStarted = true;
        }
        if (already) {
            LOGD("duplicate enrollmentProgress(0) dropped");
            return STATUS_OK;
        }
        AIBinder* fw = sp->frameworkCallback;
        LOGI("enrollment complete from HAL; replaying synthetic progress 4..0");
        std::thread([fw, second] {
            sendProgress(fw, 4, second);
            std::this_thread::sleep_for(800ms);
            sendProgress(fw, 3, second);
            std::this_thread::sleep_for(800ms);
            sendProgress(fw, 2, second);
            std::this_thread::sleep_for(800ms);
            sendProgress(fw, 1, second);
            std::this_thread::sleep_for(1000ms);
            sendProgress(fw, 0, second);
            LOGI("synthetic progress replay finished");
        }).detach();
        return STATUS_OK;
    }

    if (code == kTxCbOnEnrollmentFrame) {
        int32_t infoPos = 0, vendorPos = 0, info = 0, vendor = 0;
        const bool parsed =
            parseEnrollmentFrame(data, &infoPos, &vendorPos, &info, &vendor);
        static std::atomic<int> frameLog{30};
        if (frameLog.fetch_sub(1) > 0) {
            LOGI("frame parsed=%d info=%d vendor=%d", (int)parsed, info, vendor);
        }
        if (parsed && info == kAcquiredVendor) {
            auto it = kVendorCodeRemap.find(vendor);
            if (it != kVendorCodeRemap.end()) {
                const int32_t mapped = it->second;
                binder_status_t fst = forwardRaw(
                    sp->frameworkCallback, code, const_cast<AParcel*>(data), argsStart, nullptr,
                    FLAG_ONEWAY, [&](AParcel* out, int32_t shift) {
                        AParcel_setDataPosition(out, infoPos + shift);
                        AParcel_writeInt32(out, mapped);
                        AParcel_setDataPosition(out, vendorPos + shift);
                        AParcel_writeInt32(out, 0);
                    });
                LOGI("acquire vendor %d remapped to %d status=%d", vendor, mapped, (int)fst);
                return STATUS_OK;
            } else {
                if (sp->dropLogBudget.fetch_sub(1) > 0) {
                    LOGD("dropping unknown acquire vendor code %d", vendor);
                }
                return STATUS_OK;  // drop: no strike, no hint replay
            }
        }
        if (!parsed && sp->frameLogBudget.fetch_sub(1) > 0) {
            LOGW("onEnrollmentFrame parse failed; forwarding verbatim");
        }
        return forwardRaw(sp->frameworkCallback, code, const_cast<AParcel*>(data), argsStart,
                          nullptr, FLAG_ONEWAY);
    }

    // Everything else (auth frames/results, errors, session closed, ...):
    // forward verbatim.
    binder_status_t fst = forwardRaw(sp->frameworkCallback, code, const_cast<AParcel*>(data),
                                     argsStart, nullptr, FLAG_ONEWAY);
    if (code < 20) LOGI("callback code=%u forwarded status=%d", (unsigned)code, (int)fst);
    return fst;
}

// ---------------------------------------------------------------------------
// ISession proxy: mostly raw forwarding; enroll() is inspected only to
// record (and dup) the preview-surface handle fds for diagnostics.
// ---------------------------------------------------------------------------

bool parcelByteAlloc(void* data, int32_t length, int8_t** buffer) {
    auto* v = static_cast<std::vector<int8_t>*>(data);
    if (length < 0) {
        v->clear();
        *buffer = nullptr;
        return true;
    }
    v->assign(static_cast<size_t>(length), 0);
    *buffer = v->data();
    return true;
}

void inspectEnrollParcel(const AParcel* data, SessionProxy* sp) {
    auto rd32 = [&](int32_t* v) { return AParcel_readInt32(data, v) == STATUS_OK; };
    auto rd64 = [&](int64_t* v) { return AParcel_readInt64(data, v) == STATUS_OK; };
    // HardwareAuthToken { byte[] hat; long challenge; long userId;
    //                     long authenticatorId; int authenticatorType; long timestamp }
    int32_t presence = 0;
    if (!rd32(&presence) || presence == 0) return;
    int32_t hatSize = 0;
    if (!rd32(&hatSize)) return;
    std::vector<int8_t> hat;
    if (AParcel_readByteArray(data, &hat, parcelByteAlloc) != STATUS_OK) return;
    (void)hatSize;
    int64_t v64 = 0;
    int32_t v32 = 0;
    rd64(&v64); rd64(&v64); rd64(&v64); rd32(&v32); rd64(&v64);
    // EnrollmentType
    if (!rd32(&v32)) return;
    // vector<Feature>
    int32_t featCount = 0;
    if (!rd32(&featCount) || featCount < 0 || featCount > 64) return;
    for (int i = 0; i < featCount; ++i) {
        if (!rd32(&v32)) return;
    }
    // optional<NativeHandle> preview surface
    int32_t hasHandle = 0;
    if (!rd32(&hasHandle) || hasHandle == 0) {
        LOGI("enroll: no preview surface handle");
        return;
    }
    int32_t numFds = 0, numInts = 0;
    if (!rd32(&numFds) || !rd32(&numInts)) return;
    LOGI("enroll preview handle: fds=%d ints=%d", numFds, numInts);
    for (int i = 0; i < numFds; ++i) {
        int fd = -1;
        if (AParcel_readParcelFileDescriptor(data, &fd) != STATUS_OK) break;
        int dupFd = dup(fd);
        if (dupFd >= 0) sp->previewFds.push_back(dupFd);
        LOGI("  preview fd[%d]=%d (dup=%d)", i, fd, dupFd);
        close(fd);
    }
    for (int i = 0; i < numInts; ++i) {
        int32_t v = 0;
        if (!rd32(&v)) break;
        LOGI("  preview int[%d]=%d", i, v);
    }
}

binder_status_t onSessionTransact(AIBinder* binder, transaction_code_t code, const AParcel* data,
                                  AParcel* reply) {
    SessionProxy* sp = sessionOf(binder);
    const int32_t argsStart = AParcel_getDataPosition(data);
    if (code == kTxSessionEnroll || code == 16 /* enrollWithContext */) {
        inspectEnrollParcel(data, sp);
    }
    binder_status_t st =
        forwardRaw(sp->realSession, code, const_cast<AParcel*>(data), argsStart, reply, 0);
    LOGI("session code=%u forwarded status=%d", (unsigned)code, (int)st);
    if (code == kTxSessionClose) {
        for (int fd : sp->previewFds) close(fd);
        sp->previewFds.clear();
    }
    return st;
}

// ---------------------------------------------------------------------------
// IFace proxy: createSession swaps in our session/callback wrappers.
// ---------------------------------------------------------------------------

binder_status_t onIfaceTransact(AIBinder* binder, transaction_code_t code, const AParcel* data,
                                AParcel* reply) {
    auto* fp = static_cast<FaceProxy*>(AIBinder_getUserData(binder));
    const int32_t argsStart = AParcel_getDataPosition(data);

    LOGI("iface code=%u", (unsigned)code);
    if (code != kTxIfaceCreateSession) {
        return forwardRaw(fp->realIface, code, const_cast<AParcel*>(data), argsStart, reply, 0);
    }

    int32_t sensorId = 0, userId = 0;
    AIBinder* frameworkCallback = nullptr;
    if (AParcel_readInt32(data, &sensorId) != STATUS_OK ||
        AParcel_readInt32(data, &userId) != STATUS_OK ||
        AParcel_readStrongBinder(data, &frameworkCallback) != STATUS_OK) {
        return STATUS_BAD_VALUE;
    }

    auto* sp = new SessionProxy();
    sp->frameworkCallback = frameworkCallback;
    sp->callbackProxy = AIBinder_new(callbackClass(), sp);
    markVendorStable(sp->callbackProxy);
    LOGI("associateClass(frameworkCallback)=%d", (int)AIBinder_associateClass(frameworkCallback, callbackClass()));

    AParcel* out = nullptr;
    binder_status_t st = AIBinder_prepareTransaction(fp->realIface, &out);
    if (st != STATUS_OK) return st;
    st = AParcel_writeInt32(out, sensorId);
    if (st == STATUS_OK) st = AParcel_writeInt32(out, userId);
    if (st == STATUS_OK) st = AParcel_writeStrongBinder(out, sp->callbackProxy);
    if (st != STATUS_OK) {
        AParcel_delete(out);
        return st;
    }
    AParcel* realReply = nullptr;
    st = AIBinder_transact(fp->realIface, code, &out, &realReply, 0);
    if (st != STATUS_OK) return st;

    const int32_t ex = readReplyHeader(realReply);
    if (ex != 0) {
        // Forward the failure verbatim (status header + payload as-is).
        AParcel_setDataPosition(realReply, 0);
        const int32_t rsize = AParcel_getDataSize(realReply);
        if (rsize > 0) AParcel_appendFrom(realReply, reply, 0, rsize);
        AParcel_delete(realReply);
        return STATUS_OK;
    }
    AIBinder* realSession = nullptr;
    LOGI("createSession sensor=%d user=%d ex=%d", sensorId, userId, (int)ex);
    st = AParcel_readStrongBinder(realReply, &realSession);
    AParcel_delete(realReply);
    if (st != STATUS_OK || !realSession) return STATUS_BAD_VALUE;

    sp->realSession = realSession;
    AIBinder_associateClass(realSession, sessionClass());
    sp->sessionProxy = AIBinder_new(sessionClass(), sp);
    // NOTE: session proxy deliberately stays system-stable (framework
    // calls it); only the callback proxy handed to the vendor HAL is
    // marked vendor-stable above.

    AParcel_writeInt32(reply, 0);
    return AParcel_writeStrongBinder(reply, sp->sessionProxy);
}

// ---------------------------------------------------------------------------
// Main: spawn the real HAL, take over its registration, serve forever.
// ---------------------------------------------------------------------------

volatile sig_atomic_t gChildPid = 0;

void onBinderDied(void*) {
    LOGE("real IFace binder died; exiting so init restarts the shim");
    _exit(1);
}

}  // namespace

int main() {
    signal(SIGPIPE, SIG_IGN);
    gLogFile = std::fopen("/data/vendor/faced.log", "a");

    const pid_t child = fork();
    if (child == 0) {
        execl(kRealBinary, kRealBinary, static_cast<char*>(nullptr));
        LOGE("exec %s: %s", kRealBinary, strerror(errno));
        _exit(127);
    }
    if (child < 0) {
        LOGE("fork: %s", strerror(errno));
        return 1;
    }
    gChildPid = child;
    LOGI("spawned real HAL pid=%d", (int)child);

    // Reap/notice real-child death (init then restarts this shim).
    std::thread([] {
        int status = 0;
        pid_t r;
        while ((r = waitpid(gChildPid, &status, 0)) < 0 && errno == EINTR) {
        }
        (void)r;
        LOGE("real HAL child exited (status=%d); exiting", status);
        _exit(1);
    }).detach();

    AIBinder* real = waitForIface();
    if (!real) {
        LOGE("real IFace service not found");
        return 1;
    }
    auto* fp = new FaceProxy();
    fp->realIface = real;
    AIBinder_associateClass(real, ifaceClass());

    AIBinder_DeathRecipient* recipient = AIBinder_DeathRecipient_new(onBinderDied);
    AIBinder_linkToDeath(real, recipient, nullptr);

    startBinderPool(4);

    AIBinder* shim = AIBinder_new(ifaceClass(), fp);
    const binder_status_t st = addIfaceService(shim);
    LOGI("addService(IFace/default) = %d (taking over from real HAL)", (int)st);
    if (st != STATUS_OK) {
        LOGE("could not take over IFace/default registration");
        return 1;
    }

    LOGI("faced proxy ready");
    joinBinderPool();
    return 0;
}
