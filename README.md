# mfp-daemon-rs-vndk33

Реверс-инжиниринг и переписывание на Rust демона
`vendor/bin/hw/mfp-daemon` (Xiaomi, Redmi K70 / HyperOS, VNDK 33) —
HIDL-сервиса отпечатка пальца (FOD) с Goodix HAL.
Бинарник на устройстве по-прежнему называется `mfp-daemon`
(тот же путь, юзер, SEPolicy-метка и init-rc, что у оригинала).

- **[ANALYSIS.md](ANALYSIS.md)** — полный разбор оригинала: загрузка HAL,
  раскладка `fingerprint_device`/`fingerprint_msg`, все HIDL-интерфейсы,
  FodEngine, мониторы дисплея/тача/сенсоров, quirks оригинала и
  доказательства (адреса функций, оффсеты, таблицы маппингов).
- **[src/](src/)** — вся логика на Rust: `main`, `openHal` + vendor-scan,
  `BiometricsFingerprint` + `notify`, `FingerprintEngine` (anti-mistouch,
  cloud-команды), `FodEngineCore`, `DisplayFeatureCtl`/монитор,
  `TouchFeatureCtl`/монитор, сенсорный стек, `XiaomiFingerprint::extCmd`,
  MiSight-события, файловый логгер `x_log`, dummy-сервисы.
- **[shim/hidl_shim.cpp](shim/hidl_shim.cpp)** — тонкий C++-шим (~1300 строк):
  сырой binder-транспорт (`/dev/hwbinder`), регистрация в
  hwservicemanager, диспетчеризация транзакций 5 HIDL-интерфейсов в Rust,
  outbound-клиенты (TouchFeature, SensorService, MiSight, framework-callback).
  Никаких сгенерированных BnHw/BpHw классов — только Parcel-аксессоры
  из libbinder/libhidlbase и ядерный binder-протокол.

## Сборка

Хост-тесты (x86_64 Linux):

```sh
cargo test            # 19 unit-тестов логики
```

Кросс-сборка под Android (нужен полный NDK; по умолчанию ожидается
распакованный NDK r26b в соседнем каталоге `../ndk-dl/android-ndk-r26b`
относительно корня репозитория — пути настроены в
`.cargo/config.toml`, при другом расположении NDK правьте их там):

```sh
cargo build --target aarch64-linux-android --release
# -> target/aarch64-linux-android/release/mfp-daemon
#    PIE, ARM aarch64, Android API 33, stripped, ~530 КБ
```

`build.rs` компилирует шим хостовым `aarch64-linux-gnu-g++`
(переопределяется через `CXX`) и линкует против VNDK-библиотек
прошивки (`system/system/lib64`, `vendor/lib64`, `odm/lib64`).

## Деплой

Раздел vendor на устройстве — EROFS (неперемонтируемый), поэтому
бинарь ставится KernelSU-модулем ([ksu-module/](ksu-module/)):
`post-fs-data.sh` делает bind-mount нашего бинаря поверх
`/vendor/bin/hw/mfp-daemon` (+ `remount,suid`, иначе init отклоняет
переход домена на nosuid-источнике). Дальше сервис стартует обычным
init-путём от оригинала: тот же юзер/группа, та же SEPolicy-метка
(`u:r:vendor_mfp-daemon:s0`), тот же rc — политика доступа не тронута.

Установка модуля на устройство (бинарь в `ksu-module/` — артефакт
сборки, в git не хранится):

```sh
cp target/aarch64-linux-android/release/mfp-daemon ksu-module/mfp-daemon
adb shell mkdir -p /data/adb/modules/mfp_daemon_rs_vndk33
adb push ksu-module/module.prop ksu-module/post-fs-data.sh ksu-module/mfp-daemon /data/adb/modules/mfp_daemon_rs_vndk33/
adb shell chmod 755 /data/adb/modules/mfp_daemon_rs_vndk33/mfp-daemon /data/adb/modules/mfp_daemon_rs_vndk33/post-fs-data.sh
adb reboot
```

Оригинал сохранён: `/data/local/tmp/mfp-daemon.orig` на устройстве
(sha256 `0624f8916bc03a1426e732c677ea8c283f128a44ef86aa40afddb6c9c5895747`)
и в дампе прошивки (`vendor/bin/hw/mfp-daemon`). Откат: удалить модуль
и перезагрузиться (`rm -rf /data/adb/modules/mfp_daemon_rs_vndk33`).

