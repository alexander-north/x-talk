import {execFileSync} from 'node:child_process';
/** The real window's client size and position; WebDriver only knows about the web view.
 * Pass a size to resize the window first, as dragging its edge would. */
export function nativeWindow(size){
 const script=`$ErrorActionPreference='Stop'
Add-Type @'
using System;using System.Runtime.InteropServices;
public struct Box {public int Left,Top,Right,Bottom;}
public class AppWindow {
 [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
 [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr h,out Box r);
 [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h,out Box r);
 [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h,IntPtr after,int x,int y,int w,int t,uint flags);
}
'@
[void][AppWindow]::SetProcessDPIAware()
$window=(Get-Process -Id ${Number(process.env.XTALK_DIALOG_PID)}).MainWindowHandle
${size?`[void][AppWindow]::SetWindowPos($window,[IntPtr]::Zero,${size.x},${size.y},${size.width},${size.height},0x14)`:''}
$client=New-Object Box;$outer=New-Object Box
[void][AppWindow]::GetClientRect($window,[ref]$client);[void][AppWindow]::GetWindowRect($window,[ref]$outer)
@{width=$client.Right;height=$client.Bottom;x=$outer.Left;y=$outer.Top}|ConvertTo-Json -Compress`;
 return JSON.parse(execFileSync('powershell.exe',['-NoProfile','-Command',script],{encoding:'utf8',timeout:30000}));
}
