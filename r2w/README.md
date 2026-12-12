# r2w — raise-to-wake для ColorOS 17 DSU на Xiaomi vermeer

> ## ⚠️ БАЗА ЭТОЙ РАБОТЫ / BASE OF THIS WORK
>
> # https://github.com/nischay12089/oplus-sensor-bridge
>
> **Вся основа этого фикса — репозиторий
> [nischay12089/oplus-sensor-bridge](https://github.com/nischay12089/oplus-sensor-bridge)**
> (автор — Nischay_12089), собран под vermeer без изменения его логики:
> sub-HAL `sensors.oplusbridge.so`, демон `oplus-sensor-bridged` и
> перевод событий `xiaomi.sensor.pickup` → OnePlus `pick_up_motion`
> (тип 22, `0.0` = поднят) взяты оттуда как есть. Здесь — только
> сборка под vermeer (либы вытянуты из стокового вендора) и
> упаковка для установки/интеграции в это дерево. Оригинал —
> **https://github.com/nischay12089/oplus-sensor-bridge** — все
> вопросы по логике моста туда.

## Зачем

ColorOS `ScreenOffGestureService` ждёт от tilt-сенсора
`0.0` = поднят, `1.0` = положен. Стоковый вендор Xiaomi отдаёт
тип 22 как QTI `ccd_tilt`, который шлёт только `1.0` при подъёме —
служба трактует подъём как «положили» и экран не просыпается.
Мост публикует type 22 с правильной (OnePlus) семантикой первым
в `hals.conf`, поэтому `getDefaultSensor(22, true)` возвращает
его, а не `ccd_tilt`; служба жестов ColorOS при этом не патчится.

## Что в этой ветке

- `module/` — готовый KernelSU-макет модуля (как ставился на
  устройство): демон + sub-HAL + `post-fs-data.sh` с явными
  bind/overlay (magic-mount в DSU-сборке KSU оверлеи не применяет);
- `files/vendor/` — те же файлы для встраивания в дерево
  (`redmik70-os4`): бинарь, .so, init-rc, `hals.conf`;
- `config-snippets/` — строки для `vendor_file_contexts`/`vendor_fs_config`;
- `build-linux.sh` — пересборка бинарей из исходников
  [oplus-sensor-bridge](https://github.com/nischay12089/oplus-sensor-bridge)
  под vermeer (NDK r26b из дерева, вендорные либы из
  `redmik70-os4`), результат — `out/` рядом со скриптом.

## Интеграция в дерево

1. Скопировать `files/vendor/*` в соответствующие пути дерева.
2. `sensors.oplusbridge.so` должен быть **первой** строкой
   `vendor/etc/sensors/hals.conf` (уже сделано в `files/.../hals.conf`).
3. Добавить строки из `config-snippets/` в `config/vendor_*`.
4. Для enforcing-сборок понадобятся sepolicy-правила моста
   (сокет sub-HAL↔демон) — см. `native/sepolicy.cil` в базовом
   [репозитории](https://github.com/nischay12089/oplus-sensor-bridge);
   на permissive DSU не требуется.

Проверено на устройстве (Redmi K70 / vermeer, ColorOS 17 DSU):
подъём телефона с выключенным экраном будит экран
(`mScreenOnByLiftHand = true` в GestureLog).
