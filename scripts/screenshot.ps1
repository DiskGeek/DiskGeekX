<#
.SYNOPSIS
    SpaceLens 截图工具：启动 EXE、等待主窗口出现、截取窗口区域并保存 PNG。

.DESCRIPTION
    提供稳定的窗口截图能力（视觉回归用）。

    要点：
      * DPI 感知：进程启动前调用 SetProcessDpiAwarenessContext(PER_MONITOR_AWARE_V2)，
        保证 CopyFromScreen 的坐标是物理像素，与 GetWindowRect 一致（否则 125%/150% 缩放下会截偏）。
      * 窗口定位：优先 DwmGetWindowAttribute(DWMWA_EXTENDED_FRAME_BOUNDS)（去掉 Win10 的不可见边框），
        回退 GetWindowRect。
      * 截图方式：默认先 CopyFromScreen（需要窗口在前台且未被遮挡），
        若检测到画面为空（全黑/全白，常见于独占或遮挡）则自动回退 PrintWindow(PW_RENDERFULLCONTENT)。
      * 可用 -ClientSize 把客户区强制设为 1360x840（视觉基线要求的尺寸）。

    环境变量不跨 pwsh 进程保留，本脚本自带 cargo 环境加载（仅在需要构建时）。

.PARAMETER Exe
    目标 EXE 路径。相对路径按仓库根解析。默认 target\debug\DiskGeekX.exe。

.PARAMETER Out
    输出 PNG 路径。相对路径按仓库根解析。默认 screens\disk-gx-<时间戳>.png。
    目录不存在会自动创建。

.PARAMETER WaitSeconds
    等待主窗口出现的最长秒数（默认 20）。超时抛错并给出诊断信息。

.PARAMETER WindowTitle
    窗口标题**前缀**（默认 `Disk Geek X`）。实际标题形如 `Disk Geek X`，版本号只在
    应用内「关于」页展示；脚本按前缀匹配，因此换版本不用改这里。前缀也匹配不到时
    退回按 PID 找可见顶层窗口。

.PARAMETER ClientSize
    形如 "1360x840"。给出时在截图前用 SetWindowPos 调整客户区到该像素尺寸（DPI 感知）。

.PARAMETER Method
    auto（默认）| screen | printwindow。

.PARAMETER Delay
    窗口就绪后、截图前的等待毫秒数（默认 500），用于等首帧渲染完成。

.PARAMETER KeepRunning
    截图后不结束进程（便于连续截多张）。默认截图后结束由本脚本启动的进程。

.PARAMETER ReuseExisting
    若已有同路径 EXE 的进程在运行，则复用而不新启动（常与 -KeepRunning 搭配）。

.PARAMETER Build
    强制先构建（cargo build；若 -Exe 在 target\release 下则 cargo build --release）。

.PARAMETER RepoRoot
    仓库根目录，默认取本脚本上一级目录。

.EXAMPLE
    .\scripts\screenshot.ps1 -Out screens\home.png

