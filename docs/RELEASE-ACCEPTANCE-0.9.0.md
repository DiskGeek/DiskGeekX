# Disk Geek X 单版内部验收记录 — 0.9.0

## 候选包

| 字段 | 本版记录 |
| --- | --- |
| 版本 / 日期 | 0.9.0 / 2026-12-18 |
| 候选文件名与内部路径 | `dist\v0.9.0\DiskGeekX.exe`；外层 `dist\DiskGeekX-0.9.0-win64.zip` |
| 分发文件 SHA-256 / 字节数 | EXE `62B85323EED31505DD9742E11911EE4DACF6FD2F3501561D446678B759670C1B` / 5,657,600；ZIP `E6FD8BF6619440EE8CEDB7C390CDC178583DD96F3C9965DF509D3A89735CC28C` / 2,835,767 |
| 内含 EXE SHA-256（如适用） | ZIP 内 EXE 与上表一致 |
| 源码提交 / 构建时工作区状态及变更记录 | `fa4c0f3`；从干净工作区构建 |
| 工具链 / 构建目标与命令 | rustc/cargo 1.99.1，`x86_64-pc-windows-gnu`；`$env:DGX_UPDATE_URL='https://github.com/DiskGeek/DiskGeekX/releases/latest/download/latest.json'; cargo build --release --locked --offline` |
| Authenticode 状态 / 签名决定 | `NotSigned`（沿用 SHA-256 校验与无签名策略） |
| 影响范围 / 修复项 / 对照版本 | 新增 GUI 排除管理：仅永久规则、单项减号、恢复全部；状态栏计数/悬停；恢复后重扫提示；临时排除仍会话有效且不进入管理页；对照 0.8.9 |
| 发布说明语言 | 中英双语，英文在前 |
| 开发负责人 / 验收人 / 发布负责人 | 自动化代理 / 自动化代理 / 用户（本机 M5） |
| 内部证据位置 | `dist\evidence\candidate-smoke-20261218T063402Z-3e2322cb4808\summary.json`、`dist\evidence\a1-test-0.9.0.log`、`dist\evidence\a1-build-0.9.0.log`、`dist\verify\check-0.9.0.json`、`artifacts\exclusion-ui2\*.png` |

## 结果

| 编号 | 项目 | 系统 build / 权限 | 实际结果与证据 | 状态 |
| --- | --- | --- | --- | --- |
| A1 | Release 测试和构建、忽略项说明 | Windows 10 19045 / 当前用户 | `cargo test --release --locked --offline` 退出 0（465 通过）；`cargo build --release --locked --offline` 退出 0；重复构建 SHA-256 不变 | 通过 |
| A2 | 候选 EXE 自动检查与 `summary.json` | Windows 10 19045 / 当前用户 | `verify-release.ps1 -Candidate dist\v0.9.0\DiskGeekX.exe -ExpectedVersion 0.9.0 -EvidenceRoot dist\evidence` → `automaticResult=passed` | 通过 |
| A3 | 更新链路（自动） | 本机 | 更新模块测试全部通过；清单含中英 `notes`；真实资产大小/哈希/版本已核对 | 通过 |
| M1 | 干净 Windows 10 / 11 启动退出 | — | 本机非干净环境，未执行 | 待环境 |
| M2 | 标准用户 GUI 扫描、浏览、导出、取消、重扫 | — | 结果浏览与排除恢复已跑通；完整手工清单未执行 | 待人工 |
| M3 | GUI 右键菜单（排除/删除确认/原生菜单）与夹具前后核对 | — | 菜单文案与临时排除已验证；删除/Shell 全流程未重做 | 待人工 |
| M4 | 管理员 NTFS 整卷 MFT | — | 当前会话标准用户，未执行 | 待环境 |
| M5 | 更新源已发布候选版：前一版本启动 → 检查 → 下载 → 重启更新 | Windows 10 19045 / 当前用户 | 官方 0.8.9 `--check-update` 返回 `update_available`、`latest_version=0.9.0`；下载资产大小/哈希/版本与清单一致。GUI 下载/重启待用户本机执行 | 待人工（自动预检通过） |
| M6 | 反例：哈希不一致、目录不可写 | — | 哈希不一致自动测试通过；不可写 GUI 提示未手工 | 待人工 |
| R1 | 本版功能/视觉回归 | Windows 10 19045 / 100% DPI | 永久规则页仅列永久项；单项减号恢复并写回设置；恢复全部；空态；待重扫提示条/按钮；重启后永久规则保留；英文深色长路径不溢出（`permanent-only.png`、`minus-restored.png`、`permanent-empty.png`、`after-restart.png`、`en-dark.png`） | 通过（单环境） |
| R2 | 范围收窄一致性 | Windows 10 19045 / 当前用户 | 管理页不再显示范围切换或临时批量恢复；临时排除仍只存会话且不进入管理页；CLI/CSV/JSON 未改 | 通过 |
| R3 | 保存失败/父级覆盖 | 本机隔离设置/单测 | 父级覆盖单测通过；单项永久恢复的保存失败故障注入未做（沿用 0.8.9 的保存失败逻辑，但本版未重验） | 待人工 |

## 问题和复跑

| 项目 | 首次失败的产物哈希 / 证据 | 修复或补验 | 复跑产物哈希 / 证据与结果 |
| --- | --- | --- | --- |
| 首版布局范围切换过多、单项显示文字 | 用户反馈截图 | r2：只列永久规则、单项减号、保留恢复全部 | 新截图与 465 测试通过；EXE 哈希 `62B8…0C1B` |

## 放行

| 字段 | 记录 |
| --- | --- |
| 结论 | 自动项（A1–A3）通过；R1/R2 通过；R3 与 EX-03/05/06 的手工证据未闭环。已按用户 r2 指令发布 `v0.9.0`，作为最新版供实测 |
| 未通过的必需项及后续动作 | 补单项恢复保存失败注入、CLI 同根对照、完整 A/B/C 夹具、所有语言实机长文案；M5 GUI 下载/重启待用户 |
| 上传前核对的分发文件 SHA-256 | `62B85323EED31505DD9742E11911EE4DACF6FD2F3501561D446678B759670C1B`（与 Release 资产、`latest.json` 一致） |
| 发布负责人 / 日期 | 自动化代理（代发布）/ 2026-12-18 |
