// qspmhal_client_test: dlopen Bp client test for vendor.qti.qspmhal.IQspmhal
// Uses /system_ext/lib64/vendor.qti.qspmhal-V1-ndk.so BpQspmhal methods directly.
// NDK AIDL methods return ndk::ScopedAStatus by hidden sret (x8) -> struct with
// user-declared dtor forces that ABI. ProfData/ParcelableMemory are opaque
// buffers with placement-constructed std::strings at offsets verified from
// ProfData::readFromParcel / ParcelableMemory::readFromParcel disassembly:
//   ProfData: +0x00 ParcelableMemory, +0x30 int32, +0x38 string, +0x50 opt-string
//             (+0x68 presence byte), +0x70 string
//   ParcelableMemory: +0x00 MappableFile{fd@0,size@8,offset@16}, +0x18 string
//   BpQspmhal object: binder SpAIBinder at +0x20, size >= 0x70.
#include <android/binder_ibinder.h>
#include <android/binder_status.h>
#include <dlfcn.h>
using WaitFn = AIBinder* (*)(const char*);
using GetFn = AIBinder* (*)(const char*);
static WaitFn pWait = nullptr;
static GetFn pGet = nullptr;
// AServiceManager_* are exported by on-device libbinder_ndk.so but absent
// from the NDK r26b API31 stub, hence dlsym (same trick as the bridge).
#include <cstdio>
#include <cstdint>
#include <cstring>
#include <string>
#include <unistd.h>

struct ScopedAStatus {
    AStatus* s;
    ~ScopedAStatus(); // declared -> non-trivial return (sret via x8)
};
ScopedAStatus::~ScopedAStatus() {} // empty: we delete AStatus manually

using BpCtorFn = void (*)(void*, const void*); // (this, SpAIBinder const&)
using GetGpuFn = ScopedAStatus (*)(void*, int64_t, void*);
using GetCpuFn = ScopedAStatus (*)(void*, const std::string&, void*);
using SetInfoFn = ScopedAStatus (*)(void*, int64_t, const std::string&, const std::string&);
using SetProfFn = ScopedAStatus (*)(void*, const void*, int64_t, const std::string&, int32_t);
using GetHashFn = ScopedAStatus (*)(void*, std::string*);
using GetVerFn = ScopedAStatus (*)(void*, int32_t*);

static void dumpProf(const char* tag, char* buf) {
    int32_t fd; int64_t sz, off;
    memcpy(&fd, buf + 0, 4); memcpy(&sz, buf + 8, 8); memcpy(&off, buf + 16, 8);
    uint32_t v32; memcpy(&v32, buf + 0x30, 4);
    auto* sMem = new (buf + 0x18) std::string();
    auto* s1 = new (buf + 0x38) std::string();
    auto* s2 = new (buf + 0x50) std::string();
    unsigned char hasOpt = (unsigned char)buf[0x68];
    auto* s3 = new (buf + 0x70) std::string();
    // NOTE: readFromParcel already assigned into these objects; placement-new
    // above is only declaration for the dump path BEFORE the call (see caller:
    // we construct them empty, then readFromParcel assign()s over them).
    printf("%s: fd=%d size=%lld off=%lld v32=%u memName='%s' s1='%s' hasOpt=%d s2='%s' s3='%s'\n",
           tag, fd, (long long)sz, (long long)off, v32, sMem->c_str(), s1->c_str(),
           (int)hasOpt, s2->c_str(), s3->c_str());
    fflush(stdout);
    (void)sMem; (void)s1; (void)s2; (void)s3;
}