.EXAMPLE
    .\scripts\screenshot.ps1 -Exe target\release\DiskGeekX.exe -ClientSize 1360x840 `
        -Out screens\result.png -KeepRunning

.OUTPUTS
    PSCustomObject：Exe / Pid / Title / Method / X / Y / Width / Height / Dpi / Out / Bytes
#>
[CmdletBinding()]
param(
    [string]$Exe = 'target\debug\DiskGeekX.exe',
    [string]$Out,
    [int]$WaitSeconds = 20,
    [string]$WindowTitle = 'Disk Geek X',
    [string]$ClientSize,
    [ValidateSet('auto', 'screen', 'printwindow')]
    [string]$Method = 'auto',
    [int]$Delay = 500,
    [switch]$KeepRunning,
    [switch]$ReuseExisting,
    [switch]$Build,
    [string]$RepoRoot
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version 3.0

# ---------------------------------------------------------------- 路径与前置
if (-not $RepoRoot) { $RepoRoot = Split-Path -Parent $PSScriptRoot }
if (-not (Test-Path -LiteralPath $RepoRoot)) { throw "仓库根不存在：$RepoRoot" }

function Resolve-RepoPath([string]$p) {
    if ([System.IO.Path]::IsPathRooted($p)) { return [System.IO.Path]::GetFullPath($p) }
    return [System.IO.Path]::GetFullPath((Join-Path $RepoRoot $p))
}

$ExeFull = Resolve-RepoPath $Exe
if (-not $Out) {
    $Out = Join-Path 'screens' ('disk-gx-{0}.png' -f (Get-Date -Format 'yyyyMMdd-HHmmss'))
}
$OutFull = Resolve-RepoPath $Out
$OutDir = Split-Path -Parent $OutFull
if (-not (Test-Path -LiteralPath $OutDir)) { New-Item -ItemType Directory -Path $OutDir -Force | Out-Null }

Add-Type -AssemblyName System.Drawing

# ---------------------------------------------------------------- Win32 互操作
if (-not ('SlShot.Win32' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Text;

namespace SlShot {
    [StructLayout(LayoutKind.Sequential)]
    public struct RECT { public int Left, Top, Right, Bottom; }

    [StructLayout(LayoutKind.Sequential)]
    public struct POINT { public int X, Y; }

    public static class Win32 {
        public const int DWMWA_EXTENDED_FRAME_BOUNDS = 9;
        public static readonly IntPtr DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2 = new IntPtr(-4);
        public const uint PW_RENDERFULLCONTENT = 2;
        public const uint SWP_NOSIZE = 0x0001;
        public const uint SWP_NOMOVE = 0x0002;
        public const uint SWP_NOZORDER = 0x0004;
        public const uint SWP_NOACTIVATE = 0x0010;
        public const uint SWP_FRAMECHANGED = 0x0020;
        public const int SW_RESTORE = 9;

        [DllImport("user32.dll", SetLastError = true)]
        public static extern bool SetProcessDpiAwarenessContext(IntPtr value);
        [DllImport("user32.dll", SetLastError = true)]
        public static extern bool SetProcessDPIAware();
        [DllImport("user32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
        public static extern IntPtr FindWindowW(string lpClassName, string lpWindowName);

        /// <summary>按标题找窗口。注意：PowerShell 的 $null 会marshal成空串，
        /// 必须经此包装以传真正的 NULL class，否则 FindWindow 永远失败。
        ///
        /// 标题不再带版本号（`Disk Geek X`）；仍按前缀匹配以兼容演示后缀。
        /// 因此这里同时提供**前缀匹配**：传入 `-WindowTitle "Disk Geek X"` 也能命中，
        /// 避免每发一版都要改脚本。</summary>
        public static IntPtr FindWindowByPrefix(string prefix) {
            IntPtr found = IntPtr.Zero;
            EnumWindows(delegate (IntPtr h, IntPtr l) {
                if (!IsWindowVisible(h)) return true;
                var sb = new StringBuilder(512);
                if (GetWindowTextW(h, sb, 512) <= 0) return true;
                if (sb.ToString().StartsWith(prefix, StringComparison.Ordinal)) {
                    found = h;
                    return false;
                }
                return true;
            }, IntPtr.Zero);
            return found;
        }
        [DllImport("user32.dll")]
        public static extern bool GetWindowRect(IntPtr hWnd, out RECT rect);
        [DllImport("user32.dll")]
        public static extern bool GetClientRect(IntPtr hWnd, out RECT rect);
        [DllImport("user32.dll")]
        public static extern bool ClientToScreen(IntPtr hWnd, ref POINT pt);
        [DllImport("user32.dll")]
        public static extern bool PrintWindow(IntPtr hWnd, IntPtr hdc, uint flags);
        [DllImport("user32.dll")]
        public static extern bool SetForegroundWindow(IntPtr hWnd);
        [DllImport("user32.dll")]
        public static extern bool ShowWindow(IntPtr hWnd, int nCmdShow);
        [DllImport("user32.dll")]
        public static extern bool IsIconic(IntPtr hWnd);
        [DllImport("user32.dll")]
        public static extern bool IsWindowVisible(IntPtr hWnd);
        [DllImport("user32.dll")]
        public static extern bool SetWindowPos(IntPtr hWnd, IntPtr after, int x, int y, int cx, int cy, uint flags);
        [DllImport("user32.dll")]
        public static extern uint GetDpiForWindow(IntPtr hWnd);
        [DllImport("dwmapi.dll")]
        public static extern int DwmGetWindowAttribute(IntPtr hWnd, int attr, out RECT rect, int size);

        public delegate bool EnumWindowsProc(IntPtr hWnd, IntPtr lParam);
        [DllImport("user32.dll")]
        public static extern bool EnumWindows(EnumWindowsProc cb, IntPtr lParam);
        [DllImport("user32.dll", SetLastError = true)]
        public static extern uint GetWindowThreadProcessId(IntPtr hWnd, out uint pid);
        [DllImport("user32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
        public static extern int GetWindowTextW(IntPtr hWnd, StringBuilder buf, int maxCount);
        [DllImport("user32.dll", CharSet = CharSet.Unicode)]
        public static extern int GetClassNameW(IntPtr hWnd, StringBuilder buf, int maxCount);

        /// <summary>按 PID 找该进程最大的可见顶层窗口。
        /// 不能依赖 Process.MainWindowHandle：winit 会创建一个 6x6 的
        /// "Winit Thread Event Target" 辅助窗口，它可能被 .NET 当成主窗口。</summary>
        public static IntPtr FindTopWindowForPid(uint pid) {
            IntPtr best = IntPtr.Zero;
            long bestArea = 0;
            EnumWindows(delegate (IntPtr h, IntPtr l) {
                uint owner;
                GetWindowThreadProcessId(h, out owner);
                if (owner != pid) return true;
                if (!IsWindowVisible(h)) return true;
                if (GetWindowTextW(h, new StringBuilder(512), 512) <= 0) return true;
                RECT r;
                if (!GetWindowRect(h, out r)) return true;
                long area = (long)(r.Right - r.Left) * (r.Bottom - r.Top);
                if (area > bestArea) { bestArea = area; best = h; }
                return true;
            }, IntPtr.Zero);
            return best;
        }

        /// <summary>DPI 感知的客户区换算：设置客户区像素尺寸。</summary>
        public static bool SetClientSize(IntPtr hWnd, int clientW, int clientH) {
            RECT wr, cr;
            if (!GetWindowRect(hWnd, out wr)) return false;
            if (!GetClientRect(hWnd, out cr)) return false;
            int frameW = (wr.Right - wr.Left) - (cr.Right - cr.Left);
            int frameH = (wr.Bottom - wr.Top) - (cr.Bottom - cr.Top);
            int totalW = clientW + frameW;
            int totalH = clientH + frameH;
            return SetWindowPos(hWnd, IntPtr.Zero, 0, 0, totalW, totalH,
                SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
        }

        [StructLayout(LayoutKind.Sequential)]
        public struct MONITORINFO {
            public int cbSize;
            public RECT rcMonitor;
            public RECT rcWork;
            public uint dwFlags;
        }
        [DllImport("user32.dll")]
        public static extern IntPtr MonitorFromWindow(IntPtr hWnd, uint flags);
        [DllImport("user32.dll")]
        public static extern bool GetMonitorInfoW(IntPtr hMonitor, ref MONITORINFO mi);

        public const uint MONITOR_DEFAULTTONEAREST = 2;

        /// <summary>取窗口所在显示器的工作区（已扣掉任务栏）。</summary>
        public static bool GetWorkArea(IntPtr hWnd, out RECT work) {
            work = new RECT();
            IntPtr mon = MonitorFromWindow(hWnd, MONITOR_DEFAULTTONEAREST);
            if (mon == IntPtr.Zero) return false;
            var mi = new MONITORINFO();
            mi.cbSize = Marshal.SizeOf(typeof(MONITORINFO));
            if (!GetMonitorInfoW(mon, ref mi)) return false;
            work = mi.rcWork;
            return true;
        }

        /// <summary>把窗口整体移入工作区（不改大小），避免截图把任务栏拍进来。</summary>
        public static bool FitIntoWorkArea(IntPtr hWnd) {
            RECT work, wr;
            if (!GetWorkArea(hWnd, out work)) return false;
            if (!GetWindowRect(hWnd, out wr)) return false;
            int w = wr.Right - wr.Left;
            int h = wr.Bottom - wr.Top;
            int x = wr.Left, y = wr.Top;
            if (x + w > work.Right) x = work.Right - w;
            if (y + h > work.Bottom) y = work.Bottom - h;
            if (x < work.Left) x = work.Left;
            if (y < work.Top) y = work.Top;
            if (x == wr.Left && y == wr.Top) return true;
            return SetWindowPos(hWnd, IntPtr.Zero, x, y, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
        }

        /// <summary>可视外框（去掉 Win10 不可见的阴影边框）；失败回退 GetWindowRect。</summary>
        public static bool GetVisualRect(IntPtr hWnd, out RECT rect) {
            RECT r;
            if (DwmGetWindowAttribute(hWnd, DWMWA_EXTENDED_FRAME_BOUNDS, out r, Marshal.SizeOf(typeof(RECT))) == 0
                && r.Right > r.Left && r.Bottom > r.Top) {
                rect = r;
                return true;
            }
            return GetWindowRect(hWnd, out rect);
        }

        public static string TitleOf(IntPtr hWnd) {
            var sb = new StringBuilder(512);
            GetWindowTextW(hWnd, sb, sb.Capacity);
            return sb.ToString();
        }
    }
}
'@ -ReferencedAssemblies System.Drawing | Out-Null
}

# DPI 感知：必须在任何窗口坐标 API 之前调用；已设置过则失败无妨。
try { [SlShot.Win32]::SetProcessDpiAwarenessContext([SlShot.Win32]::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) | Out-Null }
catch { try { [SlShot.Win32]::SetProcessDPIAware() | Out-Null } catch { } }
try { [SlShot.Win32]::SetProcessDPIAware() | Out-Null } catch { }   # 老系统兜底，重复调用无害

# ---------------------------------------------------------------- 构建（按需）
$needBuild = $Build -or (-not (Test-Path -LiteralPath $ExeFull))
if ($needBuild) {
    $envScript = Join-Path $RepoRoot 'scripts\env.ps1'
    if (-not (Test-Path -LiteralPath $envScript)) { throw "缺少 $envScript，无法构建" }
    Write-Host "[build] 加载工具链并构建：$Exe" -ForegroundColor Cyan
    . $envScript
    $cargoArgs = @('build')
    if ($Exe -match '[\\/]release[\\/]') { $cargoArgs += '--release' }
    & cargo @cargoArgs 2>&1 | ForEach-Object { Write-Host "  $_" }
    if ($LASTEXITCODE -ne 0) { throw "cargo build 失败（exit $LASTEXITCODE），先修复构建再截图" }
    if (-not (Test-Path -LiteralPath $ExeFull)) { throw "构建后仍未找到 EXE：$ExeFull" }
}

# ---------------------------------------------------------------- 启动或复用进程
$proc = $null
if ($ReuseExisting) {
    $proc = Get-Process -Name ([System.IO.Path]::GetFileNameWithoutExtension($ExeFull)) -ErrorAction SilentlyContinue |
        Where-Object { $_.Path -eq $ExeFull } | Select-Object -First 1
}

$startedHere = $false
if (-not $proc) {
    Write-Host "[start] $ExeFull" -ForegroundColor Cyan
    $proc = Start-Process -FilePath $ExeFull -PassThru
    $startedHere = $true
}

# ---------------------------------------------------------------- 等待主窗口
$hwnd = [IntPtr]::Zero
$deadline = (Get-Date).AddSeconds($WaitSeconds)
while ((Get-Date) -lt $deadline) {
    if ($proc.HasExited) {
        throw ("EXE 已退出（ExitCode={0}），未能截图。通常说明启动即崩溃；请先在控制台直接运行 {1} 查看报错。" -f $proc.ExitCode, $ExeFull)
    }

    $hwnd = [SlShot.Win32]::FindWindowByPrefix($WindowTitle)
    if ($hwnd -eq [IntPtr]::Zero) {
        try { $hwnd = [SlShot.Win32]::FindTopWindowForPid([uint32]$proc.Id) } catch { $hwnd = [IntPtr]::Zero }
    }
    if ($hwnd -ne [IntPtr]::Zero) { break }
    Start-Sleep -Milliseconds 120
}

if ($hwnd -eq [IntPtr]::Zero) {
    $titles = @()
    try {
        $titles = Get-Process -Id $proc.Id -ErrorAction SilentlyContinue |
            Select-Object -ExpandProperty MainWindowTitle -ErrorAction SilentlyContinue
    } catch { }
    throw ("等待 {0}s 仍未找到窗口（标题 '{1}'，PID={2}）。诊断：进程存活={3}，主窗口标题={4}。" -f `
            $WaitSeconds, $WindowTitle, $proc.Id, (-not $proc.HasExited), (($titles -join '|') -replace '^$', '<空>'))
}

