param([int]$ProcId, [int]$Ms = 9000)
Add-Type @"
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
public static class W {
  public delegate bool EnumProc(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] static extern bool EnumWindows(EnumProc p, IntPtr l);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr h, out RECT r);
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; }
  // visible top-level windows of a process that are big enough to be a real window
  public static string Visible(uint pid) {
    var o = new List<string>();
    EnumWindows((h, l) => {
      uint p; GetWindowThreadProcessId(h, out p);
      if (p == pid && IsWindowVisible(h)) { RECT r; GetWindowRect(h, out r); int w = r.R - r.L, hh = r.B - r.T; if (w >= 300 && hh >= 200) o.Add(w + "x" + hh); }
      return true;
    }, IntPtr.Zero);
    return string.Join(",", o);
  }
}
"@
$sw = [Diagnostics.Stopwatch]::StartNew()
$last = $null
while ($sw.ElapsedMilliseconds -lt $Ms) {
  $v = [W]::Visible([uint32]$ProcId)
  $now = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds()
  if ($v -ne $last) { "{0} {1}" -f $now, $(if ($v) { $v } else { "none" }); $last = $v }
  Start-Sleep -Milliseconds 15
}
