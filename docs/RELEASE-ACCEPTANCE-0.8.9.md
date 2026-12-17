# Disk Geek X 单版内部验收记录 — 0.8.9

## 候选包

| 字段 | 本版记录 |
| --- | --- |
| 版本 / 日期 | 0.8.9 / 2026-12-17 |
| 候选文件名与内部路径 | `dist\v0.8.9\DiskGeekX.exe`；外层 `dist\DiskGeekX-0.8.9-win64.zip` |
| 分发文件 SHA-256 / 字节数 | EXE `B3FE310BDDF80A811B3A612763DBB9E10B45CFA8E3A4AE84232C4AFDAD2CB598` / 5,611,008；ZIP `869F3E276BB1B60B5BE2D7A6AEE0E036344ECC5DBD3E1634588A4E7CEC8D097B` / 2,814,056 |
| 内含 EXE SHA-256（如适用） | ZIP 内 EXE 与上表一致 |
| 源码提交 / 构建时工作区状态及变更记录 | `cd1bbe0`；提交后从干净工作区构建 |
| 工具链 / 构建目标与命令 | rustc/cargo 1.99.1，`x86_64-pc-windows-gnu`；`$env:DGX_UPDATE_URL='https://github.com/DiskGeek/DiskGeekX/releases/latest/download/latest.json'; cargo build --release --locked --offline` |
| Authenticode 状态 / 签名决定 | `NotSigned`（沿用 SHA-256 校验与无签名策略） |
| 影响范围 / 修复项 / 对照版本 | 更新对话框直接显示发布说明；`latest.json` 新增可选 `notes` 多语言表，按界面语言选择、缺失回退英文；旧 `notes_url` 兼容；对照 0.8.8 |
| 发布说明语言 | 中英双语，英文在前 |
| 开发负责人 / 验收人 / 发布负责人 | 自动化代理 / 自动化代理 / 用户（本机 M5） |
| 内部证据位置 | `dist\evidence\candidate-smoke-20261217T074543Z-07614c967c85\summary.json`、`dist\evidence\a1-test-0.8.9.log`、`dist\evidence\a1-build-0.8.9.log`、`dist\verify\check-0.8.9.json`、`artifacts\settings-ui\19-update-notes-zh.png`、`20-update-notes-en-fallback.png` |

## 结果

| 编号 | 项目 | 系统 build / 权限 | 实际结果与证据 | 状态 |
| --- | --- | --- | --- | --- |
| A1 | Release 测试和构建、忽略项说明 | Windows 10 19045 / 当前用户 | `cargo test --release --locked --offline` 退出 0（460 通过）；`cargo build --release --locked --offline` 退出 0；重复构建 SHA-256 不变 | 通过 |
| A2 | 候选 EXE 自动检查与 `summary.json` | Windows 10 19045 / 当前用户 | `verify-release.ps1 -Candidate dist\v0.8.9\DiskGeekX.exe -ExpectedVersion 0.8.9 -EvidenceRoot dist\evidence` → `automaticResult=passed` | 通过 |
| A3 | 更新链路（自动） | 本机 | `update::`、`update_http`、`update_flow` 全部通过；`notes_for` 语言匹配/英文回退/空说明/超大说明测试通过 | 通过 |
| M1 | 干净 Windows 10 / 11 启动退出 | — | 本机非干净环境，未执行 | 待环境 |
| M2 | 标准用户 GUI 扫描、浏览、导出、取消、重扫 | — | 本版复用 0.8.8 已跑通路径；完整手工清单未执行 | 待人工 |
| M3 | GUI 右键菜单（排除/删除确认/原生菜单）与夹具前后核对 | — | 与 0.8.8 相同；夹具手动全流程仍未做 | 待人工 |
| M4 | 管理员 NTFS 整卷 MFT | — | 当前会话标准用户，未执行 | 待环境 |
| M5 | 更新源已发布候选版：前一版本启动 → 检查 → 下载 → 重启更新 | Windows 10 19045 / 当前用户 | 官方 0.8.8 `--check-update` 返回 `update_available`、`latest_version=0.8.9`；线上 `latest.json` 含 `notes.en`/`notes.zh-CN`；下载资产大小/哈希/版本一致。0.8.8 是旧客户端，不显示 notes；GUI 下载/重启与 0.8.9 对新版的说明显示待用户本机执行 | 待人工（自动预检通过） |
| M6 | 反例：哈希不一致、目录不可写 | — | 哈希不一致自动测试通过；不可写 GUI 提示未手工 | 待人工 |
| R1 | 本版缺陷复现与影响回归 | Windows 10 19045 / 100% DPI | 本地调试清单（9.9.9，含 en/zh-CN）：中文界面显示中文说明与项目符号；日文界面（无 ja）显示英文说明。截图 19/20 | 通过 |
| R2 | 安全与资源边界 | — | 单语言 notes ≤8 KiB、总计 ≤32 KiB、语言数 ≤24；超限/空说明测试通过；notes 只作为纯文本绘制 | 通过 |
| R3 | 视觉和资源影响 | Windows 10 19045 / 浅色 / 100% DPI | 说明区标题加粗、项目符号、自动换行、`max_height(180)` 可滚动；按钮仍在说明下方可操作 | 通过（单环境） |

## 问题和复跑

| 项目 | 首次失败的产物哈希 / 证据 | 修复或补验 | 复跑产物哈希 / 证据与结果 |
| --- | --- | --- | --- |
| — | 本版无自动检查失败 | — | 新增超大 notes 测试后重新构建，EXE 哈希仍为 `B3FE…B598` |

## 放行

| 字段 | 记录 |
| --- | --- |
| 结论 | 自动项（A1–A3）通过；R1–R3 通过；M5 自动预检通过。已作为 `v0.8.9` 最新版发布，GUI 下载/重启和实际新版说明展示待用户本机完成 |
| 未通过的必需项及后续动作 | M5 仅剩 GUI 下载/重启；M3 夹具手工核对补填。下一次发版后，0.8.9 的更新对话框会直接展示对应语言说明 |
| 上传前核对的分发文件 SHA-256 | `B3FE310BDDF80A811B3A612763DBB9E10B45CFA8E3A4AE84232C4AFDAD2CB598`（与 Release 资产、`latest.json` 一致） |
| 发布负责人 / 日期 | 自动化代理（代发布）/ 2026-12-17 |
