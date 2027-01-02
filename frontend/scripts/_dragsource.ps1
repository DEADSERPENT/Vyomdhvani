# A small window that gives files to whatever they are dragged onto, as Explorer does: x y path
param([int]$X, [int]$Y, [string]$File)
Add-Type @'
using System;using System.Runtime.InteropServices;public class D{[DllImport("user32.dll")] public static extern bool SetProcessDpiAwarenessContext(IntPtr c);}
'@
[void][D]::SetProcessDpiAwarenessContext([IntPtr](-4))
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
$f = New-Object Windows.Forms.Form -Property @{ Text = 'Drag source'; TopMost = $true; FormBorderStyle = 'None'; StartPosition = 'Manual'; Location = (New-Object Drawing.Point $X, $Y); Size = (New-Object Drawing.Size 120, 80); BackColor = 'SteelBlue' }
$f.Add_MouseDown({ $d = New-Object Windows.Forms.DataObject; $c = New-Object Collections.Specialized.StringCollection; [void]$c.Add($File); $d.SetFileDropList($c); [Console]::WriteLine('result ' + $f.DoDragDrop($d, 'Copy, Move, Link')) })
$f.Add_Shown({ [Console]::WriteLine('ready') })
[Windows.Forms.Application]::Run($f)
