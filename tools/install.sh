#!/usr/bin/env bash
# Builds the release .exe and installs it on Windows: copied to %LOCALAPPDATA%\Programs\rig-meter (so it runs
# without WSL), with shortcuts on the desktop and in the Startup folder (runs at login). Run it again to update.
set -euo pipefail
cd "$(dirname "$0")/.."

cargo build --release
if tasklist.exe /FI "IMAGENAME eq rig-meter.exe" /NH | grep -q rig-meter.exe; then
    echo "rig-meter is running: close it, then run this again." >&2
    exit 1
fi

exe=$(wslpath -w target/x86_64-pc-windows-gnu/release/rig-meter.exe)
powershell.exe -NoProfile -Command "
    \$ErrorActionPreference = 'Stop'
    \$dir = Join-Path \$env:LOCALAPPDATA 'Programs\rig-meter'
    \$target = Join-Path \$dir 'rig-meter.exe'
    New-Item -ItemType Directory -Force \$dir | Out-Null
    Copy-Item -Force '$exe' \$target
    \$shell = New-Object -ComObject WScript.Shell
    foreach (\$folder in 'Desktop', 'Startup') {
        \$link = \$shell.CreateShortcut((Join-Path \$shell.SpecialFolders(\$folder) 'rig-meter.lnk'))
        \$link.TargetPath = \$target
        \$link.WorkingDirectory = \$dir
        \$link.IconLocation = \"\$target,0\"
        \$link.Description = 'rig-meter'
        \$link.Save()
        Write-Output \$link.FullName
    }
    Write-Output \$target
" | tr -d '\r'
