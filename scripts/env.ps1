# 开发环境激活脚本（只修改当前 PowerShell 会话的 PATH，不写系统 PATH、不改注册表）。
#
# 用法：  . .\scripts\env.ps1    然后 cargo build / cargo run / cargo test
#
# 优先使用仓库内自带的便携工具链 `.toolchain/`（Rust + MinGW-w64 + git）；
# 没有该目录时回退到系统已安装的 Rust（rustup）。
# `.toolchain/` 体积很大且不入库，公开仓库里通常不存在——直接装 Rust 即可。

$ErrorActionPreference = 'Stop'

$Root      = Split-Path -Parent $PSScriptRoot
$Toolchain = Join-Path $Root '.toolchain'
$CargoBin  = Join-Path $Toolchain 'cargo\bin'
$MingwBin  = Join-Path $Toolchain 'mingw\mingw64\bin'
$GitBin    = Join-Path $Toolchain 'git\cmd'

if (Test-Path $CargoBin) {
    $env:RUSTUP_HOME = Join-Path $Toolchain 'rustup'
    $env:CARGO_HOME  = Join-Path $Toolchain 'cargo'
    $env:PATH        = "$CargoBin;$MingwBin;$GitBin;$env:PATH"
    Write-Host "已激活仓库内置便携工具链（.toolchain/）" -ForegroundColor Green
} else {
    if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
        throw "未找到 cargo：请安装 Rust 工具链（https://rustup.rs），或把便携工具链放到 .toolchain/"
    }
    Write-Host "未发现 .toolchain/，使用系统已安装的 Rust 工具链" -ForegroundColor Yellow
    if (-not (Get-Command x86_64-w64-mingw32-gcc -ErrorAction SilentlyContinue)) {
        Write-Host "  提示：GNU 目标需要 mingw-w64（x86_64-w64-mingw32-gcc）在 PATH 上；" -ForegroundColor Yellow
        Write-Host "        或改用 MSVC 目标构建（rustup default stable-msvc）。" -ForegroundColor Yellow
    }
}

Set-Location $Root

Write-Host "  工作目录: $Root"
Write-Host "  rustc   : $(& rustc -V)"
Write-Host "  cargo   : $(& cargo -V)"
if (Get-Command git -ErrorAction SilentlyContinue) {
    Write-Host "  git     : $(& git --version)"
}
