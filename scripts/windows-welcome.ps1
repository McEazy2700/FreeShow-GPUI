# Run only on our disposable Windows runner against its newly started process.
param([Parameter(Mandatory = $true)][Diagnostics.Process]$Operator)
$ErrorActionPreference = 'Stop'
if ($env:RUNNER_ENVIRONMENT -ne 'github-hosted') { throw 'Disposable Windows runner required' }
Add-Type -AssemblyName System.Drawing
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class WelcomeWindow {
    [StructLayout(LayoutKind.Sequential)]
    public struct Rect { public int left, top, right, bottom; }
    [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr handle, out Rect r);
    [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr handle, IntPtr dc, uint flags);
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr handle, out uint pid);
    [DllImport("user32.dll")] public static extern bool PostMessageW(IntPtr handle, uint msg, IntPtr key, IntPtr state);
}
'@
$hwnd = $Operator.MainWindowHandle
$profileRoot = Join-Path $env:LOCALAPPDATA 'FreeShow-GPUI'
$clock = Join-Path $profileRoot 'clock.txt'
if (Test-Path $clock) { throw 'Expected a clean first launch' }
[uint32]$ownerId = 0
[void][WelcomeWindow]::GetWindowThreadProcessId($hwnd, [ref]$ownerId)
if ($Operator.HasExited -or $Operator.Id -ne $ownerId) { throw 'Unexpected window owner' }
$bounds = New-Object WelcomeWindow+Rect
if (![WelcomeWindow]::GetClientRect($hwnd, [ref]$bounds)) { throw 'No welcome window' }
$image = [Drawing.Bitmap]::new($bounds.right, $bounds.bottom)
try {
    $g = [Drawing.Graphics]::FromImage($image)
    try {
        $dc = $g.GetHdc()
        try {
            if (![WelcomeWindow]::PrintWindow($hwnd, $dc, 3)) { throw 'Cannot inspect setup dialog' }
        } finally { $g.ReleaseHdc($dc) }
    } finally { $g.Dispose() }
    $image.Save((Join-Path $PWD 'windows-welcome.png'), [Drawing.Imaging.ImageFormat]::Png)
} finally { $image.Dispose() }
# Return activates the focused Get started button. No desktop-wide input.
if ($Operator.HasExited -or ![WelcomeWindow]::PostMessageW($hwnd, 0x100, 13, 0x1c0001) -or
    ![WelcomeWindow]::PostMessageW($hwnd, 0x101, 13, 0xc01c0001)) { throw 'Could not confirm initial setup' }
for ($i = 0; $i -lt 100 -and !(Test-Path $clock); $i++) { Start-Sleep -Milliseconds 100 }
if (!(Test-Path $clock) -or (Get-Content $clock -Raw).Trim() -notin @('12','24')) {
    throw 'First launch did not save a clock setting'
}
Start-Sleep -Milliseconds 700
Write-Host '::notice::First launch confirmed with Return and saved the selected time format'
