# Disk Geek X 1.1.1 发布验收记录

2026-12-25，正式标签 v1.1.1。仓库维护者授权发布，Codex 执行并复核，GitHub Actions 构建、验收和发布。说明见 [英文在前、中文在后的发布说明](releases/v1.1.1.md)。

- 候选：从标签提交独立检出，Rust 1.99.1，x86_64-pc-windows-msvc，静态 CRT，Release，未签名分发。仅发布 DiskGeekX.exe、DiskGeekX-v1.1.1-win64.zip、latest.json。
- 对照 v1.1.0（11,812,864 字节）：调整构建体积与运行库打包，启用自动发布，未改扫描、解析、导出、界面或性能算法。R1–R3 无对应产品改动；打包依赖风险由干净 Win10 上 A2 和 M1-W10 验证。M1-W11、M2–M6 顺延至下一版本，未计为通过。
- 放行条件：本次标签的 A1/A3、A2、M1-W10 均通过，双语说明、ZIP 内 EXE、清单与候选一致，草稿资产回读逐字节一致。由本次 Actions 的 release-v1.1.1/candidate.json、构建日志、win10-evidence-v1.1.1 下的 summary.json、home.png 和 win10-acceptance.json 记录实际结果。不得复用演练包。

## 实发结果：通过，已公开为 Latest

[Actions 51779440458](https://github.com/DiskGeek/DiskGeekX/actions/runs/51779440458) 使用标签提交 41bdcc48b77be6ad85450175b25b68a8b073b505，构建、Win10 验收、发布均首次成功。候选路径为 release-v1.1.1/v1.1.1/DiskGeekX.exe。

- A1/A3：cargo test --release --locked 和 cargo build --release --locked 均使用上述 MSVC 目标，通过 501 项，失败 0 项；忽略 7 项（导出诊断、两项 UI 性能、对比度报告、两项真实目录进度、一个文档示例），未改对应功能，不计为通过。详见 tests.log、build.log、build-toolchain.log。
- A2 / M1-W10：Windows 10 Pro x64 19045 标准用户，实际 EXE 版本 1.1.1，自动冒烟通过，前后哈希一致；已复核首页截图，窗口正常关闭，退出码 0。未签名，启动未受阻，未单独验证浏览器下载时的安全提示。
- EXE 9,889,792 字节，比 v1.1.0 减少 1,923,072 字节（16.3%）。ZIP 内外及公开下载 EXE 的 SHA-256：822C5531C733B99489FF65644EB9E56388C7A061AFB5FC36E7843E43BBC4EBF5。
- ZIP 4,282,276 字节，SHA-256：910E97D631835ED462C1CD8F8B79098AC5468B2856AAAE9A54D3E2DBBF470AB2。latest.json 1,175 字节，SHA-256：CBBF3549EAFE3664C6FF836C2CECE42A0CE7B3913D11B3D693C4A3041365A36C。
- 草稿三项资产回读一致；公开后确认 Latest 指向 v1.1.1，复下载 latest.json 及所指 EXE 与候选一致，清单含 en、zh-CN。未执行旧版本重启替换测试。
