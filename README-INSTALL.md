# Установщик zoporter — универсальный, для Windows / Linux / macOS

Один скрипт `deploy/install.ps1` (плюс тонкие обёртки `install.cmd` и `install.sh`)
ставит **zoporter** как системный сервис на любой из трёх ОС:

| ОС | Как запускается | Менеджер сервиса | Требуется |
|---|---|---|---|
| Windows 10/11 | `install.cmd` или `install.ps1` | Планировщик задач (Task Scheduler) | права администратора |
| Linux | `install.sh` или `pwsh install.ps1` | systemd | root (sudo) + PowerShell 7 (`pwsh`) |
| macOS | `install.sh` или `pwsh install.ps1` | launchd | root (sudo) + PowerShell 7 (`pwsh`) |

Скрипт сам определяет ОС и архитектуру, сам подбирает **свободный порт**
(начиная с 5500), устанавливает бинарь, регистрирует сервис с автозапуском
и проверяет, что экспортёр отвечает на `/healthz`.

---

## 1. Что нужно до установки

**Windows.** Ничего, кроме самого скрипта и бинаря `zoporter.exe`.
PowerShell 5.1 уже встроен в Windows 10/11.

**Linux / macOS.** Нужен PowerShell 7 (`pwsh`) — он кроссплатформенный,
именно он и исполняет `install.ps1`:

```sh
# Linux (Debian/Ubuntu):
sudo apt-get install -y powershell        # если нет — см. ниже
# или универсально (скрипт установки Microsoft):
#   https://learn.microsoft.com/powershell/scripting/install/installing-powershell

# macOS (Homebrew):
brew install --cask powershell
```

Если `pwsh` ставить не хочется — установщик можно не использовать, а просто
скачать бинарь из Releases и запустить вручную (см. раздел 5).

**Бинарь.** Установщик ищет `zoporter` / `zoporter.exe`:
1. по пути из `-Binary`;
2. рядом со скриптом (`deploy/`);
3. в текущем каталоге.

Если бинаря нет — скрипт скажет, какой именно файл нужен для вашей платформы,
и даст ссылку на Releases.

> Важно про Windows: в текущих GitHub Releases пока публикуются только
> Linux-бинари (x86_64/aarch64/armv7). Для Windows нужен `zoporter.exe`,
> собранный с таргетом `x86_64-pc-windows-msvc` (см. раздел 5).

---

## 2. Быстрый старт

### Windows

```powershell
# PowerShell от имени администратора, из каталога с install.ps1:
.\install.ps1                       # порт подберётся сам (5500, если занят — 5501, 5502, ...)
.\install.ps1 -Port 9285            # или явно
.\install.ps1 -Role server          # роль в build_info
.\install.ps1 -Binary .\zoporter.exe
```

Или двойным кликом по `install.cmd` (он запустит PowerShell с обходом
ExecutionPolicy — менять политику системы не нужно).

### Linux / macOS

```sh
# бинарь лежит рядом со скриптом:
sudo pwsh ./deploy/install.ps1 -Binary ./zoporter
sudo pwsh ./deploy/install.ps1 -Binary ./zoporter -Port 9285 -Role server

# или обёрткой (позиционные аргументы: бинарь, роль):
sudo ./deploy/install.sh ./zoporter server
```

Обёртка `install.sh` просто проверяет наличие `pwsh` и вызывает `install.ps1`.

---

## 3. Как работает автоподбор порта

По умолчанию `-Port 0` — «подобрать самому». Алгоритм:

1. Берётся стартовый порт **5500** (стандартный порт zoporter).
2. Порт проверяется попыткой открыть `TcpListener` на `0.0.0.0:порт`
   (то есть тем же способом, каким его займёт сам zoporter — listen на всех
   интерфейсах). Если порт свободен — он выбран.
3. Если занят — перебор идёт вверх: 5501, 5502, … до `-PortMax` (65000).

Что это значит на практике:

