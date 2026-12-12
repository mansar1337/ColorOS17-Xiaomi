// Thin C++ HIDL shim for the Rust mfp-daemon rewrite.
//
// The original binary used generated HIDL BnHw/BpHw C++ classes from five
// interface libraries. This shim replaces them with a small raw-binder
// transport (kernel /dev/hwbinder protocol) plus libbinder/libhidlbase
// Parcel helpers, forwarding every method to Rust `extern "C"` handlers.
// All wire formats (transaction codes, parcel layouts, embedded-buffer
// vec/string encoding, interface hashes) were reverse-engineered from the
// interface libraries shipped in this firmware dump; see ANALYSIS.md.
//
// Deliberately header-light: no C++ stdlib headers are included (this
// machine's NDK sysroot is incomplete); only C headers and hand-written
// ABI declarations for libbinder/libhidlbase/libutils/libmisight symbols.

#include <stddef.h>
#include <new>
#include <stdint.h>
#include <stdbool.h>
#include <string.h>
#include <stdlib.h>
#include <stdio.h>
#include <unistd.h>
#include <fcntl.h>
#include <pthread.h>
#include <sys/ioctl.h>
#include <sys/mman.h>
#include <dlfcn.h>
#include <errno.h>

// NDK binder C API for the OPlus IOplusTouch AIDL stub (below),
// hand-declared like the rest of this shim (no NDK headers: mixing
// sysroots breaks the host libstdc++ headers).
typedef int32_t binder_status_t;
typedef uint32_t transaction_code_t;
struct AIBinder;
struct AIBinder_Class;
struct AParcel;
struct AStatus;
typedef void* (*AIBinder_Class_onCreate)(void* args);
typedef void (*AIBinder_Class_onDestroy)(void* user_data);
typedef binder_status_t (*AIBinder_Class_onTransact)(AIBinder* binder,
                                                     transaction_code_t code,
                                                     const AParcel* in, AParcel* out);
typedef bool (*AParcel_stringAllocator)(void* string_data, int32_t length, char** buffer);
enum {
    STATUS_OK = 0,
    STATUS_UNKNOWN_ERROR = (-2147483647 - 1),
    STATUS_UNKNOWN_TRANSACTION = -74, // -EBADMSG
};
extern "C" {
AIBinder_Class* AIBinder_Class_define(const char* interface_descriptor,
                                      AIBinder_Class_onCreate on_create,
                                      AIBinder_Class_onDestroy on_destroy,
                                      AIBinder_Class_onTransact on_transact);
AIBinder* AIBinder_new(const AIBinder_Class* clazz, void* args);
void AIBinder_decStrong(AIBinder* binder);
binder_status_t AServiceManager_addService(AIBinder* binder, const char* instance);
void ABinderProcess_startThreadPool();
AStatus* AStatus_newOk();
binder_status_t AParcel_writeStatusHeader(AParcel* parcel, const AStatus* status);
binder_status_t AParcel_readInt32(const AParcel* parcel, int32_t* value);
binder_status_t AParcel_writeInt32(AParcel* parcel, int32_t value);
binder_status_t AParcel_readInt64(const AParcel* parcel, int64_t* value);
binder_status_t AParcel_readStrongBinder(const AParcel* parcel, AIBinder** binder);
binder_status_t AParcel_writeString(AParcel* parcel, const char* string, int32_t length);
binder_status_t AParcel_readString(const AParcel* parcel, void* string_data,
                                   AParcel_stringAllocator allocator);
}

typedef int32_t status_t;
struct native_handle;

extern "C" int* __errno(void);
extern "C" int __android_log_print(int prio, const char* tag, const char* fmt, ...);

namespace std {
namespace __1 {
template <typename T> class char_traits;
template <typename T> class allocator;
template <typename C, typename Traits, typename Alloc> class basic_string;
typedef basic_string<char, char_traits<char>, allocator<char> > string;
} // namespace __1
} // namespace std


// ---------------------------------------------------------------------------
// Kernel binder ABI (values from <linux/android/binder.h>)
// ---------------------------------------------------------------------------

typedef uint64_t binder_uintptr_t;
typedef uint64_t binder_size_t;
typedef uint32_t binder_handle_t;

#define BINDER_WRITE_READ      0xC0306201U
#define BINDER_SET_MAX_THREADS 0x40046205U
#define BINDER_GET_SVC_MGR     0xC0046201U

#define BC_ACQUIRE             0x40046305U
#define BC_TRANSACTION         0x40406300U
#define BC_REPLY               0x40406301U
#define BC_FREE_BUFFER         0x40086303U
#define BC_TRANSACTION_SG      0x40486311U
#define BC_REPLY_SG            0x40486312U
#define BC_REGISTER_LOOPER     0x630BU
#define BC_ENTER_LOOPER        0x630CU
#define BC_REQUEST_DEATH_NOTIFICATION 0x4010630EU
#define BC_CLEAR_DEATH_NOTIFICATION   0x4010630FU
#define BC_DEAD_BINDER_DONE    0x40086310U

#define BR_TRANSACTION         0x80407202U
#define BR_TRANSACTION_SEC_CTX 0x80487202U
#define BR_REPLY               0x80407203U
#define BR_NOOP                0x720CU
#define BR_TRANSACTION_COMPLETE 0x7206U
#define BR_DEAD_BINDER         0x8008720FU
#define BR_FAILED_REPLY        0x7211U
#define BR_ERROR               0x8004720DU
#define BR_TRANSACTION_PENDING_FROZEN 0x7214U

#define TF_ONE_WAY 0x01U

#define BINDER_TYPE_BINDER 0x73622A85U
#define BINDER_TYPE_HANDLE 0x73682A85U
#define BINDER_TYPE_PTR 0x70742A85U

struct binder_object_header {
    uint32_t type;
    uint32_t flags;
};

struct flat_binder_object {
    struct binder_object_header hdr;
    union {
        binder_uintptr_t binder;
        binder_uintptr_t handle;
    };
    binder_uintptr_t cookie;
};

struct binder_transaction_data {
    union {
        binder_handle_t handle;
        binder_uintptr_t ptr;
    } target;
    binder_uintptr_t cookie;
    uint32_t code;
    uint32_t flags;
    int32_t sender_pid;
    uint32_t sender_euid;
    binder_size_t data_size;
    binder_size_t offsets_size;
    union {
        struct {
            binder_uintptr_t buffer;
            binder_uintptr_t offsets;
        } ptr;
        uint8_t buf[8];
    } data;
};

struct binder_transaction_data_sg {
    struct binder_transaction_data transaction_data;
    binder_size_t buffers_size;
};

struct binder_write_read {
    binder_size_t write_size;
    binder_size_t write_consumed;
    binder_uintptr_t write_buffer;
    binder_size_t read_size;
    binder_size_t read_consumed;
    binder_uintptr_t read_buffer;
};

struct binder_handle_cookie {
    binder_handle_t handle;
    binder_uintptr_t cookie;
};

// ---------------------------------------------------------------------------
// Minimal ABI declarations for libbinder / libutils / libhidlbase symbols.
// Objects crossing the boundary are always allocated with slack storage
// and constructed by the libraries themselves.
// ---------------------------------------------------------------------------

namespace android {

class RefBase {
public:
    RefBase();
    void incStrong(const void* id) const;
    void decStrong(const void* id) const;
};

class IBinder : public RefBase {};

class BBinder : public IBinder {
public:
    BBinder();
    ~BBinder();
private:
    uint8_t mStorage[512];
};


template <typename T>
class sp {
    T* mPtr;
    static long adjustable(T* p) {
        void** vptr = *reinterpret_cast<void***>(p);
        return *reinterpret_cast<long*>((char*)vptr - 0x18);
    }
    static void inc_ref(T* p) {
        if (!p) return;
        RefBase* rb = reinterpret_cast<RefBase*>((char*)p + adjustable(p));
        rb->incStrong(p);
    }
    static void dec_ref(T* p) {
        if (!p) return;
        RefBase* rb = reinterpret_cast<RefBase*>((char*)p + adjustable(p));
        rb->decStrong(p);
    }
public:
    sp() : mPtr(nullptr) {}
    explicit sp(T* p) : mPtr(p) { inc_ref(mPtr); }
    sp(const sp& o) : mPtr(o.mPtr) { inc_ref(mPtr); }
    sp& operator=(const sp& o) {
        if (this != &o) {
            dec_ref(mPtr);
            mPtr = o.mPtr;
            inc_ref(mPtr);
        }
        return *this;
    }
    ~sp() { dec_ref(mPtr); }
    T* get() const { return mPtr; }
    T* operator->() const { return mPtr; }
    explicit operator bool() const { return mPtr != nullptr; }
};

class String16 {
public:
    String16(const char16_t* str);
    ~String16();
    size_t size() const;
    const char16_t* string() const;
private:
    uint8_t mUnused[64];
};

class Parcel {
    // Non-empty dummy member: prevents empty-base optimisation from
    // collapsing this subobject to offset 0 inside hardware::Parcel
    // (real android::Parcel is ~128 bytes; we never allocate by sizeof).
    uint8_t mStorage[128];
public:
    Parcel();
    ~Parcel();
    status_t writeInt32(int32_t val);
    status_t writeUint32(uint32_t val);
    status_t writeInt64(int64_t val);
    status_t writeUint64(uint64_t val);
    status_t writeBool(bool val);
    int32_t readInt32() const;
    uint32_t readUint32() const;
    int64_t readInt64() const;
    uint64_t readUint64() const;
    bool readBool() const;
    float readFloat() const;
    status_t write(const void* data, size_t len);
    status_t read(void* data, size_t len);
    status_t writeString16(const String16& str);
    status_t writeStrongBinder(const sp<IBinder>& binder);
    String16 readString16() const;
    const uint8_t* data() const;
    size_t dataSize() const;
    size_t dataPosition() const;
    status_t setDataPosition(size_t pos) const;
    status_t setData(const uint8_t* data, size_t len);
    int objectsCount() const;
};

class IPCThreadState {
public:
    static IPCThreadState* self();
    status_t transact(int handle, uint32_t code, const Parcel& data,
                      Parcel* reply, uint32_t flags);
};

class ProcessState {
public:
    static sp<ProcessState> self();
    sp<IBinder> getStrongProxyForHandle(int handle);
    void startThreadPool();
};

} // namespace android

namespace android {
namespace hidl {
namespace base {
namespace V1_0 {
class IBase;
} // namespace V1_0
} // namespace base
namespace manager {
namespace V1_0 {
class IServiceManager {
public:
    static sp<IServiceManager> getService(const std::__1::string& name, bool allowLazy);
};
} // namespace V1_0
namespace V1_2 {
class IServiceManager {
public:
    static sp<IServiceManager> getService(const std::__1::string& name, bool allowLazy);
};
} // namespace V1_2
} // namespace manager
} // namespace hidl
} // namespace android

namespace android {
namespace frameworks {
namespace sensorservice {
namespace V1_0 {
class ISensorManager {
public:
    static sp<ISensorManager> getService(const std::__1::string& name, bool allowLazy);
};
} // namespace V1_0
} // namespace sensorservice
} // namespace frameworks
} // namespace android

namespace vendor {
namespace xiaomi {
namespace hw {
namespace touchfeature {
namespace V1_0 {
class ITouchFeature {
public:
    static android::sp<ITouchFeature> tryGetService(const std::__1::string& name, bool allowLazy);
};
} // namespace V1_0
} // namespace touchfeature
} // namespace hw
} // namespace xiaomi
} // namespace vendor

namespace android {
namespace hardware {
class IBinder;
class hidl_death_recipient;
namespace biometrics {
namespace fingerprint {
namespace V2_1 {
class BpHwBiometricsFingerprintClientCallback {
public:
    explicit BpHwBiometricsFingerprintClientCallback(const sp<android::hardware::IBinder>& binder);
private:
    uint8_t mStorage[1024];
};
} // namespace V2_1
} // namespace fingerprint
} // namespace biometrics
} // namespace hardware
} // namespace android

namespace android {


namespace hardware {

// hardware::Parcel embeds its android::Parcel base at offset +0x20
// (verified from writeBuffer/initState field offsets in libhidlbase:
// mData at +0x28, mDataPos at +0x40). Model that with a 32-byte prefix
// base so `this` adjustment for android::Parcel methods is correct.
struct ParcelPrefix {
    uint8_t mBytes[32];
};

class Parcel : public ParcelPrefix, public ::android::Parcel {
public:
    Parcel();
    ~Parcel();
    void initState();
    bool enforceInterface(const char* interfaceName) const;
    status_t writeInterfaceToken(const char* interfaceName);
    status_t writeBuffer(const void* data, size_t len, size_t* outLen);
    status_t writeEmbeddedBuffer(const void* data, size_t len, size_t* outLen,
                                   size_t parentOffset, size_t parentLen);
    status_t readBuffer(size_t minSize, size_t* outLen, const void** outBuffer) const;
    status_t readNullableEmbeddedBuffer(size_t len, size_t* outLen, size_t parentOffset,
                                          size_t parentLen, const void** outBuffer) const;
    status_t readNullableStrongBinder(sp<IBinder>* outBinder) const;
    status_t writeStrongBinder(const ::android::sp<::android::hardware::IBinder>& binder)
        asm("_ZN7android8hardware6Parcel17writeStrongBinderERKNS_2spINS0_7IBinderEEE");
    status_t readNullableNativeHandleNoDup(const native_handle** handle, bool dup,
                                            size_t parentOffset, size_t parentLen) const;
};

class hidl_string {
public:
    const char* c_str() const;
    size_t size() const;
    const char* mBuffer;
    size_t mSize;
    bool mOwnsBuffer;
    uint8_t mPad[7];
};

struct Status {
    int32_t exceptionCode;
    uint32_t mPad;
    hidl_string exceptionMessage;
    ~Status();
    static Status ok();
};

status_t writeToParcel(const Status& status, Parcel* parcel);
status_t readFromParcel(Status* status, const Parcel& parcel);
status_t writeEmbeddedToParcel(const hidl_string& str, Parcel* parcel,
                                size_t parentOffset, size_t parentLen);
status_t readEmbeddedFromParcel(const hidl_string& str, const Parcel& parcel,
                                 size_t parentOffset, size_t parentLen);

void configureRpcThreadpool(size_t maxThreads, bool callerWillJoin);
void joinRpcThreadpool();

} // namespace hardware
} // namespace android

// libc++ string (std::__1) — only for libmisight's MiEvent::putInt ABI.
namespace std {
namespace __1 {
template <typename T> class char_traits;
template <typename T> class allocator;
template <typename C, typename Traits, typename Alloc>
class basic_string {
public:
    basic_string(const char* s);
    ~basic_string();
    uint8_t mStorage[32];
};
typedef basic_string<char, char_traits<char>, allocator<char> > string;
} // namespace __1
} // namespace std

