# Disk Geek X 1.1.2 单版验收记录

## 候选包

2026-12-27，用户已确认本地验收并授权发布。Codex 执行开发和发布核对，Actions 自动验收。对照 v1.1.1，本次仅改更新窗口布局、滚动和操作区。沿用未签名分发，说明英文在前、中文在后。使用标签干净检出、Rust 1.99.1、x86_64-pc-windows-msvc 静态 CRT，cargo test/build --release --locked。正式证据见 release-v1.1.2 和 win10-evidence-v1.1.2。

## 结果

| 项目 | 证据 | 状态 |
|---|---|---|
| A1、A3 | 正式构建、更新链路和打包 | 待验收 |
| A2、M1-W10 | 标准用户候选包冒烟、首页和正常退出 | 待验收 |
| R1、R3 | Win10 19045 标准用户会话 1，复验 win10-evidence-main 的 dialog-tests.log 通过。对照 before/after-standard.png 和 before/after-narrow.png，中文浅色和英文深色（125%）均清晰，长说明独立滚动，窄窗口操作换行且可点击。 | 通过 |
| R2 | 未改扫描、解析、内存或结果渲染 | 不适用 |
| M1-W11、M2 至 M6 | 下版复核。未改更新下载、替换与回滚机制 | 顺延 |

## 问题和复跑

[首次演练](https://github.com/DiskGeek/DiskGeekX/actions/runs/52066338320) 的 EXE SHA-256 为 ca8689b848e739751ab94fef3f3a6201d1cb93a172299dac77cc28eb1c13c8ba。自动检查通过，人工复核发现窄窗口示例背景与文字主题不一致。285e58d 将示例改为与正式程序一致的每帧应用主题。[复验](https://github.com/DiskGeek/DiskGeekX/actions/runs/52067622206) 使用独立示例，模拟目标版本 1.1.3，不随包分发。

## 放行

待正式工作流和公开资产复核。
