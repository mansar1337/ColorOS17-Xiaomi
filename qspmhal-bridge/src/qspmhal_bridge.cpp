// qspmhal_bridge: AIDL vendor.qti.qspmhal.IQspmhal service (for the
// ColorOS system_server caller) forwarding to the stock HIDL
// vendor.qti.qspmhal@1.0::IQspmhal service on Xiaomi vendor.
//
// Without this, servicemanager logs on every access attempt:
//   "Tried to start aidl service vendor.qti.qspmhal.IQspmhal/default
//    as a lazy service, but was unable to ... service is not installed"
// because Xiaomi ships only the HIDL HAL.
//
// AIDL interface (from vendor.qti.qspmhal-V1-ndk.so, codes):
//   1 getGpuProf(long, out ProfData)
//   2 getCpuProf(string, out ProfData)
//   3 setAppInfoH(long, String, String) -> void
//   4 setAppProfile(ParcelableMemory, long, String, Command) -> void
// ProfData encoding is produced by the V1 lib's own
// ProfData::writeToParcel on a hand-built zeroed struct.
#include <android/binder_ibinder.h>
#include <android/binder_status.h>
#include <dlfcn.h>
#include <cstdio>
#include <cstdint>
#include <cstring>
#include <string>
#include <mutex>
#include <condition_variable>
#include <functional>
#include <unistd.h>
#include <csignal>

struct Sp {
    void* p = nullptr;
    ~Sp() {}
};
struct Ret {
    char buf[64] = {};
    ~Ret() {}
};

static void* libh() {
    static void* h = dlopen("/system/lib64/libbinder_ndk.so", RTLD_NOW);
    return h;
}
typedef binder_status_t (*add_fn)(AIBinder*, const char*);
typedef AIBinder* (*new_fn)(const AIBinder_Class*, void*);
typedef AIBinder_Class* (*define_fn)(const char*, AIBinder_Class_onCreate, AIBinder_Class_onDestroy, AIBinder_Class_onTransact);
typedef AStatus* (*status_new_ok_fn)(void);
typedef AStatus* (*status_new_err_fn)(binder_status_t);
typedef binder_status_t (*write_status_fn)(AParcel*, const AStatus*);
typedef void (*status_del_fn)(AStatus*);
// AParcel_readString(parcel, stringData, allocator): allocator =
// bool(void* stringData, int32_t length, char** buffer). The previous
// 2-arg (parcel, char**) typedef passed garbage as the allocator fn
// pointer and crashed in AParcel_readString on the first string arg.
struct StrAllocCtx { char* buf = nullptr; };
static bool strAlloc(void* data, int32_t len, char** out) {
    StrAllocCtx* c = (StrAllocCtx*)data;
    if (len < 0) { *out = nullptr; c->buf = nullptr; return true; }
    char* b = (char*)malloc(len > 0 ? len : 1);
    *out = b; c->buf = b;
    return b != nullptr;
}
typedef binder_status_t (*read_str_fn)(const AParcel*, void*, bool (*)(void*, int32_t, char**));
static std::string readParcelString(const AParcel* in) {
    static read_str_fn rs = (read_str_fn)dlsym(libh(), "AParcel_readString");
    StrAllocCtx ctx;
    binder_status_t rc = rs(in, &ctx, &strAlloc);
    std::string s = (rc == STATUS_OK && ctx.buf) ? std::string(ctx.buf) : std::string("");
    free(ctx.buf);
    return s;
}
typedef binder_status_t (*read_i64_fn)(const AParcel*, int64_t*);
typedef binder_status_t (*read_i32_fn)(const AParcel*, int32_t*);

// ---------- HIDL client ----------
struct hidl_memory {
    void* handle; // native_handle_t*
    size_t size;
};
// android::hardware::hidl_string layout (verified from libhidlbase.so
// hidl_string(const char*) ctor): { const char* data @0; uint32_t size @8;
// uint8_t owned @0xc; padding } = 16 bytes. This is NOT std::string
// (24 bytes); using std::string in callback/param signatures would
// misread callback output strings (garbage size/capacity -> crash).
struct hidl_string_t {
    const char* data;
    uint32_t size;
    uint8_t owned;
    uint8_t pad[3];
};
static hidl_string_t makeHidlString(const std::string& s) {
    hidl_string_t h;
    h.data = s.data();
    h.size = (uint32_t)s.size();
    h.owned = 0;
    h.pad[0] = h.pad[1] = h.pad[2] = 0;
    return h;
}
static std::string hidlStringToStd(const hidl_string_t& h) {
    return std::string(h.data ? h.data : "", h.size);
}
using GetServiceFn = Sp (*)(const std::string&, bool);
using HidlGetCpuFn = Ret (*)(void*, const hidl_string_t&,
    const std::function<void(const hidl_memory&, uint32_t, const hidl_string_t&, const hidl_string_t&, int32_t)>&);
