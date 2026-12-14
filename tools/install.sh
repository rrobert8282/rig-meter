#!/usr/bin/env bash
# Builds the release .exe and updates the copy on the Windows desktop: closes the app, backs up its database and
# settings, replaces the .exe and opens it again. The history lives in %APPDATA%\rig-meter and is only read here.
set -euo pipefail
cd "$(dirname "$0")/.."

tools/build.sh
exe=$(wslpath -w target/x86_64-pc-windows-gnu/release/rig-meter.exe)

update=$(cat <<'POWERSHELL'
$ErrorActionPreference = 'Stop'
$target = Join-Path ([Environment]::GetFolderPath('Desktop')) 'rig-meter.exe'
$data = Join-Path $env:APPDATA 'rig-meter'
$backup = Join-Path $data 'backup'

# Closed like with the X, never killed: the app saves its last readings on the way out. Not with CloseMainWindow: while
# the app is minimised that picks a hidden helper window of winit's, and without it the app can't quit any more.
Add-Type -Namespace Win -Name User32 -MemberDefinition @'
[DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr FindWindow(string type, string title);
[DllImport("user32.dll")] public static extern bool PostMessage(IntPtr window, uint message, IntPtr w, IntPtr l);
'@
$WM_CLOSE = 0x10
foreach ($app in Get-Process rig-meter -ErrorAction SilentlyContinue) {
    $null = [Win.User32]::PostMessage([Win.User32]::FindWindow('Window Class', 'rig-meter'), $WM_CLOSE, 0, 0)
    if (-not $app.WaitForExit(15000)) { throw 'rig-meter did not close. Close it and run this again.' }
}

if (Test-Path (Join-Path $data 'rig-meter.db')) {
    # One backup, from before the latest update. A -wal file left from an older one would not match the database.
    if (Test-Path $backup) { Remove-Item -Recurse $backup }
    $null = New-Item -ItemType Directory $backup
    Get-ChildItem $data -File | Copy-Item -Destination $backup
    Write-Output ('Backed up to ' + $backup)
}

# Copied next to it first, so a failed copy leaves the old version in place.
Copy-Item -Force $source ($target + '.new')
Move-Item -Force ($target + '.new') $target
Start-Process $target
Write-Output ('Updated and opened ' + $target)
POWERSHELL
)
# Encoded, because quotes don't survive the trip to powershell.exe.
command=$(printf '%s\n' "\$ProgressPreference = 'SilentlyContinue'" "\$source = '$exe'" "$update" | iconv -t UTF-16LE | base64 -w0)
powershell.exe -NoProfile -EncodedCommand "$command" | tr -d '\r'