namespace android {
class MiEvent {
public:
    MiEvent(unsigned int code);
    ~MiEvent();
    int putInt(const std::__1::string& key, int value);
};
class MiSight {
public:
    static int sendEvent(MiEvent& event);
};
} // namespace android

using android::hardware::Parcel;
using android::hardware::Status;
using android::hardware::hidl_string;

// libhidlbase's Status destructor is header-defined (no exported symbol);
// provide the definition so our TU's ABI (hidden return for Status::ok)
// matches. Our Status values never own the exception message buffer.
namespace android {
namespace hardware {
Status::~Status() {}
} // namespace hardware
} // namespace android

// ---------------------------------------------------------------------------
// Rust entry points (implemented in src/*.rs)
// ---------------------------------------------------------------------------

extern "C" {
uint64_t mfp_rust_biometrics_set_notify(uint64_t callback_handle);
uint64_t mfp_rust_biometrics_pre_enroll();
int32_t mfp_rust_biometrics_enroll(const uint8_t* hat, uint32_t gid, uint32_t timeout_sec);
int32_t mfp_rust_biometrics_post_enroll();
uint64_t mfp_rust_biometrics_get_authenticator_id();
void mfp_rust_biometrics_cancel();
int32_t mfp_rust_biometrics_enumerate();
int32_t mfp_rust_biometrics_remove(uint32_t gid, uint32_t fid);
int32_t mfp_rust_biometrics_set_active_group(uint32_t gid, const char* store_path);
void mfp_rust_biometrics_authenticate(uint64_t operation_id, uint32_t gid);
void mfp_rust_biometrics_debug(int32_t fd, uint32_t num_options);
// OPlus ColorOS extension (vendor.oplus...@2.1 IBiometricsFingerprint)
uint64_t mfp_rust_biometrics_set_hal_callback(uint64_t callback_handle);
void mfp_rust_biometrics_on_finger_down(int32_t x, int32_t y, float minor, float major);
void mfp_rust_biometrics_on_finger_up();
int32_t mfp_rust_oplus_send_cmd(int32_t cmd_id, const uint8_t* data, size_t len);
// Display panel feature HAL (xiaomi2oplus, src/display_panel.rs)
int32_t mfp_rust_display_panel_get(int32_t id, uint32_t* out_vals, uint32_t* out_count);
int32_t mfp_rust_display_panel_set(int32_t id, const uint32_t* vals, uint32_t count);
int32_t mfp_rust_display_panel_info(int32_t id, uint8_t* out_buf, uint32_t cap);
// OPlus touch HAL AIDL stub (translated in Rust, src/touch.rs)
int32_t mfp_rust_touch_write_node(int32_t device_id, int32_t node_flag, const char* info);
int32_t mfp_rust_touch_read_node(int32_t device_id, int32_t node_flag, char* buf, uint32_t cap);
int32_t mfp_rust_xiaomi_ext_cmd(uint32_t cmd, uint32_t param);
void mfp_rust_tunnel_set_notify(uint64_t callback_handle);
int32_t mfp_rust_tunnel_invoke_command(int32_t cmd, const int8_t* data, size_t len);
void mfp_rust_sensortest_stub(uint32_t method_code);
void mfp_rust_navigation_stub(uint32_t method_code);
bool mfp_rust_navigation_is_enabled();
void mfp_rust_touch_service_died();
void mfp_rust_sensor_event(const void* event80);
}

// ---------------------------------------------------------------------------
// Parcel storage helper (hardware::Parcel via placement construction)
// ---------------------------------------------------------------------------

struct HwParcel {
    alignas(8) uint8_t storage[1024];
    Parcel* p() { return reinterpret_cast<Parcel*>(storage); }
    HwParcel() {
        memset(storage, 0, sizeof(storage));
        new (storage) Parcel();
    }
    ~HwParcel() {} // leak: ~Parcel crashes on our parcels (freeDataNoInit)
    HwParcel(const HwParcel&) = delete;
    HwParcel& operator=(const HwParcel&) = delete;
};

// Defined below (needs dispatch_* handlers); used by the server loop and
// by the client path for nested inbound transactions.
static bool service_incoming_txn(const binder_transaction_data& tr,
                                 const uint8_t* rbuf, void* mmapBase,
                                 int fd, uint8_t* wbuf);

// ---------------------------------------------------------------------------
// Raw binder transport (client side, mutex-serialised synchronous calls)
// ---------------------------------------------------------------------------

struct BinderClient {
    int fd;
    pthread_mutex_t mutex;
    uint8_t* rbuf;
    uint8_t* wbuf;
    BinderClient() : fd(-1), rbuf(nullptr), wbuf(nullptr) {
        pthread_mutexattr_t mattr;
        pthread_mutexattr_init(&mattr);
        pthread_mutexattr_settype(&mattr, PTHREAD_MUTEX_RECURSIVE);
        pthread_mutex_init(&mutex, &mattr);
        pthread_mutexattr_destroy(&mattr);
    }
    void* mmapBase = nullptr;
    bool openOk = false;
    // Guarded by the (recursive) mutex: main and server threads both call
    // open(); without this they can see fd>=0 before buffers exist.
    bool open() {
        pthread_mutex_lock(&mutex);
        if (openOk) { pthread_mutex_unlock(&mutex); return true; }
        fd = ::open("/dev/hwbinder", O_RDWR | O_CLOEXEC);
        if (fd < 0) { pthread_mutex_unlock(&mutex); return false; }
        rbuf = (uint8_t*)malloc(1 << 20);
        wbuf = (uint8_t*)malloc(1 << 20);
        mmapBase = mmap(nullptr, 1 << 20, PROT_READ, MAP_SHARED, fd, 0);
        if (mmapBase == MAP_FAILED) mmapBase = nullptr;
        if (!rbuf || !wbuf) { pthread_mutex_unlock(&mutex); return false; }
        android::ProcessState::self()->startThreadPool();
        // Acquire a reference on the context manager (handle 0); without
        // a ref the driver answers BR_FAILED_REPLY to transactions to it.
        {
            uint32_t cmds[2] = {BC_ACQUIRE, 0};
            memcpy(wbuf, cmds, sizeof(cmds));
            binder_write_read bwr;
            memset(&bwr, 0, sizeof(bwr));
            bwr.read_size = 1 << 20;
            bwr.read_buffer = (binder_uintptr_t)rbuf;
            bwr.write_size = sizeof(cmds);
            bwr.write_buffer = (binder_uintptr_t)wbuf;
            if (::ioctl(fd, BINDER_WRITE_READ, &bwr) < 0) {
                pthread_mutex_unlock(&mutex);
                return false;
            }
        }
        openOk = true;
        pthread_mutex_unlock(&mutex);
        return true;
    }
    bool write_read(binder_write_read& bwr) {
        return ::ioctl(fd, BINDER_WRITE_READ, &bwr) >= 0;
    }
    // Raw synchronous transaction (used for sensor calls whose parcels
    // carry no embedded buffers beyond the token, plus manual offsets).
    // Caller holds mutex. Kernel offsets are supplied explicitly (only
    // BINDER/HANDLE/FD objects; PTR embedded objects are excluded, as in
    // libbinder's flatten step).
    bool transact_locked(uint32_t handle, uint32_t code, uint32_t flags,
                         Parcel& data, Parcel* replyOut,
                         const binder_size_t* offsets = nullptr,
                         size_t offsetsSize = 0, size_t buffersSize = 0) {
        size_t wpos = 0;
        uint32_t cmd = buffersSize > 0 ? BC_TRANSACTION_SG : BC_TRANSACTION;
        memcpy(wbuf + wpos, &cmd, 4); wpos += 4;
        binder_transaction_data tr;
        memset(&tr, 0, sizeof(tr));
        tr.target.handle = handle;
        tr.cookie = 0;
        tr.code = code;
        tr.flags = flags;
        tr.data_size = data.dataSize();
        tr.data.ptr.buffer = (binder_uintptr_t)data.data();
        tr.data.ptr.offsets = (binder_uintptr_t)offsets;
        tr.offsets_size = offsetsSize;
        if (buffersSize > 0) {
            binder_transaction_data_sg sg;
            sg.transaction_data = tr;
            sg.buffers_size = buffersSize;
            memcpy(wbuf + wpos, &sg, sizeof(sg)); wpos += sizeof(sg);
        } else {
            memcpy(wbuf + wpos, &tr, sizeof(tr)); wpos += sizeof(tr);
        }
        binder_write_read bwr;
        memset(&bwr, 0, sizeof(bwr));
        bwr.read_size = 1 << 20;
        bwr.read_buffer = (binder_uintptr_t)rbuf;
        bwr.write_size = wpos;
        bwr.write_buffer = (binder_uintptr_t)wbuf;
        if (!write_read(bwr)) return false;

        if (flags & TF_ONE_WAY) return true;
        for (int iter = 0; iter < 1000; iter++) {
            size_t rpos = 0;
            size_t rsize = bwr.read_consumed;
            while (rpos + 4 <= rsize) {
                uint32_t rc;
                memcpy(&rc, rbuf + rpos, 4);
                rpos += 4;
                if (rc == BR_REPLY) {
                    if (rpos + sizeof(binder_transaction_data) > rsize) return false;
                    binder_transaction_data rtr;
                    memcpy(&rtr, rbuf + rpos, sizeof(rtr));
                    if (!replyOut) return true;
                    if (rtr.data_size == 0) {
                        replyOut->setData(nullptr, 0);
                        return true;
                    }
                    // Kernel may return the reply buffer pointer untagged
                    // while our malloc'd rbuf is tagged (top byte). Compare
                    // untagged addresses.
                    uintptr_t srcRaw = (uintptr_t)rtr.data.ptr.buffer;
                    uintptr_t baseRaw = (uintptr_t)rbuf;
                    uintptr_t srcOff = (srcRaw & 0x00FFFFFFFFFFFFFFULL) -
                                       (baseRaw & 0x00FFFFFFFFFFFFFFULL);
                    const uint8_t* src = nullptr;
                    if (srcOff <= (1 << 20) && srcOff + rtr.data_size <= (1 << 20)) {
                        src = rbuf + srcOff;
                    } else if (mmapBase) {
                        uintptr_t mmapOff = (srcRaw & 0x00FFFFFFFFFFFFFFULL) -
                                            ((uintptr_t)mmapBase & 0x00FFFFFFFFFFFFFFULL);
                        if (mmapOff + rtr.data_size <= (1 << 20)) {
                            src = (const uint8_t*)mmapBase + mmapOff;
                        }
                    }

                    if (!src) return false;
                    replyOut->setData(src, (size_t)rtr.data_size);
                    return true;
                }
                if (rc == BR_FAILED_REPLY) return false;
                if (rc == BR_TRANSACTION_COMPLETE || rc == BR_NOOP ||
                    rc == BR_TRANSACTION_PENDING_FROZEN) {
                    continue;
                }
                if (rc == BR_TRANSACTION || rc == BR_TRANSACTION_SEC_CTX) {
                    if (rpos + sizeof(binder_transaction_data) > rsize) return false;
                    binder_transaction_data itr;
                    memcpy(&itr, rbuf + rpos, sizeof(itr));
                    rpos += sizeof(itr);
                    if (rc == BR_TRANSACTION_SEC_CTX && rpos + 8 <= rsize) rpos += 8;

                    service_incoming_txn(itr, rbuf, mmapBase, fd, wbuf);
                    {
                        size_t wp3 = 0;
                        uint32_t fc = BC_FREE_BUFFER;
                        memcpy(wbuf + wp3, &fc, 4); wp3 += 4;
                        uintptr_t bp = (uintptr_t)itr.data.ptr.buffer;
                        memcpy(wbuf + wp3, &bp, 8); wp3 += 8;
                        memset(&bwr, 0, sizeof(bwr));
                        bwr.read_size = 0;
                        bwr.read_buffer = (binder_uintptr_t)rbuf;
                        bwr.write_size = wp3;
                        bwr.write_buffer = (binder_uintptr_t)wbuf;
                        write_read(bwr);
                    }
                    // rbuf was reused while servicing; discard and re-read.
                    break;
                }
                // Unknown BR command: skip its _IOC-sized payload if any.
                rpos += (rc >> 16) & 0x3fffU;
            }
            // No reply yet: block on the next read. Deliberately do NOT
            // enter the looper: inbound transactions (e.g. hwservicemanager
            // calling interfaceChain back into our binder during add) must
            // go to the server thread, not be consumed here.
            memset(&bwr, 0, sizeof(bwr));
            bwr.read_size = 1 << 20;
            bwr.read_buffer = (binder_uintptr_t)rbuf;
            bwr.write_size = 0;
            bwr.write_buffer = (binder_uintptr_t)wbuf;
            if (!write_read(bwr)) return false;
            if (bwr.read_consumed == 0) return false;
        }
        return false;
    }
    bool transact(uint32_t handle, uint32_t code, uint32_t flags,
                  Parcel& data, Parcel& reply,
                  const binder_size_t* offsets = nullptr, size_t offsetsSize = 0,
                  size_t buffersSize = 0) {
        pthread_mutex_lock(&mutex);
        bool ok = open() && transact_locked(handle, code, flags, data, &reply,
                                            offsets, offsetsSize, buffersSize);
        pthread_mutex_unlock(&mutex);
        return ok;
    }
    bool transact_oneway(uint32_t handle, uint32_t code, Parcel& data) {
        pthread_mutex_lock(&mutex);
        bool ok = open() && transact_locked(handle, code, TF_ONE_WAY, data, nullptr);
        pthread_mutex_unlock(&mutex);
        return ok;
    }
    // Transaction via libbinder IPCThreadState (production flatten path).
    bool transact_ipc(uint32_t handle, uint32_t code, uint32_t flags,
                      Parcel& data, Parcel* reply) {
        if (!open()) return false;
        pthread_mutex_lock(&mutex);
        status_t rc = android::IPCThreadState::self()->transact(
            (int)handle, code, data, reply, flags);

        pthread_mutex_unlock(&mutex);
        return rc == 0;
    }
    bool death_ctl(uint32_t cmd, uint32_t handle, uintptr_t cookie) {
        pthread_mutex_lock(&mutex);
        if (!open()) { pthread_mutex_unlock(&mutex); return false; }
        size_t wpos = 0;
        memcpy(wbuf + wpos, &cmd, 4); wpos += 4;
        binder_handle_cookie hc;
        hc.handle = handle;
        hc.cookie = cookie;
        memcpy(wbuf + wpos, &hc, sizeof(hc)); wpos += sizeof(hc);
        binder_write_read bwr;
        memset(&bwr, 0, sizeof(bwr));
        bwr.read_size = 1 << 20;
        bwr.read_buffer = (binder_uintptr_t)rbuf;
        bwr.write_size = wpos;
        bwr.write_buffer = (binder_uintptr_t)wbuf;
        bool ok = write_read(bwr);
        pthread_mutex_unlock(&mutex);
        return ok;
    }
};