using HidlGetGpuFn = Ret (*)(void*, uint32_t,
    const std::function<void(const hidl_memory&, uint32_t, const hidl_string_t&, const hidl_string_t&, const hidl_string_t&, int32_t)>&);
using HidlSetInfoFn = Ret (*)(void*, uint32_t, const hidl_string_t&, const hidl_string_t&);
using HidlSetProfFn = Ret (*)(void*, const hidl_memory&, uint32_t, const hidl_string_t&, int32_t);

static void* g_hidlLib = nullptr;
static void* g_hidlObj = nullptr;
static HidlGetCpuFn g_hidlGetCpu = nullptr;
static HidlGetGpuFn g_hidlGetGpu = nullptr;
static HidlSetInfoFn g_hidlSetInfo = nullptr;
static HidlSetProfFn g_hidlSetProf = nullptr;

static std::mutex g_hidlMutex;
static bool hidlInit() {
    std::lock_guard<std::mutex> lock(g_hidlMutex);
    if (g_hidlObj) return true;
    if (!g_hidlLib) {
        g_hidlLib = dlopen("/vendor/lib64/vendor.qti.qspmhal@1.0.so", RTLD_NOW);
        if (!g_hidlLib) { fprintf(stderr, "qspmhal_bridge: dlopen hidl iface fail: %s\n", dlerror()); return false; }
    }
    GetServiceFn getService = (GetServiceFn)dlsym(g_hidlLib,
        "_ZN6vendor3qti7qspmhal4V1_08IQspmhal10getServiceERKNSt3__112basic_stringIcNS4_11char_traitsIcEENS4_9allocatorIcEEEEb");
    g_hidlGetCpu = (HidlGetCpuFn)dlsym(g_hidlLib,
        "_ZN6vendor3qti7qspmhal4V1_011BpHwQspmhal10getCpuProfERKN7android8hardware11hidl_stringENSt3__18functionIFvRKNS5_11hidl_memoryEjS8_S8_NS2_6StatusEEEE");
    g_hidlGetGpu = (HidlGetGpuFn)dlsym(g_hidlLib,
        "_ZN6vendor3qti7qspmhal4V1_011BpHwQspmhal10getGpuProfEjNSt3__18functionIFvRKN7android8hardware11hidl_memoryEjRKNS7_11hidl_stringESD_SD_NS2_6StatusEEEE");
    g_hidlSetInfo = (HidlSetInfoFn)dlsym(g_hidlLib,
        "_ZN6vendor3qti7qspmhal4V1_011BpHwQspmhal11setAppInfoHEjRKN7android8hardware11hidl_stringES8_");
    g_hidlSetProf = (HidlSetProfFn)dlsym(g_hidlLib,
        "_ZN6vendor3qti7qspmhal4V1_011BpHwQspmhal13setAppProfileERKN7android8hardware11hidl_memoryEjRKNS5_11hidl_stringENS2_7CommandE");
    if (!getService || !g_hidlGetCpu || !g_hidlGetGpu || !g_hidlSetInfo || !g_hidlSetProf) {
        fprintf(stderr, "qspmhal_bridge: hidl symbols missing get=%p cpu=%p gpu=%p info=%p prof=%p\n",
            (void*)getService, (void*)g_hidlGetCpu, (void*)g_hidlGetGpu, (void*)g_hidlSetInfo, (void*)g_hidlSetProf);
        return false;
    }
    std::string instance("default");
    Sp sp = getService(instance, false);
    g_hidlObj = sp.p;
    fprintf(stderr, "qspmhal_bridge: hidl obj=%p\n", g_hidlObj);
    fflush(stderr);
    return g_hidlObj != nullptr;
}

