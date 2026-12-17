# 生成自动更新清单（latest.json）
#
# 用法：
#   .\scripts\make-update-manifest.ps1 -Exe .\dist\DiskGeekX.exe -Version 0.6.0 `
#       -Url https://github.com/<owner>/DiskGeekX/releases/download/v0.6.0/DiskGeekX.exe `
#       -NotesUrl https://github.com/<owner>/DiskGeekX/releases/tag/v0.6.0 `
#       -NotesFile .\dist\v0.6.0\RELEASE-NOTES.md
#
# 输出 schema 与客户端 `src/update/manifest.rs` 的校验完全对应：
#   schema=spacelens.update/1、version 数字版本、asset.url 必须 https 且主机在白名单、
#   size>0 且 <=64 MiB、sha256 为 64 位十六进制。
#
# 脚本只读 EXE 并写清单文件，不上传、不改 EXE。

[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)][string]$Exe,
    [Parameter(Mandatory = $true)][string]$Version,
    [Parameter(Mandatory = $true)][string]$Url,
    [string]$NotesUrl = '',
    [string]$NotesFile = '',
    [string]$Out = 'latest.json',
    [switch]$Mandatory,
    [string]$Channel = 'stable'
)

$ErrorActionPreference = 'Stop'

function Fail([string]$Message) { throw "生成更新清单失败：$Message" }

$ExePath = (Resolve-Path -LiteralPath $Exe).Path
if (-not (Test-Path -LiteralPath $ExePath -PathType Leaf)) { Fail "找不到 EXE：$Exe" }

# ---- 版本 ----
if ($Version -notmatch '^\d+(\.\d+){0,3}$') { Fail "版本号应为 1–4 段数字，收到「$Version」" }
$VersionParts = @($Version.Split('.') | ForEach-Object { [int]$_ })
while ($VersionParts.Count -lt 4) { $VersionParts += 0 }
$ExpectedFileVersion = ($VersionParts -join '.')

$Info = [System.Diagnostics.FileVersionInfo]::GetVersionInfo($ExePath)
$ActualFileVersion = $Info.FileVersion
if ($ActualFileVersion) {
    # PE 版本可能是 3 段（0.6.0）也可能是 4 段（0.6.0.0）：按数字段比较，缺失补 0。
    if ($ActualFileVersion -notmatch '^\d+(\.\d+){0,3}$') {
        Fail "无法解析 EXE 的 FileVersion：$ActualFileVersion"
    }
    $ActualParts = @($ActualFileVersion.Split('.') | ForEach-Object { [int]$_ })
    while ($ActualParts.Count -lt 4) { $ActualParts += 0 }
    if (($ActualParts -join '.') -ne $ExpectedFileVersion) {
        Fail "EXE 的 FileVersion 是 $ActualFileVersion，与 -Version $Version 不一致；先确认候选包版本"
    }
}

# ---- 资产地址 ----
if ($Url -notmatch '^https://') { Fail "下载地址必须是 https：$Url" }
$HostName = ([Uri]$Url).Host.ToLowerInvariant()
$Allowed = ($HostName -eq 'github.com') -or $HostName.EndsWith('.githubusercontent.com')
if (-not $Allowed) { Fail "下载地址主机不在白名单（github.com / *.githubusercontent.com）：$HostName" }

if ($NotesUrl -and $NotesUrl -notmatch '^https://') { Fail "说明页地址必须是 https：$NotesUrl" }
if ($Channel -ne 'stable') { Fail "当前只支持 stable 渠道（客户端会拒绝其它值）" }