static BinderClient g_client;

// ---------------------------------------------------------------------------
// Parcel helpers (HIDL embedded-buffer encodings)
// ---------------------------------------------------------------------------

static status_t write_status_ok(Parcel* p) {
    Status ok = Status::ok();
    return android::hardware::writeToParcel(ok, p);
}

struct VecHdr {
    const void* ptr;
    uint32_t size;
    bool owns;
    uint8_t pad[3];
};

static status_t write_hidl_string_value(Parcel* p, const char* s) {
    // In-parcel hidl_string header is 16 bytes: {ptr, u32 size, bool, pad}.
    struct StrHdr { const char* ptr; uint32_t size; bool owns; uint8_t pad[3]; };
    // Header storage must outlive the transaction: the parcel PTR object
    // points at it and the kernel copies from it at send time, after this
    // frame would be gone. Leak intentionally.
    StrHdr* hdrp = (StrHdr*)malloc(sizeof(StrHdr));
    StrHdr& hdr = *hdrp;
    memset(&hdr, 0, sizeof(hdr));
    hdr.ptr = s;
    hdr.size = (uint32_t)strlen(s);
    hdr.owns = false;
    hidl_string str;
    memset(&str, 0, sizeof(str));
    str.mBuffer = s;
    str.mSize = strlen(s);
    str.mOwnsBuffer = false;
    size_t headerOffset = 0;
    status_t rc = p->writeBuffer(&hdr, sizeof(hdr), &headerOffset);
    if (rc != 0) return rc;
    return android::hardware::writeEmbeddedToParcel(str, p, headerOffset, 0);
}

// Reads a hidl_string value; copies into out (NUL-terminated). Returns false on error.
static bool read_hidl_string_value(Parcel* p, char* out, size_t cap) {
    size_t len = 0;
    const void* hdr = nullptr;
    if (p->readBuffer(16, &len, &hdr) != 0 || !hdr) return false;
    hidl_string str;
    memset(&str, 0, sizeof(str));
    memcpy(&str, hdr, 16); // parcel header is 16 bytes
    if (android::hardware::readEmbeddedFromParcel(str, *p, len, 0) != 0) return false;
    if (!str.mBuffer) { if (cap) out[0] = 0; return true; }
    snprintf(out, cap, "%s", str.mBuffer);
    return true;
}

// Reads hidl_vec<uint8_t>; caller frees *outData. Returns false on error.
static bool read_byte_vec(Parcel* p, uint8_t** outData, size_t* outLen) {
    *outData = nullptr;
    *outLen = 0;
    size_t hdrOffset = 0;
    const void* hdr = nullptr;
    if (p->readBuffer(16, &hdrOffset, &hdr) != 0 || !hdr) return false;
    uint32_t size = 0;
    memcpy(&size, (const char*)hdr + 8, 4);
    if (size == 0) return true;
    const void* buf = nullptr;
    size_t outLen2 = 0;
    if (p->readNullableEmbeddedBuffer(size, &outLen2, hdrOffset, 0, &buf) != 0 || !buf) return false;
    uint8_t* copy = (uint8_t*)malloc(size);
    if (!copy) return false;
    memcpy(copy, buf, size);
    *outData = copy;
    *outLen = size;
    return true;
}

static status_t write_byte_vec(Parcel* p, const uint8_t* data, size_t len) {
    VecHdr* hdrp = (VecHdr*)malloc(sizeof(VecHdr)); // leaked: must outlive send
    VecHdr& hdr = *hdrp;
    hdr.ptr = data;
    hdr.size = (uint32_t)len;
    hdr.owns = false;
    memset(hdr.pad, 0, sizeof(hdr.pad));
    size_t headerOffset = 0;
    status_t rc = p->writeBuffer(&hdr, sizeof(hdr), &headerOffset);
    if (rc != 0) return rc;
    size_t embeddedOffset = 0;
    return p->writeEmbeddedBuffer(data, len, &embeddedOffset, headerOffset, 0);
}

// Reads a flat binder object manually at the current parcel position.
static bool read_flat_binder(Parcel* p, uint32_t* kindOut, uintptr_t* valueOut) {
    size_t pos = p->dataPosition();
    const uint8_t* base = p->data();
    if (!base || pos + sizeof(flat_binder_object) > p->dataSize()) return false;
    flat_binder_object flat;
    memcpy(&flat, base + pos, sizeof(flat));
    *kindOut = flat.hdr.type;
    if (flat.hdr.type == BINDER_TYPE_HANDLE || flat.hdr.type == BINDER_TYPE_BINDER) {
        *valueOut = flat.binder;
    } else if (flat.hdr.type == 0) {
        *valueOut = 0;
    } else {
        return false;
    }
    p->setDataPosition(pos + sizeof(flat));
    return true;
}

// Writes a local-binder flat object manually (Parcel::writeObject and
// objects() are header-inlined in libbinder; we reproduce them with an
// explicit offsets array at the transaction layer). Returns the byte
// offset of the flat object inside the parcel data, or (size_t)-1.
struct ServiceDesc;

// A real local binder object (libbinder BBinder) per service node,
// created once via its constructor on slack storage. Transactions to it
// arrive on our raw server-loop fd; the node's identity is its address.
static void* g_binder_cache[16];
static uintptr_t g_binder_cache_key[16];
static int g_binder_cache_n = 0;

static android::IBinder* make_local_binder(uintptr_t token) {
    static void* cache[16];
    static uintptr_t cache_key[16];
    static int cache_n = 0;
    for (int i = 0; i < cache_n; i++) {
        if (cache_key[i] == token) return (android::IBinder*)cache[i];
    }
    void* mem = calloc(1, 1024);
    if (!mem) return nullptr;
    android::BBinder* b = new (mem) android::BBinder();
    // Leak one strong reference forever so the object (and its identity
    // as a binder node) lives for the process lifetime. Without this,
    // the sp<IBinder> in write_flat_local_binder would drop the last
    // reference and delete the BBinder under us.
    void* spmem = calloc(1, sizeof(android::sp<android::IBinder>));
    if (spmem) {
        new (spmem) android::sp<android::IBinder>((android::IBinder*)b);
    }
    if (cache_n < 16) {
        cache_key[cache_n] = token;
        cache[cache_n] = b;
        cache_n++;
        if (g_binder_cache_n < 16) {
            g_binder_cache_key[g_binder_cache_n] = token;
            g_binder_cache[g_binder_cache_n] = b;
            g_binder_cache_n++;
        }
    }
    return b;
}

// Fabricated android::hardware::IBinder wrapping a libbinder BBinder.
// hardware::Parcel::flatten_binder calls onAsBinder() (vtable slot +0x38)
// and then writes the flat object itself (stability flags, no pad) —
// matching what the original daemon (generated BnHw/BpHw) sends.
static void shim_noop_fn() {}
static bool shim_noop_true() { return true; }

static android::IBinder* shim_hw_onAsBinder(const void* self) {
    return *(android::IBinder* const*)((const uint8_t*)self + 0x100);
}

static android::hardware::IBinder* make_hw_binder(android::IBinder* bb) {
    static void** tbl = nullptr;
    if (!tbl) {
        void* templ = dlsym(RTLD_DEFAULT, "_ZTVN7android8hardware7IBinderE");
        if (!templ) return nullptr;
        // 3 leading slots (pad for adjustable(), offset-to-top, RTTI),
        // then a copy of the library vtable entries.
        tbl = (void**)calloc(3 + 24, sizeof(void*));
        void** src = (void**)templ;
        tbl[1] = src[0];
        tbl[2] = src[1];
        for (int i = 0; i < 24; i++) tbl[3 + i] = src[2 + i];
        tbl[3 + 7] = (void*)shim_hw_onAsBinder; // onAsBinder at byte +0x38
        // RefBase virtuals: replace with safe stubs (template may hold
        // pure-virtual stubs for slots we must never dispatch to).
        tbl[3 + 0] = (void*)shim_noop_fn;
        tbl[3 + 1] = (void*)shim_noop_fn;
        tbl[3 + 2] = (void*)shim_noop_fn;
        tbl[3 + 3] = (void*)shim_noop_fn;
        tbl[3 + 4] = (void*)shim_noop_true;
        tbl[3 + 5] = (void*)shim_noop_fn;
        tbl[3 + 6] = (void*)shim_noop_true;
    }
    void* mem = calloc(1, 1024);
    if (!mem) return nullptr;
    new (mem) android::RefBase();
    *(void**)mem = &tbl[3];
    *(android::IBinder**)((uint8_t*)mem + 0x100) = bb;
    void* spmem = calloc(1, sizeof(android::sp<android::hardware::IBinder>));
    if (spmem) {
        new (spmem) android::sp<android::hardware::IBinder>(
            (android::hardware::IBinder*)mem);
    }
    return (android::hardware::IBinder*)mem;
}

ServiceDesc* desc_for_binder_ptr(uintptr_t bb) {
    for (int i = 0; i < g_binder_cache_n; i++) {
        if ((uintptr_t)g_binder_cache[i] == bb) {
            return (ServiceDesc*)g_binder_cache_key[i];
        }
    }
    return nullptr;
}

// Writes the local binder for `token` using libbinder's writeStrongBinder
// (registers the object in the parcel offsets for IPCThreadState flatten).
static bool write_flat_local_binder(Parcel* p, uintptr_t token) {
    android::IBinder* b = make_local_binder(token);
    if (!b) return false;
    android::sp<android::IBinder> sp(b);
    return ((android::Parcel*)p)->writeStrongBinder(sp) == 0;
}


// Convert embedded BINDER_TYPE_PTR objects in a hardware parcel from
// absolute sender addresses to parcel-relative offsets (what libbinder's
// flatten does before sending). The tracked offsets vector lives at
// hardware::Parcel+8 (begin) / +0x10 (end).
// Collect kernel offsets for a hardware parcel. The parcel's tracked
// offsets vector lives at Parcel+0x48 (begin) / +0x50 (count). Objects are
// already in kernel layout ({buffer@+8, length@+16} for PTR); the kernel
// copies PTR buffers from the sender pointers, so buffers_size (for
// BC_TRANSACTION_SG) is the sum of 8-aligned PTR lengths. Flat binder
// objects are registered in android::Parcel's object list rather than the
// hardware vector, so also scan parcel bytes for binder-object type words
// and merge in ascending order (kernel requires sorted offsets).
struct Flattened {
    binder_size_t offsets[128];
    size_t count = 0;
    size_t buffersSize = 0;
};

static Flattened flatten_parcel(Parcel* p) {
    Flattened f;
    uint8_t* base = (uint8_t*)p->data();
    if (!base) return f;
    size_t dataSize = p->dataSize();
    auto add_off = [&](size_t off) {
        for (size_t i = 0; i < f.count; i++) if (f.offsets[i] == (binder_size_t)off) return;
        if (f.count >= 128) return;
        size_t pos = f.count;
        while (pos > 0 && f.offsets[pos - 1] > (binder_size_t)off) {
            f.offsets[pos] = f.offsets[pos - 1];
            pos--;
        }
        f.offsets[pos] = (binder_size_t)off;
        f.count++;
    };
    uint64_t* vec = *(uint64_t**)((uint8_t*)p + 0x48);
    size_t vcount = *(size_t*)((uint8_t*)p + 0x50);
    if (vec && vcount <= 1024) {
        for (size_t i = 0; i < vcount; i++) {
            size_t off = (size_t)vec[i];
            if (off + 8 <= dataSize) add_off(off);
        }
    }
    // Scan for binder/handle/ptr type words not tracked in the vector.
    for (size_t off = 0; off + 8 <= dataSize; off += 4) {
        uint32_t ty;
        memcpy(&ty, base + off, 4);
        if (ty == BINDER_TYPE_BINDER || ty == BINDER_TYPE_HANDLE ||
            ty == 0x77622A85U /*weak binder*/ || ty == 0x77682A85U /*weak handle*/ ||
            ty == BINDER_TYPE_PTR) {
            add_off(off);
        }
    }
    for (size_t i = 0; i < f.count; i++) {
        size_t off = (size_t)f.offsets[i];
        uint32_t ty;
        memcpy(&ty, base + off, 4);
        if (ty == BINDER_TYPE_PTR && off + 24 <= dataSize) {
            uint64_t len;
            memcpy(&len, base + off + 16, 8);
            f.buffersSize += (size_t)((len + 7) & ~(uint64_t)7);
        }
    }
    return f;
}

// Find a flat binder object (by type) in parcel data. Note: libbinder's
// writeStrongBinder stores the local binder pointer in the *cookie* field
// and a parcel-buffer address in the binder field; dispatch keys off the
// cookie (see desc_for_binder_candidates).
static bool find_flat_pos(const uint8_t* data, size_t size, uintptr_t token, size_t* outPos) {
    (void)token;
    for (size_t off = 0; off + sizeof(flat_binder_object) <= size; off += 4) {
        uint32_t ty;
        memcpy(&ty, data + off, 4);
        if (ty == BINDER_TYPE_BINDER) { *outPos = off; return true; }
    }
    return false;
}

// Short std::__1::string (libc++ SSO layout: byte0 = len<<1, chars at +1).
static void make_short_std_string(uint8_t* storage, const char* text) {
    memset(storage, 0, 32);
    size_t len = strlen(text);
    storage[0] = (uint8_t)(len << 1);
    memcpy(storage + 1, text, len);
    storage[1 + len] = 0;
}

// Locate a virtual function in an object's vtable by its mangled symbol.
// Call a BpHw virtual whose hidden return-status pointer goes in x8
// (AAPCS64 indirect-result register), not x0.
template <typename Fn, typename... Args>
static void call_hidden(Fn fn, uint8_t* ret, Args... args) {
    register uint8_t* x8reg asm("x8") = ret;
    asm volatile("" : "+r"(x8reg));
    fn(args...);
}

static void* find_vmethod(void* obj, const char* mangled) {
    if (!obj) return nullptr;
    void* target = dlsym(RTLD_DEFAULT, mangled);
    if (!target) return nullptr;
    void** vt = *(void***)obj;
    if (!vt) return nullptr;
    for (int i = 0; i < 80; i++) {
        if (vt[i] == target) return vt[i];
    }
    return nullptr;
}

// ---------------------------------------------------------------------------
// Service descriptors / nodes
// ---------------------------------------------------------------------------

enum ServiceKind {
    KIND_BIOMETRICS,
    KIND_XIAOMI,
    KIND_TUNNEL,
    KIND_SENSORTEST,
    KIND_NAVIGATION,
    KIND_SENSOR_CALLBACK,
    KIND_TOUCH_DEATH,
    KIND_DISPLAY_PANEL,
};

