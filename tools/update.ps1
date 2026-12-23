# Builds the app and puts it where the owner's app was started from. That one notices it and goes over into it by itself
# (docs/RESTART.md); Claude goes on meanwhile. A version without that (before v0.31) stays open until it is closed by hand.
#   pwsh -File tools/update.ps1 [-Exe path] [-From exe]
param([string]$Exe = "$(Split-Path $PSScriptRoot)\target\release\claude-hud.exe", [string]$From)
$ErrorActionPreference = 'Stop'
if (-not $From) { $From = & "$PSScriptRoot\build.ps1" }
$new = "$Exe.new"; $old = $Exe -replace '\.exe$', '.old.exe'
Copy-Item $From $new
# A copy keeps the time of the original.
(Get-Item $new).LastWriteTime = Get-Date
# A running exe can't be replaced, but it can get another name.
if (Test-Path $old) {
  try { Remove-Item $old } catch { $old = $Exe -replace '\.exe$', ".old-$(Get-Date -Format yyyyMMddHHmmss).exe" }
}
if (Test-Path $Exe) { Move-Item $Exe $old }
try { Move-Item $new $Exe } catch { if (Test-Path $old) { Move-Item $old $Exe }; throw }
"updated: $Exe"
