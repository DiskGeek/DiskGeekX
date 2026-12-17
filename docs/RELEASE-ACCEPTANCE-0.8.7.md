# Disk Geek X 单版内部验收记录 — 0.8.7

## 候选包

| 字段 | 本版记录 |
| --- | --- |
| 版本 / 日期 | 0.8.7 / 2026-12-17 |
| 候选文件名与内部路径 | `dist\v0.8.7\DiskGeekX.exe`；外层 `dist\DiskGeekX-0.8.7-win64.zip` |
| 分发文件 SHA-256 / 字节数 | EXE `0F60B8556ECEF13AE6815C35DD332E4225B1C4927ECC447FCB8AD7DB347925DD` / 5,584,384；ZIP `23319195E398FC91BE95CAE87439A73C1D7390F7F4EF00E8221A2AAAB6C36509` / 2,798,412 |
| 内含 EXE SHA-256（如适用） | ZIP 内 EXE 与上表一致 |
| 源码提交 / 构建时工作区状态及变更记录 | `b1c2883`；提交后从干净工作区构建 |
| 工具链 / 构建目标与命令 | rustc/cargo 1.99.1，`x86_64-pc-windows-gnu`；`$env:DGX_UPDATE_URL='https://github.com/DiskGeek/DiskGeekX/releases/latest/download/latest.json'; cargo build --release --locked --offline` |
| Authenticode 状态 / 签名决定 | `NotSigned`（沿用 SHA-256 校验与无签名策略） |
| 影响范围 / 修复项 / 对照版本 | 结果表格使用 Windows Shell 默认图标（盘符/文件夹/按扩展名文件图标），正文 12px、行高 22px；图标失败回退自绘；对照 0.8.6 |
| 发布说明语言 | 中英双语，英文在前 |
| 开发负责人 / 验收人 / 发布负责人 | 自动化代理 / 自动化代理 / 用户（本机 M5） |
| 内部证据位置 | `dist\evidence\candidate-smoke-20261217T035148Z-d8ee97f59ee6\summary.json`、`dist\evidence\a1-test-0.8.7.log`、`dist\evidence\a1-build-0.8.7.log`、`dist\verify\check-0.8.7.json`、`artifacts\settings-ui\15-windows-icons-light.png`、`16-windows-icons-dark.png` |

## 结果

| 编号 | 项目 | 系统 build / 权限 | 实际结果与证据 | 状态 |
| --- | --- | --- | --- | --- |
| A1 | Release 测试和构建、忽略项说明 | Windows 10 19045 / 当前用户 | `cargo test --release --locked --offline` 退出 0（456 通过）；`cargo build --release --locked --offline` 退出 0；重复构建 SHA-256 不变 | 通过 |
| A2 | 候选 EXE 自动检查与 `summary.json` | Windows 10 19045 / 当前用户 | `verify-release.ps1 -Candidate dist\v0.8.7\DiskGeekX.exe -ExpectedVersion 0.8.7 -EvidenceRoot dist\evidence` → `automaticResult=passed` | 通过 |
| A3 | 更新链路（自动） | 本机 | `update::`、`update_http`、`update_flow` 全部通过；真实清单/资产校验见 M5 预检 | 通过 |
| M1 | 干净 Windows 10 / 11 启动退出 | — | 本机非干净环境，未执行 | 待环境 |
| M2 | 标准用户 GUI 扫描、浏览、导出、取消、重扫 | — | 演示结果浏览已跑通；完整手工清单未执行 | 待人工 |
| M3 | GUI 右键菜单（排除/删除确认/原生菜单）与夹具前后核对 | — | 与 0.8.6 相同；夹具手动全流程仍未做 | 待人工 |
| M4 | 管理员 NTFS 整卷 MFT | — | 当前会话标准用户，未执行 | 待环境 |
| M5 | 更新源已发布候选版：前一版本启动 → 检查 → 下载 → 重启更新 | Windows 10 19045 / 当前用户 | 官方 0.8.6 `--check-update` 返回 `update_available`、`latest_version=0.8.7`；下载资产大小/哈希/版本与清单一致。GUI 下载与重启替换待用户本机执行 | 待人工（自动预检通过） |
| M6 | 反例：哈希不一致、目录不可写 | — | 哈希不一致自动测试通过；不可写 GUI 提示未手工 | 待人工 |
| R1 | 本版缺陷复现与影响回归 | Windows 10 19045 / 100% DPI | 文件夹使用 Windows 黄色系统图标；盘符根、文件夹、文件按 key 提取；`.txt` 与 `.exe` 图标内容不同；提取失败回退自绘 | 通过 |
| R2 | 性能影响 | Windows 10 19045 / 当前用户 | 图标按扩展名缓存，首帧每个可见类型约一次 `SHGetFileInfoW`；后续帧仅 clone texture handle；表格滚动无新增磁盘 I/O | 通过（单环境） |
| R3 | 视觉和资源影响 | Windows 10 19045 / 深色+浅色 / 100% DPI | `15-windows-icons-light.png`、`16-windows-icons-dark.png`：16px 系统图标、12px 正文、22px 行高；与资源管理器默认密度一致 | 通过（单环境） |

## 问题和复跑

| 项目 | 首次失败的产物哈希 / 证据 | 修复或补验 | 复跑产物哈希 / 证据与结果 |
| --- | --- | --- | --- |
| 文件夹被识别为磁盘图标 | 首轮 `C:\` 作为 USEFILEATTRIBUTES 路径返回盘符图标 | 普通文件夹改用 `C:\__spacelens_folder__`，盘符根单独一个 key | `15-windows-icons-light.png`：黄色文件夹图标；盘符根走 Drive key |
| 首轮构建被运行中实例占用 | `Access is denied` | 先停止测试实例再构建 | 构建成功，哈希与候选包一致 |

## 放行

| 字段 | 记录 |
| --- | --- |
| 结论 | 自动项（A1–A3）通过；R1–R3 通过；M5 自动预检通过。已作为 `v0.8.7` 最新版发布，GUI「重启并更新」待用户本机完成 |
| 未通过的必需项及后续动作 | M5 仅剩 GUI 下载与重启替换；M3 夹具手工核对补填 |
| 上传前核对的分发文件 SHA-256 | `0F60B8556ECEF13AE6815C35DD332E4225B1C4927ECC447FCB8AD7DB347925DD`（与 Release 资产、`latest.json` 一致） |
| 发布负责人 / 日期 | 自动化代理（代发布）/ 2026-12-17 |
