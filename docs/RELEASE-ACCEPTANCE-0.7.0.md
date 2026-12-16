# Disk Geek X 单版内部验收记录 — 0.7.0

## 候选包

| 字段 | 本版记录 |
| --- | --- |
| 版本 / 日期 | 0.7.0 / 2026-12-16 |
| 候选文件名与内部路径 | `dist\v0.7.0\DiskGeekX.exe`；外层 `dist\DiskGeekX-0.7.0-win64.zip` |
| 分发文件 SHA-256 / 字节数 | EXE `A8F86648065034332AC877C1E3F1BFFC3F539443D397161A4CC7589052BC8F55` / 5,505,536；ZIP `B8908B71471197560A995B0C2659AB15ADF89151CBE3E30E2D427D7E36BD4BA8` / 2,764,766 |
| 内含 EXE SHA-256（如适用） | ZIP 内 EXE 与上表一致 |
| 源码提交 / 构建时工作区状态及变更记录 | 提交 `18604ff`；功能与文档提交后从干净工作区构建 |
| 工具链 / 构建目标与命令 | rustc/cargo 1.99.1，`x86_64-pc-windows-gnu`；`$env:DGX_UPDATE_URL='https://github.com/DiskGeek/DiskGeekX/releases/latest/download/latest.json'; cargo build --release --locked --offline` |
| Authenticode 状态 / 签名决定 | `NotSigned`（沿用 0.6.x 无代码签名策略，SHA-256 校验） |
| 影响范围 / 修复项 / 对照版本 | 右键菜单启用临时/永久排除、回收站删除、原生 Windows Shell 菜单；对照 0.6.2 |
| 开发负责人 / 验收人 / 发布负责人 | 自动化代理 / 自动化代理 / 用户（本机 M5） |
| 内部证据位置 | `dist\evidence\candidate-smoke-20261216T032445Z-f123a131b024\summary.json`、`dist\evidence\a1-test.log`、`dist\evidence\a1-build.log`、`dist\verify\check-after.json`、`artifacts\context-menu\*.png` |

## 结果

| 编号 | 项目 | 系统 build / 权限 | 实际结果与证据 | 状态 |
| --- | --- | --- | --- | --- |
| A1 | Release 测试和构建、忽略项说明 | Windows 10 19045 / 当前用户 | `cargo test --release --locked --offline` 退出 0（446 单元 + 全部集成）；`cargo build --release --locked --offline` 退出 0；重复构建 EXE SHA-256 不变 | 通过 |
| A2 | 候选 EXE 自动检查与 `summary.json` | Windows 10 19045 / 当前用户 | `verify-release.ps1 -Candidate dist\v0.7.0\DiskGeekX.exe -ExpectedVersion 0.7.0 -EvidenceRoot dist\evidence` → `automaticResult=passed`，`passedChecks` 全部写入 | 通过 |
| A3 | 更新链路（自动） | 本机 | `update::`、`update_http`、`update_flow` 全部通过；真实 GitHub 清单与资产下载校验见 M5 预检 | 通过 |
| M1 | 干净 Windows 10 启动/退出 | — | 本机非干净环境，未执行 | 待环境 |
| M1 | 干净 Windows 11 启动/退出 | — | 无 Windows 11 干净环境 | 待环境 |
| M2 | 标准用户 GUI 扫描、浏览、导出、取消、重扫 | — | 演示扫描与真实 C: 扫描已跑通；完整手工清单未执行 | 待人工 |
| M3 | GUI 右键菜单（排除/删除确认/原生菜单）与夹具前后核对 | Windows 10 19045 / 当前用户 | 四项菜单已启用并有截图；原生 Shell 菜单实测可弹出并执行「属性」；回收站删除在单测中对临时文件实测成功。夹具删除确认未做手工全流程 | 待人工 |
| M4 | 管理员 NTFS 整卷 MFT，CLI 与 GUI | — | 当前会话标准用户，未执行 | 待环境 |
| M5 | 更新源已发布候选版：前一版本启动 → 检查 → 下载 → 重启更新 | Windows 10 19045 / 当前用户 | 已发布 v0.7.0；官方 0.6.2 `--check-update` 返回 `update_available`、`latest_version=0.7.0`；资产下载大小与 SHA-256 均与清单一致；在隔离副本上用 `--apply-update` 完成 0.6.2→0.7.0 替换，`.old` 为 0.6.2 哈希。GUI 下载/重启流程待用户本机执行 | 待人工（自动预检通过） |
| M6 | 反例：哈希不一致、目录不可写 | — | 哈希不一致拒绝/删除的自动测试通过；不可写目录 GUI 提示未做手工 | 待人工 |
| R1 | 本版缺陷复现与影响回归 | — | 本版为功能新增，非缺陷修复 | 不适用 |
| R2 | 性能影响 | — | 排除剪枝仅在存在排除项时执行；未做基准对比 | 待人工 |
| R3 | 视觉和资源影响 | Windows 10 19045 / 深色 / 中文 / 100% DPI | 菜单启用与原生菜单截图见 `artifacts\context-menu\` | 通过（单环境） |

## 问题和复跑

| 项目 | 首次失败的产物哈希 / 证据 | 修复或补验 | 复跑产物哈希 / 证据与结果 |
| --- | --- | --- | --- |
| A2 首次运行 | 同一 EXE，`docs\evidence\candidate-smoke-20261216T031733Z-6fe71d5bc9e1` 中 `contract` 退出 1 | 该目录对候选进程不可写；改用 `-EvidenceRoot dist\evidence` 重跑 | `candidate-smoke-20261216T032445Z-f123a131b024` → `automaticResult=passed` |

## 放行

| 字段 | 记录 |
| --- | --- |
| 结论 | 自动项（A1–A3）通过，已作为 `v0.7.0` 最新版发布用于 0.6.2 自动更新实测；M3/M5 的 GUI 手工步骤待用户本机完成 |
| 未通过的必需项及后续动作 | M5 本机「重启并更新」完成后补填截图与结果；M3 夹具手工核对补填 |
| 上传前核对的分发文件 SHA-256 | `A8F86648065034332AC877C1E3F1BFFC3F539443D397161A4CC7589052BC8F55`（已与 Release 资产、`latest.json` 一致） |
| 发布负责人 / 日期 | 自动化代理（代发布）/ 2026-12-16 |