struct ServiceDesc {
    ServiceKind kind;
    const char* descriptor;
    uint8_t hash[32];
    // Optional multi-interface chain (used by the biometrics node so the
    // OPlus ColorOS framework can castFrom it to V2_3 / vendor.oplus).
    const char* const* chain;
    int chain_count;
    const uint8_t* hashes; // chain_count * 32 bytes, same order as chain
};

static const uint8_t IBASE_HASH[32] = {
    0xec,0x7f,0xd7,0x9e,0xd0,0x2d,0xfa,0x85,0xbc,0x49,0x94,0x26,0xad,0xae,0x3e,0xbe,
    0x23,0xef,0x05,0x24,0xf3,0xcd,0x69,0x57,0x13,0x93,0x24,0xb8,0x3b,0x18,0xca,0x4c};

// OPlus ColorOS extension chain for the biometrics node. The ColorOS
// framework castFrom()s the android@2.1 binder to
// vendor.oplus...@2.1::IBiometricsFingerprint (sendFingerprintCmd /
// setHalCallback) and to android...@2.3::IBiometricsFingerprint
// (onFingerDown/onFingerUp/isUdfps); both require these descriptors in
// interfaceChain(). Hashes verified against
// vendor.oplus...-V2.1-java.jar Stub.getHashChain().
static const char* const kBiometricsOplusChain[] = {
    "vendor.oplus.hardware.biometrics.fingerprint@2.1::IBiometricsFingerprint",
    "android.hardware.biometrics.fingerprint@2.3::IBiometricsFingerprint",
    "android.hardware.biometrics.fingerprint@2.2::IBiometricsFingerprint",
    "android.hardware.biometrics.fingerprint@2.1::IBiometricsFingerprint",
    "android.hidl.base@1.0::IBase",
};
static const uint8_t kBiometricsOplusHashes[5 * 32] = {
    0x1a,0x7c,0xed,0x98,0x5d,0x86,0xf1,0xa3,0x1c,0x3a,0xc5,0xe8,0x2b,0x5a,0x89,0xb1,
    0x56,0xec,0x77,0x4b,0x45,0x08,0xbd,0x05,0x0e,0x91,0xa5,0x1e,0x98,0x57,0xfc,0x36,
    0x7a,0x78,0xe9,0x96,0x3b,0xec,0x0b,0x07,0x1e,0x7d,0x46,0x92,0x8c,0x61,0x00,0xe2,
    0x17,0x42,0x70,0x89,0x2d,0x3f,0x15,0xaa,0xd0,0x74,0x99,0x7a,0xdf,0x27,0x9a,0xd0,
    0x14,0x0f,0x8f,0x62,0x10,0x0c,0xcf,0x9c,0xd2,0x82,0xae,0x36,0x85,0xa0,0xf4,0xef,
    0x0a,0x9f,0x97,0x1d,0x77,0xdf,0xbc,0x73,0x50,0xcc,0xb4,0xe0,0x4c,0xf2,0x95,0xec,
    0x1f,0xbd,0xc1,0xf8,0x52,0xf8,0xbd,0x2e,0x4a,0x6c,0x5c,0xb3,0x0a,0xc2,0xb7,0x86,
    0x68,0xc9,0x8d,0xce,0x11,0x8a,0x61,0x76,0x2d,0x40,0x34,0xae,0x85,0x9f,0x43,0xd8,
    0xec,0x7f,0xd7,0x9e,0xd0,0x2d,0xfa,0x85,0xbc,0x49,0x94,0x26,0xad,0xae,0x3e,0xbe,
    0x23,0xef,0x05,0x24,0xf3,0xcd,0x69,0x57,0x13,0x93,0x24,0xb8,0x3b,0x18,0xca,0x4c};

static ServiceDesc g_desc_biometrics = {KIND_BIOMETRICS,
    "android.hardware.biometrics.fingerprint@2.1::IBiometricsFingerprint",
    {0x1f,0xbd,0xc1,0xf8,0x52,0xf8,0xbd,0x2e,0x4a,0x6c,0x5c,0xb3,0x0a,0xc2,0xb7,0x86,
     0x68,0xc9,0x8d,0xce,0x11,0x8a,0x61,0x76,0x2d,0x40,0x34,0xae,0x85,0x9f,0x43,0xd8},
    kBiometricsOplusChain, 5, kBiometricsOplusHashes};
static ServiceDesc g_desc_xiaomi = {KIND_XIAOMI,
    "vendor.xiaomi.hardware.fingerprintextension@1.0::IXiaomiFingerprint",
    {0xd4,0x43,0x92,0xdc,0x9c,0x20,0xc5,0xd1,0x9d,0x48,0x7e,0x5e,0x68,0x4f,0x2a,0x22,
     0x59,0x75,0x2d,0x4e,0xb2,0xa2,0x3a,0xda,0xf7,0x4a,0x02,0x79,0x7a,0x2a,0x91,0x31}};
static ServiceDesc g_desc_tunnel = {KIND_TUNNEL,
    "vendor.xiaomi.hardware.fx.tunnel@1.0::IMiFxTunnel",
    {0xbd,0xc2,0xf1,0x29,0xd5,0xf8,0x5d,0xfb,0xcb,0xda,0x68,0xf6,0xd1,0xfa,0xae,0x05,
     0x13,0x5c,0x11,0xdb,0x9a,0xff,0x8f,0x96,0x84,0x2d,0xb6,0x97,0x91,0x0d,0x9c,0xf0}};
static ServiceDesc g_desc_sensortest = {KIND_SENSORTEST,
    "com.fingerprints.extension@3.0::IFingerprintSensorTest",
    {0x8d,0xb4,0x3a,0x83,0xff,0xa4,0x62,0xfd,0xe1,0x09,0x24,0x71,0x14,0x4d,0x9d,0x06,
     0x0c,0x08,0xf2,0xa1,0x94,0x46,0xdb,0xa9,0x9c,0x8d,0x3c,0x81,0x21,0x70,0x3e,0x63}};
static ServiceDesc g_desc_navigation = {KIND_NAVIGATION,
    "com.fingerprints.extension@3.0::IFingerprintNavigation",
    {0x52,0x49,0x39,0xb6,0xb9,0x66,0x27,0xab,0x0e,0xd9,0x88,0xff,0xee,0xdb,0x53,0x6d,
     0x06,0xb9,0x3a,0xe3,0xc0,0x76,0x6f,0xe5,0xd6,0x18,0xb8,0x9a,0x90,0x5b,0xb4,0x80}};
static ServiceDesc g_desc_sensor_cb = {KIND_SENSOR_CALLBACK,
    "android.frameworks.sensorservice@1.0::IEventQueueCallback",
    {0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0}};
static ServiceDesc g_desc_touch_death = {KIND_TOUCH_DEATH, "", {0}};
// OPlus ColorOS display panel feature stub. Without this service the
// ColorOS keyguard cannot query FOD color-calibration support
// (feature 179) and forces the secure color mode to 0, shifting
// lockscreen colors (oversaturated wallpaper, dimmed clock) on this
// panel. The stub reports calibrate support and FOD color support and
// accepts all sets as no-ops. Hash verified against
// vendor.oplus...displaypanelfeature-V1.0-java Stub.getHashChain().
static ServiceDesc g_desc_display_panel = {KIND_DISPLAY_PANEL,
    "vendor.oplus.hardware.displaypanelfeature@1.0::IDisplayPanelFeature",
    {0x4e,0xc1,0x74,0x20,0xf5,0x96,0x21,0x68,0x95,0xef,0x5d,0x88,0xd4,0x17,0xfb,0x4b,
     0x6d,0x9f,0x47,0x8b,0x54,0x7b,0x9f,0xfd,0xd9,0xd5,0x8b,0x3a,0x43,0x55,0x0d,0x54}};

static uintptr_t TOUCH_DEATH_TOKEN = (uintptr_t)&g_desc_touch_death;
static uintptr_t SENSOR_CB_TOKEN = (uintptr_t)&g_desc_sensor_cb;

static const char* kServiceManagerDesc = "android.hidl.manager@1.0::IServiceManager";
static const char* kSensorManagerDesc = "android.frameworks.sensorservice@1.0::ISensorManager";
static const char* kEventQueueDesc = "android.frameworks.sensorservice@1.0::IEventQueue";
static const char* kTouchFeatureDesc = "vendor.xiaomi.hw.touchfeature@1.0::ITouchFeature";
static const char* kClientCallbackDesc =
    "android.hardware.biometrics.fingerprint@2.1::IBiometricsFingerprintClientCallback";
static const char* kBaseDesc = "android.hidl.base@1.0::IBase";
// OPlus ColorOS extension descriptors (verified against
// vendor.oplus.hardware.biometrics.fingerprint-V2.1-java.jar).
static const char* kBiometricsV23Desc =
    "android.hardware.biometrics.fingerprint@2.3::IBiometricsFingerprint";
static const char* kOplusBiometricsDesc =
    "vendor.oplus.hardware.biometrics.fingerprint@2.1::IBiometricsFingerprint";
static const char* kOplusCallbackExDesc =
    "vendor.oplus.hardware.biometrics.fingerprint@2.1::IBiometricsFingerprintClientCallbackEx";

static uint64_t g_device_token = 0;

static const uint32_t kCodeInterfaceChain = 0x0f43484e;
static const uint32_t kCodeDebug = 0x0f444247;
static const uint32_t kCodeInterfaceDescriptor = 0x0f445343;
static const uint32_t kCodeGetHashChain = 0x0f485348;
static const uint32_t kCodeSetHALInstrumentation = 0x0f494e54;
static const uint32_t kCodeLinkToDeath = 0x0f4c5444;
static const uint32_t kCodePing = 0x0f504e47;
static const uint32_t kCodeGetDebugInfo = 0x0f524546;
static const uint32_t kCodeNotifySyspropsChanged = 0x0f535953;
static const uint32_t kCodeUnlinkToDeath = 0x0f555444;

static void write_string_vec_n(Parcel* p, const char* const* strs, size_t n) {
    // Parcel element form is 16 bytes: {ptr, u32 size, bool, pad}.
    struct StrHdr { const char* ptr; uint32_t size; bool owns; uint8_t pad[3]; };
    StrHdr* elems = (StrHdr*)calloc(n ? n : 1, sizeof(StrHdr)); // leaked
    for (size_t i = 0; i < n; i++) {
        elems[i].ptr = strs[i];
        elems[i].size = (uint32_t)strlen(strs[i]);
    }
    VecHdr* hdrp = (VecHdr*)malloc(sizeof(VecHdr));
    VecHdr& hdr = *hdrp;
    hdr.ptr = n ? elems : nullptr;
    hdr.size = (uint32_t)n;
    hdr.owns = false;
    memset(hdr.pad, 0, sizeof(hdr.pad));
    size_t headerOffset = 0;
    if (p->writeBuffer(&hdr, sizeof(hdr), &headerOffset) != 0) return;
    size_t embeddedOffset = 0;
    if (n && p->writeEmbeddedBuffer(elems, sizeof(StrHdr) * n, &embeddedOffset,
                                    headerOffset, 0) != 0) return;
    for (size_t i = 0; i < n; i++) {
        hidl_string s; memset(&s, 0, sizeof(s));
        s.mBuffer = strs[i]; s.mSize = strlen(strs[i]);
        android::hardware::writeEmbeddedToParcel(s, p, embeddedOffset,
                                                 i * sizeof(StrHdr));
    }
}

static void write_string_vec2(Parcel* p, const char* a, const char* b) {
    const char* strs[2] = {a, b};
    write_string_vec_n(p, strs, 2);
}

static void write_u32_vec(Parcel* p, const uint32_t* data, size_t n) {
    uint32_t* copy = (uint32_t*)malloc((n ? n : 1) * sizeof(uint32_t)); // leaked
    if (n) memcpy(copy, data, n * sizeof(uint32_t));
    VecHdr* hdrp = (VecHdr*)malloc(sizeof(VecHdr));
    VecHdr& hdr = *hdrp;
    hdr.ptr = n ? copy : nullptr;
    hdr.size = (uint32_t)n;
    hdr.owns = false;
    memset(hdr.pad, 0, sizeof(hdr.pad));
    size_t headerOffset = 0;
    if (p->writeBuffer(&hdr, sizeof(hdr), &headerOffset) != 0) return;
    size_t embeddedOffset = 0;
    if (n) p->writeEmbeddedBuffer(copy, n * sizeof(uint32_t), &embeddedOffset,
                                  headerOffset, 0);
}

static void write_hash_vec_n(Parcel* p, const uint8_t* hashes, size_t count) {
    size_t bytes = count * 32;
    uint8_t* hcopy = (uint8_t*)malloc(bytes ? bytes : 1); // leaked
    if (bytes) memcpy(hcopy, hashes, bytes);
    VecHdr* hdrp = (VecHdr*)malloc(sizeof(VecHdr));
    VecHdr& hdr = *hdrp;
    hdr.ptr = count ? hcopy : nullptr;
    hdr.size = (uint32_t)count;
    hdr.owns = false;
    memset(hdr.pad, 0, sizeof(hdr.pad));
    size_t headerOffset = 0;
    if (p->writeBuffer(&hdr, sizeof(hdr), &headerOffset) != 0) return;
    size_t embeddedOffset = 0;
    if (count) p->writeEmbeddedBuffer(hcopy, bytes, &embeddedOffset, headerOffset, 0);
}

static void write_hash_vec(Parcel* p, const uint8_t* hashes64) {
    write_hash_vec_n(p, hashes64, 2);
}

