#requires -Version 5.1
<#
.SYNOPSIS
    Универсальный установщик zoporter для Windows, Linux и macOS.

.DESCRIPTION
    Ставит zoporter как системный сервис (Windows — планировщик задач,
    Linux — systemd, macOS — launchd), сам определяет ОС/архитектуру,
    сам подбирает свободный порт (начиная с 5500) и проверяет, что
    экспортёр отвечает на /healthz.

    Скрипт написан на PowerShell, потому что он есть из коробки и на
    Windows (Windows PowerShell 5.1), и на Linux/macOS (pwsh 7).
    Использует только встроенные возможности — без внешних зависимостей.

.PARAMETER Port
    Желаемый порт. 0 (по умолчанию) — подобрать свободный автоматически.
    Если указанный порт занят, установщик сообщит об этом и предложит
    оставить 0 или выбрать другой (см. -AllowBusyPort).

.PARAMETER PortMax
    Верхняя граница поиска свободного порта (по умолчанию 65000).

.PARAMETER Binary
    Путь к готовому бинарю zoporter. Если не указан, установщик ищет
    zoporter[.exe] рядом со скриптом и в текущем каталоге. Можно указать
    URL — бинарь будет скачан.

.PARAMETER InstallDir
    Каталог установки. По умолчанию: %ProgramFiles%\zoporter (Windows)
    или /usr/local/lib/zoporter (Linux/macOS).

.PARAMETER Role
    Значение метки role в build_info: opi, server, mac, manual...

.PARAMETER Ip
    Значение метки ip в build_info. По умолчанию определяется сам.

.PARAMETER User
    Учётная запись для запуска сервиса (Windows: Task Scheduler, по
    умолчанию SYSTEM; Linux: systemd-юнит, по умолчанию root).

.PARAMETER Uninstall
    Удалить установленный сервис и файлы.

.PARAMETER DryRun
    Показать, что будет сделано, но ничего не менять.

.PARAMETER AllowBusyPort
    Не отказываться, если заданный порт занят (не рекомендуется).

.EXAMPLE
    .\install.ps1
    Установить с бинарём рядом со скриптом, порт подобрать автоматически.

.EXAMPLE
    .\install.ps1 -Port 9285 -Role server
    Установить на порту 9285 с ролью server.

.EXAMPLE
    sudo pwsh ./install.ps1 -Binary ./zoporter
    Установить на Linux из локального файла (через sudo для systemd).