// ---------- ProfData construction ----------
typedef binder_status_t (*prof_write_fn)(const void*, AParcel*);
typedef binder_status_t (*mem_read_fn)(void*, const AParcel*);
static prof_write_fn g_profWrite = nullptr;
static mem_read_fn g_memRead = nullptr;

static void* v1lib() {
    static void* h = dlopen("/system_ext/lib64/vendor.qti.qspmhal-V1-ndk.so", RTLD_NOW);
    if (h && !g_profWrite) {
        g_profWrite = (prof_write_fn)dlsym(h, "_ZNK4aidl6vendor3qti7qspmhal8ProfData13writeToParcelEP7AParcel");
        g_memRead = (mem_read_fn)dlsym(h, "_ZN4aidl6vendor3qti7qspmhal16ParcelableMemory13readFromParcelEPK7AParcel");
    }
    return h;
}

// Zeroed ProfData with given fields. Buffer intentionally leaked
// (calls are rare; process is long-lived).
static char* makeProfData(int fd, int64_t memSize, uint32_t v32,
                          const std::string& s1, bool hasOpt,
                          const std::string& s2opt, const std::string& s3) {
    char* buf = (char*)calloc(1, 256);
    // ParcelableMemory at +0: MappableFile { int32 fd; int64 size; int64 offset; }
    *(int32_t*)(buf + 0) = fd;
    *(int64_t*)(buf + 8) = memSize;
    *(int64_t*)(buf + 16) = 0;
    new (buf + 24) std::string(""); // memory name
    *(uint32_t*)(buf + 0x30) = v32;
    new (buf + 0x38) std::string(s1);
    if (hasOpt) {
        *(uint8_t*)(buf + 0x68) = 1; // optional presence
        new (buf + 0x50) std::string(s2opt);
    }
    new (buf + 0x70) std::string(s3);
    return buf;
}

static binder_status_t writeReply(AParcel* out, bool ok, char* profBuf) {
    static status_new_ok_fn newOk = (status_new_ok_fn)dlsym(libh(), "AStatus_newOk");
    // Device libbinder_ndk has no AStatus_newError symbol (null -> crash
    // on the error path, tombstone_03); AStatus_fromStatus is the
    // available equivalent.
    static status_new_err_fn newErr = (status_new_err_fn)dlsym(libh(), "AStatus_fromStatus");
    static write_status_fn writeStatus = (write_status_fn)dlsym(libh(), "AParcel_writeStatusHeader");
    static status_del_fn delStatus = (status_del_fn)dlsym(libh(), "AStatus_delete");
    if (!newOk || !newErr || !writeStatus || !delStatus) {
        fprintf(stderr, "qspmhal_bridge: writeReply missing fn newOk=%p newErr=%p write=%p del=%p\n",
                (void*)newOk, (void*)newErr, (void*)writeStatus, (void*)delStatus);
        fflush(stderr);
        return STATUS_UNKNOWN_ERROR;
    }
    AStatus* st = ok ? newOk() : newErr(STATUS_UNKNOWN_ERROR);
    binder_status_t rc = writeStatus(out, st);
    delStatus(st);
    if (rc != STATUS_OK) return rc;
    if (ok && profBuf && g_profWrite) {
        return g_profWrite(profBuf, out);
    }
    return STATUS_OK;
}

// native_handle helpers (layout: int version, int numFds, int numInts, data[])
static void* makeHandle(int fd, int numInts) {
    size_t sz = sizeof(int) * 3 + sizeof(int) * (1 + numInts);
    int32_t* h = (int32_t*)malloc(sz);
    h[0] = (int32_t)sz; h[1] = 1; h[2] = numInts; h[3] = fd;
    return h;
}
static int handleFd(void* handle) {
    return handle ? ((int32_t*)handle)[3] : -1;
}

struct ProfResult {
    bool done = false;
    int32_t status = -1;
    int fd = -1;
    size_t memSize = 0;
    uint32_t v32 = 0;
    std::string s1, s2, s3;
};

