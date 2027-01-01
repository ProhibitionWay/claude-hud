# Installs or updates the relay (docs/RELAY.md) on a server. Runs there, as administrator, next to claude-relay.exe:
#   powershell -ExecutionPolicy Bypass -File relay-install.ps1             (-Uninstall takes all of it away again)
# -ChatOnly: only Global Chat, no phones (docs/GLOBAL-CHAT.md, "A relay of your own").
# It touches nothing but its own folder, its own task and its own firewall rule. For Windows PowerShell 5.1 too.
param([int]$Port = 47831, [int]$RateKB = 3000, [switch]$ChatOnly, [switch]$Uninstall)
$ErrorActionPreference = 'Stop'
$name = 'ClaudeRelay'
$rule = 'Claude relay'
$folder = Join-Path $env:ProgramFiles 'Claude Relay'
$data = Join-Path $env:ProgramData 'Claude Relay'
$exe = Join-Path $folder 'claude-relay.exe'

$me = [Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()
if (-not $me.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) { throw 'This needs an administrator.' }
$new = Join-Path $PSScriptRoot 'claude-relay.exe'
if (-not $Uninstall -and -not (Test-Path $new)) { throw "There is no $new" }

function Get-Ours { Get-Process claude-relay -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $exe } }
if (Get-ScheduledTask -TaskName $name -ErrorAction SilentlyContinue) {
  Stop-ScheduledTask -TaskName $name
  Unregister-ScheduledTask -TaskName $name -Confirm:$false
}
Get-Ours | Stop-Process -Force
for ($i = 0; $i -lt 50 -and (Get-Ours); $i++) { Start-Sleep -Milliseconds 100 }
Get-NetFirewallRule -DisplayName $rule -ErrorAction SilentlyContinue | Remove-NetFirewallRule
if ($Uninstall) {
  foreach ($d in $folder, $data) { if (Test-Path $d) { Remove-Item $d -Recurse -Force } }
  'The relay is gone: task, firewall rule and folders.'
  exit 0
}

if (Get-NetTCPConnection -State Listen -LocalPort $Port -ErrorAction SilentlyContinue) { throw "Port $Port is used by another program." }
# Only administrators can change the exe; the relay itself, with few rights, only writes its log.
New-Item -ItemType Directory -Force $folder, $data | Out-Null
Copy-Item $new $exe -Force
icacls $data /inheritance:r /grant:r '*S-1-5-18:(OI)(CI)F' '*S-1-5-32-544:(OI)(CI)F' '*S-1-5-19:(OI)(CI)M' | Out-Null
if ($LASTEXITCODE) { throw 'The rights of the log folder could not be set.' }

$log = Join-Path $data 'relay.log'
$action = New-ScheduledTaskAction -Execute $exe -Argument "--listen 0.0.0.0:$Port --rate $RateKB --log `"$log`"$(if ($ChatOnly) { ' --chat-only' })" -WorkingDirectory $data
$who = New-ScheduledTaskPrincipal -UserId 'NT AUTHORITY\LOCAL SERVICE' -LogonType ServiceAccount -RunLevel Limited
$how = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -StartWhenAvailable `
  -ExecutionTimeLimit ([TimeSpan]::Zero) -RestartCount 999 -RestartInterval (New-TimeSpan -Minutes 1) -MultipleInstances IgnoreNew
Register-ScheduledTask -TaskName $name -Action $action -Trigger (New-ScheduledTaskTrigger -AtStartup) -Principal $who -Settings $how `
  -Description $(if ($ChatOnly) { 'Passes on Global Chat of Claude HUD. No phones.' } else { 'Joins phones with Claude HUD on their PC. It cannot read what they say.' }) | Out-Null
New-NetFirewallRule -DisplayName $rule -Direction Inbound -Protocol TCP -LocalPort $Port -Program $exe -Action Allow -Profile Any | Out-Null
Start-ScheduledTask -TaskName $name

for ($i = 0; $i -lt 50; $i++) {
  if (Get-NetTCPConnection -State Listen -LocalPort $Port -ErrorAction SilentlyContinue) { "The relay listens on port $Port."; exit 0 }
  Start-Sleep -Milliseconds 200
}
throw "The relay does not listen on port $Port. Its log: $log"
