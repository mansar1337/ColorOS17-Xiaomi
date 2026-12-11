# Реверс-инжиниринг `mfp-daemon` (Redmi K70 / HyperOS, vendor)

> **English abstract.** This document is the full reverse-engineering
> report of the stock `mfp-daemon` binary (Xiaomi, Redmi K70 /
> HyperOS, VNDK 33) that the Rust rewrite in this repository is based
> on; the body below is in Russian. It covers: HAL module loading
> (`hw_get_module_by_vendor`, vendor scan order), the
> `fingerprint_device` and `fingerprint_msg` layouts (function-pointer
> offsets `+0x80..+0xd0`, message union at `+0x08`, HAT at `+0x10`),
> all five HIDL interfaces and their transaction codes, the
> `BiometricsFingerprint` dispatch (status machine, error/acquired
> mapping, anti-mistouch), `FingerprintEngine`, the `FodEngineCore`
> condition state machine (gxzwAnim/colorfade/powerMode/LocalHBM,
> `checkFodTouchStatus`, PrePowerMode), display/touch/sensor
> monitors, `IXiaomiFingerprint.extCmd` routing, MiSight events,
> hwservicemanager registration quirks, and binder transport details.
> Addresses are VAs in the PIE image (base 0) taken from the
> mini-symbols in `.gnu_debugdata`. Key post-bringup corrections
> discovered on a live device (callback-handle acquire, trailing
> debugErrno in void replies, HAT as `hidl_array<uint8_t,69>`,
> `'fdup'` forwarding `extCmd(cmd,param)`) are summarized in the
> README and marked in the relevant sections below.

Цель документа — всё, что установлено по бинарю, для переписывания на Rust
(`mfp-daemon-rs-vndk33/`). Адреса — VA в PIE-образе (image base 0), как в mini-symbols
из секции `.gnu_debugdata`.

## 1. Идентичность файла

| Поле | Значение |
|---|---|
| Путь | `vendor/bin/hw/mfp-daemon` |
| Размер | 102 488 байт |
| SHA-256 | `0624f8916bc03a1426e732c677ea8c283f128a44ef86aa40afddb6c9c5895747` |
| Тип | ELF64 LSB PIE, ARM aarch64, stripped, interpreter `/system/bin/linker64`, Android API 33 |
| BuildID | `0245791bef9c001899a904af70709894` |
| Секции кода | `.text` 0xa000–0x146ac (~42 КБ), `.rodata` 0x5c48+0x1f8a |
| Символы | есть `.gnu_debugdata` (XZ-мини-ELF): 240 записей, 180 уникальных адресов функций — имена восстановлены оттуда |
| Исходные пути в строках | `vendor/xiaomi/proprietary/mifingerprint/mfp_service/FodEngine/FodEngineCore.cpp:333/334` |
| Язык оригинала | C++ (libc++, android::sp/RefBase, HIDL generated Bp/BnHw) |

NEEDED: `libcutils.so, liblog.so, libhidlbase.so, libhardware.so,
libutils.so, android.hardware.biometrics.fingerprint@2.1.so,
vendor.xiaomi.hardware.fingerprintextension@1.0.so, libvndksupport.so,
libbinder.so, com.fingerprints.extension@3.0.so,
vendor.xiaomi.hw.touchfeature@1.0.so, libstagefright_foundation.so,
android.frameworks.sensorservice@1.0.so, libmisight.so, libc++.so, libc.so,
libm.so, libdl.so`. Флаги `BIND_NOW`, `NOW PIE`.

## 2. Роль в системе

Сервис запускается из `vendor/etc/init/init.mfp-daemon.rc`:

```
service mfp-daemon /vendor/bin/hw/mfp-daemon
    class late_start
    user system
    group system drmrpc diag input uhid
    seclabel u:r:vendor_mfp-daemon:s0
    capabilities SYS_NICE
```

Инит также выдаёт права: `/dev/goodix_fp` 0666 system, все sysfs-ноды
`soc:fingerprint_fpc/*` (irq, hw_reset, device_prepare, vendor, screen, …) 0700
system, `/dev/input/event2` 0666, создаёт каталоги `/data/vendor/misc/mi_fp`,
`/persist/mi_fp`, `/mnt/vendor/persist/mi_fp`, `/data/vendor/{fpc,fpdump,
goodix,fingerprint}`, `/mnt/vendor/persist/{goodix,fpc}`.

Рестарты:
- `on property:vendor.fps_hal.restartimes=max` → `stop mfp-daemon`
  (предохранитель от бесконечного рестарта при ненахождении HAL, см. §7).
- `on property:vendor.fp.dummy.dfs=*` → stop+start.

VINTF (`vendor/etc/vintf/manifest/fod.xml` + целевой манифест):
- `android.hardware.biometrics.fingerprint@2.1::IBiometricsFingerprint/default` (hwbinder)
- `vendor.xiaomi.hardware.fingerprintextension@1.0::IXiaomiFingerprint/default`
- `com.fingerprints.extension@3.0::IFingerprintSensorTest/default`
- `com.fingerprints.extension@3.0::IFingerprintNavigation/default`
- `vendor.xiaomi.hardware.fx.tunnel@1.0::IMiFxTunnel/default`

## 3. Архитектура (компоненты и потоки)

```
main (0xde4c)
 └─ BiometricsFingerprint::getInstance() ── ctor (0xa98c) ── openHal() (0xa070)
 │     ├─ run_fx_dummy()        → IMiFxTunnel dummy registerAsService
 │     ├─ run_fx_two_dummy()    → FingerprintSensorTest/Navigation instantiate()
 │     ├─ hw_get_module_by_vendor("fingerprint", vendor) → fingerprint_device*
 │     ├─ device->set_notify(+0x80, notify)          (колбэк от вендор-HAL)
 │     └─ addXiaomiFingerService() (0xdcd4) → IXiaomiFingerprint registerAsService
 ├─ FingerprintEngine (0xcc28) — ALooper-поток, AMessage: AUTH/CANC/ENRL
 ├─ FodEngineCore (getInstance 0x10970) — ALooper-поток, сообщение 'fdup', init() (0x10174)
 │    ├─ TouchFeatureCtl (0x13274): TouchFeatureHandler (ITouchFeature клиент,
 │    │    death-recipient) + TouchMonitorThread "FodEngineCore_TMThread"
 │    ├─ DisplayFeatureCtl (0xf55c): DisplayMonitorThread "FodEngineCore_DMThread"
 │    └─ FodSensorMonitor (0x11050) → SensorCtrlIntf singleton → SensorControl
 │         (ISensorManager клиент: свет 5 / fold 0x1fa2689 / fold2 0x1fa268f)
 ├─ configureRpcThreadpool(1, true)
 ├─ IBiometricsFingerprint::registerAsService()
 └─ joinRpcThreadpool()         (блокирует главный поток)
```

Публичные HIDL-сервисы (все в одном процессе):
1. `IBiometricsFingerprint` — настоящий мост HAL C API ↔ HIDL (фреймворк).
2. `IXiaomiFingerprint::extCmd(cmd,param)` — маршрутизация команд
   (FodEngine / cloud-обновления / прямо в устройство).
3. `IMiFxTunnel` (dummyFingerprint) — заглушка туннеля.
4. `IFingerprintSensorTest`, `IFingerprintNavigation` — заглушки.

Вспомогательное: `x_log` файловый логгер (§16), MiSight-события (§17),
bugreport-дамп логов (§10.6).

## 4. `main()` (0xde4c)

1. `BiometricsFingerprint::getInstance()` (синглтон, создаётся в ленивцем ctor + `openHal`).
2. `android::hardware::configureRpcThreadpool(1, true)`.
3. Если экземпляр null — лог `Can't create instance of BiometricsFingerprint, nullptr`
   (ERROR), затем **всё равно** `joinRpcThreadpool()` и выход 0.
4. Иначе `registerAsService("default")`; при ошибке регистрацияа — выход **1 без**
   joinRpcThreadpool; при успехе — `joinRpcThreadpool()`, выход 0.

