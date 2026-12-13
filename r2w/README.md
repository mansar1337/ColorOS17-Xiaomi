# r2w — raise-to-wake для ColorOS 17 DSU на Xiaomi vermeer

> ## ⚠️ REFERENCE WORK TAKEN FROM
>
> # https://github.com/nischay12089/oplus-sensor-bridge
>
> **The reference work for this branch was taken from the
> [nischay12089/oplus-sensor-bridge](https://github.com/nischay12089/oplus-sensor-bridge) repository**
> (by Nischay_12089): the sensor-bridge architecture — a Multi-HAL
> sub-HAL exposing OnePlus `pick_up_motion` (type 22, `0.0` = lifted,
> `1.0` = put down) fed by a daemon translating
> `xiaomi.sensor.pickup` events — originates there.
> **The HAL in this branch is our own implementation** of that
> design, written for this repository (`hal/`, `daemon/`,
> `common/` below; only the AOSP generated HIDL headers are taken
> from the base project's tree as a build dependency). All credit
> for the original bridge idea and logic:
> **https://github.com/nischay12089/oplus-sensor-bridge**.

## Зачем

ColorOS `ScreenOffGestureService` ждёт от tilt-сенсора
`0.0` = поднят, `1.0` = положен. Стоковый вендор Xiaomi отдаёт
тип 22 как QTI `ccd_tilt`, который шлёт только `1.0` при подъёме —
служба трактует подъём как «положили» и экран не просыпается.
Мост публикует type 22 с правильной (OnePlus) семантикой первым
в `hals.conf`, поэтому `getDefaultSensor(22, true)` возвращает
его, а не `ccd_tilt`; служба жестов ColorOS при этом не патчится.

## Что в этой ветке

- `hal/r2w_subhal.cpp` + `daemon-rs/` (Rust) +
  `common/r2w_proto.h` — наш HAL: sub-HAL `sensors.r2wbridge.so`
  (Multi-HAL 2.1, `pick_up_motion` тип 22 + `amd_oplus` 33171026,
  C++) и фидер-демон `r2w-bridged` на Rust (NDK sensor API,
  pickup/motion/stationary → перевод в OnePlus-конвенцию,
  abstract socket);
- `module/` — готовый KernelSU-макет модуля (как ставился на
  устройство): демон + sub-HAL + `post-fs-data.sh` с явными
  bind/overlay (magic-mount в DSU-сборке KSU оверлеи не применяет);
- `files/vendor/` — те же файлы для встраивания в дерево
  (`redmik70-os4`): бинарь, .so, init-rc, `hals.conf`;
- `config-snippets/` — строки для `vendor_file_contexts`/`vendor_fs_config`;
- `build-linux.sh` — пересборка наших бинарей под vermeer
  (NDK r26b из дерева, вендорные либы из `redmik70-os4`, хедеры
  HIDL — из чекаута базового
  [oplus-sensor-bridge](https://github.com/nischay12089/oplus-sensor-bridge)),
  результат — `out/` рядом со скриптом.

## Интеграция в дерево

1. Скопировать `files/vendor/*` в соответствующие пути дерева.
2. `sensors.r2wbridge.so` должен быть **первой** строкой
   `vendor/etc/sensors/hals.conf` (уже сделано в `files/.../hals.conf`).
3. Добавить строки из `config-snippets/` в `config/vendor_*`.
4. Для enforcing-сборок понадобятся sepolicy-правила сокета
   sub-HAL↔демон (`module/sepolicy.rule` в модуле; на permissive
   DSU не требуется).

Проверено на устройстве (Redmi K70 / vermeer, ColorOS 17 DSU):
подъём телефона с выключенным экраном будит экран
(`mScreenOnByLiftHand = true` в GestureLog).