## Проверено на устройстве (Redmi K70, vermeer, Enforcing)

- `cargo test` — 19/19.
- Кросс-сборка PIE под `aarch64-linux-android`, API 33, ~535 КБ.
- Запуск как штатный сервис `mfp-daemon` (system, домен
  `vendor_mfp-daemon`): регистрация всех 5 HIDL-интерфейсов в
  hwservicemanager (`lshal` показывает `DM,FC Y ... pid=<наш>` —
  как у оригинала), framework подключается
  (`FingerprintUpdateActiveUserClient ... success: true` в logcat,
  вызовы setNotify/setActiveGroup/getAuthenticatorId/enumerate/extCmd).
- Goodix HAL (`fingerprint.goodix_fod.so`) открывается и работает:
  extCmd от фреймворка, enumerate (enrolledList), authenticate/cancel
  через сырой клиент проходят без крашей демона.
- Перезагрузка с модулем: bind-mount + suid-remount, сервис стартует
  сам, Enforcing, framework подключается после загрузки.

Полный цикл с физическим пальцем проверен на устройстве (2026-12-11):
- enroll нового отпечатка завершается (`onEnrollResult(..., rem=0)`),
  authenticate обоими пальцами разблокирует экран с анимацией
  (HBM + gxzwAnim + `onAuthenticated`), scheduler после операций idle,
  system_server стабилен (нет FATAL в FingerprintHandler).

Ключевые фиксы, найденные только на живом устройстве:
- Callback handle из setNotify нужно `BC_ACQUIRE` в нашем binder-proc
  (write-only ioctl, 8 байт `{BC_ACQUIRE, handle}`; предыдущий handle
  — `BC_RELEASE`): без этого драйвер переиспользует номер хэндла после
  уничтожения framework session adapter, и колбэки (onEnumerate…)
  уходят в мёртвый узел — InternalCleanup висит, очередь операций
  встаёт (enroll зависал на «checking for security issues»).
- Reply на void-методы `authenticate`/`cancel` должен содержать
  trailing int32 debugErrno после Status (как BnHw): Java Proxy
  читает его безусловно, пустой reply → `HwBinder Error: (-61)` →
  FATAL EXCEPTION IN SYSTEM PROCESS в FingerprintHandler.
- HIDL `enroll` HAT — `hidl_array<uint8_t,69>`, читается через
  `readBuffer(69)`, а не как hidl_vec (иначе HAT нулевой и DSP
  отклоняет enroll с «hardware unavailable»).
- `FodEngineCore::onMessageReceived('fdup')` форвардит `(cmd, param)`
  из сообщения в `device->ext_cmd(cmd, param)`: на finger down/up
  уходит `extCmd(1, 1|0)`, что запускает захват в GF_HAL
  (`customizedNotifyAcquiredInfo(1002/1003)` + `EventCenter::postEvent`).
  Без этого HBM включается, но сканирования нет.

## Структура репозитория

- `src/` — Rust-логика демона (все модули: `biometrics`, `engine`,
  `fod`, `touch`, `display`, `sensors`, `hal`, `hidl`, `xiaomi`,
  `mievent`, `xlog`, `dummy`, `sys`, `main`).
- `shim/hidl_shim.cpp` — тонкий C++ HIDL/binder-шим (см. выше).
- `build.rs` — сборка шима хостовым кросс-компилятором, линковка
  против VNDK-библиотек прошивки.
- `ANALYSIS.md` — полный разбор оригинала (HAL, раскладки структур,
  HIDL-интерфейсы, FodEngine, quirks) с доказательствами.
- `ksu-module/` — KernelSU-модуль для установки на устройство
  (`module.prop`, `post-fs-data.sh`; бинарь `mfp-daemon` — артефакт
  сборки, добавляется копированием из `target/`).
- `init/init.mfp-daemon.rc` — init-rc сервиса (тот же, что у оригинала).
- `tools/rawget.c` — сырой binder-диагностический клиент
  (get/list/enumerate/preauth/auth против живого демона).
- `.cargo/config.toml` — кросс-линкер и sysroot NDK (API 33).

## Лицензия

ISC, см. [LICENSE](LICENSE).