## 5. Загрузка вендорного HAL (`openHal`, 0xa070)

Порядок важен:

1. Лог `Opening fingerprint hal library (native OpenHal)`.
2. Спец-обработка продукта: читает `ro.product.name` → buf1 (≤0x20), `ro.boot.hwlevel` → buf2.
   Если `hwlevel` равен `"P1"` или `"P0.1"` **и** product равен `"umi"` или `"cmi"`,
   то `property_set("persist.vendor.sys.fp.fod.location.X_Y", "449,1825")`.
3. `mieventEnabled = property_get_bool("ro.hardware.fp.mievent", false)` (глобальный флаг §17).
4. `run_fx_dummy()`, затем `run_fx_two_dummy()` (регистрация dummy-сервисов — ДО открытия HAL).
5. Выбор вендора:
   - Читает `persist.vendor.sys.fp.vendor` (буфер 0x5c). Если пусто/нет →
     ветка scan. Если значение `"none"` (первые 4 байта `0x656e6f6e` + NUL) → scan.
   - Scan: перебор списка `["goodix_fod", "fpc_fod", "goodix_fod6", "goodix", "fpc"]`
     (таблица по VA 0x161a8, 5 указателей), для каждого `hw_get_module_by_vendor("fingerprint", vendor, &module)`;
     при первом успехе — `property_set("persist.vendor.sys.fp.vendor", vendor)`.
   - Прямой путь: `hw_get_module_by_vendor("fingerprint", persistValue, &module)`; при любой ошибке
     откат в scan.
6. Открытие устройства: `module->methods->open(module, NULL, &device)`
   (`methods` по смещению модуля +0x20, `open` — первое поле methods).
   Ошибки логируются; при ошибке open и включённом mievent — `send_mievent_initial_message(rc)`.
7. Если вендор не найден вообще: инкремент `vendor.fps_hal.restartimes`:
   если текущее значение != `"max"`: `n=atoi(cur)`; новое = `n<4 ? "%d"%(n+1) : "max"`;
   `property_set(...)`. Инит при `"max"` останавливает демон (§2) — цикл ограничен ~5 стартами.
8. Проверка версии устройства: `*(int*)(device+4) == 0x201`, иначе
   `Wrong fp version. Expected %d, got %d` (514? нет: 0x201=513 decimal в логе).
9. `device->set_notify(device, &BiometricsFingerprint::notify)` (смещение +0x80, §8);
   ошибка → `Can't register fingerprint module callback, error: %d`.
10. `addXiaomiFingerService(device)`; ошибка → `Can't register mifingerprint service, error: %d`.
11. Успех → лог `mifingerprint HAL initialized successfully`, возврат device.

### 5.1 `hw_get_module_by_vendor` (0xdbf4) / `hw_module_exists` (0xd914) / `load` (0xd9e8)

Переизобретение классического AOSP `hw_get_module` (не системный):

- Кандидаты в порядке: `/odm/lib64/hw/fingerprint.<vendor>.so`,
  `/vendor/lib64/hw/fingerprint.<vendor>.so`, `/system/lib64/hw/fingerprint.<vendor>.so`;
  проверка `access(path, R_OK=4)`. Нет ни одного → возврат `-2` (ENOENT).
- `load(id, path, &module)`:
  - если path начинается с `/system/` → `dlopen(path, RTLD_NOW=2)`,
  - иначе → `android_load_sphal_library(path, 2)` (SP-HAL загрузчик).
  - `dlsym(handle, "HMI")` → `hw_module_t*`; проверка `strcmp(id, hmi->id@+8)==0`;
  - `hmi->dso@+0x28 = handle`; при несоответствии/ошибке `dlclose`, возврат `-22` (EINVAL),
    при ошибке загрузки — лог с `dlerror()` и `-22`.

### 5.2 Раскладка `hw_module_t` (подтверждено обеими сторонами)

`tag u32@0, module_api_version u16@4, hal_api_version u16@6, id const char*@8,
name@16, author@24(0x18), methods@32(0x20), dso@40(0x28), reserved[…]`.
Методы модуля: `methods->open` @+0.

## 6. Вендорная библиотека на этом устройстве

В дампе лежит `odm/lib64/hw/fingerprint.goodix_fod.so` (15 912 байт; значит, на
Redmi K70 вендор = `goodix_fod`). Это тонкий шим: `open()` аллоцирует устройство
`calloc(1, 240)` и заполняет таблицу методов (§8), делегируя в `libgf_hal.so`
(`goodix::HalContextExt`). Экспортирует `gf_hal_set_hbm_cyan_status(u32)`.

## 7. `fingerprint_device` — вендорная (Xiaomi/Goodix) раскладка

**Важно:** смещения методов расходятся с «ванильной» AOSP `hw_product` при
стандартном `hw_device_t` (там close @0x40). Здесь общая часть занимает 0x80
байт; обе стороны (вызовы в демоне и запись полей в `goodix_fod.so::open`
по адресам 0x2104–0x21d0) согласуются:

| Смещение | Поле | Сигнатура (C) |
|---:|---|---|
| +0x00 | `tag` u32 | `HARDWARE_DEVICE_TAG` (в Goodix кладётся из .rodata: байты `TDWH`, LE = 0x54445748 — значение 0x48574454) |
| +0x04 | `version` u32 | ожидается `0x201` |
| +0x08 | `module` ptr | |
| +0x70 | `common.close` | `int (*close)(hw_device_t*)` — вызывается в деструкторе демона |
| +0x80 | `set_notify` | `int (*)(device, fingerprint_notify_t)` |
| +0x88 | `pre_enroll` | `uint64 (*)(device)` → токен; HIDL `preEnroll` генерирует `(uint64_t token)` (проверено по BnHw/BpHw в fingerprint@2.1.so: reply = Status + writeUint64). В Goodix шиме `preEnroll(device)` игнорирует device и tail-call'ит `FingerprintCore::preEnroll()` |
| +0x90 | `enroll` | `int (*)(device, const uint8_t* hat69, u32 gid, u32 timeout_sec)` |
| +0x98 | `post_enroll` | `int (*)(device)` |
| +0xa0 | `get_authenticator_id` | `uint64 (*)(device)` |
| +0xa8 | `cancel` | `int (*)(device)` |
| +0xb0 | `enumerate` | `int (*)(device)` |
| +0xb8 | `remove` | `int (*)(device, u32 gid, u32 fid)` |
| +0xc0 | `set_active_group` | `int (*)(device, u32 gid, const char* store_path)` |
| +0xc8 | `authenticate` | `int (*)(device, u64 operation_id, u32 gid)` |
| +0xd0 | `ext_cmd` (вендорное) | `int (*)(device, u32 cmd, u32 param)`; может быть NULL («this vendor do not support extCmd») |

Имена методов в Goodix шиме: `setNotifyCallBack, preEnroll, enroll, postEnroll,
getAuthId, cancel, authenticate, enumerate, remove, setActiveGroup, close,
goodix_extCmd`.

> Для Rust: `#[repr(C)]` структура с явными reserved-массивами, дающими ровно
> эти смещения; проверка `offset_of!` в тестах. AOSP-заголовкам тут верить нельзя.

## 8. `fingerprint_msg` (колбэк вендора, `notify`, 0xbe04)

Раскладка (выведена из обращений кода):

```
+0x00 i32 type
union @ +0x08:
  acquired/error:  +8 i32 code (acquired_info или error), +12 i32 vendor_code
  result:          +8 u32 gid, +12 u32 fid, +16 u32 remaining,
                   +20 uint8 hat[69]   (до +0x55 эксклюзивно)
```

Типы: `-1`=ERROR, `0`=пропадает (нет ветки), `1`=ACQUIRED, `2`=нет ветки
(TEMPLATE_ENROLLING, игнорируется), `3`=ENROLL_RESULT, `4`=REMOVED,
`5`=AUTHENTICATED, `6`=ENUMERATED. Проверка диапазона в начале:
`if (type+1 > 7) return` (т.е. допустимы −1..6). Плюс: если клиентский колбэк
ещё не зарегистрирован (`setNotify` не вызывался) — лог
`Receiving callbacks before the client callback is registered.` и выход.
Всё — под мьютексом `mCallbackMutex` объекта.

