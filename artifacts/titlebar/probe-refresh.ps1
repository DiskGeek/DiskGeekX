<#
.SYNOPSIS
    探针：Win10 上运行时切换标题栏深浅色时，**哪一个刷新调用**能让 DWM 重新绘制非客户区。

.DESCRIPTION
    背景：`DwmSetWindowAttribute(DWMWA_USE_IMMERSIVE_DARK_MODE)` 写入成功后，
    属性读回来已经是新值（`DwmGetWindowAttribute` 立即反映），但窗口标题栏仍然
    保持旧颜色，直到窗口发生一次真实的尺寸/激活变化（实测「最大化」后才变色）。
    生产代码里补的那次 `SetWindowPos(SWP_FRAMECHANGED)` 在 Win10 19045 上不够。

    本脚本直接把应用窗口当靶子，逐个试候选刷新手段，每步截图取标题栏颜色，
    找出真正生效的那一个（顺序试，第一个让颜色翻转的就是答案）：

      A  SetWindowPos(SWP_FRAMECHANGED)                 （生产代码原本用的）
      B  RedrawWindow(RDW_FRAME|RDW_INVALIDATE|RDW_UPDATENOW|RDW_ALLCHILDREN)
      C  SetWindowPos(HWND_TOP, SWP_NOMOVE|SWP_NOSIZE|SWP_NOACTIVATE)
      D  SendMessage(WM_NCACTIVATE, FALSE) + (WM_NCACTIVATE, TRUE)
      E  客户区尺寸 ±1px 抖动后还原
      F  最大化后还原（已知能刷新，作为对照）

    结果写 refresh-probe.txt。必须用「完全权限 / 非沙箱」跑（要写 settings.json 与本目录）。
#>
[CmdletBinding()]
param(
    [string]$RepoRoot = 'E:\diskgeek',
    [string]$Exe,
    [string]$OutDir
)
$ErrorActionPreference = 'Stop'
if (-not $OutDir) { $OutDir = $PSScriptRoot }
if (-not $Exe) { $Exe = Join-Path $RepoRoot 'target\release\DiskGeekX.exe' }
$Settings = Join-Path $env:APPDATA 'SpaceLens\settings.json'
$Out = Join-Path $OutDir 'refresh-probe.txt'
$Shot = Join-Path $OutDir 'refresh-probe.png'

Add-Type -AssemblyName System.Drawing