- Если на машине уже крутится другой zoporter (или что-то ещё на 5500) —
  новый экземпляр встанет на 5501 и т.д., конфликта не будет;
- Указанный явно порт (`-Port 9285`) проверяется так же. Если он занят,
  установщик **не падает молча**, а печатает предупреждение и (в
  интерактивном режиме) предлагает: Enter — подобрать свободный, число —
  использовать его, `q` — отмена. В неинтерактивном режиме — ошибка с
  подсказкой;
- Флаг `-AllowBusyPort` — «поставить на этот порт, даже если он занят»
  (на свой страх и риск: сервис не стартует);
- `-PortMax 70000` расширяет верхнюю границу поиска.

Выбранный порт записывается в аргументы сервиса (`--listen 0.0.0.0:<порт>`)
и показывается в выводе установщика и в `/metrics` (метка instance).

---

## 4. Параметры

| Параметр | По умолчанию | Смысл |
|---|---|---|
| `-Port <n>` | `0` (авто) | желаемый порт; 0 — подобрать свободный |
| `-PortMax <n>` | `65000` | верхняя граница автоподбора |
| `-Binary <путь\|URL>` | ищется рядом | готовый бинарь (можно URL — скачается) |
| `-InstallDir <путь>` | `%ProgramFiles%\zoporter` (Win) / `/usr/local/lib/zoporter` | куда ставить |
| `-Role <строка>` | `manual` | метка role в `build_info` (opi/server/mac…) |
| `-Ip <адрес>` | определяется сам | метка ip в `build_info` |
| `-User <имя>` | SYSTEM (Win) / root | под кем крутить сервис |
| `-Uninstall` | — | удалить сервис и файлы |
| `-DryRun` | — | показать план, ничего не менять |
| `-AllowBusyPort` | — | не отказываться, если порт занят |
| `-NoElevation` | — | тестовый режим Windows без прав администратора |

Примеры:

```powershell
.\install.ps1 -DryRun                              # посмотреть, что будет сделано
.\install.ps1 -Port 5500 -Role opi -Ip 192.168.1.42
.\install.ps1 -Binary https://github.com/ulysses434/zoporter/releases/latest/download/zoporter-x86_64-linux-musl
.\install.ps1 -Uninstall
```

---

## 5. Что именно делает установщик

### Windows

1. Копирует бинарь в `C:\Program Files\zoporter\zoporter.exe`.
2. Регистрирует задачу планировщика **`zoporter`**:
   - триггер — при старте системы (`AtStartup`);
   - от имени `SYSTEM` с максимальными правами (или от указанного `-User`);
   - перезапуск при падении: до 3 раз, интервал 1 мин;
   - без ограничения времени работы.
3. Запускает задачу и проверяет `http://127.0.0.1:<порт>/healthz`.

Команда сервиса:
```
"C:\Program Files\zoporter\zoporter.exe" --listen 0.0.0.0:<порт> --interval-secs 1 --role <роль> --ip <ip>
```

### Linux (systemd)

1. Копирует бинарь в `/usr/local/lib/zoporter/zoporter` (`chmod 755`).
2. Пишет юнит `/etc/systemd/system/zoporter.service` (аналог `deploy/zoporter.service`,
   но с выбранным портом и ролью/ip):
   ```
   ExecStart=/usr/local/lib/zoporter/zoporter --listen 0.0.0.0:<порт> --interval-secs 1 --role <роль> --ip <ip>
   ```
   с `Restart=always`, `MemoryMax=64M`, `ProtectSystem=strict` и т.д.
3. `systemctl daemon-reload && systemctl enable zoporter && systemctl restart zoporter`.

### macOS (launchd)

1. Копирует бинарь в `/usr/local/lib/zoporter/zoporter`.
2. Пишет агент `/Library/LaunchDaemons/com.zoporter.exporter.plist`
   (`RunAtLoad`, `KeepAlive`, лог в `/var/log/zoporter.log`).