### 8.1 ACQUIRED (type=1)

Вход: `code = msg->acquired_info @+8`.
Маппинг в HIDL `(info, vendor)`:

- `code ∈ {0..5}`: `(code, 0)`; для 0 — info=0,vendor=0.
- `code >= 1000`: `(6, code-1000)`, вендорная ветка (`isVendor=true`).
- иначе (<1000, >5): лог `Unknown acquiredmsg…`, `(2, 0)`.

Anti-mistouch: если вендорная ветка **и** `vendor == FingerprintEngine.vendorCode-1000`
(начальное значение 1028, т.е. код 1028) **и** `antiMistouchEnable` **и**
`antiMistouchCount < validTimesPerScreenlock`, то дополнительно:
`DisplayFeatureCtl::setLocalHBM(1)`; колбэк; глобальный флаг `mistouchReported=1`;
`antiMistouchCount++`, лог `mistouch count is add up to = %d`.
Иначе просто колбэк `onAcquired(info, vendor)`.
При включённом mievent: `send_mievent_acquired_message(rawCode, info, vendor)` (§17).

### 8.2 ERROR (type=-1)

Вход `code@+8`. Маппинг `(error, vendor)`:

- `code ∈ {1,2,3,4,6,7}` (маска `0xde`): `(code, 0)`.
- `code == 5` (CANCELED): `(5, 0)` и `currentStatus = IDLE(0)` (лог `On Error Canceled,enter idle status`).
- `code >= 1000`: `(8 /*VENDOR*/, code-1000)`.
- прочие `<1000` (включая 0): лог `Unknown error…`, `(2, 0)`.

Затем `onError(error, vendor)`; при mievent — `send_mievent_onerror_message(raw, error, vendor)`.

### 8.3 ENROLL_RESULT (type=3)

Если `currentStatus==IDLE(0)`: только WARN-лог `<IDLE STATUS>,onEnrollResult…` и **выход без колбэка**.
Иначе лог + `onEnrolled(fid, gid, remaining)`; при `remaining==0` → статус-IDLE (`enroll:enter idle status`).

### 8.4 REMOVED (type=4)

При IDLE — только WARN-лог, **но колбэк всё равно вызывается** (асимметрия с ENROLL!):
всегда лог + `onRemoved(fid,gid,remaining)`; при `remaining==0` → IDLE (`rm:enter idle status`).

### 8.5 AUTHENTICATED (type=5)

При IDLE: WARN-лог `<IDLE STATUS>,onAuthenticated…` и выход (без колбэка).
Иначе:
- `fid == 0` (неудачная попытка): если `mistouchReported` НЕ установлен →
  `onAuthenticated(0, gid, пустой hat)` и `FodEngineCore::setFodAuthState(1)`.
  Если установлен — колбэк **не вызывается** (подавление после mistouch).
  В конце `mistouchReported = 0`.
- `fid != 0`: `FingerprintEngine::setAntiMistouchCount(0)`;
  `onAuthenticated(fid, gid, hat=msg.hat[69])`; `FodEngineCore::setFodAuthState(0)`;
  статус → IDLE (`auth:enter idle status`); `mistouchReported = 0`.

### 8.6 ENUMERATED (type=6)

При IDLE — WARN-лог, но колбэк всё равно: лог + `onEnumerate(fid,gid,remaining)`;
`remaining==0` → IDLE (`enum:enter idle status`).

Прокси-колбэк `IBiometricsFingerprintClientCallback` вызывается по vtable-слотам
BpHw: `onEnrolled` +0x68, `onAcquired` +0x70, `onAuthenticated` +0x78, `onError` +0x80,
`onRemoved` +0x88, `onEnumerate` +0x90. Ошибка вызова (`return_status != 0`) → ERROR-лог
`failed to invoke fingerprint onX callback`.

## 9. `BiometricsFingerprint` (HIDL-сервер методов, 0xa070..0xc8f0)

Объект (полезные поля, смещения от `this` лимп-объекта):
`+0x30` sp-клиент `mClientCallback`, `+0x38` `fingerprint_device* mDevice`,
`+0x40` sp `FingerprintEngine`, `+0x48` i32 `mCurrentStatus`
(0=IDLE, 2=ENROLL, 5=ENUMERATE, 6=REMOVE, 8=AUTHENTICATE), мьютексы в ctor обнуляются.

Ctor (0xa98c): `DAT_1188e8=this`; `mDevice=openHal()`; при null — ERROR `Can't open HAL module`
и ранний возврат (остальное не инициализируется движками); иначе:
`mFingerprintEngine=FingerprintEngine::getInstance()` (глобально `DAT_1188d0`),
`FingerprintEngine::start()` (ALooper), `FingerprintEngine::setDevice(device)`,
`DisplayFeatureCtl::getInstance()` (глобально `DAT_1188d8`),
`FodEngineCore::getInstance()` (глобально `DAT_1188e0`), `FodEngineCore::init()`.

Методы (все логируют в тег `mfp_service` через `__android_log_print` + `x_log`):

| Метод | Поведение |
|---|---|
| `setNotify(cb)` (0xaf84) | под мьютексом заменить клиентский колбэк; **возвращает uint64 = (uintptr)mDevice** (этот токен фреймворк передаёт обратно первым аргументом во всех колбэках `on*`) |
| `preEnroll()` (0xb034) | возвращает `device->pre_enroll()` как u64-токен в reply (Status + uint64) |
| `enroll(hat69, gid, timeout)` (0xb074) | статус=2; `device->enroll(dev, hat, gid, timeout)` → ErrorFilter |
| `postEnroll()` | `device->post_enroll()` → ErrorFilter |
| `getAuthenticatorId()` | `device->get_authenticator_id()` |
| `cancel()` (0xb188) | idle: статус=0; прямой `client->onError(deviceToken=(u64)mDevice, 5 /*CANCELED*/, 0)`. Не-idle: постит AMessage `'CANC'` (0x43414e43) в FingerprintEngine → асинхронный `device->cancel()` |
| `enumerate()` (0xb464) | статус=5; `device->enumerate()` → ErrorFilter |
| `remove(gid, fid)` | статус=6; `device->remove(dev, gid, fid)` → ErrorFilter |
| `setActiveGroup(gid, storePath)` (0xb64c) | проверки: `0 < size < 0x1000`; `c_str()!=NULL`; `access(path, W_OK=2)==0`; `mDevice!=NULL`. Любой провал → статус `-22` (EINVAL) в return и ERROR-лог (`Bad path length: %zd` / `No valid storePath` / `No valid device`). Успех: `device->set_active_group()` → ErrorFilter |
| `authenticate(opId, gid)` (0xb81c) | статус=8; `engine.setAntiMistouchCount(0)`; постит `'AUTH'` (0x41555448) с int64 `operationId`, int32 `gid` в FingerprintEngine. **Не вызывает HAL напрямую** |
| `ErrorFilter(rc)` (0xade4) | 0→0; `-2`→-2, `-4`→-4, `-5`→-5, `-11`→-11, `-12`→-12, `-13`→-13, `-14`→-14, `-16`→-16, `-22`→-22, `-28`→-28, `-110`→-110 (проброс errno); прочее → лог `An unknown error returned…` и `1` |
| `ErrorCANCELED` особ. | см. cancel() выше |
| `debug(handle, options)` (0xbcac) | если handle null или `fd<1` → ERROR `Invalid parameters passed to debug()`. Иначе: при `options[0]`-признаке ==0 дампит 4 файла в fd (см. ниже); всегда INFO-лог `bugreport fd = %d` |
| `CopyDataToBugreport(fd, path)` (0xb988) | пишет `start to dump fp log file:%s to bugreport\n\n`; open(path, O_RDWR); stat; копия блоками по 1024; `stop dumping fp log file:%s to bugreport\n\n\n`; лог размера. Ошибки: `data_fd = %d is null…`, `stat failed`, `read failed` |

