<#
.SYNOPSIS
    task-ui-theme 视觉取证：按主题 + 演示模式批量截取 Disk Geek X 主窗口。

.DESCRIPTION
    用法（必须用「完全权限」跑，因为要写 %APPDATA%\SpaceLens\settings.json）：
        .\artifacts\ui-theme\capture.ps1 -Theme light -Modes home,scanning,result,tree,menu
        .\artifacts\ui-theme\capture.ps1 -Theme dark  -Modes home,scanning,result,tree,menu
        .\artifacts\ui-theme\capture.ps1 -Restore        # 恢复原始 theme 设置

    主题通过 `%APPDATA%\SpaceLens\settings.json` 的 `"theme"` 字段切换（应用启动时读），
    截图走仓库自带的 `scripts/screenshot.ps1`（DPI 感知 + 客户区 1360x840）。
    每次截图后核对 `%TEMP%\spacelens-i18n-diag.txt` 里的 `theme=`，确保真的按预期主题渲染。
#>
[CmdletBinding()]
param(
    [ValidateSet('light', 'dark')][string]$Theme = 'light',
    [string[]]$Modes = @('home', 'scanning', 'result', 'tree', 'menu'),
    [switch]$Restore,
    [string]$OriginalTheme = 'dark'
)

$ErrorActionPreference = 'Stop'
$Root = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)   # E:\diskgeek
$OutDir = Join-Path $Root 'artifacts\ui-theme'
$Exe = Join-Path $Root 'target\release\DiskGeekX.exe'
$Settings = Join-Path $env:APPDATA 'SpaceLens\settings.json'
$Backup = Join-Path $OutDir 'settings.original.json'
$Diag = Join-Path $env:TEMP 'spacelens-i18n-diag.txt'

if (-not (Test-Path $OutDir)) { New-Item -ItemType Directory -Path $OutDir | Out-Null }

function Set-ThemePref([string]$t) {
    $json = if (Test-Path $Settings) { Get-Content $Settings -Raw | ConvertFrom-Json } else { New-Object psobject }
    $json | Add-Member -NotePropertyName theme -NotePropertyValue $t -Force
    ($json | ConvertTo-Json -Depth 6) + "`n" | Set-Content -Path $Settings -Encoding UTF8 -NoNewline
}

if ($Restore) {
    if (Test-Path $Backup) {
        Copy-Item $Backup $Settings -Force
        Write-Host "[restore] settings.json <- $Backup"
    } else {
        Set-ThemePref $OriginalTheme
        Write-Host "[restore] settings.json theme=$OriginalTheme"
    }
    Get-Content $Settings -Raw
    return
}

if (-not (Test-Path $Backup)) { Copy-Item $Settings $Backup -Force; Write-Host "[backup] $Settings -> $Backup" }
if (-not (Test-Path $Exe)) { throw "缺少 Release EXE：$Exe（先 cargo build --release）" }

Set-ThemePref $Theme
Write-Host "[theme] settings.json theme=$Theme"

foreach ($mode in $Modes) {
    Get-Process -Name DiskGeekX -ErrorAction SilentlyContinue | Stop-Process -Force
    Start-Sleep -Milliseconds 300
    Remove-Item $Diag -ErrorAction SilentlyContinue

    $env:SPACELENS_DEMO = $mode
    $proc = Start-Process -FilePath $Exe -PassThru
    $png = Join-Path $OutDir ("{0}-{1}.png" -f $Theme, $mode)
    try {
        & (Join-Path $Root 'scripts\screenshot.ps1') `
            -Exe 'target\release\DiskGeekX.exe' -Out $png -ClientSize '1360x840' `
            -WindowTitle 'Disk Geek X' -ReuseExisting -WaitSeconds 25 | Out-Host
    }
    finally {
        Get-Process -Name DiskGeekX -ErrorAction SilentlyContinue | Stop-Process -Force
        $env:SPACELENS_DEMO = $null
        Remove-Item Env:\SPACELENS_DEMO -ErrorAction SilentlyContinue
    }
    $diagLine = if (Test-Path $Diag) { (Get-Content $Diag | Where-Object { $_ -like 'theme=*' }) -join ' ' } else { '<无诊断文件>' }
    $ok = if (Test-Path $png) { "OK $((Get-Item $png).Length) B" } else { "MISSING" }
    Write-Host ("[shot] {0,-8} mode={1,-9} {2}  {3}" -f $Theme, $mode, $ok, $diagLine)
    Start-Sleep -Milliseconds 250
}