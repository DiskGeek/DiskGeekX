<#
.SYNOPSIS
    task-titlebar 取证：Disk Geek X 原生标题栏跟随浅色/深色主题。

.DESCRIPTION
    一次跑完并留下可核对的证据：

      01 启动时浅色（settings.json theme=light）→ 整窗截图（含原生标题栏/边框）
      02 运行时点命令条主题开关（不重启）→ 深色 → 整窗截图
      03 进程重启（settings.json 已被上一步写成 dark）→ 深色 → 整窗截图
      04 运行时切回浅色 → 整窗截图
      05 运行时切到深色 + 最大化 → 整窗截图（最大化态标题栏）
      06 最大化后还原 → 整窗截图（检查没有错乱）
      07 深色 + 失焦（前台换成探针窗口）→ 截图
      08 浅色 + 失焦 → 截图
      09/10 启动时序探针：从进程启动开始每 2ms 采样 DWMWA_USE_IMMERSIVE_DARK_MODE，
         直到窗口首次可见，输出「属性先设好、窗口后显示」的时间线（证明启动不闪）

    01–04 用 `scripts\screenshot.ps1`（它会把客户区固定成 1360x840，
    外框 = DWMWA_EXTENDED_FRAME_BOUNDS，含标题栏与边框）。
    05–08 不能用它（SetClientSize 会把最大化态撤销），改用本脚本自己的
    `Capture-AppRect`：直接按窗口可视矩形 CopyFromScreen，不碰窗口尺寸。

    产出（全部落在本脚本所在目录）：
      *.png                   整窗截图
      capture-log.txt         每步的 settings.json 主题 + 应用自己的 DWM 诊断行 + 取色
      titlebar-samples.csv    每张图标题栏/边框的实测 RGB
      startup-probe-*.txt     启动时序时间线
      refresh-probe.txt       （另一个脚本）刷新手段对照
      settings.original.json  跑之前的 settings.json（结束时原样恢复）
      spacelens-titlebar-diag.app.txt / spacelens-i18n-diag.app.txt  应用诊断副本

    坐标：窗口客户区固定 1360x840（与 scripts/screenshot.ps1 口径一致）。
    命令条右侧布局（src/ui/cmdbar.rs）：Treemap 开关中心 x=1334，主题开关中心
    x = 1334-6-32 = 1296，y = 26 → 主题开关点击点 client(1296, 26)。

    必须用「完全权限 / 非沙箱」跑：要写 %APPDATA%\SpaceLens\settings.json 与本目录 PNG。

.EXAMPLE
    pwsh -NoProfile -File E:\diskgeek\artifacts\titlebar\capture-titlebar.ps1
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
$ShotScript = Join-Path $RepoRoot 'scripts\screenshot.ps1'
$ClickScript = Join-Path $RepoRoot 'scripts\ui-click.ps1'
$Settings = Join-Path $env:APPDATA 'SpaceLens\settings.json'
$Backup = Join-Path $OutDir 'settings.original.json'
$DiagDwm = Join-Path $env:TEMP 'spacelens-titlebar-diag.txt'
$DiagI18n = Join-Path $env:TEMP 'spacelens-i18n-diag.txt'
$Log = Join-Path $OutDir 'capture-log.txt'
$Csv = Join-Path $OutDir 'titlebar-samples.csv'
$ExeName = 'DiskGeekX'
$ThemeToggleX = 1296
$ThemeToggleY = 26

Add-Type -AssemblyName System.Drawing
Add-Type -AssemblyName System.Windows.Forms

