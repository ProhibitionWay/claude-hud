# Closes the real app on an invisible desktop, with "Keep Claude running" off and on, and looks what becomes of Claude. Uses a little Haiku.
# It has its own settings and its own keeper (--home), so the owner's app and conversations are not touched. Build first.
# "again": another exe is put in the place of the running one, and the app goes over into it by itself while Claude works.
# "reboot": tools/reboot.ps1 does it for an app that does not do it by itself.
# "quit": "Close Claude in the background" on the icon, with the app open and closed.
#   pwsh -File tools/close.ps1 [off | on | icon | again | reboot | quit]     each alone: they can run side by side
# "icon" shows the icon by the clock for a few seconds; the others have none, because their desktop has no taskbar.
param([ValidateSet('off', 'on', 'icon', 'again', 'reboot', 'quit')][string[]]$Runs = @('off', 'on', 'icon', 'again', 'reboot', 'quit'))
Add-Type -TypeDefinition @"
using System; using System.Text; using System.Threading; using System.Runtime.InteropServices;
public static class Desk {
  [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)] struct SI { public int cb; public string r1, desktop, title;
    public int x, y, w, h, cx, cy, fill, flags; public short show, r2; public IntPtr r3, i, o, e; }
  [StructLayout(LayoutKind.Sequential)] struct PI { public IntPtr process, thread; public int pid, tid; }
  delegate bool Each(IntPtr w, IntPtr l);
  [DllImport("user32", CharSet = CharSet.Unicode, SetLastError = true)] static extern IntPtr CreateDesktopW(string n, IntPtr a, IntPtr b, int f, uint access, IntPtr s);
  [DllImport("kernel32", CharSet = CharSet.Unicode, SetLastError = true)] static extern bool CreateProcessW(string app, StringBuilder cmd, IntPtr a, IntPtr b, bool inherit, uint flags, IntPtr env, string cwd, ref SI si, out PI pi);
  [DllImport("user32", SetLastError = true)] static extern bool SetThreadDesktop(IntPtr d);
  [DllImport("user32")] static extern bool EnumDesktopWindows(IntPtr d, Each e, IntPtr l);
  [DllImport("user32")] static extern bool IsWindowVisible(IntPtr w);
  [DllImport("user32")] static extern int GetWindowThreadProcessId(IntPtr w, out int pid);
  [DllImport("user32")] static extern bool PostMessageW(IntPtr w, uint m, IntPtr a, IntPtr b);
  [DllImport("user32", CharSet = CharSet.Unicode)] static extern int GetClassNameW(IntPtr w, StringBuilder s, int n);
  [DllImport("user32", CharSet = CharSet.Unicode)] static extern int GetWindowTextW(IntPtr w, StringBuilder s, int n);
  [StructLayout(LayoutKind.Sequential)] struct Id { public int cb; public IntPtr w; public int id; public Guid guid; }
  [StructLayout(LayoutKind.Sequential)] struct Rect { public int l, t, r, b; }
  [DllImport("shell32")] static extern int Shell_NotifyIconGetRect(ref Id id, out Rect r);
  static string Class(IntPtr w) { var s = new StringBuilder(64); GetClassNameW(w, s, 64); return s.ToString(); }
  // The window behind the icon of this keeper, on our desktop or on the owner's.
  static void Icon(int of, bool ours, Action<IntPtr> act) {
    var t = new Thread(() => { if (ours) SetThreadDesktop(desk);
      EnumDesktopWindows(ours ? desk : IntPtr.Zero, (w, l) => { int pid; GetWindowThreadProcessId(w, out pid);
        if (pid == of && Class(w) == "claude-hud-tray") act(w); return true; }, IntPtr.Zero); });
    t.Start(); t.Join();
  }
  // What the icon says; "" without an icon on the taskbar.
  public static string Tip(int of) {
    string tip = "";
    Icon(of, false, w => { var id = new Id { w = w, id = 1 }; id.cb = Marshal.SizeOf(id); Rect r;
      if (Shell_NotifyIconGetRect(ref id, out r) == 0) { var s = new StringBuilder(200); GetWindowTextW(w, s, 200); tip = s.ToString(); } });
    return tip;
  }
  public static void Click(int of) { Icon(of, true, w => PostMessageW(w, 0x8002, IntPtr.Zero, (IntPtr)0x202)); }
  // What its menu does for the last entry.
  public static string Says(int of) { string text = ""; Icon(of, true, w => { var s = new StringBuilder(200); GetWindowTextW(w, s, 200); text = s.ToString(); }); return text; }
  public static void Quit(int of) { Icon(of, true, w => PostMessageW(w, 0x8003, IntPtr.Zero, IntPtr.Zero)); }
  // Answers its question: 6 yes, 7 no. Gives whether there was one.
  public static bool Answer(int of, int with) {
    bool found = false;
    var t = new Thread(() => { SetThreadDesktop(desk);
      EnumDesktopWindows(desk, (w, l) => { int pid; GetWindowThreadProcessId(w, out pid);
        if (pid == of && IsWindowVisible(w) && Class(w) == "#32770") { found = true; PostMessageW(w, 0x111, (IntPtr)with, IntPtr.Zero); } return true; }, IntPtr.Zero); });
    t.Start(); t.Join(); return found;
  }
  [StructLayout(LayoutKind.Sequential)] struct Gui { public int cb, flags; public IntPtr active, focus, capture, menu, move, caret; public Rect r; }
  [DllImport("user32")] static extern bool GetGUIThreadInfo(int thread, ref Gui g);
  [DllImport("user32")] static extern IntPtr GetForegroundWindow();
  [DllImport("user32")] static extern bool IsIconic(IntPtr w);
  // The visible windows of this program: is one active, and which place from the top do they have.
  public static string Seen(int of) {
    string s = ""; int n = 0;
    var t = new Thread(() => { SetThreadDesktop(desk);
      EnumDesktopWindows(desk, (w, l) => { int pid, thread = GetWindowThreadProcessId(w, out pid);
        if (!IsWindowVisible(w)) return true;
        n++;
        if (pid == of) { var g = new Gui(); g.cb = Marshal.SizeOf(g); GetGUIThreadInfo(thread, ref g);
          s += (IsIconic(w) ? "down " : "") + (g.active == w ? "active" : "quiet") + (GetForegroundWindow() == w ? " front" : "") + " " + n + ";"; }
        return true; }, IntPtr.Zero); });
    t.Start(); t.Join(); return s;
  }
  static string name = "claude-hud-" + Guid.NewGuid().ToString("N");
  static IntPtr desk = CreateDesktopW(name, IntPtr.Zero, IntPtr.Zero, 0, 0x10000000, IntPtr.Zero);
  public static int Start(string cmd, string cwd) {
    var si = new SI { desktop = name }; si.cb = Marshal.SizeOf(si); PI pi;
    if (!CreateProcessW(null, new StringBuilder(cmd), IntPtr.Zero, IntPtr.Zero, false, 0x08000000, IntPtr.Zero, cwd, ref si, out pi)) throw new System.ComponentModel.Win32Exception();
    return pi.pid;
  }
  // The cross of its windows. Gives how many there were.
  public static int Cross(int of) {
    int n = 0;
    var t = new Thread(() => { SetThreadDesktop(desk);
      EnumDesktopWindows(desk, (w, l) => { int pid; GetWindowThreadProcessId(w, out pid);
        if (pid == of && IsWindowVisible(w)) { n++; PostMessageW(w, 0x10, IntPtr.Zero, IntPtr.Zero); } return true; }, IntPtr.Zero); });
    t.Start(); t.Join(); return n;
  }
}
"@
$root = Split-Path $PSScriptRoot
$base = Join-Path ([IO.Path]::GetTempPath()) ("hudclose" + [guid]::NewGuid().ToString('N').Substring(0, 8))
$sid = [Security.Principal.WindowsIdentity]::GetCurrent().User.Value
$script:failed = 0
function Assert-That($ok, $what) { if ($ok) { "ok    $what" } else { "FAIL  $what"; $script:failed++ } }
function Wait-For([scriptblock]$until, $seconds = 40) {
  $end = (Get-Date).AddSeconds($seconds)
  while ((Get-Date) -lt $end) { if (& $until) { return $true }; Start-Sleep -Milliseconds 100 }
  return $false
}
# What the keeper has.
function Get-Held($pipe) {
  $c = [IO.Pipes.NamedPipeClientStream]::new('.', $pipe, 'InOut')
  try {
    $c.Connect(200)
    $w = [IO.StreamWriter]::new($c); $w.AutoFlush = $true; $w.WriteLine('{"do":"list"}')
    , @([IO.StreamReader]::new($c).ReadLine() | ConvertFrom-Json)
  } catch { , @() } finally { $c.Dispose() }
}
function Get-Hud($pipe, $kind) {
  (Get-CimInstance Win32_Process -Filter "name like 'claude-hud%'" | Where-Object CommandLine -like "*$kind*$pipe*").ProcessId
}
function Test-Running($id) { [bool](Get-Process -Id $id -ErrorAction SilentlyContinue) }
function Start-App($h, $more) { [Desk]::Start("`"$root\target\debug\claude-hud.exe`" --home `"$h`" --model haiku $more", $root) }
$off = '{"keep_running":"false","reopen":"conversations"}'

if ($Runs -contains 'again') {
  '--- again'
  $h = "${base}again"; $project = "$h\project"; $pipe = "claude-hud-keeper-$sid-" + ($h -replace '[^A-Za-z0-9]', '')
  $null = New-Item -ItemType Directory -Force $project, "$h\app"
  $exe = "$h\app\claude-hud.exe"
  Copy-Item "$root\target\debug\claude-hud.exe" $exe
  Set-Content "$h\app.ron" $off
  $app = [Desk]::Start("`"$exe`" --home `"$h`" --model haiku `"$project`" --say `"Write a story of 3000 words about a ship. No tools.`"", $root)
  Assert-That (Wait-For { $k = Get-Held $pipe; $k.Count -eq 1 -and $k[0].busy }) 'Claude works'
  $claude = (Get-Held $pipe)[0].pid
  # Another program in front, as when the owner does something else.
  $other = [Desk]::Start("$env:SystemRoot\System32\charmap.exe", $root)
  Assert-That (Wait-For { [Desk]::Seen($other) } 10) "another program is there: $([Desk]::Seen($other)) the app: $([Desk]::Seen($app))"
  $front = [Desk]::Seen($other)
  & "$PSScriptRoot\update.ps1" -Exe $exe -From "$root\target\debug\claude-hud.exe"
  $start = Get-Date
  Assert-That (Wait-For { -not (Test-Running $app) } 35) "the app closes by itself ($([int]((Get-Date) - $start).TotalSeconds) s)"
  $find = { $script:found = Get-CimInstance Win32_Process -Filter "name='claude-hud.exe'" | Where-Object CommandLine -like "*$h*--again*" | Select-Object -First 1; $script:found }
  Assert-That (Wait-For $find 10) 'and the new one opens'
  $new = $script:found.ProcessId
  "      $($script:found.CommandLine -replace '^.*--again', '--again')"
  Assert-That (Wait-For { $k = Get-Held $pipe; $k.Count -eq 1 -and $k[0].taken -and $k[0].pid -eq $claude }) "with the same Claude, busy: $((Get-Held $pipe)[0].busy)"
  Assert-That (Wait-For { [Desk]::Seen($new) } 10) 'its window is there'
  Start-Sleep 2
  Assert-That ([Desk]::Seen($new) -notmatch 'active|front') "it leaves the focus alone: $([Desk]::Seen($new)) the other: $front -> $([Desk]::Seen($other))"
  Assert-That ((Get-Held $pipe).Count -eq 1) 'and started no other Claude'
  taskkill /PID $other /F | Out-Null
  # It ends with the app, as chosen: only the change of the version let it go on.
  $null = [Desk]::Cross($new); Start-Sleep 1; $null = [Desk]::Cross($new)
  Assert-That (Wait-For { -not (Test-Running $new) } 20) 'the new one closes'
  Assert-That (Wait-For { -not (Test-Running $claude) } 10) 'Claude ends with it, as the setting says'
  # As after a window that was down at the taskbar.
  $down = [Desk]::Start("`"$exe`" --home `"$h`" --again minimized", $root)
  Assert-That (Wait-For { [Desk]::Seen($down) -match 'down' } 15) "one that was minimized comes back so: $([Desk]::Seen($down))"
  $null = [Desk]::Cross($down)
  Assert-That (Wait-For { -not (Test-Running $down) } 20) 'and closes'
  Assert-That (Wait-For { -not (Get-Hud $pipe '') } 20) 'the keeper has ended too'
  if (-not $script:failed) { Remove-Item -Recurse -Force $h }
}
if ($Runs -contains 'reboot') {
  '--- reboot'
  $h = "${base}reboot"; $project = "$h\project"; $pipe = "claude-hud-keeper-$sid-" + ($h -replace '[^A-Za-z0-9]', '')
  $null = New-Item -ItemType Directory -Force $project, "$h\app"
  $exe = "$h\app\claude-hud.exe"
  Copy-Item "$root\target\debug\claude-hud.exe" $exe
  Set-Content "$h\app.ron" '{"renew":"false"}'
  $app = [Desk]::Start("`"$exe`" --home `"$h`" --model haiku `"$project`" --say `"Write a story of 2000 words about a ship. No tools.`"", $root)
  Assert-That (Wait-For { $k = Get-Held $pipe; $k.Count -eq 1 -and $k[0].busy }) 'Claude works'
  $claude = (Get-Held $pipe)[0].pid
  $reboot = [Desk]::Start("cmd /c pwsh -NoProfile -File `"$PSScriptRoot\reboot.ps1`" -Exe `"$exe`" -From `"$root\target\debug\claude-hud.exe`" -Arguments:`"--home $h`" > `"$h\reboot.log`" 2>&1", $root)
  Assert-That (Wait-For { -not (Test-Running $app) } 20) 'the app closes'
  Assert-That (Wait-For { -not (Test-Running $reboot) } 20) 'the script is done'
  Get-Content "$h\reboot.log" | ForEach-Object { "      $_" }
  Assert-That (Wait-For { $k = Get-Held $pipe; $k.Count -eq 1 -and $k[0].taken -and $k[0].pid -eq $claude }) "the new one has the same Claude, busy: $((Get-Held $pipe)[0].busy)"
  $found = @(Get-CimInstance Win32_Process -Filter "name='claude-hud.exe'" | Where-Object CommandLine -like "*--home*$h*")
  Assert-That ($found.Count -eq 1) "it is open once: $($found.Count)"
  foreach ($f in $found) { taskkill /PID $f.ProcessId /F | Out-Null }
  # It would keep the killed conversation to show it.
  Get-Hud $pipe '--keep' | ForEach-Object { taskkill /PID $_ /T /F | Out-Null }
  Assert-That (Wait-For { -not (Test-Running $claude) } 10) 'all is ended'
  if (-not $script:failed) { Remove-Item -Recurse -Force $h }
}
if ($Runs -contains 'quit') {
  '--- quit'
  $h = "${base}quit"; $project = "$h\project"; $pipe = "claude-hud-keeper-$sid-" + ($h -replace '[^A-Za-z0-9]', '')
  $null = New-Item -ItemType Directory -Force $project
  foreach ($open in $true, $false) {
    $app = Start-App $h "`"$project`" --say `"Write a story of 3000 words about a ship. No tools.`""
    Assert-That (Wait-For { $script:busy = @((Get-Held $pipe).Where({ $_.busy })); $script:busy.Count -eq 1 }) "Claude works, app open: $open"
    $claude = $script:busy[0].pid
    $keeper = Get-Hud $pipe '--keep'
    if (-not $open) {
      $null = [Desk]::Cross($app)
      Assert-That (Wait-For { -not (Test-Running $app) } 20) 'the app is closed'
      Assert-That (Test-Running $claude) 'Claude goes on'
    }
    # Without a taskbar there is no icon, but the text is there. The keeper renews it once a second.
    Assert-That (Wait-For { [Desk]::Says($keeper) -like '*working*' } 5) "the icon knows: $([Desk]::Says($keeper) -replace "`n", ' / ')"
    [Desk]::Quit($keeper)
    Assert-That (Wait-For { [Desk]::Answer($keeper, 7) } 5) 'it asks, because Claude works'
    Start-Sleep 2
    Assert-That ((Test-Running $claude) -and (Test-Running $app) -eq $open) 'after a no all goes on'
    [Desk]::Quit($keeper)
    Assert-That (Wait-For { [Desk]::Answer($keeper, 6) } 5) 'it asks again'
    $start = Get-Date
    Assert-That (Wait-For { -not (Test-Running $app) -and -not (Test-Running $claude) } 20) 'after a yes the app and Claude are gone'
    Assert-That (Wait-For { -not (Get-Hud $pipe '') } 5) "and the keeper ($([int]((Get-Date) - $start).TotalSeconds) s)"
    Assert-That ((Get-Content "$h\app.ron" -Raw) -match '"keep_running":\s*"true"') 'the setting is as before'
  }
  if (-not $script:failed) { Remove-Item -Recurse -Force $h }
}
foreach ($keep in $Runs | Where-Object { $_ -notin 'again', 'reboot', 'quit' }) {
  "--- $keep"
  $h = "$base$keep"; $project = "$h\project"; $pipe = "claude-hud-keeper-$sid-" + ($h -replace '[^A-Za-z0-9]', '')
  $null = New-Item -ItemType Directory -Force $project
  # On is the default, so nothing is written for it.
  if ($keep -eq 'off') { Set-Content "$h\app.ron" $off }
  if ($keep -eq 'icon') {
    # Started here, on the desktop of the owner: only there is a taskbar. Nothing takes the focus.
    $i = [Diagnostics.ProcessStartInfo]::new("$root\target\debug\claude-hud.exe", "--keep \\.\pipe\$pipe")
    $i.CreateNoWindow = $true; $i.UseShellExecute = $false
    $keeper = [Diagnostics.Process]::Start($i).Id
  }
  $app = Start-App $h "`"$project`" --say `"Write a story of 1200 words about a ship. No tools.`""
  Assert-That (Wait-For { $k = Get-Held $pipe; $k.Count -eq 1 -and $k[0].busy }) 'Claude works'
  $claude = (Get-Held $pipe)[0].pid
  if ($keep -eq 'icon') {
    Assert-That (Wait-For { [Desk]::Tip($keeper) -eq "Claude HUD is open`nproject: working" } 5) "the icon: $([Desk]::Tip($keeper) -replace "`n", ' / ')"
  }
  $null = [Desk]::Cross($app)
  if ($keep -eq 'off') {
    Start-Sleep 1
    Assert-That (Test-Running $app) 'the app asks first, because Claude works'
    $null = [Desk]::Cross($app)
  }
  Assert-That (Wait-For { -not (Test-Running $app) } 20) 'the app is closed'
  if ($keep -eq 'off') {
    Assert-That (-not (Test-Running $claude)) "Claude ($claude) has stopped"
    Assert-That ((Get-Held $pipe).Count -eq 0) 'nothing goes on'
  } else {
    Assert-That (Test-Running $claude) "Claude ($claude) goes on"
    $k = Get-Held $pipe
    Assert-That ($k.Count -eq 1 -and -not $k[0].taken) 'without a window'
    Assert-That $k[0].busy 'in the middle of its work'
    if ($keep -eq 'icon') {
      Assert-That (Wait-For { [Desk]::Tip($keeper) -eq "Claude HUD is closed`nproject: working" } 5) "the icon: $([Desk]::Tip($keeper) -replace "`n", ' / ')"
    }
    Assert-That (Wait-For { -not (Get-Held $pipe)[0].busy } 60) 'and finishes it'
    if ($keep -eq 'icon') {
      $app = Start-App $h ''
    } else {
      # A click on the icon opens the app again. It starts on the desktop of the keeper, which is ours.
      [Desk]::Click((Get-Hud $pipe '--keep'))
      Assert-That (Wait-For { $script:app = Get-CimInstance Win32_Process -Filter "name='claude-hud.exe'" | Where-Object CommandLine -like "*--home*$h*" | Select-Object -First 1 -ExpandProperty ProcessId; $script:app } 10) 'a click on the icon opens the app'
      $app = $script:app
    }
    Assert-That (Wait-For { $k = Get-Held $pipe; $k.Count -eq 1 -and $k[0].taken -and $k[0].pid -eq $claude }) 'opened again, the app has the same Claude'
    Start-Sleep 2
    Assert-That ((Get-Held $pipe).Count -eq 1) 'and started no other'
    $null = [Desk]::Cross($app)
    Assert-That (Wait-For { -not (Test-Running $app) } 20) 'the app is closed again'
    Assert-That (Test-Running $claude) 'Claude is still there'
    Set-Content "$h\app.ron" $off
    $app = Start-App $h ''
    Assert-That (Wait-For { $k = Get-Held $pipe; $k.Count -eq 1 -and $k[0].taken }) 'opened with the setting off'
    Start-Sleep 2
    $null = [Desk]::Cross($app)
    Assert-That (Wait-For { -not (Test-Running $app) } 20) 'the app is closed'
    Assert-That (-not (Test-Running $claude)) 'Claude has stopped'
    if ($keep -eq 'icon') { Assert-That (Wait-For { [Desk]::Tip($keeper) -eq '' } 4) 'the icon is gone, with the app closed and nothing running' }
  }
  Assert-That (Wait-For { -not (Get-Hud $pipe '') } 20) 'the keeper has ended too'
  if (-not $script:failed) { Remove-Item -Recurse -Force $h }
}
if ($script:failed) { "$script:failed failed; files: $base*"; exit 1 }
'all ok'