static bool handle_ibase(ServiceDesc* desc, uint32_t code, Parcel* data, Parcel* reply) {
    switch (code) {
        case kCodeInterfaceChain: {
            if (!data->enforceInterface(kBaseDesc)) return true;
            write_status_ok(reply);
            if (desc->chain && desc->chain_count > 0) {
                write_string_vec_n(reply, desc->chain, (size_t)desc->chain_count);
            } else {
                write_string_vec2(reply, desc->descriptor, kBaseDesc);
            }
            return true;
        }
        case kCodeInterfaceDescriptor: {
            if (!data->enforceInterface(kBaseDesc)) return true;
            write_status_ok(reply);
            write_hidl_string_value(reply, desc->descriptor);
            return true;
        }
        case kCodeGetHashChain: {
            if (!data->enforceInterface(kBaseDesc)) return true;
            write_status_ok(reply);
            if (desc->hashes && desc->chain_count > 0) {
                write_hash_vec_n(reply, desc->hashes, (size_t)desc->chain_count);
            } else {
                uint8_t buf[64];
                memcpy(buf, desc->hash, 32);
                memcpy(buf + 32, IBASE_HASH, 32);
                write_hash_vec(reply, buf);
            }
            return true;
        }
        case kCodePing:
        case kCodeNotifySyspropsChanged: {
            if (!data->enforceInterface(kBaseDesc)) return true;
            write_status_ok(reply);
            return true;
        }
        case kCodeGetDebugInfo: {
            if (!data->enforceInterface(kBaseDesc)) return true;
            write_status_ok(reply);
            struct DebugInfo { uint32_t pid; uint32_t sharedFdCount; uint32_t arch; uint8_t reserved[12]; };
            DebugInfo* infop = (DebugInfo*)malloc(sizeof(DebugInfo));
            memset(infop, 0, sizeof(DebugInfo));
            infop->pid = (uint32_t)getpid();
            // Match original BnHwBase DebugInfo contents byte-for-byte
            // (word at offset 16 is 1 in the original daemon's replies).
            memcpy((uint8_t*)infop + 16, "\x01\x00\x00\x00", 4);
            size_t outLen = 0;
            reply->writeBuffer(infop, sizeof(DebugInfo), &outLen);
            return true;
        }
        case kCodeDebug: {
            if (!data->enforceInterface(kBaseDesc)) return true;
            const native_handle* handle = nullptr;
            int32_t fd = -1;
            uint32_t numOptions = 0;
            if (data->readNullableNativeHandleNoDup(&handle, false, 0, 0) == 0 && handle) {
                memcpy(&fd, (const char*)handle + 12, 4);
            }
            {
                size_t len = 0; const void* hdr = nullptr;
                if (data->readBuffer(16, &len, &hdr) == 0 && hdr) {
                    memcpy(&numOptions, (const char*)hdr + 8, 4);
                }
            }
            if (desc->kind == KIND_BIOMETRICS) {
                mfp_rust_biometrics_debug(fd, numOptions);
            }
            write_status_ok(reply);
            return true;
        }
        case kCodeSetHALInstrumentation:
        case kCodeLinkToDeath:
        case kCodeUnlinkToDeath:
            return true;
        default:
            return false;
    }
}

// ---------------------------------------------------------------------------
// Per-service dispatch
// ---------------------------------------------------------------------------

// Acquire a framework callback handle in our binder proc (and release
// the previously acquired one). Without the acquire the driver may
// reuse the handle number after the framework destroys its session
// adapter, and callbacks then go to a dead/wrong node.
static void acquire_callback_handle(uint64_t handle, uint32_t* last) {
    uint32_t hc = (uint32_t)handle;
    if (hc == 0) return;
    {
        uint32_t cmds[2] = {BC_ACQUIRE, hc};
        binder_write_read bwr;
        memset(&bwr, 0, sizeof(bwr));
        bwr.write_size = sizeof(cmds);
        bwr.write_buffer = (binder_uintptr_t)cmds;
        ioctl(g_client.fd, BINDER_WRITE_READ, &bwr);
    }
    if (*last != 0 && *last != hc) {
        uint32_t rel[2] = {0x40046306U /*BC_RELEASE*/, *last};
        binder_write_read bwr2;
        memset(&bwr2, 0, sizeof(bwr2));
        bwr2.write_size = sizeof(rel);
        bwr2.write_buffer = (binder_uintptr_t)rel;
        ioctl(g_client.fd, BINDER_WRITE_READ, &bwr2);
    }
    *last = hc;
}

static bool dispatch_biometrics(ServiceDesc* desc, uint32_t code, Parcel* data, Parcel* reply) {
    // Interface token depends on the method set: codes 1..10 are V2_1
    // (android token), 11..13 are V2_3 (isUdfps/onFingerDown/onFingerUp),
    // 14..15 are the OPlus extension. The ColorOS framework calls the
    // same binder through castFrom() proxies, each writing its own token.
    const char* expectedToken = desc->descriptor;
    if (code >= 11 && code <= 13) expectedToken = kBiometricsV23Desc;
    else if (code >= 14) expectedToken = kOplusBiometricsDesc;
    if (!data->enforceInterface(expectedToken)) return true;
    switch (code) {
        case 1: {
            uint32_t kind = 0; uintptr_t value = 0;
            uint64_t handle = 0;
            if (read_flat_binder(data, &kind, &value)) handle = (uint64_t)value;
            (void)kind;
            {
                static uint32_t last_cb_handle = 0;
                acquire_callback_handle(handle, &last_cb_handle);
            }
            uint64_t token = mfp_rust_biometrics_set_notify(handle);

            g_device_token = token;
            write_status_ok(reply);

            reply->writeUint64(token);

            return true;
        }
        case 2: {
            uint64_t tok = mfp_rust_biometrics_pre_enroll();
            write_status_ok(reply);
            reply->writeUint64(tok);
            return true;
        }
        case 3: {
            uint8_t hat[69];
            memset(hat, 0, sizeof(hat));
            {
                // BnHw reads the HAT as a hidl_array<uint8_t,69> embedded
                // buffer via readBuffer(69), not as a hidl_vec.
                size_t hatOff = 0;
                const void* hatBuf = nullptr;
                status_t rrc = data->readBuffer(69, &hatOff, &hatBuf);
                if (rrc == 0 && hatBuf) memcpy(hat, hatBuf, 69);
            }
            uint32_t gid = data->readUint32();
            uint32_t timeout = data->readUint32();
            int32_t rc = mfp_rust_biometrics_enroll(hat, gid, timeout);
            write_status_ok(reply);
            reply->writeInt32(rc);
            return true;
        }
        case 4: {
            int32_t rc = mfp_rust_biometrics_post_enroll();
            write_status_ok(reply);
            reply->writeInt32(rc);
            return true;
        }
        case 5: {
            uint64_t v = mfp_rust_biometrics_get_authenticator_id();
            write_status_ok(reply);
            reply->writeUint64(v);
            return true;
        }
        case 6: {
            mfp_rust_biometrics_cancel();
            write_status_ok(reply);
            // BnHw appends a trailing debugErrno int32 for void methods;
            // the Java proxy reads it unconditionally.
            reply->writeInt32(0);
            return true;
        }
        case 7: {
            int32_t rc = mfp_rust_biometrics_enumerate();
            write_status_ok(reply);
            reply->writeInt32(rc);
            return true;
        }
        case 8: {
            uint32_t gid = data->readUint32();
            uint32_t fid = data->readUint32();
            int32_t rc = mfp_rust_biometrics_remove(gid, fid);
            write_status_ok(reply);
            reply->writeInt32(rc);
            return true;
        }
        case 9: {
            uint32_t gid = data->readUint32();
            char path[1024];
            path[0] = 0;
            read_hidl_string_value(data, path, sizeof(path));
            int32_t rc = mfp_rust_biometrics_set_active_group(gid, path);
            write_status_ok(reply);
            reply->writeInt32(rc);
            return true;
        }
        case 10: {
            uint64_t opId = data->readUint64();
            uint32_t gid = data->readUint32();
            mfp_rust_biometrics_authenticate(opId, gid);
            write_status_ok(reply);
            // Trailing debugErrno int32 (see cancel above).
            reply->writeInt32(0);
            return true;
        }
        // --- android...@2.3 methods (ColorOS UdfpsHelper casts to V2_3) ---
        case 11: { // isUdfps(sensorId) -> bool
            (void)data->readUint32();
            write_status_ok(reply);
            reply->writeBool(true);
            return true;
        }
        case 12: { // onFingerDown(x, y, minor, major) -> void
            int32_t x = data->readInt32();
            int32_t y = data->readInt32();
            float minor = data->readFloat();
            float major = data->readFloat();
            mfp_rust_biometrics_on_finger_down(x, y, minor, major);
            write_status_ok(reply);
            return true;
        }
        case 13: { // onFingerUp() -> void
            mfp_rust_biometrics_on_finger_up();
            write_status_ok(reply);
            return true;
        }
        // --- vendor.oplus...@2.1 methods ---
        case 14: { // setHalCallback(callbackEx) -> int64 deviceId
            uint32_t kind = 0; uintptr_t value = 0;
            uint64_t handle = 0;
            if (read_flat_binder(data, &kind, &value)) handle = (uint64_t)value;
            (void)kind;
            {
                static uint32_t last_ex_handle = 0;
                acquire_callback_handle(handle, &last_ex_handle);
            }
            uint64_t token = mfp_rust_biometrics_set_hal_callback(handle);
            write_status_ok(reply);
            reply->writeUint64(token);
            return true;
        }
        case 15: { // sendFingerprintCmd(cmdId, vec<int8>) -> int32
            int32_t cmdId = data->readInt32();
            uint8_t* bytes = nullptr;
            size_t len = 0;
            read_byte_vec(data, &bytes, &len);
            int32_t rc = mfp_rust_oplus_send_cmd(cmdId, bytes, len);
            free(bytes);
            write_status_ok(reply);
            reply->writeInt32(rc);
            return true;
        }
        default:
            return false;
    }
}

// OPlus display panel feature HAL (xiaomi2oplus): logic lives in Rust
// (src/display_panel.rs) on top of Xiaomi's disp_feature interface;
// this dispatcher only marshals parcels. Reply formats verified
// against the V1_0 Java Proxy: synchronous replies
// (Status + int32 ret [+ vec]), not binder callbacks.
static bool dispatch_display_panel(ServiceDesc* desc, uint32_t code, Parcel* data, Parcel* reply) {
    if (!data->enforceInterface(desc->descriptor)) return true;
    switch (code) {
        case 1: { // getDisplayPanelFeatureValue(id) -> (int32, vec<int32>)
            int32_t id = data->readInt32();
            uint32_t vals[16];
            uint32_t count = 0;
            int32_t ret = mfp_rust_display_panel_get(id, vals, &count);
            __android_log_print(4, "shimdp", "getPanelFeature id=%d ret=%d val=%u", id, ret,
                                count ? vals[0] : 0);
            write_status_ok(reply);
            reply->writeInt32(ret);
            write_u32_vec(reply, vals, count);
            return true;
        }
        case 2: { // setDisplayPanelFeatureValue(id, vec<int32>) -> int32
            int32_t id = data->readInt32();
            uint8_t* bytes = nullptr;
            size_t len = 0;
            read_byte_vec(data, &bytes, &len);
            int32_t ret = mfp_rust_display_panel_set(
                id, reinterpret_cast<const uint32_t*>(bytes), (uint32_t)(len / 4));
            uint32_t first_val = (bytes && len >= 4) ? reinterpret_cast<const uint32_t*>(bytes)[0] : 0;
            free(bytes);
            __android_log_print(4, "shimdp", "setPanelFeature id=%d val=%u ret=%d", id, first_val, ret);
            write_status_ok(reply);
            reply->writeInt32(ret);
            return true;
        }
        case 3: { // getDisplayPanelInfo(id) -> (int32, vec<string>)
            int32_t id = data->readInt32();
            char buf[256];
            int32_t ret = mfp_rust_display_panel_info(id, reinterpret_cast<uint8_t*>(buf),
                                                      sizeof(buf));
            write_status_ok(reply);
            reply->writeInt32(ret);
            // One string (possibly empty): a null/empty vec crashes the
            // Java Proxy's readStringVector on this firmware.
            const char* strs[1] = {buf};
            write_string_vec_n(reply, strs, 1);
            return true;
        }
        default:
            return false;
    }
}

// ---------------------------------------------------------------------------
// OPlus IOplusTouch AIDL stub (vendor.oplus.hardware.touch.IOplusTouch):
// ColorOS system_server drives double-tap-to-wake through
// touchWriteNodeFile(nodeFlag=1) on this HAL, which does not exist on
// the Xiaomi vendor; serve it here (NDK binder C API) and translate
// in Rust to Xiaomi TouchFeature mode 14. Transaction codes and
// parcel layouts are from the V2 Stub/Proxy in
// vendor.oplus.hardware.touch-V2-java.jar.
// ---------------------------------------------------------------------------

static bool oplus_touch_str_alloc(void* string_data, int32_t length, char** buffer) {
    if (length < 0) {
        *buffer = nullptr;
        if (string_data) *reinterpret_cast<char**>(string_data) = nullptr;
        return true;
    }
    char* p = (char*)malloc((size_t)length);
    if (!p) return false;
    if (string_data) *reinterpret_cast<char**>(string_data) = p;
    *buffer = p;
    return true;
}

static binder_status_t oplus_touch_reply_ok(AParcel* out) {
    static AStatus* ok_status = AStatus_newOk();
    return ok_status ? AParcel_writeStatusHeader(out, ok_status) : STATUS_UNKNOWN_ERROR;
}

static binder_status_t oplus_touch_on_transact(AIBinder* binder, transaction_code_t code,
                                               const AParcel* in, AParcel* out) {
    (void)binder;
    switch (code) {
        case 1: { // initialize
            mfp_rust_touch_write_node(0, 1, "1");
            oplus_touch_reply_ok(out);
            return AParcel_writeInt32(out, 0);
        }
        case 2: { // isTouchNodeSupport(deviceId, nodeFlag)
            int32_t device_id = 0, node_flag = 0;
            AParcel_readInt32(in, &device_id);
            AParcel_readInt32(in, &node_flag);
            __android_log_print(4, "oplus_touch", "isTouchNodeSupport dId=%d flag=%d",
                                device_id, node_flag);
            oplus_touch_reply_ok(out);
            return AParcel_writeInt32(out, 1);
        }
        case 3: { // touchReadNodeFile(deviceId, nodeFlag) -> String
            int32_t device_id = 0, node_flag = 0;
            AParcel_readInt32(in, &device_id);
            AParcel_readInt32(in, &node_flag);
            char buf[32] = {0};
            int32_t n = mfp_rust_touch_read_node(device_id, node_flag, buf, sizeof(buf));
            if (n < 0) n = 0;
            oplus_touch_reply_ok(out);
            return AParcel_writeString(out, buf, n);
        }
        case 4: // touchWriteNodeFile(deviceId, nodeFlag, info)
        case 5: { // touchWriteBtInfo(deviceId, nodeFlag, info)
            int32_t device_id = 0, node_flag = 0;
            char* info = nullptr;
            AParcel_readInt32(in, &device_id);
            AParcel_readInt32(in, &node_flag);
            AParcel_readString(in, &info, oplus_touch_str_alloc);
            int32_t rc = mfp_rust_touch_write_node(device_id, node_flag, info ? info : "");
            free(info);
            oplus_touch_reply_ok(out);
            return AParcel_writeInt32(out, rc);
        }
        case 6: { // touchWriteNodeFileOneWay (no reply)
            int32_t device_id = 0, node_flag = 0;
            char* info = nullptr;
            AParcel_readInt32(in, &device_id);
            AParcel_readInt32(in, &node_flag);
            AParcel_readString(in, &info, oplus_touch_str_alloc);
            mfp_rust_touch_write_node(device_id, node_flag, info ? info : "");
            free(info);
            return STATUS_OK;
        }
        case 7: { // touchNotifyClient(clientFlag, OplusTouchInfo)
            int32_t client_flag = 0;
            AParcel_readInt32(in, &client_flag);
            int32_t present = 0;
            if (AParcel_readInt32(in, &present) == STATUS_OK && present != 0) {
                int64_t t = 0;
                int32_t a = 0, b = 0, c = 0;
                char* s = nullptr;
                AParcel_readInt64(in, &t);
                AParcel_readInt32(in, &a);
                AParcel_readInt32(in, &b);
                AParcel_readInt32(in, &c);
                AParcel_readString(in, &s, oplus_touch_str_alloc);
                free(s);
            }
            oplus_touch_reply_ok(out);
            return AParcel_writeInt32(out, 1);
        }
        case 8: // registerEventCallback
        case 9: { // unregisterEventCallback
            AIBinder* cb = nullptr;
            AParcel_readStrongBinder(in, &cb);
            if (cb) AIBinder_decStrong(cb);
            oplus_touch_reply_ok(out);
            return AParcel_writeInt32(out, 0);
        }
        case 16777214: { // getInterfaceHash (V2)
            const char* h = "ef41c5fab372bb5ad6a417f606845c87cf0e9b17";
            oplus_touch_reply_ok(out);
            return AParcel_writeString(out, h, (int32_t)strlen(h));
        }
        case 16777215: // getInterfaceVersion
            oplus_touch_reply_ok(out);
            return AParcel_writeInt32(out, 2);
        default:
            return STATUS_UNKNOWN_TRANSACTION;
    }
}

