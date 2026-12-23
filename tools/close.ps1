# Closes the real app on an invisible desktop, with "Keep Claude running" off and on, and looks what becomes of Claude. Uses a little Haiku.
# It has its own settings and its own keeper (--home), so the owner's app and conversations are not touched. Build first.
#   pwsh -File tools/close.ps1 [off | on | icon]     each alone: they can run side by side
# "icon" shows the icon by the clock for a few seconds; the others have none, because their desktop has no taskbar.
param([ValidateSet('off', 'on', 'icon')][string[]]$Runs = @('off', 'on', 'icon'))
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

foreach ($keep in $Runs) {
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
