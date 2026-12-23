# Brings the newest version of the app: builds it, closes the app that is open, opens the new one. Claude goes on meanwhile
# (setting "Keep Claude running", on by default). Right click, "Run with PowerShell", or:
#   pwsh -File tools/reboot.ps1        (-NoBuild: only closes the app and opens it again)
# -Exe, -From and -Arguments are for checks: another place, a ready exe, arguments for the new app.
param([switch]$NoBuild, [string]$Exe = "$(Split-Path $PSScriptRoot)\target\release\claude-hud.exe", [string]$From, [string]$Arguments)
if ($PSVersionTable.PSVersion.Major -lt 7) {
  # The menu of Windows takes the old PowerShell; the build script needs the new one.
  if (-not (Get-Command pwsh -ErrorAction SilentlyContinue)) { Read-Host 'This needs PowerShell 7 (winget install Microsoft.PowerShell). Enter closes'; exit 1 }
  $same = @(foreach ($p in $PSBoundParameters.GetEnumerator()) { if ($p.Value -is [switch]) { "-$($p.Key)" } else { "-$($p.Key)"; $p.Value } })
  pwsh -NoProfile -ExecutionPolicy Bypass -File $PSCommandPath @same
  exit $LASTEXITCODE
}
$ErrorActionPreference = 'Stop'
# CloseMainWindow of .NET picks a helper window of the app, which does not care.
Add-Type -TypeDefinition @'
using System; using System.Runtime.InteropServices;
public static class Windows {
  delegate bool Each(IntPtr w, IntPtr l);
  [DllImport("user32")] static extern bool EnumWindows(Each e, IntPtr l);
  [DllImport("user32")] static extern bool IsWindowVisible(IntPtr w);
  [DllImport("user32")] static extern int GetWindowTextLengthW(IntPtr w);
  [DllImport("user32")] static extern int GetWindowThreadProcessId(IntPtr w, out int pid);
  [DllImport("user32")] static extern bool PostMessageW(IntPtr w, uint m, IntPtr a, IntPtr b);
  // A click on the cross of each window with a title.
  public static int Close(int of) {
    int n = 0;
    EnumWindows((w, l) => { int pid; GetWindowThreadProcessId(w, out pid);
      if (pid == of && IsWindowVisible(w) && GetWindowTextLengthW(w) > 0) { n++; PostMessageW(w, 0x10, IntPtr.Zero, IntPtr.Zero); }
      return true; }, IntPtr.Zero);
    return n;
  }
}
'@
try {
  # Asked before the exe gets another name. The keeper runs from a copy elsewhere, so it is never among them.
  $folder = Split-Path $Exe
  $open = @(Get-Process claude-hud* -ErrorAction SilentlyContinue | Where-Object { $_.Path -and (Split-Path $_.Path) -eq $folder })
  if (-not $NoBuild) {
    'Building the new version (the app stays open)...'
    & "$PSScriptRoot\update.ps1" -Exe $Exe -From $From
  }
  foreach ($p in $open) {
    # As a click on its cross. From v0.31 on it may have closed by itself already.
    if (-not $p.HasExited) { "Closing the app ($($p.Id))..."; if (-not [Windows]::Close($p.Id)) { 'It has no window to close.' } }
  }
  $end = (Get-Date).AddMinutes(3); $told = (Get-Date).AddSeconds(8)
  while ($open | Where-Object { -not $_.HasExited }) {
    if ((Get-Date) -gt $told) { 'The app is still open. If it asks something, answer it there.'; $told = $end }
    if ((Get-Date) -gt $end) { throw 'The app did not close, so nothing was restarted. The new version opens at the next start.' }
    Start-Sleep -Milliseconds 100
  }
  # One that restarts itself (v0.31) opens the new one on its own.
  Start-Sleep 3
  $new = Get-Process claude-hud -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $Exe }
  if (-not $new) {
    # Through the Explorer: started from here it could end together with whatever runs this script.
    if ($Arguments) { Start-Process $Exe $Arguments } else { explorer.exe $Exe }
  }
  'The new version opens.'
} catch {
  "It did not work: $_"
  if ([Environment]::UserInteractive -and -not $Arguments) { Read-Host 'Enter closes' }
  exit 1
}