$title = [SlShot.Win32]::TitleOf($hwnd)

# ---------------------------------------------------------------- 前置整形
if ([SlShot.Win32]::IsIconic($hwnd)) { [SlShot.Win32]::ShowWindow($hwnd, [SlShot.Win32]::SW_RESTORE) | Out-Null; Start-Sleep -Milliseconds 250 }

if ($ClientSize) {
    if ($ClientSize -notmatch '^\s*(\d+)\s*[xX*]\s*(\d+)\s*$') { throw "ClientSize 格式应为 WxH，例如 1360x840" }
    $cw = [int]$Matches[1]; $ch = [int]$Matches[2]
    [SlShot.Win32]::SetClientSize($hwnd, $cw, $ch) | Out-Null
    Start-Sleep -Milliseconds 350
}

# 把窗口整体移进显示器工作区：否则窗口底部会被任务栏压住，CopyFromScreen 会把任务栏拍进图里
# （状态栏 28px 需要可见，被任务栏盖住就没法判定）
if ([SlShot.Win32]::FitIntoWorkArea($hwnd)) { Start-Sleep -Milliseconds 200 }

# 提到前台（CopyFromScreen 需要窗口可见且未被遮挡）
[SlShot.Win32]::SetForegroundWindow($hwnd) | Out-Null
Start-Sleep -Milliseconds $Delay