static bool callHidlGet(bool gpu, const std::string& name, uint32_t id, ProfResult& res) {
    if (!hidlInit()) return false;
    std::mutex m;
    std::condition_variable cv;
    if (!gpu) {
        auto cb = [&](const hidl_memory& mem, uint32_t v, const hidl_string_t& a,
                      const hidl_string_t& b, int32_t st) {
            res.fd = dup(handleFd(mem.handle));
            res.memSize = mem.size;
            res.v32 = v; res.s1 = hidlStringToStd(a); res.s2 = hidlStringToStd(b); res.status = st;
            std::lock_guard<std::mutex> lk(m);
            res.done = true;
            cv.notify_one();
        };
        hidl_string_t hn = makeHidlString(name);
        Ret r = g_hidlGetCpu(g_hidlObj, hn,
            std::function<void(const hidl_memory&, uint32_t, const hidl_string_t&, const hidl_string_t&, int32_t)>(cb));
        (void)r;
    } else {
        auto cb = [&](const hidl_memory& mem, uint32_t v, const hidl_string_t& a,
                      const hidl_string_t& b, const hidl_string_t& c, int32_t st) {
            res.fd = dup(handleFd(mem.handle));
            res.memSize = mem.size;
            res.v32 = v; res.s1 = hidlStringToStd(a); res.s2 = hidlStringToStd(b); res.s3 = hidlStringToStd(c); res.status = st;
            std::lock_guard<std::mutex> lk(m);
            res.done = true;
            cv.notify_one();
        };
        Ret r = g_hidlGetGpu(g_hidlObj, id,
            std::function<void(const hidl_memory&, uint32_t, const hidl_string_t&, const hidl_string_t&, const hidl_string_t&, int32_t)>(cb));
        (void)r;
    }
    std::unique_lock<std::mutex> lk(m);
    return cv.wait_for(lk, std::chrono::seconds(3), [&] { return res.done; }) && res.status == 0;
}

static void* onCreate(void* args) { return args; }
static void onDestroy(void*) {}