static void* oplus_touch_on_create(void* args) { return args; }
static void oplus_touch_on_destroy(void* user_data) { (void)user_data; }

static void* oplus_touch_pool_main(void*) {
    ABinderProcess_startThreadPool();
    return nullptr;
}

extern "C" int mfp_shim_register_oplus_touch() {
    AIBinder_Class* clazz = AIBinder_Class_define(
        "vendor.oplus.hardware.touch.IOplusTouch", oplus_touch_on_create,
        oplus_touch_on_destroy, oplus_touch_on_transact);
    if (!clazz) {
        __android_log_print(6, "oplus_touch", "AIBinder_Class_define failed");
        return -1;
    }
    AIBinder* binder = AIBinder_new(clazz, nullptr);
    if (!binder) {
        __android_log_print(6, "oplus_touch", "AIBinder_new failed");
        return -1;
    }
    binder_status_t st =
        AServiceManager_addService(binder, "vendor.oplus.hardware.touch.IOplusTouch/default");
    __android_log_print(4, "oplus_touch", "addService st=%d", (int)st);
    AIBinder_decStrong(binder);
    if (st != STATUS_OK) return -1;
    static pthread_once_t once = PTHREAD_ONCE_INIT;
    pthread_once(&once, []() {
        pthread_t th;
        if (pthread_create(&th, nullptr, oplus_touch_pool_main, nullptr) == 0) {
            pthread_detach(th);
        }
    });
    return 0;
}

static bool dispatch_xiaomi(ServiceDesc* desc, uint32_t code, Parcel* data, Parcel* reply) {
    if (code != 1) return false;
    if (!data->enforceInterface(desc->descriptor)) return true;
    uint32_t cmd = data->readUint32();
    uint32_t param = data->readUint32();
    int32_t rc = mfp_rust_xiaomi_ext_cmd(cmd, param);
    write_status_ok(reply);
    reply->writeInt32(rc);
    return true;
}

static bool dispatch_tunnel(ServiceDesc* desc, uint32_t code, Parcel* data, Parcel* reply) {
    if (!data->enforceInterface(desc->descriptor)) return true;
    if (code == 1) {
        uint32_t kind = 0; uintptr_t value = 0;
        uint64_t handle = 0;
        if (read_flat_binder(data, &kind, &value)) handle = (uint64_t)value;
        mfp_rust_tunnel_set_notify(handle);
        write_status_ok(reply);
        reply->writeInt32(0); // trailing debugErrno read by proxies
        return true;
    }
    if (code == 2) {
        int32_t cmd = data->readInt32();
        uint8_t* bytes = nullptr;
        size_t len = 0;
        read_byte_vec(data, &bytes, &len);
        int32_t rc = mfp_rust_tunnel_invoke_command(cmd, (const int8_t*)bytes, len);
        free(bytes);
        write_status_ok(reply);
        reply->writeInt32(rc);
        write_byte_vec(reply, nullptr, 0);
        return true;
    }
    return false;
}

static bool dispatch_sensortest(ServiceDesc* desc, uint32_t code, Parcel* data, Parcel* reply) {
    if (code < 1 || code > 6) return false;
    if (!data->enforceInterface(desc->descriptor)) return true;
    mfp_rust_sensortest_stub(code);
    write_status_ok(reply);
    reply->writeInt32(0); // trailing debugErrno read by proxies
    return true;
}

static bool dispatch_navigation(ServiceDesc* desc, uint32_t code, Parcel* data, Parcel* reply) {
    if (code < 1 || code > 4) return false;
    if (!data->enforceInterface(desc->descriptor)) return true;
    if (code == 4) {
        write_status_ok(reply);
        reply->writeBool(mfp_rust_navigation_is_enabled());
        return true;
    }
    mfp_rust_navigation_stub(code);
    write_status_ok(reply);
    reply->writeInt32(0); // trailing debugErrno read by proxies
    return true;
}

static bool dispatch_sensor_callback(ServiceDesc* desc, uint32_t code, Parcel* data, Parcel* reply) {
    if (code != 1) return false;
    if (!data->enforceInterface(desc->descriptor)) return true;
    uint8_t ev[80];
    memset(ev, 0, sizeof(ev));
    size_t outLen = 0;
    const void* buf = nullptr;
    if (data->readBuffer(80, &outLen, &buf) == 0 && buf) {
        memcpy(ev, buf, 80);
    }
    mfp_rust_sensor_event(ev);
    write_status_ok(reply);
    return true;
}


static ServiceDesc* desc_for_token(uintptr_t token) {
    if (token == (uintptr_t)&g_desc_biometrics) return &g_desc_biometrics;
    if (token == (uintptr_t)&g_desc_xiaomi) return &g_desc_xiaomi;
    if (token == (uintptr_t)&g_desc_tunnel) return &g_desc_tunnel;
    if (token == (uintptr_t)&g_desc_sensortest) return &g_desc_sensortest;
    if (token == (uintptr_t)&g_desc_navigation) return &g_desc_navigation;
    if (token == (uintptr_t)&g_desc_sensor_cb) return &g_desc_sensor_cb;
    if (token == (uintptr_t)&g_desc_touch_death) return &g_desc_touch_death;
    if (token == (uintptr_t)&g_desc_display_panel) return &g_desc_display_panel;
    return nullptr;
}

static ServiceDesc* desc_for_binder_candidates(uintptr_t buffer, uintptr_t cookie) {
    if (ServiceDesc* d = desc_for_token(buffer)) return d;
    if (ServiceDesc* d = desc_for_token(cookie)) return d;
    // BBinder* cookie -> desc via make_local_binder cache (keyed by desc addr/value)
    extern ServiceDesc* desc_for_binder_ptr(uintptr_t bb);
    if (ServiceDesc* d = desc_for_binder_ptr(cookie)) return d;
    if (ServiceDesc* d = desc_for_binder_ptr(buffer)) return d;
    return nullptr;
}

// ---------------------------------------------------------------------------
// ---------------------------------------------------------------------------
// Server loop (single thread; binder transactions are dispatched here)
// ---------------------------------------------------------------------------

static bool service_incoming_txn(const binder_transaction_data& tr,
                                 const uint8_t* rbuf, void* mmapBase,
                                 int fd, uint8_t* wbuf) {
    HwParcel data, reply;
    {
        // Kernel delivers the buffer in the mmap area (or rbuf);
        // resolve untagged offset into whichever region it is.
        uintptr_t raw = (uintptr_t)tr.data.ptr.buffer;
        const uint8_t* src = nullptr;
        uintptr_t off1 = (raw & 0x00FFFFFFFFFFFFFFULL) -
                         ((uintptr_t)rbuf & 0x00FFFFFFFFFFFFFFULL);
        if (off1 + tr.data_size <= (1 << 20)) src = rbuf + off1;
        else if (mmapBase) {
            uintptr_t off2 = (raw & 0x00FFFFFFFFFFFFFFULL) -
                             ((uintptr_t)mmapBase & 0x00FFFFFFFFFFFFFFULL);
            if (off2 + tr.data_size <= (1 << 20)) src = (const uint8_t*)mmapBase + off2;
        }
        if (src) data.p()->setData(src, (size_t)tr.data_size);
        // Populate the hardware parcel's offsets vector from the kernel
        // offsets array (libhidlbase readBuffer/readEmbedded require it).
        if (src && tr.offsets_size >= 8 && tr.offsets_size <= (1 << 16)) {
            uintptr_t oraw = (uintptr_t)tr.data.ptr.offsets;
            const uint8_t* osrc = nullptr;
            uintptr_t ooff1 = (oraw & 0x00FFFFFFFFFFFFFFULL) -
                              ((uintptr_t)rbuf & 0x00FFFFFFFFFFFFFFULL);
            if (ooff1 + tr.offsets_size <= (1 << 20)) osrc = rbuf + ooff1;
            else if (mmapBase) {
                uintptr_t ooff2 = (oraw & 0x00FFFFFFFFFFFFFFULL) -
                                  ((uintptr_t)mmapBase & 0x00FFFFFFFFFFFFFFULL);
                if (ooff2 + tr.offsets_size <= (1 << 20)) osrc = (const uint8_t*)mmapBase + ooff2;
            }
            if (osrc) {
                size_t ocnt = (size_t)(tr.offsets_size / 8);
                uint64_t* ocopy = (uint64_t*)malloc(ocnt * 8);
                if (ocopy) {
                    memcpy(ocopy, osrc, ocnt * 8);
                    uint8_t* hw = (uint8_t*)data.p();
                    *(uint64_t**)(hw + 0x48) = ocopy;
                    *(size_t*)(hw + 0x50) = ocnt;
                    *(size_t*)(hw + 0x58) = ocnt;
                }
            }
        }
    }

    ServiceDesc* desc = desc_for_binder_candidates((uintptr_t)tr.target.ptr, (uintptr_t)tr.cookie);
    bool oneway = (tr.flags & TF_ONE_WAY) != 0;
    bool handled = false;
    if (desc && desc->kind != KIND_TOUCH_DEATH) {
        if (tr.code == 0x5f4e5446U /*INTERFACE_TRANSACTION*/) {
            // libbinder BBinder descriptor reply: String16.
            size_t dlen = strlen(desc->descriptor);
            uint16_t u16buf[256];
            size_t ncopy = dlen < 255 ? dlen : 255;
            for (size_t i = 0; i < ncopy; i++) u16buf[i] = (uint16_t)(uint8_t)desc->descriptor[i];
            u16buf[ncopy] = 0;
            reply.p()->writeInt32((int32_t)dlen);
            reply.p()->write(u16buf, (ncopy + 1) * sizeof(uint16_t));
            handled = true;
        } else if (tr.code == 0x5f504e47U /*PING_TRANSACTION*/) {
            handled = true;
        } else if (handle_ibase(desc, tr.code, data.p(), reply.p())) {
            handled = true;
        } else {
            switch (desc->kind) {
                case KIND_BIOMETRICS: handled = dispatch_biometrics(desc, tr.code, data.p(), reply.p()); break;
                case KIND_XIAOMI: handled = dispatch_xiaomi(desc, tr.code, data.p(), reply.p()); break;
                case KIND_DISPLAY_PANEL: handled = dispatch_display_panel(desc, tr.code, data.p(), reply.p()); break;
                case KIND_TUNNEL: handled = dispatch_tunnel(desc, tr.code, data.p(), reply.p()); break;
                case KIND_SENSORTEST: handled = dispatch_sensortest(desc, tr.code, data.p(), reply.p()); break;
                case KIND_NAVIGATION: handled = dispatch_navigation(desc, tr.code, data.p(), reply.p()); break;
                case KIND_SENSOR_CALLBACK: handled = dispatch_sensor_callback(desc, tr.code, data.p(), reply.p()); break;
                default: break;
            }
        }
    }
    if (!handled && !oneway) {
        Status st;
        memset(&st, 0, sizeof(st));
        st.exceptionCode = -4;
        android::hardware::writeToParcel(st, reply.p());
    }
    if (!oneway) {
        Flattened rf = flatten_parcel(reply.p());
        size_t wp2 = 0;
        uint32_t rc2 = rf.buffersSize > 0 ? BC_REPLY_SG : BC_REPLY;
        memcpy(wbuf + wp2, &rc2, 4); wp2 += 4;
        binder_transaction_data rtr;
        memset(&rtr, 0, sizeof(rtr));
        rtr.target.ptr = tr.target.ptr;
        rtr.cookie = tr.cookie;
        rtr.code = 0;
        rtr.flags = 0;
        rtr.data_size = reply.p()->dataSize();
        rtr.data.ptr.buffer = (binder_uintptr_t)reply.p()->data();
        rtr.data.ptr.offsets = rf.count ? (binder_uintptr_t)rf.offsets : 0;
        rtr.offsets_size = rf.count * sizeof(binder_size_t);
        if (rf.buffersSize > 0) {
            binder_transaction_data_sg rsg;
            rsg.transaction_data = rtr;
            rsg.buffers_size = rf.buffersSize;
            memcpy(wbuf + wp2, &rsg, sizeof(rsg)); wp2 += sizeof(rsg);
        } else {
            memcpy(wbuf + wp2, &rtr, sizeof(rtr)); wp2 += sizeof(rtr);
        }
        binder_write_read rbwr;
        memset(&rbwr, 0, sizeof(rbwr));
        rbwr.read_size = 0;
        rbwr.read_buffer = (binder_uintptr_t)rbuf;
        rbwr.write_size = wp2;
        rbwr.write_buffer = (binder_uintptr_t)wbuf;
        ::ioctl(fd, BINDER_WRITE_READ, &rbwr);
    }
    return handled;
}

