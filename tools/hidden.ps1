# Runs the app on its own invisible desktop, so it can't take the focus from whoever is using the computer. For pictures:
#   pwsh -File tools/hidden.ps1 '"C:\some\folder" --model haiku --say "hi" --shot "C:\out.png"'
param([Parameter(Mandatory)][string]$Arguments, [int]$Seconds = 40, [string]$Exe = "$(Split-Path $PSScriptRoot)\target\debug\claude-hud.exe")
Add-Type -TypeDefinition @"
using System; using System.Text; using System.Runtime.InteropServices;
public static class Hidden {
  [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)] struct SI { public int cb; public string r1, desktop, title;
    public int x, y, w, h, cx, cy, fill, flags; public short show, r2; public IntPtr r3, i, o, e; }
  [StructLayout(LayoutKind.Sequential)] struct PI { public IntPtr process, thread; public int pid, tid; }
  [DllImport("user32", CharSet = CharSet.Unicode, SetLastError = true)] static extern IntPtr CreateDesktopW(string n, IntPtr a, IntPtr b, int f, uint access, IntPtr s);
  [DllImport("kernel32", CharSet = CharSet.Unicode, SetLastError = true)] static extern bool CreateProcessW(string app, StringBuilder cmd, IntPtr a, IntPtr b, bool inherit, uint flags, IntPtr env, string cwd, ref SI si, out PI pi);
  public static int Start(string cmd, string cwd) {
    string name = "claude-hud-" + Guid.NewGuid().ToString("N");
    // The handle stays open until this script ends: the desktop must outlive the start.
    if (CreateDesktopW(name, IntPtr.Zero, IntPtr.Zero, 0, 0x10000000, IntPtr.Zero) == IntPtr.Zero) throw new System.ComponentModel.Win32Exception();
    var si = new SI { desktop = name }; si.cb = Marshal.SizeOf(si); PI pi;
    if (!CreateProcessW(null, new StringBuilder(cmd), IntPtr.Zero, IntPtr.Zero, false, 0x08000000, IntPtr.Zero, cwd, ref si, out pi)) throw new System.ComponentModel.Win32Exception();
    return pi.pid;
  }
}
"@
$root = Split-Path $PSScriptRoot
$id = [Hidden]::Start("`"$Exe`" $Arguments", $root)
$p = Get-Process -Id $id -ErrorAction SilentlyContinue
if ($p -and -not $p.WaitForExit($Seconds * 1000)) { taskkill /PID $id /T /F; exit 1 }
"done, pid $id"
