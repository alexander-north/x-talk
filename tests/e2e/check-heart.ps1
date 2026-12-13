param([int]$ProcessId, [ValidateSet('idle','recording')][string]$Phase)
$ErrorActionPreference = 'Stop'
$app = Get-Process -Id $ProcessId
if ($app.ProcessName -ne 'x-talk') { throw 'Expected the WebDriver x-talk process' }
Add-Type -AssemblyName System.Drawing
Add-Type @"
using System;
using System.Runtime.InteropServices;
public class HeartWindow {
    [DllImport("user32.dll")] public static extern IntPtr SendMessage(IntPtr hwnd, uint msg, IntPtr w, IntPtr l);
}
"@
# WM_GETICON for ICON_SMALL and ICON_BIG. A webview screenshot sees neither.
foreach ($size in 0,1) {
    $handle = [HeartWindow]::SendMessage($app.MainWindowHandle, 0x007F, [IntPtr]$size, [IntPtr]::Zero)
    if ($handle -eq [IntPtr]::Zero) { throw "Missing window icon $size during $Phase" }
    $bitmap = [Drawing.Icon]::FromHandle($handle).ToBitmap()
    try {
        $center = $bitmap.GetPixel([int]($bitmap.Width / 2), [int]($bitmap.Height / 2))
        if ($bitmap.GetPixel(0,0).A -ne 0 -or $center.A -ne 255 -or ($center.R -gt $center.B) -ne ($Phase -eq 'recording')) {
            throw "Unexpected window icon $size during $Phase"
        }
    } finally {
        $bitmap.Dispose()
    }
}