3. `launchctl load -w … && launchctl kickstart -k system/com.zoporter.exporter`.

### После установки (все ОС)

- Проверка: `http://127.0.0.1:<порт>/healthz` → `ok`;
- Метрики: `http://127.0.0.1:<порт>/metrics`;
- Если `/healthz` не ответил за 10 с — установщик сообщит и подскажет,
  где смотреть.

---

## 6. Управление сервисом

**Windows**
```powershell
Get-ScheduledTask -TaskName zoporter            # состояние
Start-ScheduledTask -TaskName zoporter          # запустить
Stop-ScheduledTask -TaskName zoporter           # остановить
.\install.ps1 -Uninstall                        # удалить
```

**Linux**
```sh
systemctl status zoporter
systemctl restart zoporter
journalctl -u zoporter -f
sudo pwsh ./deploy/install.ps1 -Uninstall
```

**macOS**
```sh
sudo launchctl list | grep zoporter
sudo launchctl kickstart -k system/com.zoporter.exporter
tail -f /var/log/zoporter.log
sudo pwsh ./deploy/install.ps1 -Uninstall
```

---

## 7. Проверка и отладка

```sh
curl -s http://127.0.0.1:<порт>/healthz        # ok
curl -s http://127.0.0.1:<порт>/metrics | head
```

- Порт не тот, что ожидали — посмотрите вывод установщика: он печатает
  `порт: <n>`. Смените порт: `-Port <n>` (занятый порт будет перепроверен).
- «нужны права администратора/root» — запустите PowerShell/терминал от
  администратора (Windows) или через `sudo` (Linux/macOS).
- Linux/macOS: `pwsh не найден` — установите PowerShell 7 (раздел 1).
- Windows: нет `zoporter.exe` — нужен бинарь под Windows (раздел 1, примечание).

---

## 8. Сборка бинарей

Установщик не собирает zoporter — он ставит готовый бинарь. Собрать:

```sh
cargo build --release --target x86_64-unknown-linux-musl       # Linux x86_64
cargo build --release --target aarch64-unknown-linux-musl      # Linux ARM64
cargo build --release --target armv7-unknown-linux-musleabihf  # Linux ARMv7
cargo build --release --target x86_64-pc-windows-msvc          # Windows x64
cargo build --release --target aarch64-pc-windows-msvc         # Windows ARM64
cargo build --release --target x86_64-apple-darwin             # macOS Intel
cargo build --release --target aarch64-apple-darwin            # macOS Apple Silicon
```

Для ARM-кросса линкер — `rust-lld` через `tools/lld-wrap.sh` (прописан в
`.cargo/config.toml`).

---

## 9. Ограничения и заметки

- Установщик написан на PowerShell, потому что он есть «из коробки» на
  Windows и на Linux/macOS (pwsh 7). Никаких внешних зависимостей.
- На Linux/macOS сервис ставится в системный (`/etc/systemd/system`,
  `/Library/LaunchDaemons`), поэтому нужен root.
- На macOS бинарь должен быть собран под нужную архитектуру (Intel vs
  Apple Silicon) — `Get-Arch` сам выберет нужный ассет для подсказки.
- На Windows без прав администратора можно посмотреть план (`-DryRun`),
  но зарегистрировать задачу нельзя.
- `install.cmd`/`install.sh` — тонкие обёртки; вся логика в `install.ps1`.

> **Точность метрик в контейнере на Windows.** Если zoporter запущен в
> Docker Desktop (WSL2), его --path-rootfs /host указывает на WSL2-машину,
> а не на Windows: память/CPU будут показывать WSL2-VM (например, 15.5 GiB
> вместо 32 GiB), а не физическую машину. Диск C: (через 9p) и метрики
> контейнеров совпадают с Windows/docker stats. Подробности и замеры —
> в [observability/TEST-STAND.md](observability/TEST-STAND.md), раздел
> «Точность метрик».

