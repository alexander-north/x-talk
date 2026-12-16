param([int]$ProcessId, [ValidateSet('idle','recording','processing','done')][string]$Phase)
$ErrorActionPreference = 'Stop'
$app = Get-Process -Id $ProcessId
if ($app.ProcessName -ne 'x-talk') { throw 'Expected the WebDriver x-talk process' }
Add-Type -AssemblyName System.Drawing
Add-Type @"
using System;
using System.Runtime.InteropServices;
public class HeartWindow {
    [DllImport("user32.dll")] public static extern IntPtr CopyIcon(IntPtr icon);
    [DllImport("user32.dll")] public static extern bool DestroyIcon(IntPtr icon);
    [DllImport("user32.dll")] public static extern IntPtr SendMessage(IntPtr hwnd, uint msg, IntPtr w, IntPtr l);
}
"@
# WM_GETICON for ICON_SMALL and ICON_BIG. A webview screenshot sees neither.
foreach ($size in 0,1) {
    # The next spinner frame can release the borrowed handle during ToBitmap.
    for ($i = 0; $i -lt 5; $i++) {
        $handle = [HeartWindow]::CopyIcon([HeartWindow]::SendMessage($app.MainWindowHandle, 0x007F, [IntPtr]$size, [IntPtr]::Zero))
        if ($handle -ne [IntPtr]::Zero) { break }
    }
    if ($handle -eq [IntPtr]::Zero) { throw "Missing window icon $size during $Phase" }
    $bitmap = $null
    try {
        $bitmap = [Drawing.Icon]::FromHandle($handle).ToBitmap()
        # Opposite halves of the spinner, and the elbow of the check mark.
        $left = $bitmap.GetPixel([int]($bitmap.Width * 52/128), [int]($bitmap.Height * 48/128))
        $right = $bitmap.GetPixel([int]($bitmap.Width * 76/128), [int]($bitmap.Height * 72/128))
        $tick = $bitmap.GetPixel([int]($bitmap.Width * 58/128), [int]($bitmap.Height * 70/128))
        $matchesPhase = switch ($Phase) {
            idle { $left.R -gt 150 -and $left.B -gt $left.R -and $right.B -gt 190 }
            recording { $left.R -gt $left.B -and $right.R -gt $right.B }
            processing { [Math]::Abs($left.G - $right.G) -gt 140 -and $left.B -gt $left.R -and $right.B -gt $right.R }
            done { $left.G -gt $left.B -and $right.G -gt $right.B -and $tick.R -gt 220 }
        }
        if ($bitmap.GetPixel(0,0).A -ne 0 -or $left.A -ne 255 -or !$matchesPhase) {
            throw "Unexpected window icon $size during $Phase ($left, $right, $tick)"
        }
    } finally {
        if ($bitmap) { $bitmap.Dispose() }
        [void][HeartWindow]::DestroyIcon($handle)
    }
}