#>
[CmdletBinding()]
param(
    [int]$Port = 0,
    [int]$PortMax = 65000,
    [string]$Binary = '',
    [string]$InstallDir = '',
    [string]$Role = 'manual',
    [string]$Ip = '',
    [string]$User = '',
    [switch]$Uninstall,
    [switch]$DryRun,
    [switch]$AllowBusyPort,
    [switch]$NoElevation
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

# ---------------------------------------------------------------- константы

$DefaultPort = 5500
$IsWindowsHost = $PSVersionTable.PSVersion.Major -lt 6 -or $IsWindows
$IsLinuxHost = (-not $IsWindowsHost) -and $IsLinux
$IsMacHost = (-not $IsWindowsHost) -and $IsMacOS
$TaskName = 'zoporter'

function Write-Info { param([string]$m) Write-Host "[zoporter] $m" -ForegroundColor Cyan }
function Write-Ok { param([string]$m) Write-Host "[zoporter] $m" -ForegroundColor Green }
function Write-Warn2 { param([string]$m) Write-Host "[zoporter] $m" -ForegroundColor Yellow }
function Write-Err { param([string]$m) Write-Host "[zoporter] ОШИБКА: $m" -ForegroundColor Red }

function Die {
    param([string]$m)
    Write-Err $m
    exit 1
}

function Test-Admin {
    if ($IsWindowsHost) {
        try {
            $id = [Security.Principal.WindowsIdentity]::GetCurrent()
            $p = New-Object Security.Principal.WindowsPrincipal($id)
            return $p.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
        } catch {
            return $false
        }
    }
    try {
        return ((& id -u 2>$null) -eq '0')
    } catch {
        return $false
    }
}

# ---------------------------------------------------------------- ОС / архитектура

function Get-Platform {
    if ($IsWindowsHost) { return 'windows' }
    if ($IsMacHost) { return 'macos' }
    if ($IsLinuxHost) { return 'linux' }
    Die 'не удалось определить ОС (поддерживаются Windows, Linux, macOS)'
}

function Get-Arch {
    $a = [System.Runtime.InteropServices.RuntimeInformation]::OSArchitecture
    if ($null -ne $a) {
        switch ($a.ToString()) {
            'X64' { return 'x86_64' }
            'Arm64' { return 'aarch64' }
            'Arm' { return 'armv7' }
            'X86' { return 'i686' }
        }
    }
    switch ($env:PROCESSOR_ARCHITECTURE) {
        'AMD64' { return 'x86_64' }
        'ARM64' { return 'aarch64' }
        'x86' { return 'i686' }
    }
    return 'x86_64'
}

function Get-ReleaseAssetName {
    param([string]$Platform, [string]$Arch)
    if ($Platform -eq 'linux') {
        switch ($Arch) {
            'x86_64' { return 'zoporter-x86_64-linux-musl' }
            'aarch64' { return 'zoporter-aarch64-linux-musl' }
            'armv7' { return 'zoporter-armv7-linux-musleabihf' }
            'i686' { return 'zoporter-i686-linux-musl' }
        }
    }
    if ($Platform -eq 'windows') {
        switch ($Arch) {
            'x86_64' { return 'zoporter-x86_64-pc-windows-msvc.exe' }
            'aarch64' { return 'zoporter-aarch64-pc-windows-msvc.exe' }
        }
    }
    if ($Platform -eq 'macos') {
        switch ($Arch) {
            'x86_64' { return 'zoporter-x86_64-apple-darwin' }
            'aarch64' { return 'zoporter-aarch64-apple-darwin' }
        }
    }
    return $null
}

# ---------------------------------------------------------------- порт

function Test-PortFree {
    param([int]$P)
    if ($P -lt 1 -or $P -gt 65535) { return $false }
    try {
        $l = [System.Net.Sockets.TcpListener]::new([System.Net.IPAddress]::Any, $P)
        $l.Start()
        $l.Stop()
        return $true
    } catch {
        return $false
    }
}

function Find-FreePort {
    param([int]$Start, [int]$Max)
    for ($p = $Start; $p -le $Max; $p++) {
        if (Test-PortFree $p) { return $p }
    }
    return 0
}

function Resolve-Port {
    param([int]$Wanted, [int]$Max)

    if ($Wanted -le 0) {
        $p = Find-FreePort -Start $DefaultPort -Max $Max
        if ($p -eq 0) { Die "не найден свободный порт в диапазоне $DefaultPort..$Max" }
        return $p
    }

    if (Test-PortFree $Wanted) { return $Wanted }

    if ($AllowBusyPort) {
        Write-Warn2 "порт $Wanted занят — продолжаю, потому что указан -AllowBusyPort"
        return $Wanted
    }

    Write-Warn2 "порт $Wanted занят."
    Write-Host '  Выберите:'
    Write-Host '    [Enter] — подобрать свободный автоматически'
    Write-Host '    число  — использовать этот порт'
    Write-Host '    q      — отмена'
    if ([Console]::IsInputRedirected) {
        Die "порт $Wanted занят. Укажите свободный порт через -Port или 0 для автоподбора"
    }
    $ans = Read-Host '  Ваш выбор'
    if ($ans -eq 'q') { exit 1 }
    if ([string]::IsNullOrWhiteSpace($ans)) {
        $p = Find-FreePort -Start $DefaultPort -Max $Max
        if ($p -eq 0) { Die 'не найден свободный порт' }
        return $p
    }
    $n = 0
    if ([int]::TryParse($ans.Trim(), [ref]$n) -and (Test-PortFree $n)) { return $n }
    Die "порт '$ans' недоступен"
}

# ---------------------------------------------------------------- сеть / IP

function Get-HostIp {
    if (-not [string]::IsNullOrWhiteSpace($Ip)) { return $Ip }
    try {
        $s = New-Object System.Net.Sockets.Socket(
            [System.Net.Sockets.AddressFamily]::InterNetwork,
            [System.Net.Sockets.SocketType]::Dgram,
            [System.Net.Sockets.ProtocolType]::Udp)
        $s.Connect('8.8.8.8', 80)
        $addr = $s.LocalEndPoint.Address.ToString()
        $s.Close()
        if ($addr -and $addr -ne '0.0.0.0') { return $addr }
    } catch { }
    return '127.0.0.1'
}

function Test-Health {
    param([int]$P, [int]$TimeoutSec = 10)
    $deadline = (Get-Date).AddSeconds($TimeoutSec)
    while ((Get-Date) -lt $deadline) {
        try {
            $r = Invoke-WebRequest -Uri "http://127.0.0.1:$P/healthz" -TimeoutSec 2 -UseBasicParsing
            if ($r.StatusCode -eq 200) { return $true }
        } catch { }
        Start-Sleep -Milliseconds 400
    }
    return $false
}

# ---------------------------------------------------------------- поиск бинаря

function Resolve-Binary {
    param([string]$Requested, [string]$Platform, [string]$Arch)

    $candidates = @()
    if (-not [string]::IsNullOrWhiteSpace($Requested)) {
        if ($Requested -match '^https?://') {
            $tmp = Join-Path ([System.IO.Path]::GetTempPath()) ('zoporter-dl-' + [guid]::NewGuid().ToString('N'))
            Write-Info "скачиваю бинарь: $Requested"
            try {
                Invoke-WebRequest -Uri $Requested -OutFile $tmp -UseBasicParsing
            } catch {
                Die "не удалось скачать $Requested : $($_.Exception.Message)"
            }
            return $tmp
        }
        $candidates += $Requested
    }

    $scriptDir = if ($PSScriptRoot) { $PSScriptRoot } else { (Get-Location).Path }
    $candidates += (Join-Path $scriptDir 'zoporter')
    $candidates += (Join-Path $scriptDir 'zoporter.exe')
    $candidates += (Join-Path $scriptDir ('zoporter-' + $Arch + '-linux-musl'))
    $candidates += (Join-Path $scriptDir ('zoporter-' + $Arch + '-pc-windows-msvc.exe'))
    $candidates += (Join-Path (Get-Location).Path 'zoporter')
    $candidates += (Join-Path (Get-Location).Path 'zoporter.exe')

    foreach ($c in $candidates) {
        if ($c -and (Test-Path -LiteralPath $c -PathType Leaf)) { return $c }
    }

    $asset = Get-ReleaseAssetName -Platform $Platform -Arch $Arch
    if ($asset) {
        Write-Warn2 'бинарь zoporter не найден локально (искал рядом со скриптом и в текущем каталоге).'
        Write-Warn2 "Скачайте его из Releases: https://github.com/ulysses434/zoporter/releases  ($asset)"
        Write-Warn2 "или укажите путь:  -Binary <путь к $asset>"
    } else {
        Write-Warn2 "для платформы $Platform/$Arch готового ассета нет — нужен локальный бинарь (-Binary)"
    }
    return $null
}

# ---------------------------------------------------------------- Windows

function Stop-TaskIfExists {
    param([string]$Name)
    try {
        $t = Get-ScheduledTask -TaskName $Name -ErrorAction SilentlyContinue
        if ($t) {
            $state = [string]$t.State
            if ($state -ne 'Disabled' -and $state -ne 'Ready') {
                Stop-ScheduledTask -TaskName $Name -ErrorAction SilentlyContinue
            }
            Unregister-ScheduledTask -TaskName $Name -Confirm:$false -ErrorAction SilentlyContinue
        }
    } catch { }
}

function Install-Windows {
    param([string]$Bin, [int]$P, [string]$Dir, [string]$RoleValue, [string]$IpValue, [string]$UserValue, [bool]$Dry)

    $exe = Join-Path $Dir 'zoporter.exe'
    $argsList = "--listen 0.0.0.0:$P --interval-secs 1 --role $RoleValue --ip $IpValue"

    if ($Dry) {
        Write-Info "DRY-RUN: скопировал бы $Bin -> $exe"
        Write-Info "DRY-RUN: зарегистрировал бы задачу '$TaskName' с командой: $exe $argsList"
        return
    }
    if (-not (Test-Admin) -and -not $NoElevation) {
        Die 'нужны права администратора (запустите PowerShell от имени администратора)'
    }

    New-Item -ItemType Directory -Force -Path $Dir | Out-Null
    Stop-TaskIfExists -Name $TaskName
    Copy-Item -LiteralPath $Bin -Destination $exe -Force

    $action = New-ScheduledTaskAction -Execute $exe -Argument $argsList
    $trigger = New-ScheduledTaskTrigger -AtStartup
    $settings = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -RestartCount 3 -RestartInterval (New-TimeSpan -Minutes 1) -ExecutionTimeLimit ([TimeSpan]::Zero)

    # -NoElevation: тестовый/пользовательский режим — задача без SYSTEM и без
    # требования администратора (для проверки установщика без прав).
    if ($NoElevation) {
        $principal = New-ScheduledTaskPrincipal -UserId ([Security.Principal.WindowsIdentity]::GetCurrent().Name) -LogonType Interactive -RunLevel Limited
    } elseif ([string]::IsNullOrWhiteSpace($UserValue)) {
        $principal = New-ScheduledTaskPrincipal -UserId 'SYSTEM' -LogonType ServiceAccount -RunLevel Highest
    } else {
        $principal = New-ScheduledTaskPrincipal -UserId $UserValue -LogonType S4U -RunLevel Highest
    }

    $task = New-ScheduledTask -Action $action -Trigger $trigger -Settings $settings -Principal $principal
    Register-ScheduledTask -TaskName $TaskName -InputObject $task -Force | Out-Null
    Start-ScheduledTask -TaskName $TaskName
    Write-Ok "задача '$TaskName' зарегистрирована и запущена"
}

function Uninstall-Windows {
    param([string]$Dir, [bool]$Dry)
    if ($Dry) {
        Write-Info 'DRY-RUN: удалил бы задачу и каталог установки'
        return
    }
    Stop-TaskIfExists -Name $TaskName
    if (Test-Path -LiteralPath $Dir) {
        Remove-Item -LiteralPath $Dir -Recurse -Force -ErrorAction SilentlyContinue
    }
    Write-Ok "сервис '$TaskName' и $Dir удалены"
}

# ---------------------------------------------------------------- Linux / macOS

function Get-SystemdUnit {
    param([string]$Exe, [string]$P, [string]$RoleValue, [string]$IpValue)

    $lines = @(
        '[Unit]',
        'Description=zoporter — lightweight metrics exporter',
        'After=network.target',
        '',
        '[Service]',
        "ExecStart=$Exe --listen 0.0.0.0:$P --interval-secs 1 --role $RoleValue --ip $IpValue",
        'Restart=always',
        'RestartSec=2',
        'Nice=10',
        'IOSchedulingClass=best-effort',
        'IOSchedulingPriority=7',
        'MemoryMax=64M',
        'CPUWeight=10',
        'ProtectSystem=strict',
        'ProtectHome=yes',
        'PrivateTmp=yes',
        'NoNewPrivileges=yes',
        '',
        '[Install]',
        'WantedBy=multi-user.target'
    )
    return ($lines -join "`n")
}

function Get-LaunchdPlist {
    param([string]$Exe, [string]$P, [string]$RoleValue, [string]$IpValue, [string]$UserValue)

    $u = if ([string]::IsNullOrWhiteSpace($UserValue)) { 'root' } else { $UserValue }
    $lines = @(
        '<?xml version="1.0" encoding="UTF-8"?>',
        '<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">',
        '<plist version="1.0">',
        '<dict>',
        '  <key>Label</key><string>com.zoporter.exporter</string>',
        '  <key>ProgramArguments</key>',
        '  <array>',
        "    <string>$Exe</string>",
        "    <string>--listen</string><string>0.0.0.0:$P</string>",
        '    <string>--interval-secs</string><string>1</string>',
        "    <string>--role</string><string>$RoleValue</string>",
        "    <string>--ip</string><string>$IpValue</string>",
        '  </array>',
        '  <key>RunAtLoad</key><true/>',
        '  <key>KeepAlive</key><true/>',
        "  <key>UserName</key><string>$u</string>",
        '  <key>StandardOutPath</key><string>/var/log/zoporter.log</string>',
        '  <key>StandardErrorPath</key><string>/var/log/zoporter.log</string>',
        '</dict>',
        '</plist>'
    )
    return ($lines -join "`n")
}

function Install-Unix {
    param([string]$Bin, [int]$P, [string]$Dir, [string]$RoleValue, [string]$IpValue, [string]$UserValue, [bool]$Dry, [string]$Platform)

    $exe = Join-Path $Dir 'zoporter'
    $argsLine = "--listen 0.0.0.0:$P --interval-secs 1 --role $RoleValue --ip $IpValue"

    if ($Dry) {
        Write-Info "DRY-RUN: скопировал бы $Bin -> $exe (chmod +x)"
        if ($Platform -eq 'linux') {
            Write-Info "DRY-RUN: создал бы /etc/systemd/system/zoporter.service: ExecStart=$exe $argsLine"
        } else {
            Write-Info "DRY-RUN: создал бы /Library/LaunchDaemons/com.zoporter.exporter.plist: $exe $argsLine"
        }
        return
    }
    if (-not (Test-Admin)) { Die 'нужны права root (запустите через sudo)' }

    New-Item -ItemType Directory -Force -Path $Dir | Out-Null
    Copy-Item -LiteralPath $Bin -Destination $exe -Force
    & chmod 755 $exe

    if ($Platform -eq 'linux') {
        $unit = '/etc/systemd/system/zoporter.service'
        $content = Get-SystemdUnit -Exe $exe -P $P -RoleValue $RoleValue -IpValue $IpValue
        Set-Content -LiteralPath $unit -Value $content -Encoding ASCII
        & systemctl daemon-reload
        & systemctl enable zoporter | Out-Null
        & systemctl restart zoporter
        Write-Ok 'systemd-юнит zoporter установлен и запущен'
    } else {
        $plist = '/Library/LaunchDaemons/com.zoporter.exporter.plist'
        $content = Get-LaunchdPlist -Exe $exe -P $P -RoleValue $RoleValue -IpValue $IpValue -UserValue $UserValue
        Set-Content -LiteralPath $plist -Value $content -Encoding UTF8
        & launchctl load -w $plist 2>$null
        & launchctl kickstart -k 'system/com.zoporter.exporter' 2>$null
        Write-Ok 'launchd-агент com.zoporter.exporter установлен и запущен'
    }
}

function Uninstall-Unix {
    param([string]$Dir, [bool]$Dry, [string]$Platform)
    if ($Dry) {
        Write-Info 'DRY-RUN: удалил бы сервис и каталог установки'
        return
    }
    if ($Platform -eq 'linux') {
        & systemctl disable --now zoporter 2>$null
        Remove-Item -LiteralPath '/etc/systemd/system/zoporter.service' -Force -ErrorAction SilentlyContinue
        & systemctl daemon-reload 2>$null
    } else {
        $plist = '/Library/LaunchDaemons/com.zoporter.exporter.plist'
        & launchctl unload -w $plist 2>$null
        Remove-Item -LiteralPath $plist -Force -ErrorAction SilentlyContinue
    }
    if (Test-Path -LiteralPath $Dir) {
        Remove-Item -LiteralPath $Dir -Recurse -Force -ErrorAction SilentlyContinue
    }
    Write-Ok "сервис и $Dir удалены"
}

# ---------------------------------------------------------------- main

$platform = Get-Platform
$arch = Get-Arch

if ([string]::IsNullOrWhiteSpace($InstallDir)) {
    if ($platform -eq 'windows') { $InstallDir = Join-Path $env:ProgramFiles 'zoporter' }
    else { $InstallDir = '/usr/local/lib/zoporter' }
}

if ($Uninstall) {
    if (-not (Test-Admin) -and -not $NoElevation) { Die 'для удаления нужны права администратора/root' }
    if ($platform -eq 'windows') { Uninstall-Windows -Dir $InstallDir -Dry $DryRun.IsPresent }
    else { Uninstall-Unix -Dir $InstallDir -Dry $DryRun.IsPresent -Platform $platform }
    exit 0
}

Write-Info "ОС: $platform, архитектура: $arch"

$bin = Resolve-Binary -Requested $Binary -Platform $platform -Arch $arch
if (-not $bin) {
    Die 'не найден бинарь zoporter. Укажите -Binary <путь> или положите zoporter рядом со скриптом'
}
Write-Info "бинарь: $bin"

$chosen = Resolve-Port -Wanted $Port -Max $PortMax
$ipValue = Get-HostIp
Write-Info "порт: $chosen, ip: $ipValue, роль: $Role"

if ($platform -eq 'windows') {
    Install-Windows -Bin $bin -P $chosen -Dir $InstallDir -RoleValue $Role -IpValue $ipValue -UserValue $User -Dry $DryRun.IsPresent
} else {
    Install-Unix -Bin $bin -P $chosen -Dir $InstallDir -RoleValue $Role -IpValue $ipValue -UserValue $User -Dry $DryRun.IsPresent -Platform $platform
}

if ($DryRun) { exit 0 }

if (Test-Health -P $chosen -TimeoutSec 10) {
    Write-Ok "zoporter отвечает: http://127.0.0.1:$chosen/healthz"
    Write-Ok "метрики:  http://127.0.0.1:$chosen/metrics"
    Write-Ok 'установка завершена'
} else {
    Write-Warn2 "сервис установлен, но /healthz на порту $chosen не ответил за 10 с"
    Write-Warn2 "проверьте вручную: http://127.0.0.1:$chosen/healthz"
    exit 2
}