static void* server_thread_main(void* arg) {
    (void)arg;
    // Share the client fd: each open() is a separate binder_proc, and
    // transactions for our nodes are delivered only to that proc's threads.
    if (!g_client.open()) return nullptr;
    int fd = g_client.fd;
    uint32_t maxThreads = 15;
    ::ioctl(fd, BINDER_SET_MAX_THREADS, &maxThreads);
    uint8_t* rbuf = (uint8_t*)malloc(1 << 20);
    uint8_t* wbuf = (uint8_t*)malloc(1 << 20);
    if (!rbuf || !wbuf) return nullptr;

    uintptr_t free_next[64];
    int free_count = 0;
    for (;;) {
        size_t wpos = 0;
        uint32_t enter = BC_ENTER_LOOPER;
        memcpy(wbuf + wpos, &enter, 4); wpos += 4;
        for (int i = 0; i < free_count; i++) {
            uint32_t fc = BC_FREE_BUFFER;
            memcpy(wbuf + wpos, &fc, 4); wpos += 4;
            memcpy(wbuf + wpos, &free_next[i], 8); wpos += 8;
        }
        free_count = 0;
        binder_write_read bwr;
        memset(&bwr, 0, sizeof(bwr));
        bwr.read_size = 1 << 20;
        bwr.read_buffer = (binder_uintptr_t)rbuf;
        bwr.write_size = wpos;
        bwr.write_buffer = (binder_uintptr_t)wbuf;
        int iores = ::ioctl(fd, BINDER_WRITE_READ, &bwr);
        if (iores < 0) {
            static int failPrint = 0;
            if (failPrint < 20) {

                failPrint++;
            }
            usleep(100000);
            continue;
        }

        size_t rpos = 0;
        size_t rsize = bwr.read_consumed;
        while (rpos + 4 <= rsize) {
            uint32_t cmd;
            memcpy(&cmd, rbuf + rpos, 4);
            rpos += 4;
            if (cmd == BR_TRANSACTION || cmd == BR_TRANSACTION_SEC_CTX) {
                if (rpos + sizeof(binder_transaction_data) > rsize) break;
                binder_transaction_data tr;
                memcpy(&tr, rbuf + rpos, sizeof(tr));
                rpos += sizeof(tr);
                if (cmd == BR_TRANSACTION_SEC_CTX && rpos + 8 <= rsize) rpos += 8;
                service_incoming_txn(tr, rbuf, g_client.mmapBase, fd, wbuf);
                if (free_count < 64) free_next[free_count++] = (uintptr_t)tr.data.ptr.buffer;
            } else if (cmd == BR_DEAD_BINDER) {
                uintptr_t cookie = 0;
                if (rpos + 8 <= rsize) {
                    memcpy(&cookie, rbuf + rpos, 8);
                    rpos += 8;
                }
                if (cookie == TOUCH_DEATH_TOKEN) {
                    mfp_rust_touch_service_died();
                }
                size_t wp2 = 0;
                uint32_t c = BC_DEAD_BINDER_DONE;
                memcpy(wbuf + wp2, &c, 4); wp2 += 4;
                memcpy(wbuf + wp2, &cookie, 8); wp2 += 8;
                binder_write_read rbwr;
                memset(&rbwr, 0, sizeof(rbwr));
                rbwr.read_size = 0;
                rbwr.read_buffer = (binder_uintptr_t)rbuf;
                rbwr.write_size = wp2;
                rbwr.write_buffer = (binder_uintptr_t)wbuf;
                ::ioctl(fd, BINDER_WRITE_READ, &rbwr);
            } else if (cmd == BR_NOOP || cmd == BR_TRANSACTION_COMPLETE ||
                       cmd == BR_TRANSACTION_PENDING_FROZEN) {
                // no payload
            } else if (cmd == BR_FAILED_REPLY) {
                // no payload
            } else if (cmd == BR_ERROR) {
                if (rpos + 4 <= rsize) rpos += 4;
            } else {
                // SPAWN_LOOPER / INCREFS / RELEASE etc: skip payload.
                rpos += (cmd >> 16) & 0x3fffU;
            }
        }
    }
    return nullptr;
}


static pthread_once_t g_server_once = PTHREAD_ONCE_INIT;
static void start_server_once() {
    pthread_t th;
    if (pthread_create(&th, nullptr, server_thread_main, nullptr) == 0) {
        pthread_detach(th);
    }
}
static void ensure_server() {
    pthread_once(&g_server_once, start_server_once);
}

// ---------------------------------------------------------------------------
// ServiceManager client helpers (raw)
// ---------------------------------------------------------------------------

static uint32_t manager_get_service(const char* descriptor, const char* instance) {
    HwParcel data, reply;
    data.p()->writeInterfaceToken(kServiceManagerDesc);
    write_hidl_string_value(data.p(), descriptor);
    write_hidl_string_value(data.p(), instance);
    Flattened gf = flatten_parcel(data.p());
    bool gok = g_client.transact(0, 1, 0, *data.p(), *reply.p(),
                           gf.count ? gf.offsets : nullptr,
                           gf.count * sizeof(binder_size_t), gf.buffersSize);

    if (!gok) return 0;
    Status st;
    memset(&st, 0, sizeof(st));
    if (android::hardware::readFromParcel(&st, *reply.p()) != 0) return 0;
    if (st.exceptionCode != 0) return 0;
    uint32_t kind = 0; uintptr_t value = 0;
    if (!read_flat_binder(reply.p(), &kind, &value)) return 0;

    if (kind == BINDER_TYPE_HANDLE) return (uint32_t)value;
    return 0;
}

static bool manager_add_service_chain(const char* descriptor, const char* instance,
                                      uintptr_t token, const char* const* chain,
                                      size_t chain_count) {
    // IServiceManager@1.2::addWithChain (code 12). NOTE: this firmware's
    // hwsm impl treats the first string argument as the *instance* name
    // (it derives the descriptor from chain[0]); sending the full
    // "descriptor/instance" string stores the submap key as the full
    // string, which get(instance="default") then misses. Send the
    // instance name only.
    static const char* kServiceManagerDesc12 = "android.hidl.manager@1.2::IServiceManager";
    HwParcel data, reply;

    status_t wrc1 = data.p()->writeInterfaceToken(kServiceManagerDesc12);
    if (wrc1 != 0) return false;
    // This firmware's hwsm addWithChain impl treats the first string as
    // the *instance* name and derives the descriptor from chain[0]
    // (sending the full fqName stores submap key=full fqName, which
    // get(instance="default") then misses). Send instance only.
    status_t wrc2 = write_hidl_string_value(data.p(), instance);
    if (wrc2 != 0) return false;
    android::IBinder* bb = make_local_binder(token);
    if (!bb) return false;
    {
        android::hardware::IBinder* hw = make_hw_binder(bb);
        if (!hw) return false;
        android::sp<android::hardware::IBinder> hwsp(hw);
        status_t wrc3 = data.p()->writeStrongBinder(hwsp);
        if (wrc3 != 0) return false;
    }
    if (chain && chain_count > 0) {
        write_string_vec_n(data.p(), chain, chain_count);
    } else {
        write_string_vec2(data.p(), descriptor, kBaseDesc);
    }
    Flattened ff = flatten_parcel(data.p());
    bool txok = g_client.transact(0, 12, 0, *data.p(), *reply.p(),
                                  ff.count ? ff.offsets : nullptr,
                                  ff.count * sizeof(binder_size_t), ff.buffersSize);

    if (!txok) return false;
    Status st;
    memset(&st, 0, sizeof(st));
    if (android::hardware::readFromParcel(&st, *reply.p()) != 0) return false;

    if (st.exceptionCode != 0) return false;
    uint8_t ok = 0;
    size_t pos = reply.p()->dataPosition();
    const uint8_t* base = reply.p()->data();
    if (base && pos < reply.p()->dataSize()) ok = base[pos];

    return ok != 0;
}

static bool manager_add_service(const char* descriptor, const char* instance,
                                uintptr_t token) {
    return manager_add_service_chain(descriptor, instance, token, nullptr, 0);
}

// ---------------------------------------------------------------------------
// Exported C API (called from Rust)
// ---------------------------------------------------------------------------