if (-not ('TBProbe.Win32' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
using System.Text;

namespace TBProbe {
    [StructLayout(LayoutKind.Sequential)]
    public struct RECT { public int Left, Top, Right, Bottom; }

    public static class Win32 {
        public const int SW_MAXIMIZE = 3;
        public const int SW_RESTORE = 9;
        public const uint SWP_NOSIZE = 0x0001;
        public const uint SWP_NOZORDER = 0x0004;
        public const uint SWP_NOACTIVATE = 0x0010;

        public delegate bool EnumProc(IntPtr h, IntPtr l);

        [DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc cb, IntPtr l);
        [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
        [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetWindowTextW(IntPtr h, StringBuilder b, int n);
        [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetWindowTextLengthW(IntPtr h);
        [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
        [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
        [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int cmd);
        [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
        [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
        [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h, IntPtr after, int x, int y, int cx, int cy, uint flags);
        [DllImport("user32.dll")] public static extern bool SetProcessDpiAwarenessContext(IntPtr v);
        [DllImport("dwmapi.dll")] public static extern int DwmGetWindowAttribute(IntPtr h, int attr, out int val, int cb);
        [DllImport("dwmapi.dll", EntryPoint = "DwmGetWindowAttribute")] public static extern int DwmGetWindowAttributeRect(IntPtr h, int attr, out RECT rect, int cb);

        /// <summary>本进程最大的顶层窗口；minWidth 用来排除 winit 的 6x6 辅助窗口。</summary>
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

        /// <summary>可视外框（去掉 Win10 的不可见阴影），失败回退 GetWindowRect。</summary>
        public static bool GetVisualRect(IntPtr h, out RECT rect) {
            RECT r;
            if (DwmGetWindowAttributeRect(h, 9 /*DWMWA_EXTENDED_FRAME_BOUNDS*/, out r, Marshal.SizeOf(typeof(RECT))) == 0
                && r.Right > r.Left && r.Bottom > r.Top) { rect = r; return true; }
            return GetWindowRect(h, out rect);
        }

        /// <summary>读 DWMWA_USE_IMMERSIVE_DARK_MODE（BOOL），返回 HRESULT。</summary>
        public static int GetDarkMode(IntPtr h, out int dark) {
            return DwmGetWindowAttribute(h, 20, out dark, 4);
        }

        public static string TitleOf(IntPtr h) {
            var sb = new StringBuilder(512);
            GetWindowTextW(h, sb, sb.Capacity);
            return sb.ToString();
        }
    }
}
'@ | Out-Null
}
try { [TBProbe.Win32]::SetProcessDpiAwarenessContext([IntPtr]::new(-4)) | Out-Null } catch { }

# ---------------------------------------------------------------- 基础工具

if (Test-Path $Log) { Remove-Item $Log -Force }
function Log([string]$m) {
    $line = "{0}  {1}" -f (Get-Date -Format 'HH:mm:ss.fff'), $m
    Write-Host $line
    Add-Content -Path $Log -Value $line -Encoding UTF8
}

function Set-ThemePref([string]$t) {
    $json = if (Test-Path $Settings) { Get-Content $Settings -Raw | ConvertFrom-Json } else { New-Object psobject }
    $json | Add-Member -NotePropertyName theme -NotePropertyValue $t -Force
    ($json | ConvertTo-Json -Depth 6) + "`n" | Set-Content -Path $Settings -Encoding UTF8 -NoNewline
}
function Get-ThemePref {
    if (-not (Test-Path $Settings)) { return '<no settings.json>' }
    return (Get-Content $Settings -Raw | ConvertFrom-Json).theme
}
function DiagTail {
    if (-not (Test-Path $DiagDwm)) { return '<无 DWM 诊断文件>' }
    $last = Get-Content $DiagDwm | Select-Object -Last 1
    if (-not $last) { return '<空>' }
    return $last.Trim()
}
function AppHwnd {
    $p = Get-Process -Name $ExeName -ErrorAction SilentlyContinue | Select-Object -First 1
    if (-not $p) { return [IntPtr]::Zero }
    return [TBProbe.Win32]::FindWindowForPid([uint32]$p.Id, 400)
}
function Stop-App {
    Get-Process -Name $ExeName -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
    Start-Sleep -Milliseconds 350
}
function Start-App {
    $p = Start-Process -FilePath $Exe -PassThru
    Start-Sleep -Milliseconds 1600
    return $p
}

$script:rows = New-Object System.Collections.ArrayList

function Sample-Shot([string]$png) {
    $bmp = [System.Drawing.Bitmap]::FromFile($png)
    try {
        $w = $bmp.Width; $h = $bmp.Height
        # 标题栏带：外框 = 客户区 840 + 顶部非客户区（Win10@96DPI = 31px）+ 1px 边框。
        # 取 x∈[32%,62%]（标题文字左对齐在左上角，右侧是系统按钮，这段是空白标题栏）、
        # y∈[5,24] 求均值 —— 空白处才代表"标题栏底色"。
        $x0 = [int]($w * 0.32); $x1 = [int]($w * 0.62)
        $sr = 0; $sg = 0; $sb = 0; $n = 0
        for ($y = 5; $y -le 24; $y += 2) {
            for ($x = $x0; $x -le $x1; $x += 9) {
                $c = $bmp.GetPixel($x, $y); $sr += $c.R; $sg += $c.G; $sb += $c.B; $n++
            }
        }
        $r = [int]($sr / $n); $g = [int]($sg / $n); $b = [int]($sb / $n)
        # 边框：取左侧第 2 列（第 1 列可能落在投影边缘）
        $edge = $bmp.GetPixel(1, [int]($h * 0.5))
        return [pscustomobject]@{
            Png      = (Split-Path -Leaf $png)
            W        = $w
            H        = $h
            TitleRGB = ("#{0:X2}{1:X2}{2:X2}" -f $r, $g, $b)
            EdgeRGB  = ("#{0:X2}{1:X2}{2:X2}" -f $edge.R, $edge.G, $edge.B)
        }
    }
    finally { $bmp.Dispose() }
}

function Record([string]$name, [string]$note, [string]$png, [string]$method) {
    $s = Sample-Shot $png
    $hwnd = AppHwnd
    $dark = -1; $hr = -999
    if ($hwnd -ne [IntPtr]::Zero) { $hr = [TBProbe.Win32]::GetDarkMode($hwnd, [ref]$dark) }
    $fg = [TBProbe.Win32]::GetForegroundWindow()
    $isApp = ($hwnd -ne [IntPtr]::Zero) -and ($fg -eq $hwnd)
    $row = [pscustomobject]@{
        Shot     = $name
        Note     = $note
        Pref     = (Get-ThemePref)
        Foreground = $isApp
        DiagDwm  = (DiagTail)
        DwmAttr  = ("dark={0} hr=0x{1:X8}" -f $dark, $hr)
        TitleRGB = $s.TitleRGB
        EdgeRGB  = $s.EdgeRGB
        Size     = ("{0}x{1}" -f $s.W, $s.H)
        Method   = $method
    }
    [void]$script:rows.Add($row)
    Log ("[shot] {0,-30} pref={1,-5} fg={2,-5} title={3} edge={4} size={5,-11} {6} dwm({7})" -f `
            $name, $row.Pref, $isApp, $s.TitleRGB, $s.EdgeRGB, $row.Size, $method, $row.DwmAttr)
    Log ("       diag: {0}" -f $row.DiagDwm)
}

function Shot([string]$name, [string]$note) {
    $png = Join-Path $OutDir "$name.png"
    if (Test-Path $png) { Remove-Item $png -Force }
    $meta = & $ShotScript -Exe $Exe -Out $png -ClientSize '1360x840' `
        -WindowTitle 'Disk Geek X' -ReuseExisting -Method auto -Delay 800
    if (-not (Test-Path $png)) { throw "截图失败：$png" }
    Record $name $note $png $meta.Method
}

# 按窗口**当前**可视矩形截图（不碰尺寸），用于最大化/失焦这类不能改客户区的场景。
function Capture-AppRect([string]$name, [string]$note) {
    $h = AppHwnd
    if ($h -eq [IntPtr]::Zero) { throw '找不到应用窗口' }
    $r = New-Object TBProbe.RECT
    [TBProbe.Win32]::GetVisualRect($h, [ref]$r) | Out-Null
    $w = $r.Right - $r.Left; $hh = $r.Bottom - $r.Top
    if ($w -le 0 -or $hh -le 0) { throw "窗口矩形无效 ${w}x${hh}" }
    $bmp = New-Object System.Drawing.Bitmap($w, $hh, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    try { $g.CopyFromScreen($r.Left, $r.Top, 0, 0, (New-Object System.Drawing.Size($w, $hh))) }
    finally { $g.Dispose() }
    $png = Join-Path $OutDir "$name.png"
    if (Test-Path $png) { Remove-Item $png -Force }
    $bmp.Save($png, [System.Drawing.Imaging.ImageFormat]::Png)
    $bmp.Dispose()
    Log ("[rect] {0} window=({1},{2})-({3},{4})" -f $name, $r.Left, $r.Top, $r.Right, $r.Bottom)
    Record $name $note $png 'screen(app rect)'
}

function Click-ThemeToggle([string]$why) {
    & $ClickScript -X $ThemeToggleX -Y $ThemeToggleY -WindowTitle 'Disk Geek X' | Out-Null
    Start-Sleep -Milliseconds 550
    Log ("[click] 主题开关 @client({0},{1})  {2} -> settings.theme={3}" -f $ThemeToggleX, $ThemeToggleY, $why, (Get-ThemePref))
}

# ---------------------------------------------------------------- 现场备份

New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
if (-not (Test-Path $Backup)) { Copy-Item $Settings $Backup -Force }
Log ("[orig] settings.json = " + ((Get-Content $Backup -Raw) -replace "`r?`n", ' '))
Log ("[env] exe=$Exe  size=" + (Get-Item $Exe).Length + "  screens=" + ([System.Windows.Forms.Screen]::AllScreens | ForEach-Object { $_.Bounds.ToString() }))

try {
    # ------------------------------------------------------------ 01 启动时浅色
    Stop-App
    Remove-Item $DiagDwm -ErrorAction SilentlyContinue
    Set-ThemePref 'light'
    $null = Start-App
    Shot '01-light-startup' '启动时（settings=light），首帧后 1.6s'

    # ------------------------------------------------------------ 02 运行时 浅→深（不重启）
    Click-ThemeToggle 'light -> dark（运行时不重启）'
    Shot '02-light-to-dark-runtime' '同一进程点主题开关后 ~0.55s，未重启'

    # ------------------------------------------------------------ 03 重启后恢复
    $prefAfter = Get-ThemePref
    Stop-App
    Log ("[restart] 关闭进程；settings.json theme={0}（运行切换已持久化）" -f $prefAfter)
    $null = Start-App
    Shot '03-dark-startup-after-restart' '同一份 settings.json 重启后（深色恢复）'

    # ------------------------------------------------------------ 04 运行时 深→浅
    Click-ThemeToggle 'dark -> auto（系统 AppsUseLightTheme=1 → 界面浅色）'
    Click-ThemeToggle 'auto -> light'
    Shot '04-dark-to-light-runtime' '同一进程再点两次后，未重启'

    # ------------------------------------------------------------ 05 最大化 + 深色
    Click-ThemeToggle 'light -> dark'
    $hwnd = AppHwnd
    if ($hwnd -eq [IntPtr]::Zero) { throw '最大化前找不到窗口' }
    [TBProbe.Win32]::ShowWindow($hwnd, [TBProbe.Win32]::SW_MAXIMIZE) | Out-Null
    Start-Sleep -Milliseconds 1200
    Capture-AppRect '05-dark-maximized' '深色 + 最大化（ShowWindow SW_MAXIMIZE）'

    # ------------------------------------------------------------ 06 最大化后还原
    [TBProbe.Win32]::ShowWindow($hwnd, [TBProbe.Win32]::SW_RESTORE) | Out-Null
    Start-Sleep -Milliseconds 900
    [TBProbe.Win32]::SetForegroundWindow((AppHwnd)) | Out-Null
    Start-Sleep -Milliseconds 300
    Capture-AppRect '06-dark-restored' '深色 + 最大化后还原'

    # ------------------------------------------------------------ 07 深色失焦
    $hwnd = AppHwnd
    # 移到左上角，避免探针窗口遮挡；尺寸不动（1360x840 客户区）
    [TBProbe.Win32]::SetWindowPos($hwnd, [IntPtr]::Zero, 10, 10, 0, 0,
        ([TBProbe.Win32]::SWP_NOSIZE -bor [TBProbe.Win32]::SWP_NOZORDER)) | Out-Null
    Start-Sleep -Milliseconds 400

    function New-Overlay {
        $f = New-Object System.Windows.Forms.Form
        $f.Text = 'TitlebarProbe Overlay'
        $f.StartPosition = 'Manual'
        $f.Location = New-Object System.Drawing.Point(1500, 80)
        $f.Size = New-Object System.Drawing.Size(280, 180)
        $f.TopMost = $true
        $f.Show()
        [System.Windows.Forms.Application]::DoEvents()
        [TBProbe.Win32]::SetForegroundWindow($f.Handle) | Out-Null
        Start-Sleep -Milliseconds 600
        [System.Windows.Forms.Application]::DoEvents()
        $fg = [TBProbe.Win32]::GetForegroundWindow()
        $app = AppHwnd
        Log ("[focus] overlay=0x{0:X} foreground=0x{1:X} app=0x{2:X}  app_is_foreground={3}" -f `
                $f.Handle.ToInt64(), $fg.ToInt64(), $app.ToInt64(), ($fg -eq $app))
        return $f
    }

    $overlay = New-Overlay
    Capture-AppRect '07-dark-inactive' '深色 + 失焦（前台是探针窗口）'
    $overlay.Close()
    $overlay.Dispose()
    Start-Sleep -Milliseconds 500
    [TBProbe.Win32]::SetForegroundWindow((AppHwnd)) | Out-Null
    Start-Sleep -Milliseconds 300

    # ------------------------------------------------------------ 08 浅色失焦
    Click-ThemeToggle 'dark -> auto'
    Click-ThemeToggle 'auto -> light'
    $overlay2 = New-Overlay
    Capture-AppRect '08-light-inactive' '浅色 + 失焦（前台是探针窗口）'
    $overlay2.Close()
    $overlay2.Dispose()
    Start-Sleep -Milliseconds 400

    # ------------------------------------------------------------ 09/10 启动时序探针
    function Probe-Startup([string]$pref, [string]$name) {
        Stop-App
        Set-ThemePref $pref
        $want = if ($pref -eq 'light') { 0 } else { 1 }
        $lines = New-Object System.Collections.ArrayList
        $p = Start-Process -FilePath $Exe -PassThru
        $sw = [System.Diagnostics.Stopwatch]::StartNew()
        $firstSeen = $null; $firstWant = $null; $firstVisible = $null; $darkAtVisible = $null
        $lastVis = $null; $lastDark = $null; $lastHr = $null
        while ($sw.ElapsedMilliseconds -lt 12000) {
            $h = [TBProbe.Win32]::FindWindowForPid([uint32]$p.Id, 400)
            if ($h -ne [IntPtr]::Zero) {
                $dark = -1
                $hr = [TBProbe.Win32]::GetDarkMode($h, [ref]$dark)
                $vis = [TBProbe.Win32]::IsWindowVisible($h)
                $t = $sw.ElapsedMilliseconds
                if ($null -eq $firstSeen) { $firstSeen = $t }
                if ($null -eq $firstWant -and $hr -eq 0 -and $dark -eq $want) { $firstWant = $t }
                if ($vis -and $null -eq $firstVisible) { $firstVisible = $t; $darkAtVisible = $dark }
                if ($vis -ne $lastVis -or $dark -ne $lastDark -or $hr -ne $lastHr) {
                    [void]$lines.Add(("{0,6} ms  visible={1,-5} DwmGetWindowAttribute(20): hr=0x{2:X8} dark={3}" -f $t, $vis, $hr, $dark))
                    $lastVis = $vis; $lastDark = $dark; $lastHr = $hr
                }
                if ($vis -and ($t - $firstVisible) -gt 300) { break }
            }
            Start-Sleep -Milliseconds 2
        }
        $sw.Stop()
        try { if (-not $p.HasExited) { $p.Kill(); $p.WaitForExit(3000) | Out-Null } } catch { }
        $verdict = if (($null -ne $firstWant) -and ($null -ne $firstVisible) -and ($firstWant -le $firstVisible)) {
            'PASS 属性在窗口首次可见之前就已生效（无标题栏启动闪烁）'
        } elseif ($null -eq $firstVisible) {
            'UNKNOWN 探针在 12s 内没抓到可见窗口'
        } else {
            'CHECK 属性生效晚于首次可见，可能有一次闪烁'
        }
        $txt = @()
        $txt += "# 启动时序探针 settings.json theme=$pref（期望属性 dark=$want）"
        $txt += "进程启动 → 首次看到窗口对象（可能仍隐藏）: $firstSeen ms"
        $txt += "首次读到属性=期望值:                      $firstWant ms"
        $txt += "窗口首次可见:                            $firstVisible ms"
        $txt += "首次可见时属性值 dark=                    $darkAtVisible"
        $txt += "verdict: $verdict"
        $txt += ''
        $txt += $lines.ToArray()
        Set-Content -Path (Join-Path $OutDir "startup-probe-$name.txt") -Value $txt -Encoding UTF8
        Log ("[probe] {0}: {1}（firstWant={2}ms firstVisible={3}ms darkAtVisible={4}）" -f $name, $verdict, $firstWant, $firstVisible, $darkAtVisible)
    }

    Probe-Startup 'light' 'light'
    Probe-Startup 'dark' 'dark'
    Stop-App

    # ------------------------------------------------------------ 收尾
    Copy-Item $DiagDwm (Join-Path $OutDir 'spacelens-titlebar-diag.app.txt') -ErrorAction SilentlyContinue
    Copy-Item $DiagI18n (Join-Path $OutDir 'spacelens-i18n-diag.app.txt') -ErrorAction SilentlyContinue
    if (Test-Path $DiagDwm) {
        Log ("[diag] 应用写入的 DWM 诊断共 {0} 行" -f (Get-Content $DiagDwm).Count)
        foreach ($l in (Get-Content $DiagDwm)) { Log ("       {0}" -f $l) }
    }
}
finally {
    Get-Process -Name $ExeName -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
    if (Test-Path $Backup) {
        Copy-Item $Backup $Settings -Force
        Log ("[restore] settings.json <- {0}（theme={1}）" -f (Split-Path -Leaf $Backup), (Get-ThemePref))
    }
    if ($script:rows.Count -gt 0) {
        $script:rows | Export-Csv -Path $Csv -NoTypeInformation -Encoding UTF8
        Log ("[csv] {0} 行 -> {1}" -f $script:rows.Count, $Csv)
    }
}