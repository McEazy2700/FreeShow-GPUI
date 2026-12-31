# The ignored desktop test supplies its own two output window handles.
param([long]$Audience, [long]$Stage)
$ErrorActionPreference = "Stop"
if ($Audience -eq 0 -or $Stage -eq 0 -or $Audience -eq $Stage) {
    throw "Two distinct output windows required"
}
Add-Type -AssemblyName System.Drawing
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class PresentationWindow {
    [StructLayout(LayoutKind.Sequential)]
    public struct Rectangle { public int left, top, right, bottom; }
    [DllImport("user32.dll")]
    public static extern bool GetClientRect(IntPtr hwnd, out Rectangle rect);
    [DllImport("user32.dll")]
    public static extern bool PrintWindow(IntPtr hwnd, IntPtr dc, uint flags);
    [DllImport("user32.dll")]
    public static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint processId);
}
'@
function Test-PresentationWindow([long]$Handle, [string]$Name) {
    $target = [IntPtr]$Handle
    [uint32]$ownerId = 0
    [void][PresentationWindow]::GetWindowThreadProcessId($target,[ref]$ownerId)
    $parent = (Get-Process -Id $PID).Parent
    if (!$parent -or $parent.Id -ne $ownerId) { throw "Unexpected output window owner" }
    $bounds = New-Object PresentationWindow+Rectangle
    if (![PresentationWindow]::GetClientRect($target,[ref]$bounds)) { throw "Missing $Name client" }
    if ($bounds.right -lt 160 -or $bounds.bottom -lt 90) { throw "Unexpected $Name dimensions" }
    $frame = [Drawing.Bitmap]::new($bounds.right,$bounds.bottom)
    try {
        for ($attempt = 0; $attempt -lt 8; $attempt++) {
            $g = [Drawing.Graphics]::FromImage($frame)
            try {
                $dc = $g.GetHdc()
                try { $painted = [PresentationWindow]::PrintWindow($target,$dc,3) }
                finally { $g.ReleaseHdc($dc) }
            } finally { $g.Dispose() }
            $frame.Save((Join-Path $PWD "windows-$Name.png"),[Drawing.Imaging.ImageFormat]::Png)
            $light = 0
            $dark = 0
            $center = 0
            for ($y = 1; $y -lt $frame.Height; $y += 3) {
                for ($x = 1; $x -lt $frame.Width; $x += 3) {
                    $c = $frame.GetPixel($x,$y)
                    if ($c.R -gt 150 -and $c.G -gt 150 -and $c.B -gt 150) {
                        $light++
                        if ($y -gt 0.3 * $frame.Height -and $y -lt 0.7 * $frame.Height) { $center++ }
                    }
                    if ($c.R -lt 110 -and $c.G -lt 110 -and $c.B -lt 110) { $dark++ }
                }
            }
            if ($painted -and $light -ge 8 -and $dark -ge 500 -and ($Name -eq "stage" -or $center -ge 8)) {
                Write-Host "::notice::Windows $Name pixels verified at $($frame.Width) x $($frame.Height). Bright $light, dark $dark"
                return
            }
            Start-Sleep -Milliseconds 200
        }
        throw "Unexpected $Name pixels. Bright $light, center $center, dark $dark"
    } finally { $frame.Dispose() }
}
Start-Sleep -Milliseconds 500
Test-PresentationWindow $Audience 'audience'
Test-PresentationWindow $Stage 'stage'
if ((Get-FileHash windows-audience.png).Hash -eq (Get-FileHash windows-stage.png).Hash) {
    throw "Expected independent audience and stage content"
}
