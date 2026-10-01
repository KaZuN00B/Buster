# Press the left mouse button at (x1,y1), drag in small steps to (x2,y2) and release. Physical pixels.
param([int]$x1, [int]$y1, [int]$x2, [int]$y2, [int]$steps = 30)
Add-Type @"
using System; using System.Runtime.InteropServices;
public class M {
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern void mouse_event(uint f, uint dx, uint dy, uint d, UIntPtr e);
}
"@
[M]::SetProcessDPIAware() | Out-Null
[M]::SetCursorPos($x1, $y1) | Out-Null
Start-Sleep -Milliseconds 400
[M]::mouse_event(2, 0, 0, 0, [UIntPtr]::Zero)
Start-Sleep -Milliseconds 250
for ($i = 1; $i -le $steps; $i++) {
  [M]::SetCursorPos([int]($x1 + ($x2 - $x1) * $i / $steps), [int]($y1 + ($y2 - $y1) * $i / $steps)) | Out-Null
  Start-Sleep -Milliseconds 40
}
Start-Sleep -Milliseconds 500
[M]::mouse_event(4, 0, 0, 0, [UIntPtr]::Zero)
Write-Output "done"
