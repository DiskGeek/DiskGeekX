<#
.SYNOPSIS
    GUI 输入模拟：在 SpaceLens 窗口的**客户区坐标**上点击 / 双击 / 右键 / 发按键。

.DESCRIPTION
    提供可重复的输入驱动（截图与交互回归），避免「只能靠人点」。
    坐标一律用**客户区像素**（与 `scripts/screenshot.ps1 -ClientSize 1360x840` 的口径一致），
    脚本内部用 `ClientToScreen` 换算成屏幕坐标，因此 DPI 缩放与窗口位置都不影响调用方。

    实现要点：
      * `SetProcessDpiAwarenessContext(PER_MONITOR_AWARE_V2)`：与截图脚本同口径，否则高 DPI 下点偏；
      * 找窗口：先按标题 `FindWindowByTitle`，再按 PID 取最大可见窗口（避免 winit 的 6x6 辅助窗口）；
      * 输入：`SetCursorPos` + `mouse_event`（左/右/双击）+ `keybd_event`；
      * 点击后 `SetForegroundWindow` 保证窗口在前台（egui 需要真实焦点才能响应）。

.PARAMETER X / Y
    客户区坐标（像素）。
.PARAMETER Button
    left（默认）| right。
.PARAMETER Double
    双击。
.PARAMETER Keys
    发送的按键（如 `{F5}`、`{ESC}`、`^c`），语法同 `[System.Windows.Forms.SendKeys]`；
    不必用 `-X/-Y` 时也可单独发键。

.PARAMETER WindowTitle
    默认 `Disk Geek X`（按前缀匹配，标题实际带版本号）。

.EXAMPLE
    # 点首页第 1 张磁盘卡片（1360x840 客户区下的 C: 卡片中心）
    .\scripts\ui-click.ps1 -X 158 -Y 190
.EXAMPLE
    # 右键结果表第一行
    .\scripts\ui-click.ps1 -X 400 -Y 110 -Button right
.EXAMPLE
    # 发 F5 重新扫描
    .\scripts\ui-click.ps1 -Keys '{F5}'
