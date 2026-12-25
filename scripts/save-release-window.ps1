param(
    [Parameter(Mandatory)][Diagnostics.Process]$Process,
    [Parameter(Mandatory)][string]$OutFile
)
$ErrorActionPreference = 'Stop'
# Capture only the candidate window, never the runner console or desktop.
Add-Type -AssemblyName System.Drawing
Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class CandidateWindow {
    [StructLayout(LayoutKind.Sequential)] public struct Rect { public int Left, Top, Right, Bottom; }
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr hwnd, out Rect rect);
    [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr hwnd, IntPtr hdc, uint flags);
}
'@
$hwnd = $Process.MainWindowHandle
$rect = New-Object CandidateWindow+Rect
if (!$hwnd -or $Process.MainWindowTitle -ne 'Disk Geek X' -or
    ![CandidateWindow]::GetWindowRect($hwnd, [ref]$rect)) { throw 'Candidate main window unavailable.' }
$bitmap = [Drawing.Bitmap]::new(($rect.Right - $rect.Left), ($rect.Bottom - $rect.Top))
try {
    $graphics = [Drawing.Graphics]::FromImage($bitmap)
    try {
        $dc = $graphics.GetHdc()
        try {
            if (![CandidateWindow]::PrintWindow($hwnd, $dc, 2)) { throw 'Window capture failed.' }
        } finally { $graphics.ReleaseHdc($dc) }
    } finally { $graphics.Dispose() }
    $bitmap.Save($OutFile, [Drawing.Imaging.ImageFormat]::Png)
} finally { $bitmap.Dispose() }
