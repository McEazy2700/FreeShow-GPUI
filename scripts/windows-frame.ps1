# Inspect only our own packaged application, with an isolated runner profile.
# No desktop/screen capture. PrintWindow asks this specific HWND to paint.
param([Parameter(Mandatory = $true)][IntPtr]$Window)
$ErrorActionPreference = "Stop"
Add-Type -AssemblyName System.Drawing
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class OperatorWindow {
    [StructLayout(LayoutKind.Sequential)]
    public struct Rectangle { public int left, top, right, bottom; }
    [DllImport("user32.dll")]
    public static extern bool GetClientRect(IntPtr hwnd, out Rectangle rect);
    [DllImport("user32.dll")]
    public static extern bool PrintWindow(IntPtr hwnd, IntPtr dc, uint flags);
}
'@
$bounds = New-Object OperatorWindow+Rectangle
if (![OperatorWindow]::GetClientRect($Window, [ref]$bounds)) { throw 'Operator client unavailable' }
if ($bounds.right -lt 640 -or $bounds.bottom -lt 400) { throw 'Unexpected operator size' }
$frame = [Drawing.Bitmap]::new($bounds.right, $bounds.bottom)
try {
    $graphics = [Drawing.Graphics]::FromImage($frame)
    try {
        $dc = $graphics.GetHdc()
        try {
            # PW_CLIENTONLY | PW_RENDERFULLCONTENT
            $painted = [OperatorWindow]::PrintWindow($Window, $dc, 3)
        } finally { $graphics.ReleaseHdc($dc) }
    } finally { $graphics.Dispose() }
    $frame.Save((Join-Path $PWD 'windows-operator.png'), [Drawing.Imaging.ImageFormat]::Png)
    $pink = 0
    $light = 0
    $dark = 0
    for ($y = 1; $y -lt $frame.Height; $y += 4) {
        for ($x = 1; $x -lt $frame.Width; $x += 4) {
            $color = $frame.GetPixel($x,$y)
            if ($color.R -gt 180 -and $color.G -lt 95 -and $color.B -gt 80) { $pink++ }
            if ($color.R -gt 170 -and $color.G -gt 170 -and $color.B -gt 170) { $light++ }
            if ($color.R -lt 95 -and $color.G -gt 16 -and $color.B -gt 20) { $dark++ }
        }
    }
    if (!$painted -or ($pink + $dark + $light) -eq 0) {
        Write-Host "::warning::PrintWindow returned no operator content. Cannot verify rendered Windows pixels on this runner."
    } elseif ($pink -lt 40 -or $light -lt 100 -or $dark -lt 1000) {
        throw "Unexpected operator content. Accent $pink, lettering $light, panels $dark"
    } else {
        Write-Host "::notice::Windows operator pixels verified at $($frame.Width) x $($frame.Height). Accent $pink, lettering $light, panels $dark"
    }
} finally { $frame.Dispose() }
