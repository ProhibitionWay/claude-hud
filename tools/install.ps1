# Builds the fast version and installs it for this user, with a Start menu entry. Run it again after an update of the app:
#   pwsh -File tools/install.ps1            (-Remove takes it away again; settings and conversations stay)
param([string]$Target = "$env:LOCALAPPDATA\Programs\Claude HUD", [switch]$NoShortcut, [switch]$Remove)
$ErrorActionPreference = 'Stop'
$exe = Join-Path $Target 'claude-hud.exe'
$link = Join-Path ([Environment]::GetFolderPath('Programs')) 'Claude HUD.lnk'
if (Get-Process claude-hud -ErrorAction SilentlyContinue | Where-Object Path -eq $exe) { throw 'Claude HUD is open. Close it first.' }
if ($Remove) {
  foreach ($f in $exe, $link) { if (Test-Path $f) { Remove-Item $f } }
  if ((Test-Path $Target) -and -not (Get-ChildItem $Target)) { Remove-Item $Target }
  'removed'; exit 0
}
$root = Split-Path $PSScriptRoot
cargo build --release --manifest-path "$root\Cargo.toml" -p claude-hud
if ($LASTEXITCODE) { throw 'The build failed, nothing was installed.' }
New-Item -ItemType Directory -Force $Target | Out-Null
Copy-Item "$root\target\release\claude-hud.exe" $exe
if (-not $NoShortcut) {
  $s = (New-Object -ComObject WScript.Shell).CreateShortcut($link)
  $s.TargetPath = $exe
  $s.WorkingDirectory = [Environment]::GetFolderPath('UserProfile')
  $s.Description = 'Claude Code in a window'
  $s.Save()
}
"installed: $exe"