if (-not ('RFProbe.Win32' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
using System.Text;

namespace RFProbe {
    [StructLayout(LayoutKind.Sequential)]
    public struct RECT { public int Left, Top, Right, Bottom; }

    public static class Win32 {
        public delegate bool EnumProc(IntPtr h, IntPtr l);
        public const uint SWP_NOSIZE = 0x0001;
        public const uint SWP_NOMOVE = 0x0002;
        public const uint SWP_NOZORDER = 0x0004;
        public const uint SWP_NOACTIVATE = 0x0010;
        public const uint SWP_FRAMECHANGED = 0x0020;
        public const uint SWP_NOOWNERZORDER = 0x0200;
        public const uint RDW_INVALIDATE = 0x0001;
        public const uint RDW_FRAME = 0x0400;
        public const uint RDW_ALLCHILDREN = 0x0080;
        public const uint RDW_UPDATENOW = 0x0100;
        public const uint WM_NCACTIVATE = 0x0086;
        public static readonly IntPtr HWND_TOP = IntPtr.Zero;

        [DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc cb, IntPtr l);
        [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
        [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetWindowTextLengthW(IntPtr h);
        [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
        [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
        [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr h, out RECT r);
        [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h, IntPtr after, int x, int y, int cx, int cy, uint flags);
        [DllImport("user32.dll")] public static extern bool RedrawWindow(IntPtr h, IntPtr rect, IntPtr rgn, uint flags);
        [DllImport("user32.dll")] public static extern IntPtr SendMessageW(IntPtr h, uint msg, IntPtr wp, IntPtr lp);
        [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
        [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
        [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int cmd);
        [DllImport("user32.dll")] public static extern bool SetProcessDpiAwarenessContext(IntPtr v);
        [DllImport("dwmapi.dll")] public static extern int DwmSetWindowAttribute(IntPtr h, int attr, ref int val, int cb);
        [DllImport("dwmapi.dll")] public static extern int DwmGetWindowAttribute(IntPtr h, int attr, out int val, int cb);
        [DllImport("dwmapi.dll", EntryPoint = "DwmGetWindowAttribute")] public static extern int DwmGetWindowAttributeRect(IntPtr h, int attr, out RECT rect, int cb);

        public static IntPtr FindWindowForPid(uint pid, int minWidth) {
            IntPtr best = IntPtr.Zero; long bestArea = 0;
            EnumWindows(delegate (IntPtr h, IntPtr l) {
                uint owner; GetWindowThreadProcessId(h, out owner);
                if (owner != pid) return true;
                if (GetWindowTextLengthW(h) <= 0) return true;
                RECT r; if (!GetWindowRect(h, out r)) return true;
                int w = r.Right - r.Left;
                if (w < minWidth) return true;
                long a = (long)w * (r.Bottom - r.Top);
                if (a > bestArea) { bestArea = a; best = h; }
                return true;
            }, IntPtr.Zero);
            return best;
        }

        public static bool GetVisualRect(IntPtr h, out RECT rect) {
            RECT r;
            if (DwmGetWindowAttributeRect(h, 9 /*DWMWA_EXTENDED_FRAME_BOUNDS*/, out r, Marshal.SizeOf(typeof(RECT))) == 0
                && r.Right > r.Left && r.Bottom > r.Top) { rect = r; return true; }
            return GetWindowRect(h, out rect);
        }
    }
}
'@ | Out-Null
}
try { [RFProbe.Win32]::SetProcessDpiAwarenessContext([IntPtr]::new(-4)) | Out-Null } catch { }

# ---------------------------------------------------------------- 工具
$script:lines = New-Object System.Collections.ArrayList
function W([string]$m) { Write-Host $m; [void]$script:lines.Add($m) }

function Set-Pref([string]$t) {
    $json = Get-Content $Settings -Raw | ConvertFrom-Json
    $json | Add-Member -NotePropertyName theme -NotePropertyValue $t -Force
    ($json | ConvertTo-Json -Depth 6) + "`n" | Set-Content -Path $Settings -Encoding UTF8 -NoNewline
}
function Get-AppHwnd {
    $p = Get-Process -Name DiskGeekX -ErrorAction SilentlyContinue | Select-Object -First 1
    if (-not $p) { return [IntPtr]::Zero }
    return [RFProbe.Win32]::FindWindowForPid([uint32]$p.Id, 400)
}

# 标题栏带实测色：窗口可视矩形顶部 4..22px、x∈[22%,30%]（避开图标与居中标题文字）
function Get-CaptionRgb([IntPtr]$h) {
    $r = New-Object RFProbe.RECT
    [RFProbe.Win32]::GetVisualRect($h, [ref]$r) | Out-Null
    $w = $r.Right - $r.Left; $hh = $r.Bottom - $r.Top
    $bw = [int]($w * 0.08); $bh = 18
    if ($bw -lt 4) { $bw = 4 }
    $bmp = New-Object System.Drawing.Bitmap($bw, $bh)
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    try { $g.CopyFromScreen($r.Left + [int]($w * 0.22), $r.Top + 4, 0, 0, (New-Object System.Drawing.Size($bw, $bh))) }
    finally { $g.Dispose() }
    $sr = 0; $sg = 0; $sb = 0; $n = 0
    for ($y = 0; $y -lt $bh; $y += 3) { for ($x = 0; $x -lt $bw; $x += 3) { $c = $bmp.GetPixel($x, $y); $sr += $c.R; $sg += $c.G; $sb += $c.B; $n++ } }
    $bmp.Save($Shot, [System.Drawing.Imaging.ImageFormat]::Png)
    $bmp.Dispose()
    $rr = [int]($sr / $n); $gg = [int]($sg / $n); $bb = [int]($sb / $n)
    return [pscustomobject]@{ R = $rr; G = $gg; B = $bb; Hex = ("#{0:X2}{1:X2}{2:X2}" -f $rr, $gg, $bb); Mean = [int](($rr + $gg + $bb) / 3) }
}
function Classify($c) { if ($c.Mean -ge 128) { 'LIGHT' } else { 'DARK' } }
function Sample([string]$label) {
    $h = Get-AppHwnd
    [RFProbe.Win32]::SetForegroundWindow($h) | Out-Null
    Start-Sleep -Milliseconds 350
    $d = 0
    $hr = [RFProbe.Win32]::DwmGetWindowAttribute($h, 20, [ref]$d, 4)
    $c = Get-CaptionRgb $h
    $line = ("{0,-46} caption={1} mean={2,-3} {3}  attr20: hr=0x{4:X8} dark={5}" -f $label, $c.Hex, $c.Mean, (Classify $c), $hr, $d)
    W $line
    return $c
}

# ---------------------------------------------------------------- 启动（浅色）
Get-Process -Name DiskGeekX -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
Start-Sleep -Milliseconds 400
Set-Pref 'light'
$null = Start-Process -FilePath $Exe -PassThru
Start-Sleep -Milliseconds 2000
$hwnd = Get-AppHwnd
if ($hwnd -eq [IntPtr]::Zero) { throw '找不到应用窗口' }
$wr = New-Object RFProbe.RECT
[RFProbe.Win32]::GetVisualRect($hwnd, [ref]$wr) | Out-Null
W ("# 刷新手段探针  {0}" -f (Get-Date -Format 'yyyy-MM-dd HH:mm:ss'))
W ("exe={0}" -f $Exe)
W ("hwnd=0x{0:X}  window=({1},{2})-({3},{4})" -f $hwnd.ToInt64(), $wr.Left, $wr.Top, $wr.Right, $wr.Bottom)
W ''
W '## 基准（浅色，属性=0）'
$base = Sample 'baseline(attr=0)'

W ''
W '## 写属性=1(dark)，不刷新'
$one = 1
$hr = [RFProbe.Win32]::DwmSetWindowAttribute($hwnd, 20, [ref]$one, 4)
W ("DwmSetWindowAttribute(20,1) hr=0x{0:X8}" -f $hr)
$c = Sample 'after set dark, no refresh'
$flipped = (Classify $c) -eq 'DARK'
$script:winner = if ($flipped) { 'none' } else { $null }

if (-not $flipped) {
    W ''
    W '## A: SetWindowPos(SWP_FRAMECHANGED|NOMOVE|NOSIZE|NOZORDER|NOACTIVATE)'
    [RFProbe.Win32]::SetWindowPos($hwnd, [IntPtr]::Zero, 0, 0, 0, 0,
        ([RFProbe.Win32]::SWP_NOMOVE -bor [RFProbe.Win32]::SWP_NOSIZE -bor [RFProbe.Win32]::SWP_NOZORDER -bor
            [RFProbe.Win32]::SWP_NOACTIVATE -bor [RFProbe.Win32]::SWP_FRAMECHANGED -bor [RFProbe.Win32]::SWP_NOOWNERZORDER)) | Out-Null
    $c = Sample 'A: SetWindowPos FRAMECHANGED'
    $flipped = (Classify $c) -eq 'DARK'
    if ($flipped) { $script:winner = 'A' }
}

if (-not $flipped) {
    W ''
    W '## B: RedrawWindow(RDW_FRAME|RDW_INVALIDATE|RDW_UPDATENOW|RDW_ALLCHILDREN)'
    [RFProbe.Win32]::RedrawWindow($hwnd, [IntPtr]::Zero, [IntPtr]::Zero,
        ([RFProbe.Win32]::RDW_FRAME -bor [RFProbe.Win32]::RDW_INVALIDATE -bor [RFProbe.Win32]::RDW_UPDATENOW -bor [RFProbe.Win32]::RDW_ALLCHILDREN)) | Out-Null
    $c = Sample 'B: RedrawWindow RDW_FRAME'
    $flipped = (Classify $c) -eq 'DARK'
    if ($flipped) { $script:winner = 'B' }
}

if (-not $flipped) {
    W ''
    W '## C: SetWindowPos(HWND_TOP, NOMOVE|NOSIZE|NOACTIVATE) —— 只改 z 序'
    [RFProbe.Win32]::SetWindowPos($hwnd, [RFProbe.Win32]::HWND_TOP, 0, 0, 0, 0,
        ([RFProbe.Win32]::SWP_NOMOVE -bor [RFProbe.Win32]::SWP_NOSIZE -bor [RFProbe.Win32]::SWP_NOACTIVATE)) | Out-Null
    $c = Sample 'C: SetWindowPos HWND_TOP'
    $flipped = (Classify $c) -eq 'DARK'
    if ($flipped) { $script:winner = 'C' }
}

if (-not $flipped) {
    W ''
    W '## D: WM_NCACTIVATE FALSE -> TRUE'
    [RFProbe.Win32]::SendMessageW($hwnd, [RFProbe.Win32]::WM_NCACTIVATE, [IntPtr]::Zero, [IntPtr]::Zero) | Out-Null
    Start-Sleep -Milliseconds 120
    [RFProbe.Win32]::SendMessageW($hwnd, [RFProbe.Win32]::WM_NCACTIVATE, [IntPtr]::new(1), [IntPtr]::Zero) | Out-Null
    $c = Sample 'D: WM_NCACTIVATE toggle'
    $flipped = (Classify $c) -eq 'DARK'
    if ($flipped) { $script:winner = 'D' }
}

if (-not $flipped) {
    W ''
    W '## E: 客户区宽度 ±1px 抖动后还原'
    $cr = New-Object RFProbe.RECT
    [RFProbe.Win32]::GetClientRect($hwnd, [ref]$cr) | Out-Null
    $cw = $cr.Right - $cr.Left; $ch = $cr.Bottom - $cr.Top
    $wr2 = New-Object RFProbe.RECT
    [RFProbe.Win32]::GetWindowRect($hwnd, [ref]$wr2) | Out-Null
    $frameW = ($wr2.Right - $wr2.Left) - $cw
    $frameH = ($wr2.Bottom - $wr2.Top) - $ch
    W ("client={0}x{1} frame={2}x{3}" -f $cw, $ch, $frameW, $frameH)
    [RFProbe.Win32]::SetWindowPos($hwnd, [IntPtr]::Zero, 0, 0, $cw + 1 + $frameW, $ch + $frameH,
        ([RFProbe.Win32]::SWP_NOMOVE -bor [RFProbe.Win32]::SWP_NOZORDER -bor [RFProbe.Win32]::SWP_NOACTIVATE)) | Out-Null
    Start-Sleep -Milliseconds 250
    [RFProbe.Win32]::SetWindowPos($hwnd, [IntPtr]::Zero, 0, 0, $cw + $frameW, $ch + $frameH,
        ([RFProbe.Win32]::SWP_NOMOVE -bor [RFProbe.Win32]::SWP_NOZORDER -bor [RFProbe.Win32]::SWP_NOACTIVATE)) | Out-Null
    $c = Sample 'E: client +1px then back'
    $flipped = (Classify $c) -eq 'DARK'
    if ($flipped) { $script:winner = 'E' }
}

if (-not $flipped) {
    W ''
    W '## F: 最大化后还原（对照：已知能刷新）'
    [RFProbe.Win32]::ShowWindow($hwnd, 3) | Out-Null
    Start-Sleep -Milliseconds 700
    $c = Sample 'F: maximized'
    [RFProbe.Win32]::ShowWindow($hwnd, 9) | Out-Null
    Start-Sleep -Milliseconds 500
    $c = Sample 'F: restore'
    $flipped = (Classify $c) -eq 'DARK'
    if ($flipped) { $script:winner = 'F' }
}

# ---------------------------------------------------------------- 反向（dark -> light）
W ''
W '## 反向验证：属性=0(light)，用上面生效的手段刷新'
$zero = 0
$hr = [RFProbe.Win32]::DwmSetWindowAttribute($hwnd, 20, [ref]$zero, 4)
W ("DwmSetWindowAttribute(20,0) hr=0x{0:X8}" -f $hr)
if ($script:winner -eq 'A') {
    [RFProbe.Win32]::SetWindowPos($hwnd, [IntPtr]::Zero, 0, 0, 0, 0,
        ([RFProbe.Win32]::SWP_NOMOVE -bor [RFProbe.Win32]::SWP_NOSIZE -bor [RFProbe.Win32]::SWP_NOZORDER -bor
            [RFProbe.Win32]::SWP_NOACTIVATE -bor [RFProbe.Win32]::SWP_FRAMECHANGED)) | Out-Null
}
elseif ($script:winner -eq 'B') {
    [RFProbe.Win32]::RedrawWindow($hwnd, [IntPtr]::Zero, [IntPtr]::Zero,
        ([RFProbe.Win32]::RDW_FRAME -bor [RFProbe.Win32]::RDW_INVALIDATE -bor [RFProbe.Win32]::RDW_UPDATENOW -bor [RFProbe.Win32]::RDW_ALLCHILDREN)) | Out-Null
}
elseif ($script:winner -eq 'C') {
    [RFProbe.Win32]::SetWindowPos($hwnd, [RFProbe.Win32]::HWND_TOP, 0, 0, 0, 0,
        ([RFProbe.Win32]::SWP_NOMOVE -bor [RFProbe.Win32]::SWP_NOSIZE -bor [RFProbe.Win32]::SWP_NOACTIVATE)) | Out-Null
}
elseif ($script:winner -eq 'D') {
    [RFProbe.Win32]::SendMessageW($hwnd, [RFProbe.Win32]::WM_NCACTIVATE, [IntPtr]::Zero, [IntPtr]::Zero) | Out-Null
    Start-Sleep -Milliseconds 120
    [RFProbe.Win32]::SendMessageW($hwnd, [RFProbe.Win32]::WM_NCACTIVATE, [IntPtr]::new(1), [IntPtr]::Zero) | Out-Null
}
elseif ($script:winner -eq 'E') {
    $cr = New-Object RFProbe.RECT
    [RFProbe.Win32]::GetClientRect($hwnd, [ref]$cr) | Out-Null
    $cw = $cr.Right - $cr.Left; $ch = $cr.Bottom - $cr.Top
    [RFProbe.Win32]::SetWindowPos($hwnd, [IntPtr]::Zero, 0, 0, $cw + 1, $ch,
        ([RFProbe.Win32]::SWP_NOMOVE -bor [RFProbe.Win32]::SWP_NOZORDER -bor [RFProbe.Win32]::SWP_NOACTIVATE)) | Out-Null
    Start-Sleep -Milliseconds 250
    [RFProbe.Win32]::SetWindowPos($hwnd, [IntPtr]::Zero, 0, 0, $cw, $ch,
        ([RFProbe.Win32]::SWP_NOMOVE -bor [RFProbe.Win32]::SWP_NOZORDER -bor [RFProbe.Win32]::SWP_NOACTIVATE)) | Out-Null
}
$c = Sample 'reverse -> light'
$backToLight = (Classify $c) -eq 'LIGHT'

W ''
W ("winner={0}  reverse_ok={1}" -f $script:winner, $backToLight)

Get-Process -Name DiskGeekX -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
Set-Content -Path $Out -Value ($script:lines.ToArray()) -Encoding UTF8
W ("-> {0}" -f $Out)