# ---- 按语言拆发布说明（`## English` / `## 中文` …）----
$Notes = [ordered]@{}
if ($NotesFile) {
    $NotesPath = (Resolve-Path -LiteralPath $NotesFile).Path
    if (-not (Test-Path -LiteralPath $NotesPath -PathType Leaf)) { Fail "找不到发布说明：$NotesFile" }

    $LangNames = @{
        'english' = 'en'; 'en' = 'en'
        '中文' = 'zh-CN'; '简体中文' = 'zh-CN'; 'chinese (simplified)' = 'zh-CN'; 'zh-cn' = 'zh-CN'
        '繁體中文' = 'zh-TW'; '繁体中文' = 'zh-TW'; 'chinese (traditional)' = 'zh-TW'; 'zh-tw' = 'zh-TW'
        '日本語' = 'ja'; 'japanese' = 'ja'; 'ja' = 'ja'
        'deutsch' = 'de'; 'german' = 'de'; 'de' = 'de'
        'français' = 'fr'; 'french' = 'fr'; 'fr' = 'fr'
        'español' = 'es'; 'spanish' = 'es'; 'es' = 'es'
        'italiano' = 'it'; 'italian' = 'it'; 'it' = 'it'
        'português' = 'pt'; 'portuguese' = 'pt'; 'pt' = 'pt'
        'nederlands' = 'nl'; 'dutch' = 'nl'; 'nl' = 'nl'
        'polski' = 'pl'; 'polish' = 'pl'; 'pl' = 'pl'
        'čeština' = 'cs'; 'czech' = 'cs'; 'cs' = 'cs'
        'türkçe' = 'tr'; 'turkish' = 'tr'; 'tr' = 'tr'
        'русский' = 'ru'; 'russian' = 'ru'; 'ru' = 'ru'
        'ελληνικά' = 'el'; 'greek' = 'el'; 'el' = 'el'
    }

    $Current = $null
    $Buffer = New-Object System.Collections.Generic.List[string]
    $Flush = {
        if ($Current -and $Buffer.Count -gt 0) {
            $Text = (($Buffer -join "`n").Trim())
            if ($Text) { $Notes[$Current] = $Text }
        }
        $Buffer.Clear()
    }

    foreach ($Line in (Get-Content -LiteralPath $NotesPath -Encoding UTF8)) {
        if ($Line -match '^##\s+(.+?)\s*$') {
            & $Flush
            $Heading = $Matches[1].Trim()
            $Key = $Heading.ToLowerInvariant()
            if ($LangNames.ContainsKey($Key)) {
                $Current = $LangNames[$Key]
            } elseif ($Key -match '^[a-z]{2}(-[a-z]{2,4})?$') {
                $Current = $Key
            } else {
                $Current = $null
            }
            continue
        }
        if ($Line -match '^\s*---\s*$') {
            & $Flush
            $Current = $null
            continue
        }
        if ($null -ne $Current) { $Buffer.Add($Line) }
    }
    & $Flush

    if ($Notes.Count -eq 0) {
        # 没有语言分段时，整份说明按英文处理。
        $Text = (Get-Content -LiteralPath $NotesPath -Raw -Encoding UTF8).Trim()
        if ($Text) { $Notes['en'] = $Text }
    }
    if ($Notes.Count -gt 24) { Fail "发布说明语言数 $($Notes.Count) 超过客户端上限 24" }
    $Total = 0
    foreach ($Key in @($Notes.Keys)) {
        $Length = [System.Text.Encoding]::UTF8.GetByteCount([string]$Notes[$Key])
        if ($Length -gt 8192) { Fail "语言 $Key 的发布说明 $Length 字节，超过客户端上限 8192" }
        $Total += $Length
    }
    if ($Total -gt 32768) { Fail "发布说明总大小 $Total 字节，超过客户端上限 32768" }
}

# ---- 大小与哈希 ----
$Item = Get-Item -LiteralPath $ExePath
$Size = [int64]$Item.Length
if ($Size -le 0) { Fail 'EXE 大小为 0' }
if ($Size -gt 64MB) { Fail "EXE 大小 $Size 超过客户端上限 64 MiB" }
$Sha = (Get-FileHash -Algorithm SHA256 -LiteralPath $ExePath).Hash.ToLowerInvariant()

# ---- 组装 JSON（字段顺序固定，便于人工比对）----
$Doc = [ordered]@{
    schema       = 'spacelens.update/1'
    version      = $Version
    channel      = $Channel
    published_at = (Get-Date).ToUniversalTime().ToString('yyyy-MM-ddTHH:mm:ssZ')
    mandatory    = [bool]$Mandatory
    asset        = [ordered]@{
        url    = $Url
        size   = $Size
        sha256 = $Sha
    }
}
if ($NotesUrl) { $Doc.notes_url = $NotesUrl }
if ($Notes.Count -gt 0) { $Doc.notes = $Notes }

$Json = $Doc | ConvertTo-Json -Depth 5
$OutFull = if ([System.IO.Path]::IsPathRooted($Out)) {
    [System.IO.Path]::GetFullPath($Out)
} else {
    [System.IO.Path]::GetFullPath((Join-Path (Get-Location) $Out))
}
$OutDir = Split-Path -Parent $OutFull
if ($OutDir -and -not (Test-Path -LiteralPath $OutDir)) {
    New-Item -ItemType Directory -Path $OutDir -Force | Out-Null
}
# 无 BOM UTF-8 + 末尾换行（与客户端 strip BOM 的容错一致）。
[System.IO.File]::WriteAllText($OutFull, $Json + "`n", (New-Object System.Text.UTF8Encoding($false)))

Write-Host "已生成：$OutFull" -ForegroundColor Green
Write-Host ("  version={0} size={1} sha256={2}" -f $Version, $Size, $Sha)
if ($Notes.Count -gt 0) { Write-Host ("  notes languages={0}" -f (($Notes.Keys | Sort-Object) -join ',')) }