static binder_status_t onTransact(AIBinder* binder, uint32_t code, const AParcel* in, AParcel* out) {
    static read_i64_fn readI64 = (read_i64_fn)dlsym(libh(), "AParcel_readInt64");
    static read_i32_fn readI32 = (read_i32_fn)dlsym(libh(), "AParcel_readInt32");
    v1lib();
    switch (code) {
        case 0xffffff: { // getInterfaceVersion -> int32 (Bp code 0xffffff)
            static read_i32_fn dummy = readI32; (void)dummy;
            typedef binder_status_t (*wfn)(AParcel*, int32_t);
            static wfn writeI32 = (wfn)dlsym(libh(), "AParcel_writeInt32");
            binder_status_t rc = writeReply(out, true, nullptr);
            if (rc == STATUS_OK && writeI32) rc = writeI32(out, 1);
            return rc;
        }
        case 0xfffffe: { // getInterfaceHash -> String (Bp code 0xfffffe)
            typedef binder_status_t (*wfn)(AParcel*, const char*, int32_t);
            static wfn writeStr = (wfn)dlsym(libh(), "AParcel_writeString");
            static const char* kHash = "d43cd1309bd4375f541a73ac5fe6b77ad29ee729"; // IQspmhal::hash in V1 lib .rodata
            binder_status_t rc = writeReply(out, true, nullptr);
            if (rc == STATUS_OK && writeStr) rc = writeStr(out, kHash, (int32_t)strlen(kHash));
            return rc;
        }
        case 1: { // getGpuProf(long, out ProfData)
            int64_t id = 0;
            readI64(in, &id);
            ProfResult res;
            bool ok = callHidlGet(true, "", (uint32_t)id, res);
            fprintf(stderr, "qspmhal_bridge: getGpuProf id=%lld ok=%d hidlStatus=%d fd=%d memSize=%zu v32=%u s1='%s' s2='%s' s3='%s'\n",
                    (long long)id, (int)ok, res.status, res.fd, res.memSize, res.v32,
                    res.s1.c_str(), res.s2.c_str(), res.s3.c_str());
            fflush(stderr);
            // Always reply OK + ProfData (pass through whatever HIDL
            // returned, fd=-1/empty on failure): an error AStatus header
            // (INT_MIN exception code) aborts ubsan-instrumented Java
            // clients (observed: `service call` -> negate-overflow).
            char* buf = makeProfData(res.fd, (int64_t)res.memSize, res.v32, res.s1,
                                     res.done, res.s2, res.s3);
            binder_status_t rc = writeReply(out, true, buf);
            if (res.fd >= 0) close(res.fd);
            return rc;
        }
        case 2: { // getCpuProf(String, out ProfData)
            std::string name = readParcelString(in);
            ProfResult res;
            bool ok = callHidlGet(false, name, 0, res);
            fprintf(stderr, "qspmhal_bridge: getCpuProf name='%s' ok=%d hidlStatus=%d fd=%d memSize=%zu v32=%u s1='%s' s2='%s' s3='%s'\n",
                    name.c_str(), (int)ok, res.status, res.fd, res.memSize, res.v32,
                    res.s1.c_str(), res.s2.c_str(), res.s3.c_str());
            fflush(stderr);
            char* buf = makeProfData(res.fd, (int64_t)res.memSize, res.v32, res.s1,
                                     res.done, res.s2, res.s3);
            binder_status_t rc = writeReply(out, true, buf);
            if (res.fd >= 0) close(res.fd);
            return rc;
        }
        case 3: { // setAppInfoH(long, String, String)
            int64_t id = 0;
            readI64(in, &id);
            std::string ss1 = readParcelString(in);
            std::string ss2 = readParcelString(in);
            if (hidlInit()) {
                hidl_string_t h1 = makeHidlString(ss1);
                hidl_string_t h2 = makeHidlString(ss2);
                Ret r = g_hidlSetInfo(g_hidlObj, (uint32_t)id, h1, h2);
                (void)r;
            }
            return writeReply(out, true, nullptr);
        }
        case 4: { // setAppProfile(ParcelableMemory, long, String, Command)
            int32_t hdr = 0;
            readI32(in, &hdr); // Bp writes an int32 before the parcelable
            char* memBuf = (char*)calloc(1, 256);
            new (memBuf + 0x18) std::string(""); // ParcelableMemory name string: construct before readFromParcel assigns into it
            if (g_memRead) g_memRead(memBuf, in);
            int64_t id = 0;
            int32_t cmd = 0;
            readI64(in, &id);
            std::string s = readParcelString(in);
            readI32(in, &cmd);
            if (hidlInit()) {
                int fd = *(int32_t*)(memBuf + 0);
                int64_t msize = *(int64_t*)(memBuf + 8);
                void* handle = makeHandle(fd >= 0 ? dup(fd) : -1, 0);
                // native_handle with fd=-1 is invalid; only forward when we have a real fd
                if (fd >= 0) {
                    hidl_memory hm{handle, (size_t)msize};
                    std::string ss = s;
                    hidl_string_t hs = makeHidlString(ss);
                    Ret r = g_hidlSetProf(g_hidlObj, hm, (uint32_t)id, hs, cmd);
                    (void)r;
                    close(((int32_t*)handle)[3]);
                }
                free(handle);
            }
            return writeReply(out, true, nullptr);
        }
        default:
            return STATUS_UNKNOWN_ERROR;
    }
}

static void sigHandler(int sig) {
    const char* m1 = "qspmhal_bridge: received signal ";
    (void)!write(STDERR_FILENO, m1, strlen(m1));
    char b[16]; int n = 0; int v = sig;
    char tmp[16]; int tn = 0;
    if (v == 0) tmp[tn++] = '0';
    while (v > 0) { tmp[tn++] = char('0' + (v % 10)); v /= 10; }
    while (tn > 0) b[n++] = tmp[--tn];
    b[n++] = '\n';
    (void)!write(STDERR_FILENO, b, n);
    _exit(128 + sig);
}

