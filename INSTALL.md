# Установка zoporter — короткая инструкция

## Вариант 0: универсальный установщик (Windows / Linux / macOS)

Одна команда — сама определяет ОС и архитектуру, подбирает свободный порт
(начиная с 5500), ставит сервис и проверяет `/healthz`. Подробно — **[README-INSTALL.md](README-INSTALL.md)**.

```powershell
# Windows (PowerShell от администратора), бинарь zoporter.exe рядом со скриптом:
.\deploy\install.ps1                 # порт подберётся сам (5500, если занят — следующий)
.\deploy\install.ps1 -Port 9285      # или задать порт явно
```

```sh
# Linux / macOS (нужен PowerShell 7 — pwsh):
sudo pwsh ./deploy/install.ps1 -Binary ./zoporter
sudo pwsh ./deploy/install.ps1 -Binary ./zoporter -Port 9285 -Role server
# или обёрткой:  sudo ./deploy/install.sh ./zoporter server
```

Удаление: `install.ps1 -Uninstall` (Windows) или `sudo pwsh ./deploy/install.ps1 -Uninstall` (Linux/macOS).

## Вариант A: одна машина, с готового бинаря (2 минуты)

> Быстрее всего — прямо со сборочной машины одной командой:
> ```sh
> tools/ship.sh user@machine            # сам узнает arch, донесёт бинарь, установит
> tools/ship.sh user@machine image opi  # то же контейнером (tar ~300 КБ)
> ```

> С v0.3.0 основной путь — **контейнер** (Вариант A2). Голый демон остаётся
> запасным для машин без docker/podman.

1. Узнай архитектуру машины:
   ```sh
   uname -m
   ```
   | `uname -m` | брать файл |
   |---|---|
   | `aarch64` (Orange Pi 5/Zero 2W/3, ARM-серверы) | `dist/zoporter-aarch64-linux-musl` |
   | `armv7l` (старые 32-бит платы: OPI PC Plus и пр.) | `dist/zoporter-armv7-linux-musleabihf` |
   | `x86_64` (серверы, десктопы) | `dist/zoporter-x86_64-linux-musl` |

2. Скопируй бинарь и скрипт установки на машину:
   ```sh
   scp dist/zoporter-aarch64-linux-musl deploy/install-local.sh user@machine:
   ```

3. На машине — установка одной командой:
   ```sh
   sudo sh install-local.sh zoporter-aarch64-linux-musl
   ```
   Скрипт положит бинарь в `/usr/local/bin/zoporter`, создаст systemd-сервис,
   включит автозапуск и покажет статус. Сервис слушает порт **5500**.

4. Проверка (с любой машины):
   ```sh
   curl -s http://machine:5500/healthz          # ok
   curl -s http://machine:5500/metrics | head   # метрики
   systemctl status zoporter                    # состояние сервиса
   ```

## Вариант A2: контейнер (рекомендуется)

1. На сборочной машине — образ для нужной архитектуры:
   ```sh
   tools/make-image.sh aarch64-unknown-linux-musl zoporter:0.6.0
   docker save -o zoporter.tar zoporter:0.6.0
   ```

2. Перенеси образ и скрипт, запусти установку:
   ```sh
   scp zoporter.tar deploy/install-container.sh user@machine:
   ssh user@machine
   sudo sh install-container.sh zoporter.tar opi     # роль: opi/server/mac
   ```

3. Скрипт сам: найдёт docker или podman, загрузит tar, сгенерирует
   systemd-юнит (`--network=host`, bind `/` → `/host:ro`, флаг `--path-rootfs /host`),
   включит автозапуск, выведет `build_info`. Сервис слушает порт **5500**.

Проверка: `curl -s http://machine:5500/metrics | grep build_info` — в
`board`/`ip` и метриках должны быть данные **хоста**, не контейнера.

## Вариант B: сразу весь парк

> Тоже через контейнер: раскладка та же, что в Варианте A2, — `docker save` →
> `scp` → `install-container.sh`, только в цикле по `boards.txt`.

1. Пропиши машины в `boards.txt` (формат `user@host:архитектура`, арх: `aarch64|armv7|x86_64`):
   ```
   opi5-0:aarch64
   opi-h3-1:armv7
   srv01:x86_64
   ```
2. Раскатка:
   ```sh
   deploy/deploy-linux.sh boards.txt
   ```

## Подключение к VictoriaMetrics

vmagent скрейпит каждую машину раз в секунду — фрагмент конфига в
`deploy/scrape-zoporter.yaml` (добавь свои targets и подключи через
`vmagent -promscrape.config=...`).

## Инвентарь (чтобы таблица парка была осмысленной)

В `ExecStart=` юнита добавь идентификацию машины — она попадёт в `build_info`
и в таблицу «zoporter — все хосты»:

```
ExecStart=/usr/local/bin/zoporter --listen 0.0.0.0:5500 --interval-secs 1 --ip 192.168.1.42 --role opi
```

Скрипт `install-local.sh` подставляет `--ip` (первый адрес `hostname -I`) и
роль из второго аргумента автоматически: `sudo sh install-local.sh zoporter-x opi`.

## Обновление версии

```sh
scp dist/zoporter-aarch64-linux-musl user@machine:zoporter.new
ssh user@machine 'sudo install -m755 zoporter.new /usr/local/bin/zoporter && rm zoporter.new && sudo systemctl restart zoporter'
```
Конфигурация (параметры запуска) живёт в `/etc/systemd/system/zoporter.service`
(строка `ExecStart=`), после правок: `sudo systemctl daemon-reload && sudo systemctl restart zoporter`.

## Сборка из исходников (разработчику)

```sh
cargo build --release --target x86_64-unknown-linux-musl
cargo build --release --target aarch64-unknown-linux-musl
cargo build --release --target armv7-unknown-linux-musleabihf
```
Зависимости — только сам Rust (rustup). Для ARM-кросса линкер — `rust-lld`
через `tools/lld-wrap.sh` (уже прописан в `.cargo/config.toml`; там
**абсолютный путь** — при переносе проекта обнови его).

## Частые проблемы

- **Порт занят** — поменяй `--listen` в ExecStart на другой (например `:9285`).
- **Нет systemd** (древние образы) — запускай вручную: `zoporter & ` или через `procd`/`runsv`.
- **Температур нет** — на некоторых ядрах сенсоры не выведены в `/sys/class/hwmon` и `thermal_zone`; проверь `ls /sys/class/hwmon` и `ls /sys/class/thermal`.
- **Виден шум docker-сетей** — по умолчанию вырезаны `lo, veth*, docker*, br-*, tunl*, tap*, kube*, flannel*, cni*`.
