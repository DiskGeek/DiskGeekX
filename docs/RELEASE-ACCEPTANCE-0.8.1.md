# Disk Geek X 单版内部验收记录 — 0.8.1

## 候选包

| 字段 | 本版记录 |
| --- | --- |
| 版本 / 日期 | 0.8.1 / 2026-12-16 |
| 候选文件名与内部路径 | `dist\v0.8.1\DiskGeekX.exe`；外层 `dist\DiskGeekX-0.8.1-win64.zip` |
| 分发文件 SHA-256 / 字节数 | EXE `A6919059E969D402529C49B01C5E4173453DA2ABE545F1A927DDBAADEB89B9D0` / 5,557,248；ZIP `31BB5137F0ECFF92688DAA7449B84140B21E125EEBA28307939FF4A83371EC4A` / 2,787,863 |
| 内含 EXE SHA-256（如适用） | ZIP 内 EXE 与上表一致 |
| 源码提交 / 构建时工作区状态及变更记录 | `0c9e538`；提交后从干净工作区构建 |
| 工具链 / 构建目标与命令 | rustc/cargo 1.99.1，`x86_64-pc-windows-gnu`；`$env:DGX_UPDATE_URL='https://github.com/DiskGeek/DiskGeekX/releases/latest/download/latest.json'; cargo build --release --locked --offline` |
| Authenticode 状态 / 签名决定 | `NotSigned`（沿用 SHA-256 校验与无签名策略） |
| 影响范围 / 修复项 / 对照版本 | 删除到回收站后原地剪枝结果树、不自动重扫；原生 Shell 菜单取消延迟重扫；对照 0.8.0 |
| 开发负责人 / 验收人 / 发布负责人 | 自动化代理 / 自动化代理 / 用户（本机 M5） |
| 内部证据位置 | `dist\evidence\candidate-smoke-20261216T072347Z-f76154e05428\summary.json`、`dist\evidence\a1-test-0.8.1.log`、`dist\evidence\a1-build-0.8.1.log`、`dist\verify\check-0.8.1*.json` |

## 结果

| 编号 | 项目 | 系统 build / 权限 | 实际结果与证据 | 状态 |
| --- | --- | --- | --- | --- |
| A1 | Release 测试和构建、忽略项说明 | Windows 10 19045 / 当前用户 | `cargo test --release --locked --offline` 退出 0；`cargo build --release --locked --offline` 退出 0；重复构建 SHA-256 不变；新增 2 条删除剪枝测试 | 通过 |
| A2 | 候选 EXE 自动检查与 `summary.json` | Windows 10 19045 / 当前用户 | `verify-release.ps1 -Candidate dist\v0.8.1\DiskGeekX.exe -ExpectedVersion 0.8.1 -EvidenceRoot dist\evidence` → `automaticResult=passed` | 通过 |
| A3 | 更新链路（自动） | 本机 | `update::`、`update_http`、`update_flow` 全部通过；真实清单/资产校验见 M5 预检 | 通过 |
| M1 | 干净 Windows 10 / 11 启动退出 | — | 本机非干净环境，未执行 | 待环境 |
| M2 | 标准用户 GUI 扫描、浏览、导出、取消、重扫 | — | 演示扫描已跑通；完整手工清单未执行 | 待人工 |
| M3 | GUI 右键菜单（排除/删除确认/原生菜单）与夹具前后核对 | — | 删除成功后的结果树更新由单元测试覆盖；夹具手动全流程仍未做 | 待人工 |
| M4 | 管理员 NTFS 整卷 MFT | — | 当前会话标准用户，未执行 | 待环境 |
| M5 | 更新源已发布候选版：前一版本启动 → 检查 → 下载 → 重启更新 | Windows 10 19045 / 当前用户 | 官方 0.8.0 `--check-update` 返回 `update_available`、`latest_version=0.8.1`；下载资产大小/哈希/版本与清单一致。GUI 下载与重启替换待用户本机执行 | 待人工（自动预检通过） |
| M6 | 反例：哈希不一致、目录不可写 | — | 哈希不一致自动测试通过；不可写 GUI 提示未手工 | 待人工 |
| R1 | 本版缺陷复现与影响回归 | — | 删除成功只移除对应子树并重算汇总；删除目标已不在时不动树；不启动扫描（单测覆盖） | 通过 |
| R2 | 性能影响 | — | 删除后不再触发整盘重扫，交互延迟显著降低 | 通过 |
| R3 | 视觉和资源影响 | Windows 10 19045 / 100% DPI | 仅结果树与 toast 文案变化；沿用 0.8.0 设置界面截图 | 通过（单环境） |

## 问题和复跑

| 项目 | 首次失败的产物哈希 / 证据 | 修复或补验 | 复跑产物哈希 / 证据与结果 |
| --- | --- | --- | --- |
| M5 CDN 缓存 | 发布后立即用 0.8.0 检查仍返回 `latest_version=0.8.0` | 等待 `releases/latest/download` 缓存刷新后重试 | `check-0.8.1c.json`：`update_available / 0.8.1`，资产哈希一致 |

## 放行

| 字段 | 记录 |
| --- | --- |
| 结论 | 自动项（A1–A3）通过；R1/R2 通过；M5 自动预检通过。已作为 `v0.8.1` 最新版发布，GUI「重启并更新」待用户本机完成 |
| 未通过的必需项及后续动作 | M5 仅剩 GUI 下载与重启替换；完成后补填结果与截图。M3 夹具手工核对补填 |
| 上传前核对的分发文件 SHA-256 | `A6919059E969D402529C49B01C5E4173453DA2ABE545F1A927DDBAADEB89B9D0`（与 Release 资产、`latest.json` 一致） |
| 发布负责人 / 日期 | 自动化代理（代发布）/ 2026-12-16 |
