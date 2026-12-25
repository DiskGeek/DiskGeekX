# Disk Geek X 1.1.1 发布验收记录

2026-12-25，正式标签 v1.1.1。仓库维护者授权发布，Codex 执行并复核，GitHub Actions 构建、验收和发布。说明见 [英文在前、中文在后的发布说明](releases/v1.1.1.md)。

- 候选：从标签提交独立检出，Rust 1.99.1，x86_64-pc-windows-msvc，静态 CRT，Release，未签名分发。仅发布 DiskGeekX.exe、DiskGeekX-v1.1.1-win64.zip、latest.json。
- 对照 v1.1.0（11,812,864 字节）：调整构建体积与运行库打包，启用自动发布，未改扫描、解析、导出、界面或性能算法。R1–R3 无对应产品改动；打包依赖风险由干净 Win10 上 A2 和 M1-W10 验证。M1-W11、M2–M6 顺延至下一版本，未计为通过。
- 放行条件：本次标签的 A1/A3、A2、M1-W10 均通过，双语说明、ZIP 内 EXE、清单与候选一致，草稿资产回读逐字节一致。由本次 Actions 的 release-v1.1.1/candidate.json、构建日志、win10-evidence-v1.1.1 下的 summary.json、home.png 和 win10-acceptance.json 记录实际结果。不得复用演练包。
