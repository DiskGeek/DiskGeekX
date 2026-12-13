<#
.SYNOPSIS
    task-ui-theme 交互态取证：选中 / 悬停 / 禁用 / toast / 搜索命中高亮 / 菜单悬停。

.DESCRIPTION
    必须用「完全权限」跑（启动 GUI + 写 PNG 到 artifacts\ui-theme）。

    坐标一律是**客户区像素**（窗口客户区固定 1360x840）：
      * 命令条高 52，表头 30 → 首行中心 y≈98，行高 26；
      * 搜索框在右侧、中心 y=26（x≈1150）；
      * 命令条「刷新」按钮中心 ≈ (213, 27)（英文界面量取）；
      * 演示 `menu` 模式的右键菜单固定开在客户区 (430, 240)，首项中心 ≈ (400, 262)。
#>
[CmdletBinding()]
param(
    [ValidateSet('light', 'dark')][string]$Theme = 'light'
)

$ErrorActionPreference = 'Stop'
$Root = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$OutDir = Join-Path $Root 'artifacts\ui-theme'
$Exe = Join-Path $Root 'target\release\DiskGeekX.exe'
$ShotScript = Join-Path $Root 'scripts\screenshot.ps1'
$ClickScript = Join-Path $Root 'scripts\ui-click.ps1'

if (-not ('UiCtl2.Win32' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
namespace UiCtl2 {
    [StructLayout(LayoutKind.Sequential)] public struct POINT { public int X; public int Y; }
    public static class Win32 {
        [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
        [DllImport("user32.dll")] public static extern bool ClientToScreen(IntPtr hWnd, ref POINT pt);
    }
}
'@
}

function Start-Demo([string]$mode) {
    Get-Process -Name DiskGeekX -ErrorAction SilentlyContinue | Stop-Process -Force
    Start-Sleep -Milliseconds 300
    $env:SPACELENS_DEMO = $mode
    Start-Process -FilePath $Exe | Out-Null
    Start-Sleep -Milliseconds 1800
    Remove-Item Env:\SPACELENS_DEMO -ErrorAction SilentlyContinue
}

function Stop-Demo {
    Get-Process -Name DiskGeekX -ErrorAction SilentlyContinue | Stop-Process -Force
    Start-Sleep -Milliseconds 300
}

function Shot([string]$name) {
    $png = Join-Path $OutDir ("{0}-{1}.png" -f $Theme, $name)
    $diag = Join-Path $env:TEMP 'spacelens-i18n-diag.txt'
    Remove-Item $diag -ErrorAction SilentlyContinue
    & $ShotScript -Exe 'target\release\DiskGeekX.exe' -Out $png -ClientSize '1360x840' `
        -WindowTitle 'Disk Geek X' -ReuseExisting -WaitSeconds 25 -Delay 700 | Out-Null
    $t = if (Test-Path $diag) { (Get-Content $diag | Where-Object { $_ -like 'theme=*' }) -join ' ' } else { '<无诊断>' }
    Write-Host ("[shot] {0}  ({1})" -f $png, $t)
}

# 只移动光标不点击 → 拍「悬停」
function Move-Client([int]$x, [int]$y) {
    $p = Get-Process -Name DiskGeekX -ErrorAction SilentlyContinue | Select-Object -First 1
    if (-not $p) { throw 'DiskGeekX 未运行' }
    $hwnd = $p.MainWindowHandle
    if ($hwnd -eq [IntPtr]::Zero) { throw '主窗口句柄为空' }
    $pt = New-Object UiCtl2.POINT
    $pt.X = $x; $pt.Y = $y
    [UiCtl2.Win32]::ClientToScreen($hwnd, [ref]$pt) | Out-Null
    [UiCtl2.Win32]::SetCursorPos($pt.X, $pt.Y) | Out-Null
}

Set-Location $Root

# 主题由 settings.json 决定（应用启动时读）：本脚本必须自己设，不能靠上一条命令的残留。
$settingsPath = Join-Path $env:APPDATA 'SpaceLens\settings.json'
$json = Get-Content $settingsPath -Raw | ConvertFrom-Json
$json | Add-Member -NotePropertyName theme -NotePropertyValue $Theme -Force
($json | ConvertTo-Json -Depth 6) + "`n" | Set-Content -Path $settingsPath -Encoding UTF8 -NoNewline
Write-Host "[theme] settings.json theme=$Theme"

# ---------------------------------------------------------------- 1) 选中 + 悬停
#
# 注意：`screenshot.ps1` 会把窗口摆进显示器工作区（FitIntoWorkArea），窗口位置会变。
# 所以必须**先拍一张把窗口摆到位**，再移动光标，否则悬停会落到别的地方
# （第一次拍 dark 时就踩了：窗口被移了 26px，悬停行变成了普通行）。
Start-Demo 'result'
& $ClickScript -X 400 -Y 124 -WindowTitle 'Disk Geek X' | Out-Null
Start-Sleep -Milliseconds 350
Shot 'result-prewarm'
Move-Client 400 176
Start-Sleep -Milliseconds 600
Shot 'result-select-hover'
Remove-Item (Join-Path $OutDir ("{0}-result-prewarm.png" -f $Theme)) -ErrorAction SilentlyContinue
Stop-Demo

# ---------------------------------------------------------------- 2) 搜索命中高亮
Start-Demo 'result'
& $ClickScript -X 1150 -Y 26 -WindowTitle 'Disk Geek X' | Out-Null
Start-Sleep -Milliseconds 250
& $ClickScript -Text 'W' -WindowTitle 'Disk Geek X' | Out-Null
Start-Sleep -Milliseconds 700
Shot 'result-searchhit'
Stop-Demo

# ---------------------------------------------------------------- 3) 菜单项悬停
Start-Demo 'menu'
Shot 'menu-prewarm'
Move-Client 400 262
Start-Sleep -Milliseconds 600
Shot 'menu-hover'
Remove-Item (Join-Path $OutDir ("{0}-menu-prewarm.png" -f $Theme)) -ErrorAction SilentlyContinue
Stop-Demo

# ---------------------------------------------------------------- 4) toast（首页刷新 → 驱动器已刷新）
Start-Demo 'home'
& $ClickScript -X 213 -Y 27 -WindowTitle 'Disk Geek X' | Out-Null
Start-Sleep -Milliseconds 400
Shot 'home-toast'
Stop-Demo

# ---------------------------------------------------------------- 5) 窄瓦片 tooltip（完整名称 + 大小）
Start-Demo 'result'
Shot 'tooltip-prewarm'
Move-Client 1119 631
Start-Sleep -Milliseconds 1500
Shot 'result-tooltip'
Remove-Item (Join-Path $OutDir ("{0}-tooltip-prewarm.png" -f $Theme)) -ErrorAction SilentlyContinue
Stop-Demo