# Window and pointer helper of two-screens-real.mjs: reads one command a line, answers one line each.
Add-Type @'
using System;using System.Runtime.InteropServices;
public class W{ [DllImport("user32.dll")] public static extern bool SetProcessDpiAwarenessContext(IntPtr c);[DllImport("user32.dll")] public static extern bool SetCursorPos(int x,int y);[DllImport("user32.dll")] public static extern bool GetCursorPos(out P p);[DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h,int n);[DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h,IntPtr a,int x,int y,int w,int t,uint f); public struct P{public int X,Y;}}
'@
[void][W]::SetProcessDpiAwarenessContext([IntPtr](-4))
while ($null -ne ($l = [Console]::In.ReadLine())) {
  $a = $l.Split(' ')
  switch ($a[0]) {
    'where' { $p = New-Object W+P; [void][W]::GetCursorPos([ref]$p); "$($p.X) $($p.Y)" }
    'cursor' { [W]::SetCursorPos([int]$a[1], [int]$a[2]) }
    'show' { $h = (Get-Process -Id $a[1]).MainWindowHandle; [W]::ShowWindow($h, [int]$a[2]) }
    'move' { $h = (Get-Process -Id $a[1]).MainWindowHandle; [W]::SetWindowPos($h, [IntPtr]::Zero, [int]$a[2], [int]$a[3], 0, 0, 0x15) }
  }
}
