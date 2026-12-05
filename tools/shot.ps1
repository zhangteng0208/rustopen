param(
  [string]$Out = "$PSScriptRoot\..\docs\_shot.png",
  [int]$ClickX = -1,
  [int]$ClickY = -1,
  [string]$Keys = "",
  [int]$HoverX = -1,
  [int]$HoverY = -1,
  [switch]$PrintWindow,
  [int]$Wait = 600
)

Add-Type @"
using System;
using System.Runtime.InteropServices;
public class RN {
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h, IntPtr hdc, uint flags);
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int c);
  [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h, IntPtr after, int x, int y, int cx, int cy, uint flags);
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern void mouse_event(uint f, uint dx, uint dy, uint d, IntPtr e);
  [DllImport("user32.dll")] public static extern void keybd_event(byte vk, byte scan, uint flags, IntPtr extra);
  public struct RECT { public int L; public int T; public int R; public int B; }
}
"@

$app = Get-Process RustOpen -ErrorAction SilentlyContinue | Where-Object { $_.MainWindowHandle -ne 0 } | Select-Object -First 1
if (-not $app) { throw "rustopen-no-window" }
$h = $app.MainWindowHandle
[RN]::ShowWindow($h, 9) | Out-Null
# 提到最前，避免其它窗口盖在截图区域上
[RN]::SetWindowPos($h, [IntPtr]::new(-1), 0, 0, 0, 0, 0x0001 -bor 0x0002) | Out-Null
[RN]::SetForegroundWindow($h) | Out-Null
Start-Sleep -Milliseconds 400

if ($HoverX -ge 0) {
  [RN]::SetCursorPos($HoverX, $HoverY) | Out-Null
  Start-Sleep -Milliseconds 350
}

if ($ClickX -ge 0) {
  [RN]::SetCursorPos($ClickX, $ClickY) | Out-Null
  Start-Sleep -Milliseconds 120
  [RN]::mouse_event(0x0002, 0, 0, 0, [IntPtr]::Zero)
  [RN]::mouse_event(0x0004, 0, 0, 0, [IntPtr]::Zero)
  Start-Sleep -Milliseconds 450
}

if ($Keys -ne "") {
  foreach ($k in $Keys.Split(" ")) {
    $parts = $k.Split("+")
    $ch = $parts[-1]
    if ($ch.Length -eq 1 -and $ch -cmatch "^[a-z]$") { $ch = $ch.ToUpper() }
    $vk = [byte][char]$ch
    $mods = @()
    if ($parts -contains "CTRL") { $mods += 0x11 }
    if ($parts -contains "SHIFT") { $mods += 0x10 }
    if ($parts -contains "ALT") { $mods += 0x12 }
    foreach ($m in $mods) { [RN]::keybd_event($m, 0, 0, [IntPtr]::Zero) }
    [RN]::keybd_event($vk, 0, 0, [IntPtr]::Zero)
    [RN]::keybd_event($vk, 0, 2, [IntPtr]::Zero)
    foreach ($m in $mods) { [RN]::keybd_event($m, 0, 2, [IntPtr]::Zero) }
    Start-Sleep -Milliseconds 150
  }
  Start-Sleep -Milliseconds 300
}

Start-Sleep -Milliseconds $Wait
$r = New-Object RN+RECT
[RN]::GetWindowRect($h, [ref]$r) | Out-Null
Add-Type -AssemblyName System.Drawing
$w = $r.R - $r.L
$ht = $r.B - $r.T
$bmp = New-Object System.Drawing.Bitmap $w, $ht
$g = [System.Drawing.Graphics]::FromImage($bmp)
if ($PrintWindow) {
  $hdc = $g.GetHdc()
  [RN]::PrintWindow($h, $hdc, 2) | Out-Null
  $g.ReleaseHdc($hdc)
} else {
  $g.CopyFromScreen($r.L, $r.T, 0, 0, $bmp.Size)
}
$bmp.Save($Out, [System.Drawing.Imaging.ImageFormat]::Png)
$g.Dispose(); $bmp.Dispose()
[RN]::SetWindowPos($h, [IntPtr]::new(-2), 0, 0, 0, 0, 0x0001 -bor 0x0002) | Out-Null
"$Out  ${w}x${ht}  origin=$($r.L),$($r.T)"