Файлы дампа: `/data/vendor/fpdump/fp_local_data.txt`, `fp_init_log.txt`,
`fp_log.txt`, `fp_log2.txt`.

Деструктор (0xabc0): если device не null — `device->close@+0x70(device)`;
0 → обнулить, иначе ERROR `Can't close fingerprint module, error: %d`. Плюс лог
`~BiometricsFingerprint()`.

## 10. `FingerprintEngine` (0xcc28, синглтон DAT_118900)

Поля: `+0x60 u32 validTimesPerScreenlock` (инит из пары `(3, 1028)` по DAT_107b70,
перезаписывается пропом `persist.vendor.sys.fp.valid_times_per_screenlock`,
дефолт `"3"`, берётся только первый символ: `byte - '0'`),
`+0x64 i32 vendorMistouchCode=1028`, `+0x68 sp<ALooper>`,
`+0x70 fingerprint_device*`, `+0x78 bool isFod`,
`+0x7c u32 sideUnlockType` (`persist.vendor.sys.fp.side_unlock_type != '0'`),
`+0x80 bool antiMistouchEnable`, `+0x84 i32 antiMistouchCount`.

Ctor-пропы:
- `isFod = (property_get("ro.hardware.fp.fod","false") == "true")`
- `sideUnlockType = (persist...side_unlock_type (дефолт "0")[0] != '0')`
- если `persist.vendor.sys.fp.fp_anti_mistouch == "true"`:
  `antiMistouchEnable = isFod ? true : (sideUnlockType == 0)`; иначе false.

`start()` (0xd32c): лениво создаёт ALooper, имя/регистрация хендлера — this, `start(false, 0)`.

`setDevice(dev)` (0xd468): хранит device; **кеширует глобалку `extCmdFn = *(dev+0xd0)`** (DAT_1188f8).

`onMessageReceived` (§3, 0xd1dc):
- `'ENRL'` (0x454e524f): только лог `async Enroll` (больше ничего; отправителя в бинаре нет — мёртвая ветка).
- `'CANC'`: лог `async Cancel`; `device->cancel@+0xa8()`.
- `'AUTH'`: читает `operationId`(i64), `gid`(i32) (лог `async Auth,operationId:%ld,gid:%u`);
  `device->authenticate@+0xc8(dev, operationId, gid)`.

Cloud-хендлеры (вызываются из `XiaomiFingerprint::extCmd`, §12):
- `handlerCloudUpdateAntiMistouch(cmd=14, param)` (0xceec):
  - если `(param|0x10)==0x10` (param ∈ {0,16}): `enable=(param==16)`;
    `property_set("persist.vendor.sys.fp.fp_anti_mistouch", enable?"true":"false")`;
    пересчёт `antiMistouchEnable` по той же формуле, что в ctor (`isFod?true:(sideType==0)`, но только при enable);
    вызов кешированного `extCmdFn(device, 14, enable)`.
  - ещё если `param&1`: `validTimes=(param>>4)&0xf`; поле; `snprintf(buf,"%d",validTimes)`;
    `property_set("persist.vendor.sys.fp.valid_times_per_screenlock", buf)`.
- `handlerCloudUpdateOcpControl(cmd=11, param)` (0xd0fc): при `(param|0x10)==0x10`:
  `on=(param==16)`; лог `ocp control function is %d`; проп
  `persist.vendor.sys.fp.fp_ocp_control` = `"true"/"false"`; `extCmdFn(device, 11, on)`.
- `handlerCloudUpdateLowBrightnessAuth` (0xd0c8): пустой стаб (только INFO-лог).

Геттеры/сеттеры anti-mistouch: +0x84 count, +0x80 enable (байты по смещениям).

## 11. `XiaomiFingerprint` + `extCmd` (0xdf90/0xe374)

Ctor: `+0x08 device=null`, `+0x10 sp<FodEngineCore>` (getInstance + **init()**),
`+0x18 bool isFactoryBuild` (`ro.boot.factorybuild` первая буква == `'1'` → лог `FactoryBuild!`),
`+0x20 sp<FingerprintEngine>` (null → ERROR `mExtFingerprintEngine is nullptr`).
`setDevice(dev)`: хранит; пробрасывает в FodEngineCore (если тот не null).

`extCmd(u32 cmd, u32 param) -> i32` (HIDL `IXiaomiFingerprint.extCmd`):

| cmd | Поведение | Возврат |
|---:|---|---|
| 1..7 | если FodEngineCore включён: `fingerprintConditionUpdate(cmd, param)`; иначе лог `mFodEngineCore is nullptr or it's disabled` | 0 |
| 10 | если НЕ(factoryBuild) и FodEngine включён: лог `Ignore FOD_UI_READY_CMD as FodEngine Enabled`; иначе форвард в device | 0 / forward |
| 11 | `FingerprintEngine::handlerCloudUpdateOcpControl(11, param)` | 0 |
| 12 | форвард | device->ext_cmd |
| 14 | `handlerCloudUpdateAntiMistouch(14, param)` | 0 |
| 15 | `handlerCloudUpdateLowBrightnessAuth(15)` (стаб) | 0 |
| прочее | лог `unknown cmd` | 0 |

Форвард: если device null → лог `mDevice is nullptrL,ignore…`, 0;
если `device->ext_cmd@+0xd0` null → лог `this vendor do not support extCmd…`, 0;
иначе лог INFO `extCmd: cmd=%d, param=%d` и `return device->ext_cmd(dev, cmd, param)`.

`addXiaomiFingerService(dev)` (0xdcd4): getInstance → setDevice → registerAsService;
ошибка любого шага → -1 с ERROR-логом.

## 12. `FodEngineCore` (0x10174 init, 0x105f0 conditionUpdate, …)

### 12.1 Поля

| Смещение | Тип | Имя (восстановлено) | Инит |
|---|---|---|---|
| +0x60 | sp<ALooper> | looper | null |
| +0x68 | bool | enabled | false (ctor-пара `0x100` в u16: байт +0x69=1 — см. ниже) |
| +0x69 | bool | lhbmOffAfterResult | из пропа (дефолт true) |
| +0x6c | pthread_mutex | mutex | |
| +0x94 | u32 | nextPowerMode | 2 |
| +0x98 | u32 | appliedPowerMode | 2 |
| +0x9c | bool | colorfade | false |
| +0x9d | bool | gxzwAnim | false |
| +0x9e | bool | lhbmRequested | false |
| +0x9f | bool | lhbmActive | false |
| +0xa0 | u32 | fpState | 0 |
| +0xa4 | u32 | lockoutMode | 0 |
| +0xa8 | u32 | lightSensorEnable | 0 |
| +0xac | u32 | lowBrightnessAuthEnable (case 7) | 0 |
| +0xb4 | i32 | luxThreshold | 3 |
| +0xb8 | i32 | brightnessThreshold | 411 |
| +0xbc | i32 | nextTouchEnable | 0 |
| +0xc0 | i32 | appliedTouchEnable | 0 |
| +0xc4 | bool | inited | false |
| +0xc8 | TouchFeatureCtl* | | |
| +0xd0 | DisplayFeatureCtl* | | |
| +0xd8 | FodSensorMonitor* | | |
| +0xe0 | fingerprint_device* | | |

Ctor-пара по DAT_107b60 = `(3, 411)` в +0xb4/+0xb8; пара `(2,2)` в +0x94/+0x98.

### 12.2 `init()`

- Уже init (+0xc4) → лог `FodEngineCore already init!`, выход.
- Проп `ro.hardware.fp.fod.touch.ctl.version` должен быть ровно `"2.0"`
  (сравнение первых 4 байт `0x00302e32`); иначе лог `FodEngineCore disable!`, выход (enabled=false).
- `enabled=true`; `lhbmOffAfterResult = property_get_bool("persist.vendor.sys.fp.fod.lhbmoffafterresult", true)`.
- ALooper (+0x60): создать, setName, registerHandler(this), start(false,0).
- `TouchFeatureCtl::getInstance()` → +200; `TouchFeatureCtl::init(wp(this))`.
- `DisplayFeatureCtl::getInstance()` → +0xd0; `DisplayFeatureCtl::init(wp(this))`.
- `new FodSensorMonitor()` → +0xd8; `switchState(false)`.
- `luxThreshold = atoi(property_get("ro.hardware.fp.fod.lowlight.lux.threshold", "3"))`.
- `brightnessThreshold = atoi(property_get("ro.hardware.fp.fod.lowlight.brightness.threshold", "411"))`.
- `inited=true`.