static char* makeProfData() {
    char* buf = (char*)calloc(1, 256);
    new (buf + 0x18) std::string("");
    new (buf + 0x38) std::string("");
    new (buf + 0x50) std::string("");
    new (buf + 0x70) std::string("");
    return buf;
}
static void dumpProf2(const char* tag, char* buf) {
    int32_t fd; int64_t sz, off;
    memcpy(&fd, buf + 0, 4); memcpy(&sz, buf + 8, 8); memcpy(&off, buf + 16, 8);
    uint32_t v32; memcpy(&v32, buf + 0x30, 4);
    auto* sMem = (std::string*)(buf + 0x18);
    auto* s1 = (std::string*)(buf + 0x38);
    auto* s2 = (std::string*)(buf + 0x50);
    unsigned char hasOpt = (unsigned char)buf[0x68];
    auto* s3 = (std::string*)(buf + 0x70);
    int fdsz = -1;
    if (fd >= 0) { fdsz = (int)lseek(fd, 0, SEEK_END); /* don't move? SEEK_END moves pos, fine for test */ }
    printf("%s: fd=%d memSize=%lld off=%lld v32=%u memName='%s' s1='%s' hasOpt=%d s2='%s' s3='%s' fdFileSize=%d\n",
           tag, fd, (long long)sz, (long long)off, v32, sMem->c_str(), s1->c_str(),
           (int)hasOpt, s2->c_str(), s3->c_str(), fdsz);
    fflush(stdout);
}

