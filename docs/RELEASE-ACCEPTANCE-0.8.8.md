# Disk Geek X 单版内部验收记录 — 0.8.8

## 候选包

| 字段 | 本版记录 |
| --- | --- |
| 版本 / 日期 | 0.8.8 / 2026-12-17 |
| 候选文件名与内部路径 | `dist\v0.8.8\DiskGeekX.exe`；外层 `dist\DiskGeekX-0.8.8-win64.zip` |
| 分发文件 SHA-256 / 字节数 | EXE `EFCE8E70917F0941B7FBB2F129FE524FD19E0CABE11E1C8068536B833D310DBB` / 5,583,872；ZIP `2C7CF681849A18F4D2B67EB267FBEB476218CBF18AE0B607F7AD80AA263E2E40` / 2,798,242 |
| 内含 EXE SHA-256（如适用） | ZIP 内 EXE 与上表一致 |
| 源码提交 / 构建时工作区状态及变更记录 | `83d3c81`；提交后从干净工作区构建 |
| 工具链 / 构建目标与命令 | rustc/cargo 1.99.1，`x86_64-pc-windows-gnu`；`$env:DGX_UPDATE_URL='https://github.com/DiskGeek/DiskGeekX/releases/latest/download/latest.json'; cargo build --release --locked --offline` |
| Authenticode 状态 / 签名决定 | `NotSigned`（沿用 SHA-256 校验与无签名策略） |
| 影响范围 / 修复项 / 对照版本 | 隐藏项文字灰度从 45% 提高到 68%，选中时恢复正文色，名称/数值/时间列统一；隐藏项图标保持 Windows 原色；对照 0.8.7 |
| 发布说明语言 | 中英双语，英文在前 |
| 开发负责人 / 验收人 / 发布负责人 | 自动化代理 / 自动化代理 / 用户（本机 M5） |
| 内部证据位置 | `dist\evidence\candidate-smoke-20261217T063229Z-0a79f2f6737f\summary.json`、`dist\evidence\a1-test-0.8.8.log`、`dist\evidence\a1-build-0.8.8.log`、`dist\verify\check-0.8.8.json`、`artifacts\settings-ui\17-hidden-items-light.png`、`18-hidden-item-selected.png` |

## 结果

| 编号 | 项目 | 系统 build / 权限 | 实际结果与证据 | 状态 |
| --- | --- | --- | --- | --- |
| A1 | Release 测试和构建、忽略项说明 | Windows 10 19045 / 当前用户 | `cargo test --release --locked --offline` 退出 0（457 通过）；`cargo build --release --locked --offline` 退出 0；重复构建 SHA-256 不变 | 通过 |
| A2 | 候选 EXE 自动检查与 `summary.json` | Windows 10 19045 / 当前用户 | `verify-release.ps1 -Candidate dist\v0.8.8\DiskGeekX.exe -ExpectedVersion 0.8.8 -EvidenceRoot dist\evidence` → `automaticResult=passed` | 通过 |
| A3 | 更新链路（自动） | 本机 | `update::`、`update_http`、`update_flow` 全部通过；真实清单/资产校验见 M5 预检 | 通过 |
| M1 | 干净 Windows 10 / 11 启动退出 | — | 本机非干净环境，未执行 | 待环境 |
| M2 | 标准用户 GUI 扫描、浏览、导出、取消、重扫 | — | 真实 C: 扫描与结果浏览已跑通；完整手工清单未执行 | 待人工 |
| M3 | GUI 右键菜单（排除/删除确认/原生菜单）与夹具前后核对 | — | 与 0.8.7 相同；夹具手动全流程仍未做 | 待人工 |
| M4 | 管理员 NTFS 整卷 MFT | — | 当前会话标准用户，未执行 | 待环境 |
| M5 | 更新源已发布候选版：前一版本启动 → 检查 → 下载 → 重启更新 | Windows 10 19045 / 当前用户 | 官方 0.8.7 `--check-update` 返回 `update_available`、`latest_version=0.8.8`；下载资产大小/哈希/版本与清单一致。GUI 下载与重启替换待用户本机执行 | 待人工（自动预检通过） |
| M6 | 反例：哈希不一致、目录不可写 | — | 哈希不一致自动测试通过；不可写 GUI 提示未手工 | 待人工 |
| R1 | 本版缺陷复现与影响回归 | Windows 10 19045 / 100% DPI | 真实 C: 扫描：隐藏项文字由 `#8C8C8C` 提升到约 `#646464`；选中隐藏项为正文色；隐藏文件夹图标为完整黄色系统图标。单测 `selected_hidden_entries_keep_readable_text` 通过 | 通过 |
| R2 | 性能影响 | Windows 10 19045 / 当前用户 | 仅颜色常量与取色分支变化，无扫描路径影响 | 通过 |
| R3 | 视觉和资源影响 | Windows 10 19045 / 浅色 / 100% DPI | `17-hidden-items-light.png`、`18-hidden-item-selected.png`：隐藏行仍可区分，名称/数值/时间一致可读 | 通过（单环境） |

## 问题和复跑

| 项目 | 首次失败的产物哈希 / 证据 | 修复或补验 | 复跑产物哈希 / 证据与结果 |
| --- | --- | --- | --- |
| 隐藏项过浅 | 45% 时名称约 `#8C8C8C`，选中蓝底不可读；图标透明度过低 | 文字 68%；选中用正文色；图标不再淡化 | 真实 C: 截图与 457 个测试通过 |

## 放行

| 字段 | 记录 |
| --- | --- |
| 结论 | 自动项（A1–A3）通过；R1–R3 通过；M5 自动预检通过。已作为 `v0.8.8` 最新版发布，GUI「重启并更新」待用户本机完成 |
| 未通过的必需项及后续动作 | M5 仅剩 GUI 下载与重启替换；M3 夹具手工核对补填 |
| 上传前核对的分发文件 SHA-256 | `EFCE8E70917F0941B7FBB2F129FE524FD19E0CABE11E1C8068536B833D310DBB`（与 Release 资产、`latest.json` 一致） |
| 发布负责人 / 日期 | 自动化代理（代发布）/ 2026-12-17 |
