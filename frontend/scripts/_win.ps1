# Window and pointer helper of two-screens-real.mjs and second-screen-real.mjs: reads one command a line, answers one line each.
Add-Type @'
using System;using System.Runtime.InteropServices;
public class W{ [DllImport("user32.dll")] public static extern bool SetProcessDpiAwarenessContext(IntPtr c);[DllImport("user32.dll")] public static extern bool SetCursorPos(int x,int y);[DllImport("user32.dll")] public static extern bool GetCursorPos(out P p);[DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h,int n);[DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h,IntPtr a,int x,int y,int w,int t,uint f); public struct P{public int X,Y;} public struct R{public int L,T,Ri,B;}
 [DllImport("user32.dll")] static extern bool EnumWindows(F f,IntPtr l); delegate bool F(IntPtr h,IntPtr l); [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h,out uint p); [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h); [DllImport("user32.dll")] static extern bool IsIconic(IntPtr h); [DllImport("user32.dll")] static extern bool IsZoomed(IntPtr h); [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr h,out R r); [DllImport("user32.dll")] static extern int GetWindowTextLength(IntPtr h); [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h,uint m,IntPtr w,IntPtr l); [DllImport("user32.dll")] public static extern void mouse_event(uint f,int x,int y,uint d,IntPtr e);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)] public static extern IntPtr SendMessage(IntPtr h,uint m,IntPtr w,string l); [DllImport("user32.dll")] public static extern IntPtr GetDlgItem(IntPtr h,int id); [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
 // every visible titled window of a process: handle,left,top,width,height,minimised,maximised
 public static string List(uint pid){ var o=new System.Collections.Generic.List<string>(); EnumWindows((h,l)=>{uint p;GetWindowThreadProcessId(h,out p); if(p==pid&&IsWindowVisible(h)&&GetWindowTextLength(h)>0){R r;GetWindowRect(h,out r);o.Add(string.Join(",",h.ToInt64(),r.L,r.T,r.Ri-r.L,r.B-r.T,IsIconic(h)?1:0,IsZoomed(h)?1:0));} return true;},IntPtr.Zero); return string.Join(" ",o); } }
'@
[void][W]::SetProcessDpiAwarenessContext([IntPtr](-4))
while ($null -ne ($l = [Console]::In.ReadLine())) {
  $a = $l.Split(' ')
  switch ($a[0]) {
    'where' { $p = New-Object W+P; [void][W]::GetCursorPos([ref]$p); "$($p.X) $($p.Y)" }
    'cursor' { [W]::SetCursorPos([int]$a[1], [int]$a[2]) }
    'show' { $h = (Get-Process -Id $a[1]).MainWindowHandle; [W]::ShowWindow($h, [int]$a[2]) }
    'move' { $h = (Get-Process -Id $a[1]).MainWindowHandle; [W]::SetWindowPos($h, [IntPtr]::Zero, [int]$a[2], [int]$a[3], 0, 0, 0x15) }
    'list' { [W]::List([uint32]$a[1]) }
    'close' { [W]::PostMessage([IntPtr][long]$a[1], 0x10, [IntPtr]::Zero, [IntPtr]::Zero) }
    'button' { [W]::mouse_event([uint32]$a[1], 0, 0, 0, [IntPtr]::Zero); 'ok' }
    'front' { [W]::GetForegroundWindow().ToInt64() }
    # a Windows file window: put a path in its name field, then press Open
    'pick' { $h = [IntPtr][long]$a[1]; $e = [W]::GetDlgItem($h, 1148); [void][W]::SendMessage($e, 0xC, [IntPtr]::Zero, ($l.Split(' ', 3)[2])); Start-Sleep -Milliseconds 300; [void][W]::PostMessage($h, 0x111, [IntPtr]1, [IntPtr]::Zero); $e.ToInt64() }
    'showh' { [W]::ShowWindow([IntPtr][long]$a[1], [int]$a[2]) }
    'moveh' { [W]::SetWindowPos([IntPtr][long]$a[1], [IntPtr]::Zero, [int]$a[2], [int]$a[3], 0, 0, 0x15) }
  }
}