### 12.3 `fingerprintConditionUpdate(stateIndex, value)` (под мьютексом)

Лог `FodEngineCore  fingerprintConditionUpdate stateIndex:%d value:%d` (два пробела).

- `1`: `gxzwAnim = value!=0`; → checkFodTouchStatus
- `2`: `colorfade = value!=0`; → checkFodTouchStatus
- `3`: `nextPowerMode=value`; `checkFodTouchStatusPrePowerMode()`; `appliedPowerMode=value`; **без** checkFodTouchStatus
- `4`: если `lhbmActive`: если `(value|2)==3` (value∈{1,3}): если `lhbmOffAfterResult==0` →
  **пропустить всё, включая сброс lhbmActive** (quirk), только `fpState=value`;
  иначе `setLocalHBM(0)`; иначе `setLocalHBM(1)`; `lhbmActive=false`. `fpState=value`; → checkFodTouchStatus
- `5`: `lockoutMode=value`; → checkFodTouchStatus
- `6`: `lightSensorEnable=value`; `FodSensorMonitor::switchState(value!=0)`; без checkFodTouchStatus
- `7`: `lowBrightnessAuthEnable=value`; без checkFodTouchStatus
- прочее: ERROR `unknown state:%d value:%d`; без check

### 12.4 `checkFodTouchStatus()` (0x10818)

```
if !gxzwAnim: next=0
else if appliedPowerMode==2:
    if !colorfade:
        next = (lockoutMode==0 && (fpState>5 || !(mask(0x2a) has bit fpState))) ? 0 : 1
        // маска 0x2a = биты {1,3,5}
    else: next = appliedTouchEnable          // удержать
else: next=1
лог "checkFodTouchStatus FP:%d gxzwAnim:%d colorfade:%d lockoutmode:%d powermode:%d TouchEnable:%d"
if next != appliedTouchEnable:
    appliedTouchEnable=next
    TouchFeatureCtl::setTouchMode(next)      // null Ctl → ERROR "mTouchFeatureCtl is NULL!"
```

### 12.5 `checkFodTouchStatusPrePowerMode()` (0x10750)

```
if nextPowerMode==0 && (fpState==3 || gxzwAnim) && appliedTouchEnable==0:
    nextTouchEnable=1; appliedTouchEnable=1   // запись u64 0x100000001 по +0xbc
    лог "checkFodTouchStatusPrePowerMode FP:%d gxzwAnim:%d colorfade:%d powermode:%d TouchEnable:%d" (powermode=0, TouchEnable=1 hardcoded)
    TouchFeatureCtl::setTouchMode(3)          // mode 3!
```

### 12.6 `HandleLocalHBMSet(param)` (0x10a44, под мьютексом)

- `param != 1`: `lhbmRequested=false`; если `lhbmActive`: `setLocalHBM(0)`, `lhbmActive=false`; возврат = результат setLocalHBM или 0.
- `param == 1`: `lhbmRequested=true`; ветвление по `fpState`:
  - `1` → `setLocalHBM(2)`
  - `3` → HBM-режим зависит от света/яркости:
    `bright=getCurrentBrightness()`, `lux=getCurrentLux()` (float);
    если `lightSensorEnable==0 || lowBrightnessAuthEnable==0` → `setLocalHBM(2)`;
    иначе лог `shouldLowBrightnessUnlock: currentBrightness:%lu, currentLux:%9.4f`, и:
    - при `appliedPowerMode==2`: если `luxThreshold<lux || brightnessThreshold<bright` → `setLocalHBM(2)`, иначе `setLocalHBM(3)`;
    - иначе: если `luxThreshold<lux` → `setLocalHBM(2)`, иначе `setLocalHBM(3)`.
  - `5` → `setLocalHBM(4)`
  - иначе → лог `skip enable lhbm as fingerprint is idle`, возврат 0 (lhbmRequested уже true!)
  - успешные ветки: `lhbmActive=true`.

### 12.7 `fodEventDispatcher(event, param)` (0x10bac)

Сначала (если TouchFeatureCtl не null) `(x,y)=getFodTouchCenterX_Y()` (дефолт 0,0).

- `event==1` (от TouchMonitorThread: down=1/up=0):
  `extCmd(dev,2,x)`; `extCmd(dev,3,y)` (каждый с null-проверками device/ext_cmd и логами);
  постит в собственный луппер AMessage `'fdup'` (0x66647570) с `cmd`,`param`;
  `HandleLocalHBMSet(param)`.
- `event==10` (от DisplayMonitorThread):
  `extCmd(dev,2,x)`; `extCmd(dev,3,y)`; `extCmd(dev,10,param)`.
- прочие события — ничего.

`onMessageReceived` (0x10e48): при `'fdup'` читает `cmd`/`param` с
`__android_log_assert` CHECK (FodEngineCore.cpp:333/334) и **форвардит их** в
`extCmd(dev, cmd, param)` (подтверждено дизасмом: `ldp w2,w1,[sp]; blr [dev+0xd0]`
по +0xe0/+0xd0; т.е. на finger down/up уходит `extCmd(1, 1|0)` — именно она
запускает захват в GF_HAL: `customizedNotifyAcquiredInfo(1002/1003)` +
`EventCenter::postEvent(2/4)`). Ранняя формулировка «extCmd(0,0)» была ошибочной
(проверено на устройстве: без extCmd(1,…) GF_HAL не захватывает изображение).

### 12.8 `setFodAuthState(state)` (0x1057c)

Если TouchFeatureCtl null → ERROR `mTouchFeatureCtl is NULL!`, возврат -1;
иначе лог `setFodAuthState:%d` и `TouchFeatureCtl::setAuthState(state)`, возврат 0.

## 13. Дисплей: `DisplayFeatureCtl` + `DisplayMonitorThread`

`DisplayFeatureCtl` (синглтон 0x48 байт): `+0x10 wp<FodEngineCore>`, `+0x20 sp<DisplayMonitorThread>`,
`+0x28 fd` (init: начальное значение из ctor не выставляется кроме 0 — в `init` открывается).

`init(wp)`: лог `DisplayFeatureCtl init`; сохранить wp; создать и `run("FodEngineCore_DMThread",0,0)`
поток (ошибка → ERROR `Run DisplayMonitorThread failed!`);
`fd = open("/dev/mi_display/disp_feature", O_RDWR|O_CLOEXEC = 0x80002)`; ошибка → ERROR `could not open %s\n`.

`setLocalHBM(mode)` (0xf7e0): если `mode<5` (u32) и `fd>=0`:
лог `%s set local hbm:%d`; `ioctl(fd, 0x400c440e, &{u64 1, u32 mode})` (12 байт);
ошибка ioctl → ERROR `%s ioctl failed`, возврат rc ioctl; иначе -1 и ERROR `%s, invalid parameter\n`.
`getCurrentBrightness()` = кэш потока по смещению +0xa0 (u64).

`DisplayMonitorThread::readyToRun` (0xf8e8):
свой `fd = open("/dev/mi_display/disp_feature", 0x80002)` (@+0x84); опросное поле
pollfd.events @+0x88 := `0x49`.
Регистрация событий ioctl `0x400c4407` (MI_DISP_IOCTL_REGISTER_EVENT), структура 12 байт
`{u32 0, u32 displayId, u32 eventId}`; успешная последовательность строго:
`(0,2)` — имя лога для evt2 = `"Fod"`; `(0,5)` — `"Brightness_clone"`; `(1,2)`; `(1,5)`.
Любой провал → ERROR `%s, ioctl MI_DISP_IOCTL_REGISTER_EVENT fail\n` (тег-функция `readyToRun`), возврат -1.