extern "C" {

void mfp_shim_configure_rpc_threadpool(size_t max_threads, bool join) {
    android::hardware::configureRpcThreadpool(max_threads, join);
}

void mfp_shim_join_rpc_threadpool() {
    android::hardware::joinRpcThreadpool();
}

int mfp_shim_register_service(const char* descriptor, const char* instance) {
    ensure_server();
    // OPlus ColorOS runs the biometrics service under the vendor.oplus
    // name as well (same binder node, full interface chain). Registration
    // may be denied by hwservicemanager on firmwares without an
    // hwservice_contexts entry for it; callers treat failure as non-fatal
    // (the framework reaches the node via castFrom() on the android
    // binder regardless).
    if (strcmp(descriptor, kOplusBiometricsDesc) == 0) {
        return manager_add_service_chain(descriptor, instance,
                                         (uintptr_t)&g_desc_biometrics,
                                         kBiometricsOplusChain, 5) ? 0 : -1;
    }
    ServiceDesc* desc = nullptr;
    if (strcmp(descriptor, g_desc_biometrics.descriptor) == 0) desc = &g_desc_biometrics;
    else if (strcmp(descriptor, g_desc_xiaomi.descriptor) == 0) desc = &g_desc_xiaomi;
    else if (strcmp(descriptor, g_desc_tunnel.descriptor) == 0) desc = &g_desc_tunnel;
    else if (strcmp(descriptor, g_desc_sensortest.descriptor) == 0) desc = &g_desc_sensortest;
    else if (strcmp(descriptor, g_desc_navigation.descriptor) == 0) desc = &g_desc_navigation;
    else if (strcmp(descriptor, g_desc_display_panel.descriptor) == 0) desc = &g_desc_display_panel;
    if (!desc) return -1;
    return manager_add_service(descriptor, instance, (uintptr_t)desc) ? 0 : -1;
}

void mfp_shim_set_device_token(uint64_t token) { g_device_token = token; }

// Framework client callbacks via the generated BpHw proxy object
// (created from the BinderProxy for the handle received in setNotify).
typedef android::hardware::biometrics::fingerprint::V2_1::
    BpHwBiometricsFingerprintClientCallback BpHwCallback;

static BpHwCallback* callback_proxy(uint64_t handle) {
    static struct CacheEntry { uint64_t handle; BpHwCallback* obj; } cache[8];
    static int cache_n = 0;
    for (int i = 0; i < cache_n; i++) {
        if (cache[i].handle == handle) return cache[i].obj;
    }
    android::sp<android::IBinder> proxy =
        android::ProcessState::self()->getStrongProxyForHandle((int)handle);
    if (!proxy.get()) return nullptr;
    void* mem = calloc(1, 1024);
    if (!mem) return nullptr;
    BpHwCallback* obj = new (mem) BpHwCallback(
        android::sp<android::hardware::IBinder>(
            reinterpret_cast<android::hardware::IBinder*>(proxy.get())));
    if (cache_n < 8) {
        cache[cache_n].handle = handle;
        cache[cache_n].obj = obj;
        cache_n++;
    }
    return obj;
}

static int cb_check(void* ret) {
    return *(int32_t*)ret == 0 ? 0 : -1;
}

// Client callbacks via raw transact on the callback handle (the handle
// lives in our raw-fd binder proc's handle space, so BpHw virtual calls
// on the libbinder fd would use the wrong handle space and crash).
static int cb_raw(uint32_t code, uint32_t handle, HwParcel& data) {
    data.p()->writeInterfaceToken(kClientCallbackDesc);
    data.p()->writeUint64(g_device_token);
    return 0;
}

int mfp_shim_cb_on_enrolled(uint64_t handle, uint32_t fid, uint32_t gid, uint32_t rem) {
    HwParcel data, reply;
    cb_raw(1, (uint32_t)handle, data);
    data.p()->writeUint32(fid);
    data.p()->writeUint32(gid);
    data.p()->writeUint32(rem);
    Flattened f = flatten_parcel(data.p());
    return g_client.transact((uint32_t)handle, 1, TF_ONE_WAY, *data.p(), *reply.p(),
                             f.count ? f.offsets : nullptr,
                             f.count * sizeof(binder_size_t), f.buffersSize) ? 0 : -1;
}
int mfp_shim_cb_on_acquired(uint64_t handle, int32_t info, int32_t vendor) {
    HwParcel data, reply;
    cb_raw(2, (uint32_t)handle, data);
    data.p()->writeInt32(info);
    data.p()->writeInt32(vendor);
    Flattened f = flatten_parcel(data.p());
    return g_client.transact((uint32_t)handle, 2, TF_ONE_WAY, *data.p(), *reply.p(),
                             f.count ? f.offsets : nullptr,
                             f.count * sizeof(binder_size_t), f.buffersSize) ? 0 : -1;
}
int mfp_shim_cb_on_authenticated(uint64_t handle, uint32_t fid, uint32_t gid,
                                 const uint8_t* hat, size_t hat_len) {
    HwParcel data, reply;
    cb_raw(3, (uint32_t)handle, data);
    data.p()->writeUint32(fid);
    data.p()->writeUint32(gid);
    if (write_byte_vec(data.p(), hat, hat_len) != 0) return -1;
    Flattened f = flatten_parcel(data.p());
    return g_client.transact((uint32_t)handle, 3, TF_ONE_WAY, *data.p(), *reply.p(),
                             f.count ? f.offsets : nullptr,
                             f.count * sizeof(binder_size_t), f.buffersSize) ? 0 : -1;
}
int mfp_shim_cb_on_error(uint64_t handle, int32_t error, int32_t vendor) {
    HwParcel data, reply;
    cb_raw(4, (uint32_t)handle, data);
    data.p()->writeInt32(error);
    data.p()->writeInt32(vendor);
    Flattened f = flatten_parcel(data.p());
    return g_client.transact((uint32_t)handle, 4, TF_ONE_WAY, *data.p(), *reply.p(),
                             f.count ? f.offsets : nullptr,
                             f.count * sizeof(binder_size_t), f.buffersSize) ? 0 : -1;
}
int mfp_shim_cb_on_removed(uint64_t handle, uint32_t fid, uint32_t gid, uint32_t rem) {
    HwParcel data, reply;
    cb_raw(5, (uint32_t)handle, data);
    data.p()->writeUint32(fid);
    data.p()->writeUint32(gid);
    data.p()->writeUint32(rem);
    Flattened f = flatten_parcel(data.p());
    return g_client.transact((uint32_t)handle, 5, TF_ONE_WAY, *data.p(), *reply.p(),
                             f.count ? f.offsets : nullptr,
                             f.count * sizeof(binder_size_t), f.buffersSize) ? 0 : -1;
}
int mfp_shim_cb_on_enumerate(uint64_t handle, uint32_t fid, uint32_t gid, uint32_t rem) {
    HwParcel data, reply;
    cb_raw(6, (uint32_t)handle, data);
    data.p()->writeUint32(fid);
    data.p()->writeUint32(gid);
    data.p()->writeUint32(rem);
    Flattened f = flatten_parcel(data.p());
    return g_client.transact((uint32_t)handle, 6, TF_ONE_WAY, *data.p(), *reply.p(),
                             f.count ? f.offsets : nullptr,
                             f.count * sizeof(binder_size_t), f.buffersSize) ? 0 : -1;
}

// OPlus CallbackEx (oneway): code 1 = onEngineeringInfoUpdated,
// code 2 = onFingerprintCmd. Token is the CallbackEx descriptor; there
// is no deviceId argument on this interface.
int mfp_shim_cb_ex_on_fingerprint_cmd(uint64_t handle, int32_t cmd_id,
                                      const uint8_t* result, size_t len,
                                      uint32_t result_len) {
    HwParcel data, reply;
    data.p()->writeInterfaceToken(kOplusCallbackExDesc);
    data.p()->writeInt32(cmd_id);
    static const uint8_t kEmptyByte = 0;
    if (write_byte_vec(data.p(), len ? result : &kEmptyByte, len) != 0) return -1;
    data.p()->writeUint32(result_len);
    Flattened f = flatten_parcel(data.p());
    return g_client.transact((uint32_t)handle, 2, TF_ONE_WAY, *data.p(), *reply.p(),
                             f.count ? f.offsets : nullptr,
                             f.count * sizeof(binder_size_t), f.buffersSize) ? 0 : -1;
}

int mfp_shim_cb_ex_on_engineering_info(uint64_t handle, uint32_t length,
                                       const uint32_t* keys, size_t nkeys,
                                       const char* const* values, size_t nvalues) {
    HwParcel data, reply;
    data.p()->writeInterfaceToken(kOplusCallbackExDesc);
    data.p()->writeUint32(length);
    write_u32_vec(data.p(), keys, nkeys);
    write_string_vec_n(data.p(), values, nvalues);
    Flattened f = flatten_parcel(data.p());
    return g_client.transact((uint32_t)handle, 1, TF_ONE_WAY, *data.p(), *reply.p(),
                             f.count ? f.offsets : nullptr,
                             f.count * sizeof(binder_size_t), f.buffersSize) ? 0 : -1;
}

// TouchFeature client (BpHw virtual calls, as in the original daemon)
typedef vendor::xiaomi::hw::touchfeature::V1_0::ITouchFeature TouchFeature;

static android::sp<TouchFeature> get_touch_service() {
    static android::sp<TouchFeature> svc;
    static bool init = false;
    if (!init) {
        init = true;
        alignas(8) uint8_t buf[32];
        make_short_std_string(buf, "default");
        svc = TouchFeature::tryGetService(
            *reinterpret_cast<std::__1::string*>(buf), false);
    }
    return svc;
}

// Fabricated hidl_death_recipient (vtable layout from the original
// daemon's TouchFeatureHandler: serviceDied in slot 0).
static void shim_death_service_died(uint64_t cookie, const void* who) {
    (void)cookie; (void)who;
    mfp_rust_touch_service_died();
}
static void* const shim_death_vtable[] = {
    0, 0, 0, // header slots read by sp adjustment (offset-to-top etc.)
    (void*)shim_death_service_died,
    (void*)shim_noop_fn, // D1
    (void*)shim_noop_fn, // D0
    (void*)shim_noop_fn, // onFirstRef
    (void*)shim_noop_fn, // onLastStrongRef
    (void*)shim_noop_fn, // onIncStrongAttempted
    (void*)shim_noop_fn, // onLastWeakRef
    (void*)shim_noop_fn, // onIncWeakAttempted
    (void*)shim_noop_fn,
};

static android::sp<android::hardware::hidl_death_recipient> make_death_recipient() {
    static void* mem = nullptr;
    if (!mem) {
        mem = calloc(1, 1024);
        new (mem) android::RefBase();
        *(void**)mem = (void*)&shim_death_vtable[3];
    }
    return android::sp<android::hardware::hidl_death_recipient>(
        reinterpret_cast<android::hardware::hidl_death_recipient*>(mem));
}

int mfp_shim_touch_available() {
    return get_touch_service().get() ? 1 : 0;
}

int mfp_shim_touch_link_to_death() {
    // No-op for bring-up: the fabricated death recipient crashes in
    // RefBase::createWeak inside BpHwTouchFeature::linkToDeath. Death
    // notification is not needed for the fingerprint path.
    return 0;
#if 0
    auto svc = get_touch_service();
    if (!svc.get()) return -1;
    using Fn = void (*)(void*, const android::sp<android::hardware::hidl_death_recipient>*, uint64_t);
    Fn fn = (Fn)(*(void***)svc.get())[6]; // linkToDeath at +0x30
    if (!fn) return -1;
    auto recip = make_death_recipient();
    alignas(8) uint8_t ret[64];
    memset(ret, 0, sizeof(ret));
    call_hidden(fn, ret, svc.get(), &recip, 1);
    return *(int32_t*)ret == 0 ? 0 : -1;
#endif
}

int mfp_shim_touch_unlink_to_death() {
    return 0;
#if 0
    auto svc = get_touch_service();
    if (!svc.get()) return -1;
    using Fn = void (*)(void*, const android::sp<android::hardware::hidl_death_recipient>*);
    Fn fn = (Fn)(*(void***)svc.get())[10]; // unlinkToDeath at +0x50
    if (!fn) return -1;
    auto recip = make_death_recipient();
    alignas(8) uint8_t ret[64];
    memset(ret, 0, sizeof(ret));
    call_hidden(fn, ret, svc.get(), &recip);
    return *(int32_t*)ret == 0 ? 0 : -1;
#endif
}

int mfp_shim_touch_get_mode_value(int32_t mode) {
    auto svc = get_touch_service();
    if (!svc.get()) return -1000;
    using Fn = void (*)(void*, int32_t, int32_t);
    Fn fn = (Fn)(*(void***)svc.get())[14]; // getTouchModeCurValue at +0x70
    if (!fn) return -1000;
    alignas(8) uint8_t ret[64];
    memset(ret, 0, sizeof(ret));
    call_hidden(fn, ret, svc.get(), 0, mode);
    if (*(int32_t*)ret != 0) return -1000;
    return *(int32_t*)(ret + 36);
}

int mfp_shim_touch_set_mode_value(int32_t mode, int32_t value) {
    auto svc = get_touch_service();
    if (!svc.get()) return -1;
    using Fn = void (*)(void*, int32_t, int32_t, int32_t);
    Fn fn = (Fn)(*(void***)svc.get())[13]; // setModeValue at +0x68 (daemon-observed)
    if (!fn) return -1;
    alignas(8) uint8_t ret[64];
    memset(ret, 0, sizeof(ret));
    call_hidden(fn, ret, svc.get(), 0, mode, value);
    if (*(int32_t*)ret != 0) return -1;
    return *(int32_t*)(ret + 36);
}

// SensorManager client
struct QueueHandle {
    uint32_t handle;
};

static uint32_t g_sensor_mgr_handle = 0;
static pthread_once_t g_sensor_mgr_once = PTHREAD_ONCE_INIT;
static void sensor_mgr_init_once() {
    g_sensor_mgr_handle = manager_get_service(kSensorManagerDesc, "default");
}
static uint32_t sensor_mgr_handle() {
    pthread_once(&g_sensor_mgr_once, sensor_mgr_init_once);
    return g_sensor_mgr_handle;
}

void* mfp_shim_sensor_create_queue() {
    uint32_t mgr = sensor_mgr_handle();
    if (!mgr) return nullptr;
    ensure_server();
    HwParcel data, reply;
    data.p()->writeInterfaceToken(kSensorManagerDesc);
    if (!write_flat_local_binder(data.p(), SENSOR_CB_TOKEN)) return nullptr;
    Flattened sf = flatten_parcel(data.p());
    if (!g_client.transact(mgr, 5, 0, *data.p(), *reply.p(),
                           sf.count ? sf.offsets : nullptr,
                           sf.count * sizeof(binder_size_t), sf.buffersSize))
        return nullptr;
    Status st;
    memset(&st, 0, sizeof(st));
    if (android::hardware::readFromParcel(&st, *reply.p()) != 0) return nullptr;
    if (st.exceptionCode != 0) return nullptr;
    uint32_t kind = 0; uintptr_t value = 0;
    if (!read_flat_binder(reply.p(), &kind, &value)) return nullptr;
    if (kind != BINDER_TYPE_HANDLE) return nullptr;
    int32_t result = reply.p()->readInt32();
    if (result != 0) return nullptr;
    QueueHandle* q = (QueueHandle*)malloc(sizeof(QueueHandle));
    if (!q) return nullptr;
    q->handle = (uint32_t)value;
    return q;
}

int mfp_shim_sensor_queue_enable(void* queue, int32_t handle, int32_t sampling_us,
                                 int64_t batch_us) {
    if (!queue) return -1;
    HwParcel data, reply;
    data.p()->writeInterfaceToken(kEventQueueDesc);
    data.p()->writeInt32(handle);
    data.p()->writeInt32(sampling_us);
    data.p()->writeInt64(batch_us);
    if (!g_client.transact(((QueueHandle*)queue)->handle, 1, 0, *data.p(), *reply.p()))
        return -1;
    Status st;
    memset(&st, 0, sizeof(st));
    if (android::hardware::readFromParcel(&st, *reply.p()) != 0) return -1;
    if (st.exceptionCode != 0) return -1;
    return reply.p()->readInt32();
}

int mfp_shim_sensor_queue_disable(void* queue, int32_t handle) {
    if (!queue) return -1;
    HwParcel data, reply;
    data.p()->writeInterfaceToken(kEventQueueDesc);
    data.p()->writeInt32(handle);
    if (!g_client.transact(((QueueHandle*)queue)->handle, 2, 0, *data.p(), *reply.p()))
        return -1;
    Status st;
    memset(&st, 0, sizeof(st));
    if (android::hardware::readFromParcel(&st, *reply.p()) != 0) return -1;
    if (st.exceptionCode != 0) return -1;
    return reply.p()->readInt32();
}

void mfp_shim_sensor_queue_release(void* queue) { free(queue); }

// Cached sensor list (fetched once; the list is static on a device).
struct CachedSensor {
    int32_t handle;
    int32_t ty;
    bool is_wakeup;
    char name[128];
    char vendor[128];
};
static CachedSensor* g_sensor_list = nullptr;
static size_t g_sensor_list_count = 0;
static bool g_sensor_list_loaded = false;
static pthread_mutex_t g_sensor_list_mutex = PTHREAD_MUTEX_INITIALIZER;

static bool load_sensor_list_locked() {
    if (g_sensor_list_loaded) return true;
    uint32_t mgr = sensor_mgr_handle();
    if (!mgr) return false;
    HwParcel data, reply;
    data.p()->writeInterfaceToken(kSensorManagerDesc);
    if (!g_client.transact(mgr, 1, 0, *data.p(), *reply.p())) return false;
    Status st;
    memset(&st, 0, sizeof(st));
    if (android::hardware::readFromParcel(&st, *reply.p()) != 0) return false;
    if (st.exceptionCode != 0) return false;
    size_t hdrOffset = 0;
    const void* hdr = nullptr;
    if (reply.p()->readBuffer(16, &hdrOffset, &hdr) != 0 || !hdr) return false;
    uint32_t count = 0;
    memcpy(&count, (const char*)hdr + 8, 4);
    if (count == 0) {
        g_sensor_list_loaded = true;
        return true;
    }
    const void* arr = nullptr;
    size_t arrOutLen = 0;
    if (reply.p()->readNullableEmbeddedBuffer((size_t)count * 112, &arrOutLen,
                                               hdrOffset, 0, &arr) != 0 || !arr) {
        return false;
    }
    size_t baseOffset = arrOutLen;
    const uint8_t* elems = (const uint8_t*)arr;
    g_sensor_list = (CachedSensor*)calloc(count, sizeof(CachedSensor));
    if (!g_sensor_list) return false;
    g_sensor_list_count = count;
    for (uint32_t i = 0; i < count; i++) {
        const uint8_t* e = elems + (size_t)i * 112;
        CachedSensor* cs = &g_sensor_list[i];
        memcpy(&cs->handle, e + 0, 4);
        memcpy(&cs->ty, e + 44, 4);
        cs->is_wakeup = ((e[104] & 1) != 0) || ((e[108] & 1) != 0);
        // name @ +8, vendor @ +24 (hidl_string headers inside the element)
        struct Fs { size_t off; char* dst; size_t cap; };
        Fs fields[2] = {{8, cs->name, sizeof(cs->name)}, {24, cs->vendor, sizeof(cs->vendor)}};
        for (int f = 0; f < 2; f++) {
            hidl_string hs;
            memset(&hs, 0, sizeof(hs));
            memcpy(&hs, e + fields[f].off, 16);
            if (android::hardware::readEmbeddedFromParcel(
                    hs, *reply.p(), baseOffset, (size_t)i * 112) == 0 && hs.mBuffer) {
                snprintf(fields[f].dst, fields[f].cap, "%s", hs.mBuffer);
            }
        }
    }
    g_sensor_list_loaded = true;
    return true;
}

int mfp_shim_sensor_list_count() {
    pthread_mutex_lock(&g_sensor_list_mutex);
    bool ok = load_sensor_list_locked();
    int n = ok ? (int)g_sensor_list_count : -1;
    pthread_mutex_unlock(&g_sensor_list_mutex);
    return n;
}

int mfp_shim_sensor_list_get(int idx, int32_t* handle, int32_t* ty, int32_t* is_wakeup,
                             char* name, size_t name_cap, char* vendor, size_t vendor_cap) {
    if (idx < 0 || (size_t)idx >= g_sensor_list_count || !g_sensor_list) return -1;
    const CachedSensor* cs = &g_sensor_list[idx];
    *handle = cs->handle;
    *ty = cs->ty;
    *is_wakeup = cs->is_wakeup ? 1 : 0;
    snprintf(name, name_cap, "%s", cs->name);
    snprintf(vendor, vendor_cap, "%s", cs->vendor);
    return 0;
}

} // extern "C"

// MiSight (libmisight.so).
// libc++ basic_string has no exported const char* ctor (header-inline), so
// build short strings manually using the verified layout:
//   byte0 = (len << 1) | is_long_bit(0), chars at +1, NUL after.
// (Confirmed from libmisight MiEvent::putInt: tests bit0 of byte0 for the
// long/heap case and frees the pointer at +16.)
static void make_short_string(uint8_t* storage, const char* text) {
    memset(storage, 0, 32);
    size_t len = strlen(text);
    storage[0] = (uint8_t)(len << 1);
    memcpy(storage + 1, text, len);
    storage[1 + len] = 0;
}

extern "C" int mfp_shim_misight_send(uint32_t event_id, int32_t vendor_error,
                                     int32_t vendor_code) {
    alignas(8) uint8_t storage[512];
    memset(storage, 0, sizeof(storage));
    android::MiEvent* ev = new (storage) android::MiEvent(event_id);
    {
        alignas(8) uint8_t k1[32];
        make_short_string(k1, "vendorError");
        ev->putInt(*reinterpret_cast<std::__1::string*>(k1), vendor_error);
    }
    {
        alignas(8) uint8_t k2[32];
        make_short_string(k2, "vendorCode");
        ev->putInt(*reinterpret_cast<std::__1::string*>(k2), vendor_code);
    }
    int rc = android::MiSight::sendEvent(*ev);
    ev->~MiEvent();
    return rc;
}