#>
[CmdletBinding()]
param(
    [int]$X = -1,
    [int]$Y = -1,
    [ValidateSet('left', 'right')][string]$Button = 'left',
    [switch]$Double,
    [string]$Keys = '',
    [string]$Text = '',
    [int]$DragToX = -1,
    [int]$DragToY = -1,
    [string]$WindowTitle = 'Disk Geek X',
    [int]$WaitMs = 220
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version 3.0

if (-not ('SlInput.Win32' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Text;

namespace SlInput {
    [StructLayout(LayoutKind.Sequential)]
    public struct RECT { public int Left, Top, Right, Bottom; }
    [StructLayout(LayoutKind.Sequential)]
    public struct POINT { public int X, Y; }

    public static class Win32 {
        public static readonly IntPtr DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2 = new IntPtr(-4);
        public const uint MOUSEEVENTF_LEFTDOWN = 0x0002;
        public const uint MOUSEEVENTF_LEFTUP = 0x0004;
        public const uint MOUSEEVENTF_RIGHTDOWN = 0x0008;
        public const uint MOUSEEVENTF_RIGHTUP = 0x0010;
        public const uint KEYEVENTF_KEYUP = 0x0002;

        [DllImport("user32.dll", SetLastError = true)]
        public static extern bool SetProcessDpiAwarenessContext(IntPtr v);
        [DllImport("user32.dll", SetLastError = true)]
        public static extern bool SetProcessDPIAware();
        [DllImport("user32.dll", CharSet = CharSet.Unicode)]
        public static extern IntPtr FindWindowW(string cls, string title);
        public static IntPtr FindWindowByTitle(string t) { return FindWindowW(null, t); }

        /// <summary>按标题**前缀**找窗口（标题形如 `Disk Geek X (0.3.2)`，含版本号）。</summary>
        public static IntPtr FindWindowByPrefix(string prefix) {
            IntPtr found = IntPtr.Zero;
            EnumWindows(delegate (IntPtr h, IntPtr l) {
                if (!IsWindowVisible(h)) return true;
                var sb = new StringBuilder(512);
                if (GetWindowTextW(h, sb, 512) <= 0) return true;
                if (sb.ToString().StartsWith(prefix, StringComparison.Ordinal)) { found = h; return false; }
                return true;
            }, IntPtr.Zero);
            return found;
        }
        [DllImport("user32.dll")] public static extern bool ClientToScreen(IntPtr h, ref POINT p);
        [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
        [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
        [DllImport("user32.dll")] public static extern void mouse_event(uint flags, int dx, int dy, uint data, UIntPtr extra);
        [DllImport("user32.dll")] public static extern void keybd_event(byte vk, byte scan, uint flags, UIntPtr extra);
        [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
        [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
        public delegate bool EnumProc(IntPtr h, IntPtr l);
        [DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc cb, IntPtr l);
        [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
        [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetWindowTextW(IntPtr h, StringBuilder b, int n);
        [DllImport("user32.dll")] public static extern byte VkKeyScan(char ch);
        [DllImport("user32.dll")] public static extern int MapVirtualKey(uint code, uint mapType);
        [DllImport("user32.dll", CharSet = CharSet.Unicode)]
        public static extern bool PostMessageW(IntPtr hWnd, uint msg, IntPtr wParam, IntPtr lParam);
[StructLayout(LayoutKind.Sequential)]
        public struct KEYBDINPUT { public ushort wVk; public ushort wScan; public uint dwFlags; public uint time; public IntPtr dwExtraInfo; }
        // 注意：Win32 的 INPUT 在 x64 上是 40 字节（union 以 MOUSEINPUT 的最大尺寸对齐）。
        // 只声明 { uint type; KEYBDINPUT ki; } 时 Marshal.SizeOf = 32，cbSize 不匹配会让
        // SendInput 直接返回 0（静默失败）。加一个 ulong 填充补齐到 40 字节。
        [StructLayout(LayoutKind.Sequential)]
        public struct INPUT { public uint type; public KEYBDINPUT ki; public ulong _pad; }
        [DllImport("user32.dll", SetLastError = true)]
        public static extern uint SendInput(uint nInputs, INPUT[] pInputs, int cbSize);

        /// <summary>以 KEYEVENTF_UNICODE 注入文本：不经过输入法，也不需要键盘布局。</summary>
        public static uint SendUnicode(string text) {
            uint sent = 0;
            int size = Marshal.SizeOf(typeof(INPUT));
            foreach (char ch in text) {
                var down = new INPUT(); down.type = 1; down.ki.wScan = ch; down.ki.dwFlags = 0x0004;   // KEYEVENTF_UNICODE
                var up = new INPUT(); up.type = 1; up.ki.wScan = ch; up.ki.dwFlags = 0x0004 | 0x0002; // + KEYEVENTF_KEYUP
                sent += SendInput(1, new INPUT[] { down }, size);
                sent += SendInput(1, new INPUT[] { up }, size);
            }
            return sent;
        }

        [DllImport("imm32.dll")] public static extern IntPtr ImmAssociateContext(IntPtr hWnd, IntPtr hIMC);
        [DllImport("imm32.dll")] public static extern bool ImmDisableIME(uint idThread);
        [DllImport("kernel32.dll")] public static extern uint GetCurrentThreadId();

        /// <summary>按 PID 取该进程最大的可见顶层窗口（带标题）。</summary>
        public static IntPtr FindTopWindowForPid(uint pid) {
            IntPtr best = IntPtr.Zero; long bestArea = 0;
            EnumWindows(delegate (IntPtr h, IntPtr l) {
                uint owner; GetWindowThreadProcessId(h, out owner);
                if (owner != pid || !IsWindowVisible(h)) return true;
                if (GetWindowTextW(h, new StringBuilder(512), 512) <= 0) return true;
                RECT r; if (!GetWindowRect(h, out r)) return true;
                long a = (long)(r.Right - r.Left) * (r.Bottom - r.Top);
                if (a > bestArea) { bestArea = a; best = h; }
                return true;
            }, IntPtr.Zero);
            return best;
        }
    }
}
'@ | Out-Null
}

try { [SlInput.Win32]::SetProcessDpiAwarenessContext([SlInput.Win32]::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) | Out-Null } catch { }
try { [SlInput.Win32]::SetProcessDPIAware() | Out-Null } catch { }

# ---- 找窗口
$hwnd = [SlInput.Win32]::FindWindowByPrefix($WindowTitle)
if ($hwnd -eq [IntPtr]::Zero) { $hwnd = [SlInput.Win32]::FindWindowByTitle($WindowTitle) }
if ($hwnd -eq [IntPtr]::Zero) {
    $proc = Get-Process -Name 'DiskGeekX' -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($proc) { $hwnd = [SlInput.Win32]::FindTopWindowForPid([uint32]$proc.Id) }
}
if ($hwnd -eq [IntPtr]::Zero) { throw "未找到窗口（标题前缀 '$WindowTitle'）。请先启动 Disk Geek X。" }

[SlInput.Win32]::SetForegroundWindow($hwnd) | Out-Null
Start-Sleep -Milliseconds 120

if ($X -ge 0 -and $Y -ge 0) {
    $pt = New-Object SlInput.POINT
    $pt.X = $X; $pt.Y = $Y
    [SlInput.Win32]::ClientToScreen($hwnd, [ref]$pt) | Out-Null
    [SlInput.Win32]::SetCursorPos($pt.X, $pt.Y) | Out-Null
    Start-Sleep -Milliseconds 60

    $down = if ($Button -eq 'right') { [SlInput.Win32]::MOUSEEVENTF_RIGHTDOWN } else { [SlInput.Win32]::MOUSEEVENTF_LEFTDOWN }
    $up = if ($Button -eq 'right') { [SlInput.Win32]::MOUSEEVENTF_RIGHTUP } else { [SlInput.Win32]::MOUSEEVENTF_LEFTUP }

    # 拖拽模式下必须"按住不放→分步移动→再抬起"，否则 egui 只看到一次点击而不是 drag。
    $isDrag = ($DragToX -ge 0 -and $DragToY -ge 0 -and $Button -eq 'left')

    [SlInput.Win32]::mouse_event($down, 0, 0, 0, [UIntPtr]::Zero)
    Start-Sleep -Milliseconds 40

    if (-not $isDrag) {
        [SlInput.Win32]::mouse_event($up, 0, 0, 0, [UIntPtr]::Zero)
        if ($Double) {
            Start-Sleep -Milliseconds 60
            [SlInput.Win32]::mouse_event($down, 0, 0, 0, [UIntPtr]::Zero)
            Start-Sleep -Milliseconds 40
            [SlInput.Win32]::mouse_event($up, 0, 0, 0, [UIntPtr]::Zero)
        }
        Write-Host ("[click] {0}{1} @ client({2},{3}) -> screen({4},{5})" -f `
            $(if ($Double) { 'double-' } else { '' }), $Button, $X, $Y, $pt.X, $pt.Y) -ForegroundColor Cyan
    }
    else {
        # 按住左键分步移动到目标客户区坐标，最后才抬起（用于分隔条拖拽）
        $to = New-Object SlInput.POINT
        $to.X = $DragToX; $to.Y = $DragToY
        [SlInput.Win32]::ClientToScreen($hwnd, [ref]$to) | Out-Null
        $fromX = $pt.X; $fromY = $pt.Y
        $stepsN = 16
        for ($s = 1; $s -le $stepsN; $s++) {
            $mx = [int]($fromX + ($to.X - $fromX) * $s / $stepsN)
            $my = [int]($fromY + ($to.Y - $fromY) * $s / $stepsN)
            [SlInput.Win32]::SetCursorPos($mx, $my) | Out-Null
            Start-Sleep -Milliseconds 30
        }
        Start-Sleep -Milliseconds 200
        [SlInput.Win32]::mouse_event($up, 0, 0, 0, [UIntPtr]::Zero)
        Write-Host ("[drag] client({0},{1}) -> ({2},{3})" -f $X, $Y, $DragToX, $DragToY) -ForegroundColor Cyan
    }
}

if ($Text) {
    # 中文输入法（IME）会劫持键盘事件，把 test 注入成候选词（实测只进了一个字母）。
    # 解法：临时解除窗口的 IME 关联，注入 ASCII 后再恢复。
    $WM_CHAR = 0x0102
    $prevImc = [IntPtr]::Zero
    $imeOff = $false
    try {
        $prevImc = [SlInput.Win32]::ImmAssociateContext($hwnd, [IntPtr]::Zero)
        $imeOff = $true
        Start-Sleep -Milliseconds 120
    } catch {
        Write-Warning "解除 IME 关联失败（$($_.Exception.Message)），继续尝试注入"
    }
    # 三种注入方式都试过：PostMessage(WM_CHAR) 无效；SendKeys 被中文 IME 吞成候选词（只剩首字母）；
    # 最终用 SendInput + KEYEVENTF_UNICODE，绕过输入法与键盘布局，稳定可控。
    $sent = 0
    foreach ($ch in $Text.ToCharArray()) {
        $sent += [int][SlInput.Win32]::SendUnicode([string]$ch)
        Start-Sleep -Milliseconds 40
    }
    Write-Host ("[text] SendInput(unicode) 事件数={0}" -f $sent) -ForegroundColor DarkGray
    Start-Sleep -Milliseconds 150
    if ($imeOff -and $prevImc -ne [IntPtr]::Zero) {
        [SlInput.Win32]::ImmAssociateContext($hwnd, $prevImc) | Out-Null
    }
    Write-Host ("[text] {0}（IME 已临时解除）" -f $Text) -ForegroundColor Cyan
}

if ($Keys) {
    # 只支持单字符 + 少数功能键；复杂语法请直接用 SendKeys
    Add-Type -AssemblyName System.Windows.Forms
    Start-Sleep -Milliseconds 80
    [System.Windows.Forms.SendKeys]::SendWait($Keys)
    Write-Host ("[keys] {0}" -f $Keys) -ForegroundColor Cyan
}

Start-Sleep -Milliseconds $WaitMs
exit 0