int main() {
    signal(SIGTERM, sigHandler);
    signal(SIGINT, sigHandler);
    fprintf(stderr, "qspmhal_bridge: starting pid=%d\n", (int)getpid()); fflush(stderr);
    static add_fn addService = (add_fn)dlsym(libh(), "AServiceManager_addService");
    static new_fn newBinder = (new_fn)dlsym(libh(), "AIBinder_new");
    static define_fn defClass = (define_fn)dlsym(libh(), "AIBinder_Class_define");
    v1lib();
    AIBinder_Class* clazz = defClass("vendor.qti.qspmhal.IQspmhal", onCreate, onDestroy, onTransact);
    if (!clazz) { fprintf(stderr, "qspmhal_bridge: define failed\n"); return 1; }
    AIBinder* binder = newBinder(clazz, nullptr);
    if (!binder) { fprintf(stderr, "qspmhal_bridge: new binder failed\n"); return 1; }
    // VINTF stability marking: BnQspmhal::createBinder() marks the binder
    // VINTF-stable + associateClass, and that is required for
    // cross-partition NDK clients (AIBinder_prepareTransaction returns
    // STATUS_INVALID_OPERATION/-38 without it, verified on device).
    // BUT the same marking makes *system* servicemanager reject
    // addService for this HAL name (-3, verified on device: unmarked
    // binder registers ->0 in system SM, marked binder is refused).
    // libbinder_ndk routes registration to the VND servicemanager when
    // /proc/self/exe is under /vendor or /odm, and to the system
    // servicemanager otherwise. So: mark only in vendor mode (tree
    // integration, binary in /vendor/bin); in runtime-module mode
    // (/data/local/tmp -> system SM) skip marking, which is the path
    // the Java system_server caller uses successfully.
    bool vendorExe = false;
    {
        char exePath[512];
        ssize_t n = readlink("/proc/self/exe", exePath, sizeof(exePath) - 1);
        if (n > 0) {
            exePath[n] = '\0';
            vendorExe = (strncmp(exePath, "/vendor/", 8) == 0 || strncmp(exePath, "/odm/", 5) == 0);
            fprintf(stderr, "qspmhal_bridge: exe=%s vendorExe=%d\n", exePath, (int)vendorExe);
        }
    }
    if (vendorExe) {
        typedef void (*mark_fn)(AIBinder*);
        mark_fn markVintf = (mark_fn)dlsym(libh(), "AIBinder_markVintfStability");
        if (markVintf) { markVintf(binder); fprintf(stderr, "qspmhal_bridge: marked VINTF stability\n"); }
        else fprintf(stderr, "qspmhal_bridge: WARN AIBinder_markVintfStability missing\n");
        typedef bool (*assoc_fn)(AIBinder*, const AIBinder_Class*);
        assoc_fn assoc = (assoc_fn)dlsym(libh(), "AIBinder_associateClass");
        if (assoc) {
            bool ok = assoc(binder, clazz);
            fprintf(stderr, "qspmhal_bridge: associateClass -> %d\n", (int)ok);
        }
    } else {
        fprintf(stderr, "qspmhal_bridge: system-SM mode, skipping VINTF mark/associate\n");
    }
    fflush(stderr);
    // Retry registration instead of exiting: killing a previous instance
    // leaves a stale servicemanager entry until its death is processed,
    // and the first addService then fails (-3 observed on device, exit
    // left the service unregistered and lazy-start spam resumed).
    binder_status_t st = STATUS_UNKNOWN_ERROR;
    for (int attempt = 1; ; attempt++) {
        st = addService(binder, "vendor.qti.qspmhal.IQspmhal/default");
        fprintf(stderr, "qspmhal_bridge: addService attempt %d -> %d\n", attempt, (int)st);
        fflush(stderr);
        if (st == STATUS_OK) break;
        sleep(2);
    }
    fprintf(stderr, "qspmhal_bridge: registered IQspmhal/default -> %d\n", (int)st);
    fflush(stderr);
    // Warm HIDL connection so first client call is fast / surfaces errors
    // early. Failure is non-fatal: getters retry lazily and fall back to
    // error replies (hidlInit returns bool, never exits).
    fprintf(stderr, "qspmhal_bridge: warming HIDL...\n"); fflush(stderr);
    bool warm = hidlInit();
    fprintf(stderr, "qspmhal_bridge: HIDL warm-init -> %d (continuing regardless)\n", (int)warm);
    fflush(stderr);
    // Serve binder transactions: joinThreadPool starts the pool and
    // blocks. (pause() here was a bug: with no binder threads, every
    // client transaction hangs forever in the kernel queue.)
    typedef void (*join_fn)(void);
    join_fn joinPool = (join_fn)dlsym(libh(), "ABinderProcess_joinThreadPool");
    fprintf(stderr, "qspmhal_bridge: joining binder thread pool (fn=%p)\n", (void*)joinPool);
    fflush(stderr);
    if (joinPool) {
        joinPool();
        fprintf(stderr, "qspmhal_bridge: joinThreadPool returned (exiting)\n");
        fflush(stderr);
        return 1;
    }
    fprintf(stderr, "qspmhal_bridge: WARN ABinderProcess_joinThreadPool missing, pausing\n");
    fflush(stderr);
    while (true) pause();
    return 0;
}