`threadLoop` (0xfad8), всегда возвращает 1 (Thread крутит заново):
- `poll(&pollfd@+0x84, 1, -1)`; <1 → ERROR `poll failed. error = %s` (strerror).
- если `revents & 0x49`: `read(fd, buf, 1024)`;
  `<0` → ERROR `read Display event failed\n`; `<12` → ERROR `Invalid event size %zd, expect %zd\n`.
- разбор подряд событий `{u32 size@0, u32 type@4, u32 ?@8, u32 value@12}`, шаг = size:
  - `type==5` (Brightness_clone): если `(size & ~1)==12` → ERROR `Invalid Backlight value\n`,
    иначе `brightnessCache = (i32)value`.
  - `type==2` (Display): лог `MI_DISP_EVENT_Display:%d`;
    биты `value`:
    - `(v&3)==3`: atrace `capture start` (если тег), лог `fod capture start`;
      `bit2==0` → `fod high brightness capture start`, dispatch(core,10,**1**);
      иначе `fod low brightness capture start`, dispatch(core,10,**6**);
      `capturing=true`; atrace end.
    - иначе если `bit3==0` и `capturing`: atrace `capture stop`, лог `fod capture stop`,
      dispatch(core,10,0); `capturing=false`; atrace end.
    - иначе если `bit3==1`: те же high/low ветки dispatch(10,1/6), `capturing=true` (без atrace begin).
  - ядро — промоутом wp из DisplayFeatureCtl (attemptIncStrong).
  - atrace: `if ((atrace_get_enabled_tags()>>1)&1) atrace_begin_body/end_body("capture start/stop")`.

## 14. Тач: `TouchFeatureCtl/Handler` + `TouchMonitorThread`

`TouchFeatureCtl` (0x30 байт): `+0x10 wp<FodEngineCore>`, `+0x20 sp<TouchFeatureHandler>`,
`+0x28 sp<TouchMonitorThread>`.
`init(wp)`: сохранить wp; создать Handler (ctor ниже), сохранить +0x20; создать
TouchMonitorThread (0x180 байт), сохранить +0x28, его `+0x168 = sp(this)`,
`run("FodEngineCore_TMThread",0,0)` (ошибка → `Run TouchMonitorThread failed!`).

`TouchFeatureHandler`: death-recipient; поля по ctor в init:
`+0x08 i32 touchModeCmd=10`, `+0x0c i32 authStateCmd=41` (пара DAT_107b78 = (10,41)),
`+0x10 pthread_mutex`, `+0x38 sp<ITouchFeature> mSvc`.

- `getTouchFeature()`: под мьютексом; если кэш пуст:
  `ITouchFeature::tryGetService("default", false)` (матрица vendor.xiaomi.hw.touchfeature@1.0);
  null → ERROR `Query ITouchFeature service returned null!`;
  иначе `svc->linkToDeath(handler, cookie=1)` (vtable BpHw +0x30).
  Возвращает sp (hidden out-param стиль HIDL).
- `setTouchMode(v)` / `setAuthState(v)`: `svc=getTouchFeature()`; если не null —
  `svc->setModeValue@+0x68(0, cmd, v)` [метод inferred `setModeValue(int32,int32)->int32`
  из BpHwTouchFeature::_hidl_setModeValue(IInterface*, HidlInstrumentor*, int,int,int);
  первый int — null instrumentor в ручном вызове]; ошибка → ERROR `Failed to sendMessage to TouchFeature`
  / `failed to %s\n`. Если null: setTouchMode молчит, setAuthState — ERROR `%s mTouchFeature is nullptr`.
  Возврат всегда 1.
- `serviceDied(cookie, who)`: под мьютексом; если кэш не пуст:
  `svc->unlinkToDeath(handler)` (BpHw +0x50); кэш=null; INFO `clean TouchFeature handle!`
  (и WARN `receive the notification, TouchFeature service die!` всегда).

`TouchFeatureCtl::setTouchMode(v)`: handler null → тихий return; иначе делегирует.
`setAuthState(v)`: handler null → ERROR `%s mTouchFeatureHandler is nullptr`.
`getFodTouchCenterX_Y(&x,&y)`: если поток не null — копирует u32 по +0x84/+0x88 потока.

`TouchMonitorThread::readyToRun` (0x135e4):
- `+0x90 (pollfd[0].events) = 10`; `fd0=open("/sys/class/touch/touch_dev/fod_press_status", O_NONBLOCK=0x800)` @+0x8c;
  провал → ERROR `open %s failed`, возврат -1.
- `getTouchEventPath()` (0x13728): `opendir("/dev/input")`; лог `[getTouchEventPath] TP have 5 default vendor`;
  для каждой записи кроме `.`/`..`: путь `/dev/input/<name>` (буфер 200); `open(path, O_RDWR)`;
  `ioctl(fd, 0x804f4506 /*EVIOCGNAME(80)*/, namebuf[80])`; если вернулось >0 и имя **точно равно**
  одному из: `"fts"`, `"fts_ts"`, `"goodix_ts"`, `"focaltech_ts"`, `"synaptics_tcm_touch"`
  (сравнение xor-константами, включая терминальный NUL) →
  копирует путь в `this+0x9c[200]`, лог `[%s] touch_event_path = %s`, close, успех 0.
  Иначе close и следующая запись. Не найдено → -1.
- `+0x98 (pollfd[1].events) = 11`; `fd1=open(touchPath, 0x800)` @+0x94; ошибка/strerror → -1.
Fields: `+0x84 centerX u32, +0x88 centerY u32, +0x8c fd0, +0x94 fd1, +0x9c path[200]`.

`threadLoop` (0x13a54), возвращает 1:
- `poll(pollfds@+0x8c, 2, -1)`; <1 → ERROR `poll failed. error = %s`.
- fd0 revents &3: `pread(fd0,&c,1,0)>0`:
  - `c=='0'`: `centerX=centerY=0`; лог `[threadLoop] SYS_NODE_EVENT_FINGER_UP`;
    промоут ядра из TouchFeatureCtl.wp → `fodEventDispatcher(core,1,0)`.
  - `c=='1'`: лог `[threadLoop] SYS_NODE_EVENT_FINGER_DOWN`;
    `fodEventDispatcher(core,1,1)`; затем **прямой** `TouchFeatureHandler::setAuthState(0)`
    (при null handler — ERROR с тем же текстом `"%s mTouchFeatureHandler is nullptr"` + `"setAuthState"`, copy-paste quirk).
- пока fd1 revents &3 и `read(fd1, &input_event[24])>0`:
  `input_event{timeval; u16 type@16; u16 code@18; i32 value@20}`:
  `type==3 (EV_ABS) && code==0x35 (ABS_MT_POSITION_X=53) && value!=0` → `centerX=value/10`;
  `code==0x36 (54, Y)` аналогично. Деление целочисленное.

## 15. Сенсоры: `ISensorManager` клиент

### 15.1 `SensorCtrlIntf` (0x126a8, синглтон DAT_118a70, мьютекс DAT_118a44)

- ctor: всё поля нули; таблица колбэков: `fn[20] @+0x70`, `cookie[20] @+0x110`, `count i32 @+0x1b0`.
  Лог `FODSensorCtrl `.
- `registerCallBack(fn, cookie)`: если fn!=NULL и count<20 — добавить.
- `SensorRecordCallbackFunction(key, cookie=SensorCtrlIntf*, event)` (0x12c8c):
  допустимые ключи `{5, 0x1fa2689, 0x1fa268f}`; иначе INFO `no match event=%d`.
  Затем для каждого зарегистрированного (с перечитыванием count в цикле):
  `fn[i](key, event, cookie[i])` — сигнатура табличных колбэков `(int, Event const&, void*)`.

Отдельные счётчики/флаги по оффсетам (u32-массивы от базы):
`+0x10/+0x18` sp<SensorControl> disp0/disp1 (light), `+0x20+disp*8` sp fold;
init-флаги `+0x30` (light0), `+0x34` (light1), `+0x38+disp*4` (fold);
running `+0x40+disp*4` (light), `+0x48+disp*4` (fold);
per-user флаги `+0x50+user*4` (light), `+0x58+user*4` (fold);
refcount `+0x60+disp*4` (light), `+0x68+disp*4` (fold).

