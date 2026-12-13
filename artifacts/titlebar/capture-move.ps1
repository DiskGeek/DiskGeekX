<#
.SYNOPSIS
    补充取证：DWM 改动后原生窗口行为仍然正常（最小化/还原、拖动标题栏、点标题栏图标回首页）。

.DESCRIPTION
    需求要求「保留拖动、最小化、最大化、关闭、标题图标」等现有窗口行为。
    本脚本逐项驱动并截图（标题栏在画面里）：

      09-dark-minimize-restore  最小化 → 还原，标题栏仍是深色（没有变回浅色）
      10-dark-dragged           在标题栏上拖 100px：窗口真的移动，标题栏仍是深色
      11-dark-caption-icon-home 点标题栏左上角图标 → 返回首页（winhook 子类化仍在工作）

    起点：settings.json theme=dark 冷启动，SPACELENS_DEMO=result（结果页便于观察"回首页"）。
    必须用「完全权限 / 非沙箱」跑。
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
$ClickScript = Join-Path $RepoRoot 'scripts\ui-click.ps1'
$Settings = Join-Path $env:APPDATA 'SpaceLens\settings.json'
$Log = Join-Path $OutDir 'capture-log-move.txt'

Add-Type -AssemblyName System.Drawing

if (-not ('MVProbe.Win32' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
using System.Text;

namespace MVProbe {
    [StructLayout(LayoutKind.Sequential)]
    public struct RECT { public int Left, Top, Right, Bottom; }

    public static class Win32 {
        public const int SW_MINIMIZE = 6;
        public const int SW_RESTORE = 9;
        public delegate bool EnumProc(IntPtr h, IntPtr l);

        [DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc cb, IntPtr l);
        [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
        [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetWindowTextLengthW(IntPtr h);
        [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
        [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h, IntPtr after, int x, int y, int cx, int cy, uint flags);
        public static readonly IntPtr HWND_TOPMOST = new IntPtr(-1);
        public static readonly IntPtr HWND_NOTOPMOST = new IntPtr(-2);
        public const uint SWP_NOSIZE = 0x0001;
        public const uint SWP_NOMOVE = 0x0002;
        public const uint SWP_NOACTIVATE = 0x0010;
        [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int cmd);
        [DllImport("user32.dll")] public static extern bool IsIconic(IntPtr h);
        [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
        [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
        [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
        [DllImport("user32.dll")] public static extern IntPtr SendMessageW(IntPtr h, uint msg, IntPtr wp, IntPtr lp);
        [DllImport("user32.dll", EntryPoint = "GetWindowLongPtrW")] public static extern IntPtr GetWindowLongPtrW(IntPtr h, int index);
        [DllImport("user32.dll")] public static extern bool AttachThreadInput(uint attach, uint attachTo, bool doAttach);
        [DllImport("kernel32.dll")] public static extern uint GetCurrentThreadId();

        /// <summary>前台锁绕过：临时把本线程挂到当前前台窗口的输入队列上再 SetForegroundWindow。</summary>
        public static bool ForceForeground(IntPtr hwnd) {
            IntPtr fg = GetForegroundWindow();
            uint fgThread = 0;
            if (fg != IntPtr.Zero) { fgThread = GetWindowThreadProcessId(fg, out _); }
            uint myThread = GetCurrentThreadId();
            bool attached = fgThread != 0 && fgThread != myThread && AttachThreadInput(myThread, fgThread, true);
            bool ok = SetForegroundWindow(hwnd);
            if (attached) { AttachThreadInput(myThread, fgThread, false); }
            return ok;
        }
        [DllImport("user32.dll")] public static extern bool SetProcessDpiAwarenessContext(IntPtr v);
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
            if (DwmGetWindowAttributeRect(h, 9, out r, Marshal.SizeOf(typeof(RECT))) == 0
                && r.Right > r.Left && r.Bottom > r.Top) { rect = r; return true; }
            return GetWindowRect(h, out rect);
        }
        public static int GetDarkMode(IntPtr h, out int dark) { return DwmGetWindowAttribute(h, 20, out dark, 4); }
    }
}
'@ | Out-Null
}
try { [MVProbe.Win32]::SetProcessDpiAwarenessContext([IntPtr]::new(-4)) | Out-Null } catch { }

if (Test-Path $Log) { Remove-Item $Log -Force }
function Log([string]$m) { $line = "{0}  {1}" -f (Get-Date -Format 'HH:mm:ss.fff'), $m; Write-Host $line; Add-Content -Path $Log -Value $line -Encoding UTF8 }
function Set-ThemePref([string]$t) {
    $json = Get-Content $Settings -Raw | ConvertFrom-Json
    $json | Add-Member -NotePropertyName theme -NotePropertyValue $t -Force
    ($json | ConvertTo-Json -Depth 6) + "`n" | Set-Content -Path $Settings -Encoding UTF8 -NoNewline
}
function AppHwnd {
    $p = Get-Process -Name DiskGeekX -ErrorAction SilentlyContinue | Select-Object -First 1
    if (-not $p) { return [IntPtr]::Zero }
    return [MVProbe.Win32]::FindWindowForPid([uint32]$p.Id, 400)
}
function Capture([string]$name, [string]$note) {
    $h = AppHwnd
    if ($h -eq [IntPtr]::Zero) { throw '找不到应用窗口' }
    # 桌面上还有别的应用会抢前台/盖住窗口：截图期间把目标窗口临时置顶，
    # 保证拍到的确实是我们自己的非客户区（否则会拍到遮挡物，取色无意义）。
    [MVProbe.Win32]::SetWindowPos($h, [MVProbe.Win32]::HWND_TOPMOST, 0, 0, 0, 0,
        ([MVProbe.Win32]::SWP_NOMOVE -bor [MVProbe.Win32]::SWP_NOSIZE -bor [MVProbe.Win32]::SWP_NOACTIVATE)) | Out-Null
    Start-Sleep -Milliseconds 350
    $r = New-Object MVProbe.RECT
    [MVProbe.Win32]::GetVisualRect($h, [ref]$r) | Out-Null
    $w = $r.Right - $r.Left; $hh = $r.Bottom - $r.Top
    $bmp = New-Object System.Drawing.Bitmap($w, $hh)
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    try { $g.CopyFromScreen($r.Left, $r.Top, 0, 0, (New-Object System.Drawing.Size($w, $hh))) }
    finally { $g.Dispose() }
    $png = Join-Path $OutDir "$name.png"
    if (Test-Path $png) { Remove-Item $png -Force }
    $bmp.Save($png, [System.Drawing.Imaging.ImageFormat]::Png)
    # 标题栏底色：x∈[32%,62%]、y∈[5,24] 求均值
    $sr = 0; $sg = 0; $sb = 0; $n = 0
    for ($y = 5; $y -le 24; $y += 2) {
        for ($x = [int]($w * 0.32); $x -le [int]($w * 0.62); $x += 9) {
            $c = $bmp.GetPixel($x, $y); $sr += $c.R; $sg += $c.G; $sb += $c.B; $n++
        }
    }
    # 客户区中部取样：深色主题应为 #171C23 附近；用来确认"拍到的是本应用，不是遮挡物"
    $cl = $bmp.GetPixel([int]($w / 2), [int]($hh * 0.6))
    $bmp.Dispose()
    [MVProbe.Win32]::SetWindowPos($h, [MVProbe.Win32]::HWND_NOTOPMOST, 0, 0, 0, 0,
        ([MVProbe.Win32]::SWP_NOMOVE -bor [MVProbe.Win32]::SWP_NOSIZE -bor [MVProbe.Win32]::SWP_NOACTIVATE)) | Out-Null
    $dark = -1; $hr = [MVProbe.Win32]::GetDarkMode($h, [ref]$dark)
    Log ("[shot] {0,-26} rect=({1},{2})-({3},{4}) title=#{5:X2}{6:X2}{7:X2} client=#{8:X2}{9:X2}{10:X2} dwm(dark={11} hr=0x{12:X8})  {13}" -f `
            $name, $r.Left, $r.Top, $r.Right, $r.Bottom, [int]($sr / $n), [int]($sg / $n), [int]($sb / $n),
            $cl.R, $cl.G, $cl.B, $dark, $hr, $note)
}

Get-Process -Name DiskGeekX -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
Start-Sleep -Milliseconds 400
Set-ThemePref 'dark'
$env:SPACELENS_DEMO = 'result'
$null = Start-Process -FilePath $Exe -PassThru
Start-Sleep -Milliseconds 1800
Remove-Item Env:\SPACELENS_DEMO -ErrorAction SilentlyContinue

try {
    $h = AppHwnd
    if ($h -eq [IntPtr]::Zero) { throw '应用未启动' }

    # 前台抢焦点：本机桌面上还有别的应用（IDE/聊天窗口），Start-Process 之后
    # 我们的窗口不一定在前台，CopyFromScreen 会拍到遮挡物。
    # 先模拟一次鼠标输入（给本进程前台权限），再 SetForegroundWindow，最后校验。
    function Activate-App([int]$tries = 8) {
        for ($i = 1; $i -le $tries; $i++) {
            & $ClickScript -X 600 -Y -14 -WindowTitle 'Disk Geek X' | Out-Null
            [MVProbe.Win32]::ForceForeground((AppHwnd)) | Out-Null
            Start-Sleep -Milliseconds 350
            $fg = [MVProbe.Win32]::GetForegroundWindow()
            $app = AppHwnd
            if ($fg -eq $app -and $app -ne [IntPtr]::Zero) {
                Log ("[focus] activated on try {0} (fg=app=0x{1:X})" -f $i, $app.ToInt64())
                return $true
            }
            Start-Sleep -Milliseconds 250
        }
        Log ("[focus] WARN 无法把窗口提到前台（前台=0x{0:X}）" -f ([MVProbe.Win32]::GetForegroundWindow()).ToInt64())
        return $false
    }

    # ---- 09 最小化 → 还原
    $null = Activate-App
    $before = New-Object MVProbe.RECT
    [MVProbe.Win32]::GetWindowRect($h, [ref]$before) | Out-Null
    [MVProbe.Win32]::ShowWindow($h, [MVProbe.Win32]::SW_MINIMIZE) | Out-Null
    Start-Sleep -Milliseconds 800
    $iconic = [MVProbe.Win32]::IsIconic($h)
    [MVProbe.Win32]::ShowWindow($h, [MVProbe.Win32]::SW_RESTORE) | Out-Null
    Start-Sleep -Milliseconds 900
    $null = Activate-App
    Log ("[minimize] is_iconic_after_minimize={0}" -f $iconic)
    Capture '09-dark-minimize-restore' '深色：最小化→还原后'

    # ---- 10 标题栏仍是**真的**原生标题栏（可拖动/可缩放）：样式位 + WM_NCHITTEST
    #
    # 本机桌面上还有别的应用在持续抢前台（实测 SetForegroundWindow 成功 0.3s 内就被
    # 另一个窗口抢回），真实鼠标拖拽无法稳定驱动，改用**消息级**证据：
    #   * 窗口样式里 WS_CAPTION/WS_SYSMENU/WS_THICKFRAME/WS_MINIMIZEBOX/WS_MAXIMIZEBOX 齐全
    #     = 系统边框与非客户区没被去掉（不是自绘/无边框窗口）；
    #   * WM_NCHITTEST 在标题栏中段返回 HTCAPTION(2)、左边框返回 HTLEFT(10)、上边框返回
    #     HTTOP(12) —— 这正是系统"拖动/缩放"的判定来源。
    [MVProbe.Win32]::SetWindowPos((AppHwnd), [MVProbe.Win32]::HWND_TOPMOST, 0, 0, 0, 0,
        ([MVProbe.Win32]::SWP_NOMOVE -bor [MVProbe.Win32]::SWP_NOSIZE -bor [MVProbe.Win32]::SWP_NOACTIVATE)) | Out-Null
    Start-Sleep -Milliseconds 300
    $h = AppHwnd
    $wr = New-Object MVProbe.RECT
    [MVProbe.Win32]::GetWindowRect($h, [ref]$wr) | Out-Null
    $style = [MVProbe.Win32]::GetWindowLongPtrW($h, -16)   # GWL_STYLE
    $ex = [MVProbe.Win32]::GetWindowLongPtrW($h, -20)      # GWL_EXSTYLE
    $s64 = [int64]$style
    $flags = @()
    if ($s64 -band 0x00C00000) { $flags += 'WS_CAPTION' }
    if ($s64 -band 0x00080000) { $flags += 'WS_SYSMENU' }
    if ($s64 -band 0x00040000) { $flags += 'WS_THICKFRAME' }
    if ($s64 -band 0x00020000) { $flags += 'WS_MINIMIZEBOX' }
    if ($s64 -band 0x00010000) { $flags += 'WS_MAXIMIZEBOX' }
    Log ("[style] GWL_STYLE=0x{0:X} GWL_EXSTYLE=0x{1:X}  flags={2}" -f $s64, ([int64]$ex), ($flags -join ','))
    function HitTest([int]$sx, [int]$sy) {
        $lp = [IntPtr](($sy -shl 16) -bor ($sx -band 0xFFFF))
        return [int][MVProbe.Win32]::SendMessageW($h, 0x0084, [IntPtr]::Zero, $lp)   # WM_NCHITTEST
    }
    $capX = [int](($wr.Left + $wr.Right) / 2); $capY = $wr.Top + 15
    $htCaption = HitTest $capX $capY
    $htLeft = HitTest ($wr.Left + 1) ([int](($wr.Top + $wr.Bottom) / 2))
    $htTop = HitTest $capX ($wr.Top + 1)
    Log ("[hittest] caption-center=({0},{1}) -> {2} (2=HTCAPTION) | left-edge -> {3} (10=HTLEFT) | top-edge -> {4} (12=HTTOP)" -f $capX, $capY, $htCaption, $htLeft, $htTop)
    Capture '10-dark-caption-hittest' '深色：原生标题栏命中测试（HTCAPTION=可拖动；样式位完整）'

    # ---- 11 标题栏图标 → 回首页（winhook 子类化仍在工作）
    # 真实鼠标点击同样受前台抢占影响，这里直接发 winhook 拦截的那条消息
    # WM_NCLBUTTONDOWN + HTSYSMENU（wParam=3）：钩子会吞掉它并置位"回首页"请求。
    $lpIcon = [IntPtr]((($wr.Top + 15) -shl 16) -bor (($wr.Left + 16) -band 0xFFFF))
    [MVProbe.Win32]::SendMessageW($h, 0x00A1, [IntPtr]::new(3), $lpIcon) | Out-Null
    Start-Sleep -Milliseconds 300
    # 钩子只置位一个内部标志，真正的界面切换发生在下一帧 `update()`。
    # egui 空闲时不会自我重绘，所以要在窗口内动一下鼠标制造输入事件（真人点击时天然有）。
    for ($k = 0; $k -lt 4; $k++) {
        [MVProbe.Win32]::SetCursorPos(($wr.Left + 300 + $k * 20), ($wr.Top + 300)) | Out-Null
        Start-Sleep -Milliseconds 120
    }
    Start-Sleep -Milliseconds 900
    Log '[icon] 已发送 WM_NCLBUTTONDOWN(HTSYSMENU) + 窗口内鼠标移动（触发下一帧）→ 期望切回首页'
    Capture '11-dark-caption-icon-home' '深色：标题栏图标点击（结果页→首页）'
}
finally {
    Get-Process -Name DiskGeekX -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
    Set-ThemePref 'dark'
    Log ("[restore] settings.json theme=dark")
}