int main(int argc, char** argv) {
    setbuf(stdout, NULL);
    void* v1 = dlopen("/system_ext/lib64/vendor.qti.qspmhal-V1-ndk.so", RTLD_NOW);
    if (!v1) { printf("dlopen V1 fail: %s\n", dlerror()); return 2; }
    BpCtorFn bpCtor = (BpCtorFn)dlsym(v1, "_ZN4aidl6vendor3qti7qspmhal9BpQspmhalC1ERKN3ndk10SpAIBinderE");
    GetGpuFn getGpu = (GetGpuFn)dlsym(v1, "_ZN4aidl6vendor3qti7qspmhal9BpQspmhal10getGpuProfElPNS2_8ProfDataE");
    GetCpuFn getCpu = (GetCpuFn)dlsym(v1, "_ZN4aidl6vendor3qti7qspmhal9BpQspmhal10getCpuProfERKNSt3__112basic_stringIcNS4_11char_traitsIcEENS4_9allocatorIcEEEEPNS2_8ProfDataE");
    SetInfoFn setInfo = (SetInfoFn)dlsym(v1, "_ZN4aidl6vendor3qti7qspmhal9BpQspmhal11setAppInfoHElRKNSt3__112basic_stringIcNS4_11char_traitsIcEENS4_9allocatorIcEEEESC_");
    SetProfFn setProf = (SetProfFn)dlsym(v1, "_ZN4aidl6vendor3qti7qspmhal9BpQspmhal13setAppProfileERKNS2_16ParcelableMemoryElRKNSt3__112basic_stringIcNS7_11char_traitsIcEENS7_9allocatorIcEEEENS2_7CommandE");
    GetHashFn getHash = (GetHashFn)dlsym(v1, "_ZN4aidl6vendor3qti7qspmhal9BpQspmhal16getInterfaceHashEPNSt3__112basic_stringIcNS4_11char_traitsIcEENS4_9allocatorIcEEEE");
    GetVerFn getVer = (GetVerFn)dlsym(v1, "_ZN4aidl6vendor3qti7qspmhal9BpQspmhal19getInterfaceVersionEPi");
    printf("syms ctor=%p gpu=%p cpu=%p info=%p prof=%p hash=%p ver=%p\n",
           (void*)bpCtor,(void*)getGpu,(void*)getCpu,(void*)setInfo,(void*)setProf,(void*)getHash,(void*)getVer);
    if (!bpCtor||!getGpu||!getCpu||!setInfo||!setProf) return 3;

    void* lbn = dlopen("/system/lib64/libbinder_ndk.so", RTLD_NOW);
    pWait = (WaitFn)dlsym(lbn, "AServiceManager_waitForService");
    pGet = (GetFn)dlsym(lbn, "AServiceManager_getService");
    printf("lbn=%p wait=%p get=%p\n", lbn, (void*)pWait, (void*)pGet);
    AIBinder* binder = pWait ? pWait("vendor.qti.qspmhal.IQspmhal/default") : nullptr;
    printf("waitForService binder=%p\n", (void*)binder);
    if (!binder && pGet) {
        binder = pGet("vendor.qti.qspmhal.IQspmhal/default");
        printf("getService binder=%p\n", (void*)binder);
    }
    if (!binder) return 4;
    printf("binder descriptor check: class=%p\n", (void*)AIBinder_getClass(binder));

    // SpAIBinder { AIBinder* } ; Bp object >= 0x70 bytes
    struct Sp { AIBinder* p; } sp{binder};
    char* bpBuf = (char*)calloc(1, 256);
    bpCtor(bpBuf, &sp);
    printf("Bp constructed, vptr=%p binder@+0x20=%p\n", *(void**)bpBuf, *(void**)(bpBuf+0x20));

    // getInterfaceVersion / Hash (codes 0xffffff / 0xfffffe)
    if (getVer) {
        int32_t ver = -99;
        ScopedAStatus st = getVer(bpBuf, &ver);
        printf("getInterfaceVersion: ok=%d status=%d ver=%d\n", (int)AStatus_isOk(st.s), (int)AStatus_getStatus(st.s), ver);
        if (st.s) AStatus_delete(st.s);
    }
    if (getHash) {
        std::string hash;
        ScopedAStatus st = getHash(bpBuf, &hash);
        printf("getInterfaceHash: ok=%d status=%d hash='%s'\n", (int)AStatus_isOk(st.s), (int)AStatus_getStatus(st.s), hash.c_str());
        if (st.s) AStatus_delete(st.s);
    }

    // getGpuProf(0)
    {
        char* prof = makeProfData();
        ScopedAStatus st = getGpu(bpBuf, 0, prof);
        int ok = st.s ? (int)AStatus_isOk(st.s) : 0;
        int code = st.s ? (int)AStatus_getStatus(st.s) : -1;
        printf("getGpuProf(0): ok=%d status=%d\n", ok, code);
        if (ok) dumpProf2("gpuProf", prof);
        else dumpProf2("gpuProf(errbuf)", prof);
        if (st.s) AStatus_delete(st.s);
    }
    // getCpuProf("test"/"") try a couple names
    for (const char* name : {"", "test", "system"}) {
        char* prof = makeProfData();
        std::string nm(name);
        ScopedAStatus st = getCpu(bpBuf, nm, prof);
        int ok = st.s ? (int)AStatus_isOk(st.s) : 0;
        int code = st.s ? (int)AStatus_getStatus(st.s) : -1;
        printf("getCpuProf('%s'): ok=%d status=%d\n", name, ok, code);
        if (ok) dumpProf2("cpuProf", prof);
        if (st.s) AStatus_delete(st.s);
    }
    // setAppInfoH(12345, "a", "b")
    {
        std::string a("testPkg"), b("testClass");
        ScopedAStatus st = setInfo(bpBuf, 12345, a, b);
        printf("setAppInfoH(12345): ok=%d status=%d\n", st.s?(int)AStatus_isOk(st.s):0, st.s?(int)AStatus_getStatus(st.s):-1);
        if (st.s) AStatus_delete(st.s);
    }
    // setAppProfile(empty mem fd=-1, 12345, "name", cmd=0)
    if (setProf) {
        char* mem = (char*)calloc(1, 256);
        *(int32_t*)(mem+0) = -1; *(int64_t*)(mem+8) = 0; *(int64_t*)(mem+16) = 0;
        new (mem+0x18) std::string("");
        std::string nm("testProfile");
        ScopedAStatus st = setProf(bpBuf, mem, 12345, nm, 0);
        printf("setAppProfile(fd=-1): ok=%d status=%d\n", st.s?(int)AStatus_isOk(st.s):0, st.s?(int)AStatus_getStatus(st.s):-1);
        if (st.s) AStatus_delete(st.s);
    }
    printf("client done\n");
    return 0;
}