### 15.2 `sensorControlOP(dispId, op, type, user)` (0x127e4) → i32

Лог: `op=%d, type=%d, dispId %d, user %d` (op=param2, type=param3).

- `type==0` (light):
  - disp0: при необходимости `new SensorControl("FODSENSORMONITOR0", 5, SensorRecordCallbackFunction, this)` в +0x10, флаг +0x30=1.
  - disp1: `"FODSENSORMONITOR1"`, тип/хэндл `0x1fa2689`, в +0x18, флаг +0x34=1.
  - `op==0`: если `refcount[disp]>0 && userFlag[user]!=0`: refcount--, userFlag=0.
    если `running[disp] && refcount==0`: `SensorControl::stop()` → running=0, лог `light sensor stop output`.
  - `op==1`: если `userFlag[user]==0`: refcount++, userFlag=1.
    если !running: `start(500000, 0, false)`; при успехе running=1 + лог `light sensor start output`,
    иначе `light sensor start output failed` (running не ставится).
- `type==1` (fold):
  - лениво: `SensorControl("DISPLAYFEATURE")` (ctor без типа) в слот `+0x20+disp*8`, флаг init +0x38+disp*4=1;
    затем если объект не null: `set(0x1fa268f, SensorRecordCallbackFunction, this, true)`.
  - `op` 0/1 аналогично с массивами fold; start(500000,0,false) без проверки rc в этой ветке,
    лог `fold sensor start output`/`fold sensor stop output`.
- иначе: INFO `sensor type:%d is not supported!`. Возврат 0 (или rc start/stop).

### 15.3 `SensorControl`

Поля: `+0x18 String16 name`, `+0x20 i32 state` (−1 не готов, 0 готов — результат `set()`),
`+0x28 sp<ISensorManager>`, `+0x30 sp<IEventQueue>`, `+0x38 i32 handle`,
копия SensorInfo `+0x38..+0xa8` (handle, name string@+0x40, vendor@+0x50, version@+0x60,
type@+0x64→лог-полем `+0xa8=type`, …32-байта string@+0x90), `+0xac mutex`.

- ctor(name) (0x114e0): только поля, state=-1.
- ctor(name, type, cb, cookie) (0x1159c): `state=set(type,cb,cookie)`; если `type==0x1fa26a4 && state!=0`
  → повтор `set(0x1fa2690, cb, cookie)`.
- `set(type, cb, cookie, wakeup=false)` (0x11c00; 3-аргументная версия 0x116b0 — дубликат с wakeup=false):
  1. `ISensorManager::getService("default", false)` → +0x28; null → ERROR `ISensorManager manager is NULL.`, -1.
  2. `new SensorCallback{fn@+8, cookie@+0x10}`; `manager->createEventQueue(cb)` (BpHw ISensorManager vtable +0x88)
     → (Result, sp<IEventQueue>); Result!=0 → ERROR `%s: Failed to create sensor queue` («set»), -1.
  3. Сохранить очередь +0x30.
  4. `manager->getSensorList(cb2)` (vtable +0x68) → hidl_vec<SensorInfo> (элемент 0x70 байт:
     handle i32@0, name@8, vendor@24, version@40, **type@44 (0x2c)**, maxRange@48, resolution@52,
     power@56, minDelay@60, fifoReserved@64, maxDelay@68, fifoMaxEventCount@72, string@80(?), flags@…, **isWakeUp bool@108 (0x6c)**);
     Result!=0 → ERROR `%s: Failed to get sensor list`, -1.
  5. Поиск **с конца**: `type==param && (isWakeUp == !wakeup)`; не найден → ERROR `%s: NO sensor match`, -1.
  6. Копирование полей SensorInfo в объект; `state=0`; `+0xa8=type`. Условные INFO при глобальном debug=1.
- `SensorCallback::onEvent(event)` (0x11bb4): если fn не null:
  `fn( *(i32*)(event+0x0c), cookie, event )` — ключ читается по смещению **+12** от начала
  `sensors::V1_0::Event` (по ассемблеру: `ldr w8,[x1,#0xc]`; затем `x1=cookie@+0x10 this`, `x2=event`).
- `start(samplingUs,maxBatchUs,wakeup)` (0x12108): под мьютексом; state!=0 → ERROR `%s: sensor does not ready yet`, возврат state.
  Иначе `queue->enableSensor@+0x68(handle, sampling, batch)`; Result!=0 → -1 (+лог при debug), иначе 0.
- `stop()` (0x11354): аналогично `queue->disableSensor@+0x70(handle)`.

### 15.4 `FodSensorMonitor` (0x11050/0x111b4/0x11248)

- ctor: RefBase; `lux float@+0x10 = 100.0f` (0x42c80000); `enabled bool@+0x14=false`;
  получить/создать SensorCtrlIntf-синглтон (под глобальным мьютексом);
  `registerCallBack(FodSensorCallbackFunction, this)`.
- `FodSensorCallbackFunction(key, event, cookie)` (0x110f8):
  если `key==5 && cookie && monitor->enabled`: `monitor->lux = *(f32*)(event+0x10)` (data[0]).
- `switchState(on)`: при смене флага — синглтон → `sensorControlOP(0, on, 0, 1)`, обновить флаг.
- `getCurrentLux()` → float@+0x10 (возврат битов точно).

## 16. `x_log(level u8, tag, fmt, ...)` (0xf114) — файловый логгер

- Уровни: работает при `level<6`, иначе возврат −1. Сопоставление с Android-приоритетом:
  `xlevel = 7 - android_prio` (2→5 DEBUG, 3→4 INFO, 4→3, 5→2 WARN, 6→1 ERROR).
- Файл (статический буфер 256, FILE* статика):
  первый вызов: если `access("/data/vendor/fpdump/fp_init_log.txt",F_OK)==0` → путь
  `/data/vendor/fpdump/fp_log.txt`, иначе `/data/vendor/fpdump/fp_init_log.txt`.
  Открытие `fopen(path,"a+")` лениво при первом успешном.
- Ротация на каждом вызове: размер файла > `0x200000` (2 МиБ) →
  закрыть; новый путь: текущий == fp_log.txt → `fp_log2.txt`, иначе `fp_log.txt`;
  `remove(newpath)` если существует; переоткрыть `"a+"`.
- Формат строки: `time(%d-%d-%d-%d:%d:%d.%ld): level:(%d): [tag ]<fmt>\n`
  (год = tm_year+1900, мсек = tv_usec; tag печатается `%s ` если непустой), `fflush`.
  Возврат 0 при записи, −1 если файл не открыт/level≥6.
- **Без мьютекса** (гонки возможны — quirk; в Rust по умолчанию добавляем Mutex,
  поведение строки не меняется).
- Почти каждый вызов `__android_log_print(prio, tag, fmt, …)` в бинаре продублирован `x_log`.

## 17. MiSight / MiEvent (0x141e8/0x14358/0x14534)

Гейт: глобальный `mieventEnabled` (`ro.hardware.fp.mievent`). Отправка:
`MiEvent(code); putInt("vendorError", X); putInt("vendorCode", Y); MiSight::sendEvent(ev)`;
rc<0 → ERROR-тег `mfp_mievent`: `Couldn't sendEvent to MiSight! rc = %d`.

- `send_mievent_initial_message(err)` (при ошибке open HAL):
  `err==1→0x367a8c69`, `err==1001→0x367a9052`, `err==1002→0x367a8c6a`, иначе ничего.
  putInt: `vendorError = err>=1001 ? 6 : err`, `vendorCode = err>=1000 ? err-1000 : 0` (по csel в asm).
- `send_mievent_onerror_message(raw, hidlError, vendor)`:
  `raw==1→0x367a8c69`, `raw==1002→0x367a9052`, `raw==1094(0x446)→0x367a9051`, иначе ничего.
  putInt: `vendorError=hidlError`, `vendorCode=vendor`.
