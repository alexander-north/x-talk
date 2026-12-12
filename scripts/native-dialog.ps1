param([Parameter(Mandatory=$true,ParameterSetName='Select')][string]$Path,[Parameter(Mandatory=$true,ParameterSetName='Cancel')][switch]$Cancel,[Parameter(Mandatory=$true,ParameterSetName='Accept')][switch]$Accept)
$ErrorActionPreference='Stop'
$app = Get-Process -Id ([int]$env:XTALK_DIALOG_PID)
if ($app.ProcessName -ne 'x-talk') { throw 'Expected the WebDriver x-talk process' }

# UI Automation can block while Explorer rebuilds the dialog between imports.
# Use the common dialog controls belonging to this WebDriver session only.
Add-Type @'
using System;using System.Text;using System.Runtime.InteropServices;
public class NativeFilePicker {
 public delegate bool EnumWindow(IntPtr h,IntPtr p);
 [DllImport("user32.dll")] public static extern bool EnumChildWindows(IntPtr h,EnumWindow cb,IntPtr p);
 [DllImport("user32.dll")] public static extern int GetDlgCtrlID(IntPtr h);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)] public static extern int GetClassName(IntPtr h,StringBuilder b,int n);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)] public static extern IntPtr SendMessage(IntPtr h,uint msg,IntPtr w,string text);
 [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h,uint msg,IntPtr w,IntPtr l);
 [DllImport("user32.dll")] public static extern bool EnumWindows(EnumWindow cb,IntPtr p);
 [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
 [DllImport("user32.dll")] public static extern bool IsWindow(IntPtr h);
 [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h,out uint pid);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)] public static extern int GetWindowText(IntPtr h,StringBuilder text,int size);
 public static IntPtr Find(uint pid) {
  IntPtr found = IntPtr.Zero;
  EnumWindows(delegate(IntPtr h,IntPtr unused) {
   uint owner;
   GetWindowThreadProcessId(h,out owner);
   if(owner != pid || !IsWindowVisible(h)) return true;
   var text = new StringBuilder(128);
   GetClassName(h,text,text.Capacity);
   if(text.ToString() != "#32770") return true;
   GetWindowText(h,text,text.Capacity);
   if(text.ToString() != "Open" && text.ToString() != "Save As") return true;
   found = h;
   return false;
  },IntPtr.Zero);
  return found;
 }
 public static IntPtr Filename(IntPtr dialog) {
  IntPtr found=IntPtr.Zero;
  EnumChildWindows(dialog,delegate(IntPtr h,IntPtr p){var b=new StringBuilder(128);GetClassName(h,b,128);if(b.ToString()=="Edit" && (GetDlgCtrlID(h)==1001 || GetDlgCtrlID(h)==1148)){found=h;return false;}return true;},IntPtr.Zero);
  return found;
 }
}
'@
$deadline = [DateTime]::UtcNow.AddSeconds(80)
$lastFailure = 'Native file dialog was not found'
while ([DateTime]::UtcNow -lt $deadline) {
    Start-Sleep -Milliseconds 150
    $handle = [NativeFilePicker]::Find($app.Id)
    if ($handle -eq [IntPtr]::Zero) { continue }
    $edit = [NativeFilePicker]::Filename($handle)
    if ($edit -eq [IntPtr]::Zero) {
        $lastFailure = 'File name input was not found'
        continue
    }
    if ($Path -and [NativeFilePicker]::SendMessage($edit,0x000C,[IntPtr]::Zero,$Path) -eq [IntPtr]::Zero) {
        throw 'Cannot set the filename'
    }
    $action = if ($Cancel) { 2 } else { 1 }
    if (![NativeFilePicker]::PostMessage($handle,0x0111,[IntPtr]$action,[IntPtr]::Zero)) {
        throw 'Cannot submit file dialog action'
    }
    while ([NativeFilePicker]::IsWindow($handle) -and [DateTime]::UtcNow -lt $deadline) {
        Start-Sleep -Milliseconds 100
    }
    if ([NativeFilePicker]::IsWindow($handle)) { throw 'The file dialog remained open' }
    exit 0
}
throw $lastFailure