$dpi = 0
try { $dpi = [SlShot.Win32]::GetDpiForWindow($hwnd) } catch { $dpi = 0 }

# ---------------------------------------------------------------- 截图
function Test-BlankBitmap([System.Drawing.Bitmap]$bmp) {
    # 采样 9x9 网格；颜色种类 <= 2 且都接近纯黑/纯白 -> 视为空白（典型：被遮挡或独占全屏）
    $colors = New-Object 'System.Collections.Generic.HashSet[int]'
    $xs = 0, ([int]($bmp.Width / 4)), ([int]($bmp.Width / 2)), ([int]($bmp.Width * 3 / 4)), ($bmp.Width - 1)
    $ys = 0, ([int]($bmp.Height / 4)), ([int]($bmp.Height / 2)), ([int]($bmp.Height * 3 / 4)), ($bmp.Height - 1)
    foreach ($y in $ys) {
        foreach ($x in $xs) {
            if ($x -lt 0 -or $y -lt 0 -or $x -ge $bmp.Width -or $y -ge $bmp.Height) { continue }
            $null = $colors.Add($bmp.GetPixel($x, $y).ToArgb())
        }
    }
    return ($colors.Count -le 2)
}

function Capture-Screen($rect) {
    $w = $rect.Right - $rect.Left
    $h = $rect.Bottom - $rect.Top
    if ($w -le 0 -or $h -le 0) { throw "窗口矩形无效：${w}x${h}" }
    $bmp = New-Object System.Drawing.Bitmap($w, $h, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    try { $g.CopyFromScreen($rect.Left, $rect.Top, 0, 0, (New-Object System.Drawing.Size($w, $h))) }
    finally { $g.Dispose() }
    return $bmp
}

function Capture-PrintWindow($hwndHandle, $rect) {
    $w = $rect.Right - $rect.Left
    $h = $rect.Bottom - $rect.Top
    if ($w -le 0 -or $h -le 0) { throw "窗口矩形无效：${w}x${h}" }
    $bmp = New-Object System.Drawing.Bitmap($w, $h, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $hdc = $g.GetHdc()
    try {
        $ok = [SlShot.Win32]::PrintWindow($hwndHandle, $hdc, [SlShot.Win32]::PW_RENDERFULLCONTENT)
    }
    finally {
        $g.ReleaseHdc($hdc)
        $g.Dispose()
    }
    if (-not $ok) { throw "PrintWindow 调用失败（窗口可能已销毁）" }
    return $bmp
}

$rect = New-Object SlShot.RECT
[SlShot.Win32]::GetVisualRect($hwnd, [ref]$rect) | Out-Null

$used = $Method
$bmp = $null
if ($Method -eq 'screen' -or $Method -eq 'auto') {
    $bmp = Capture-Screen $rect
    if (Test-BlankBitmap $bmp) {
        if ($Method -eq 'auto') {
            Write-Host "[warn] 屏幕截图疑似空白（窗口被遮挡？），回退 PrintWindow(PW_RENDERFULLCONTENT)" -ForegroundColor Yellow
            $bmp.Dispose()
            $bmp = Capture-PrintWindow $hwnd $rect
            $used = 'printwindow'
        } else {
            Write-Host "[warn] 屏幕截图疑似空白；窗口可能被其他窗口遮挡" -ForegroundColor Yellow
        }
    }
} else {
    $bmp = Capture-PrintWindow $hwnd $rect
    $used = 'printwindow'
}

try {
    $bmp.Save($OutFull, [System.Drawing.Imaging.ImageFormat]::Png)
}
finally {
    $w = $bmp.Width; $h = $bmp.Height
    $bmp.Dispose()
}

$size = (Get-Item -LiteralPath $OutFull).Length

# 客户区尺寸（默认要求 1360x840；这里报告实得值供核对）
$cr = New-Object SlShot.RECT
[SlShot.Win32]::GetClientRect($hwnd, [ref]$cr) | Out-Null
$clientW = $cr.Right - $cr.Left
$clientH = $cr.Bottom - $cr.Top
if ($ClientSize -and ($clientW -ne $cw -or $clientH -ne $ch)) {
    Write-Host ("[warn] 客户区要求 {0}x{1}，实得 {2}x{3}（窗口管理器的非客户区换算可能受限）" -f $cw, $ch, $clientW, $clientH) -ForegroundColor Yellow
}

Write-Host ("[ok] {0}  {1}x{2}  {3} bytes  method={4}  client={5}x{6}" -f $OutFull, $w, $h, $size, $used, $clientW, $clientH) -ForegroundColor Green

# ---------------------------------------------------------------- 收尾
if ($startedHere -and -not $KeepRunning) {
    try {
        if (-not $proc.HasExited) { $proc.Kill(); $proc.WaitForExit(3000) | Out-Null }
    } catch { Write-Warning "结束进程失败：$($_.Exception.Message)" }
}

[PSCustomObject]@{
    Exe          = $ExeFull
    Pid          = $proc.Id
    Title        = $title
    Method       = $used
    X            = $rect.Left
    Y            = $rect.Top
    Width        = $w
    Height       = $h
    ClientWidth  = $clientW
    ClientHeight = $clientH
    Dpi          = $dpi
    Out          = $OutFull
    Bytes        = $size
}