- `send_mievent_acquired_message(raw, hidlInfo, vendor)`:
  - `raw∈{1,2}` → `0x367a943e`
  - `raw∈{3,1030(0x406)}` → `0x367a943d`
  - `raw∈{1001,1003}` → `0x367a9052`
  - `raw==1004` → `0x367a9439`; `raw==1031` → `0x367a943b`
  - `raw∈{1032,1042,1044}` → `0x367a943c`; `raw∈{1033,1040,1045}` → `0x367a943a`
  - `raw==1035` → `0x367a9053`; `raw∈{1051,1052}` → `0x367a943e`
  - молчание (нет события) для остальных: `{1002, 1005–1029, 1034, 1036–1039, 1041, 1043, 1046–1050}`
    и любых прочих кодов вне списка.
  putInt: `vendorError=hidlInfo`, `vendorCode=vendor`.

## 18. Dummy-сервисы

### 18.1 `IMiFxTunnel` dummy (`dummyFingerprint`, 0xee18)

- Объект 0x20: `+0x08 sp<callback>`, getInstance-стобаггл.
- `setNotify(cb)`: сохранить callback (без мьютекса).
- `invokeCommand(cmd, dataVec, cb)` (0xeefc): если cb пустая → `std::__throw_bad_function_call()`
  (abort/terminate). Иначе всегда вызывает `cb(0, пустой hidl_vec<int8>`)`, игнорируя вход.
- `run_fx_dummy()` (0xefa0): getInstance; `registerAsService()`; успех → INFO
  `instance of mi FX dummy be created`, 0; провал/null → ERROR `Can't create instance of mi FX dummy, nullptr`, 1.

### 18.2 `FingerprintSensorTest` / `FingerprintNavigation` (com.fingerprints.extension@3.0)

- `instantiate()` каждого: ленивый синглтон + `registerAsService`;
  SensorTest логирует `Success to register FingerprintSensorTest` / `Failed to register…` (ERROR);
  Navigation только при ошибке `Failed to register FingerprintNavigation`.
- Все методы обоих — ОДИН общий стаб по адресу 0xe730:
  `capture(cb,bool,bool)`, `cancelCapture()`, `getSensorInfo(cb)`, `getSensorTests(cb)`,
  `runSensorTest(cb,tests,input)`, `cancelSensorTest()`, `setNavigation(bool)`,
  `getNavigationConfig(cb)`, `setNavigationConfig(cfg)`, `isEnabled()`:
  обнуляет return_status (успех; для isEnabled также bool=false) и **никогда не вызывает callback**.
- `run_fx_two_dummy()` (0xea54): логи `add_dummy_sensortest_service` → instantiate →
  `add_dummy_navigation_service` → instantiate → `instance of mi FX dummy be created`.

## 19. Глобальное состояние (BSS)

| Адрес | Что |
|---:|---|
| 0x1188d0 | sFingerprintEngine |
| 0x1188d8 | sDisplayFeatureCtl |
| 0x1188e0 | sFodEngineCore |
| 0x1188e8 | sBiometricsFingerprint (this) |
| 0x1188f0 | mieventEnabled (bool) |
| 0x1188f4 | mistouchReported (bool) |
| 0x1188f8 | cached device->ext_cmd fn ptr |
| 0x118900 | FingerprintEngine singleton raw |
| 0x118908 | XiaomiFingerprint singleton raw |
| 0x118910 | FingerprintSensorTest singleton |
| 0x118918 | FingerprintNavigation singleton |
| 0x118920 | dummyFingerprint singleton |
| 0x118928.. | x_log: path buf[256] @0x118928, FILE* @0x118a28 |
| 0x118a30 | DisplayFeatureCtl singleton |
| 0x118a38 | FodEngineCore singleton |
| 0x118a40 | sensor debug flag (нигде в бинаре не устанавливается; 0) |
| 0x118a44 | SensorCtrlIntf mutex |
| 0x118a70 | SensorCtrlIntf singleton |
| 0x118a78 | TouchFeatureCtl singleton |

## 20. Каталог проперти

Чтение: `ro.product.name`, `ro.boot.hwlevel`, `ro.hardware.fp.mievent`(bool),
`persist.vendor.sys.fp.vendor`, `vendor.fps_hal.restartimes`,
`ro.hardware.fp.fod`, `persist.vendor.sys.fp.side_unlock_type`,
`persist.vendor.sys.fp.fp_anti_mistouch`, `persist.vendor.sys.fp.valid_times_per_screenlock`,
`ro.boot.factorybuild`, `ro.hardware.fp.fod.touch.ctl.version`,
`persist.vendor.sys.fp.fod.lhbmoffafterresult`(bool,def true),
`ro.hardware.fp.fod.lowlight.lux.threshold`,
`ro.hardware.fp.fod.lowlight.brightness.threshold`.
Запись: `persist.vendor.sys.fp.fod.location.X_Y="449,1825"`,
`persist.vendor.sys.fp.vendor`, `vendor.fps_hal.restartimes`,
`persist.vendor.sys.fp.fp_anti_mistouch`, `persist.vendor.sys.fp.valid_times_per_screenlock`,
`persist.vendor.sys.fp.fp_ocp_control`.

## 21. Файлы, sysfs, ioctl

Файлы: `/data/vendor/fpdump/fp_log.txt`, `fp_log2.txt`, `fp_init_log.txt`,
`fp_local_data.txt`; `/sys/class/touch/touch_dev/fod_press_status`;
`/dev/input/event*`; `/dev/mi_display/disp_feature`; `/dev/goodix_fp` и sysfs fpc
использует сам вендор-HAL, не демон.

Ioctl:
- `0x400c440e` на disp_feature: setLocalHBM `{u64=1, u32 mode}`.
- `0x400c4407` на disp_feature: регистрация событий `{u32 0, u32 disp, u32 evt}`.
- `0x804f4506` на input event dev: `EVIOCGNAME(80)`.

## 22. Известные quirks / баги оригинала (воспроизводятся в Rust)

1. REMOVED и ENUMERATED при IDLE всё равно вызывают колбэк; ENROLL/AUTHENTICATED при IDLE — нет.
2. AUTHENTICATED fid==0 после mistouch-report подавляет колбэк.
3. `fingerprintConditionUpdate` case 4: при `lhbmOffAfterResult==false` lhbmActive не сбрасывается.
4. Cases 3/6/7 не вызывают checkFodTouchStatus.
5. `cancel()` в IDLE дёргает клиентский onError напрямую с CANCELED.
6. `onMessageReceived('fdup')` игнорирует cmd/param, шлёт ext_cmd(0,0).
7. SensorControl и reader-цикл SensorRecordCallback перечитывают count при каждой итерации.
8. x_log без блокировок; SensorCallback ключ берётся со смещения +12 события.
9. `handlerCloudUpdateLowBrightnessAuth`, `'ENRL'`, dummy-методы — пустые стабы.
10. `invokeCommand` на пустом callback — throw_bad_function_call (падение).

## 23. Что НЕ входит в этот бинарь

- Семантика `device->ext_cmd(cmd,param)` для cmd 0/2/3/10 и значения x/y — внутри
  вендор-HAL (`libgf_hal.so` / `fingerprint.goodix_fod.so`), не здесь.
- Реальный анализ отпечатка, шаблоны, secure channel — вендор-HAL.
- Точные имена полей SensorInfo и vtable-раскладки Bp/BnHw HIDL-классов —
  восстанавливаются по интерфейсным .so при написании шима; здесь зафиксированы
  только наблюдаемые слоты вызовов и сигнатуры методов.
- SEPolicy — вне бинаря (метка из init.rc указана в §2).

## 24. Метод

REA (provider недоступен: Ghidra 12.2 vs требуемая 12.1.x) → прямой
Ghidra 12.2 headless (DecompileAll скрипт) + mini-symbols из `.gnu_debugdata`
(XZ из файла по секции) + `llvm-objdump` сверка критичных мест +
`nm/readelf/strings` интерфейсных библиотек и goodix_fod.so.
Декомпиляция: 511 функций (включая PLT-стабы), ~180 своих (0xa000–0x146ac).
