# Disk Geek X 1.1.2 单版验收记录
### 2027-01-02 官网更新：Codex 会话占用和 NTFS 分配大小

[官网单独部署](https://github.com/DiskGeek/DiskGeekX/actions/runs/53268903949)，main db3aef0da7ea0fa11ce177b94226fb5bfedf3158，原标签运行 52068649845。部署前复核 264/264。本地发布构建及四页静态 SEO 通过，site-build 和 site-deploy 成功，Cloudflare 9b0f0566-ce65-4666-afc6-dfcd5ff0e56d。重新下载 website 绕缓存逐字节复核 294/294，含定价、结账、截图和 CSV，缺失路径 404。首页与 Latest 均为 1.1.2，未重发软件。

各三轮标准权限 dir 扫描，零跳过及警告。Codex 只采集元数据，三轮共用同一时点的稳定汇总，稍后 PowerShell 示例复测时 JSONL 已增长。NTFS 用 FileStandardInfo 独立核对，公开 dir alloc 与实际分配不符的限制。Edge 159 报告截图，经本地及线上各 12 组 320/390/1280px 浅深偏好验证内链、问答、图片、CSV 和溢出。
### 2026-12-29 官网更新：AppData 真实 Edge 场景

[官网单独部署](https://github.com/DiskGeek/DiskGeekX/actions/runs/52478882911)，main fd9376363830117ef6b388dec93ce62c162b0365，原始标签运行 52068649845。部署前上一版 260/260 文件一致。本地构建及 SEO 通过，site-build 和 site-deploy 成功，Cloudflare 版本 dae87e93-c79c-47da-b125-7a6b92a99bd0。下载本次 website 后绕过缓存逐字节核实 264/264，含定价、结账、CSV 和截图，缺失路径返回 404。Latest 与首页均为 1.1.2，未重发软件。

Windows 10 build 19045 普通用户 dir 三轮，单一 Edge 配置目录 913252048 字节、11199 文件、389 子目录，未跳过、无警告。仅发布汇总与裁剪后的目录图。Edge 159 隔离配置展示缓存勾选，未清除。沿用现有评测表格和图片布局，修正 320px 路径断行。Edge 本地及线上各验证 320/390/1280px 浅深偏好、四张图片、两个 CSV、FAQ 键盘操作与内链。三条微软链接 HTTP 200。
### 2026-12-29 官网更新：Windows AppData 排查指南

[官网单独部署](https://github.com/DiskGeek/DiskGeekX/actions/runs/52469062683)，main 1185412185e5ebba838f568141408c2b15d9fcac，原标签运行 52068649845。部署前核对上一版 245/245 文件一致。site-build 和 site-deploy 均成功，Cloudflare 版本 dce2afad-1fc5-4ab6-b304-52755ea0ca52。GitHub Latest 与首页 softwareVersion 均为 1.1.2。软件任务跳过，未重发软件。重新下载 website 后绕缓存逐字节核对线上 260/260 文件一致，包含定价、结账及新附件，缺失路径返回 404。

[AppData 实测](https://diskgeek.com/appdata-folder-too-large)使用 v1.1.2 普通用户 NTFS 目录扫描。两组独立样本各三轮，7 文件、96 MiB，脱敏 CSV 一致。初版两文件示例触发程序目录保护，已改为独立目录并复测 cache 与 temp。新页与 C 盘指南静态 SEO 通过。Edge 浅深偏好 320/390/1280px 本地及线上通过，覆盖内链、溢出、FAQ 键盘展开、原图及 CSV 内容。本地拦截下载取消，正式域名实际下载成功并与产物一致。IndexNow 两个 URL 返回 200，未确认收录。

### 2026-12-29 官网 P2：WinDirStat 实名评测

[官网单独部署](https://github.com/DiskGeek/DiskGeekX/actions/runs/52430718251)，main 3975816，原始标签运行 52068649845。site-build、site-deploy 均成功，Cloudflare 版本 e5757ca7-7bf6-405f-86bc-397bbae5cabc。Latest 与首页 softwareVersion 均为 1.1.2，未重发软件。下载 website 产物绕缓存复核，首次 TLS 握手失败，完整重跑时两次连接超时自动重试成功，245/245 逐字节一致，缺失路径返回 404。

WinDirStat 2.9.3 和 Disk Geek X 1.1.2 各一次预热、六轮交替导出，逐文件核对 10001 个路径和逻辑字节数，非整盘或 GUI 性能结论。新页 SEO 检查通过；Edge 360/1280px 本地和线上各 18 组检查通过，含下载、问答和结果图。IndexNow 接收 3 个网址，未验证收录。

### 2026-12-28 官网 P2：AI Agent 增量分析与 C 盘排查

[官网单独部署](https://github.com/DiskGeek/DiskGeekX/actions/runs/52228715795)，main b654380，原始标签运行 52068649845。site-build、site-deploy 一次通过，Cloudflare 版本 e463cf57-dd5a-481d-9e64-575e98936f49。GitHub Latest 与线上 softwareVersion 均为 1.1.2，未重发软件。下载本次 website 并绕缓存复核 230/230 文件一致，含定价、结账和报告样例，缺失路径检查通过。

使用正式版 CLI 对隔离样本做两次目录扫描，无跳过或警告，PowerShell 核对 29 → 39 MiB（日志增加 8 MiB、新压缩包 2 MiB）。未扫描用户系统盘，未验证第三方 Agent 自主执行。修正新页页眉图标及 Windows 剪贴板换行测试后，Edge 360/1280px 本地检查通过，覆盖下载、折叠、任务复制和手动复制。两篇 SEO 离线检查通过，线上均为 HTTP 200。IndexNow 接收 5 个网址（HTTP 200），收录待观察。

### 2026-12-28 官网 P2 首批指南

[官网单独部署](https://github.com/DiskGeek/DiskGeekX/actions/runs/52226886664)，main db8c9f3，原标签运行 52068649845。site-build、site-deploy 首次通过，Cloudflare 版本 b7ea173f-1574-453d-985b-b016c9e15134。GitHub Latest 与官网 softwareVersion 均为 1.1.2。下载 website 产物绕缓存逐字节复核 201/201 一致，含定价、结账及缺失路径 404 检查。未重发软件。工作流仍提示 Node.js 20 弃用。

正式版目录扫描在临时目录输出时退出 1，改用独立可写工作目录后通过，公开示例采用后者。4 文件、30,000,800 字节，无跳过或警告；两次隔离启动确认便携标记改变设置路径。两篇指南离线 SEO 检查通过，线上均 HTTP 200。Edge 360px 和 1280px 各复核首页及五篇指南，12 组通过，含下载弹窗与新指南问答。IndexNow 接收首页、Windows 指南及两篇新指南（HTTP 200），未验证收录。

### 2026-12-28 官网 P1

[官网单独部署](https://github.com/DiskGeek/DiskGeekX/actions/runs/52217977127)，main 861213d，原标签运行 52068649845。site-build、site-deploy 均成功，Cloudflare 版本 6bed3db3-88d3-4ce2-9717-0596b1cd111d。GitHub Latest 与线上 softwareVersion 一致（1.1.2）。下载 website 产物绕缓存逐字节核对，173/173 一致，随机缺失路径返回 404。未重新发布软件。

Edge 线上 390px 和 1280px 各验证首页、三篇指南、商业授权与定价页，12 组通过。覆盖模拟场景、脚本复制、下载格式和试用草稿；商务配置使用测试响应，未实际支付或发送邮件。工作流提示 Node.js 20 弃用，未影响部署。

### 2026-12-28 官网运营统计

[官网单独部署](https://github.com/DiskGeek/DiskGeekX/actions/runs/52207916918)，main 6af2494，原标签运行 52068649845，site-build 和 site-deploy 均通过，未重发客户端。Cloudflare 版本 bd3e3f65-ac95-473e-98a9-38dd15407839。首页 softwareVersion 和 Latest 均为 1.1.2。初验误把不存在路由的空 404 响应当成 /404 资源；分开校验后，website 168/168 个文件绕缓存逐字节一致，随机不存在路径返回 HTTP 404。


## 候选包

2026-12-27，用户已确认本地验收并授权发布。Codex 执行开发和发布核对，Actions 自动验收。对照 v1.1.1，本次仅改更新窗口布局、滚动和操作区。沿用未签名分发，说明英文在前、中文在后。使用标签干净检出、Rust 1.99.1、x86_64-pc-windows-msvc 静态 CRT，cargo test/build --release --locked。正式证据见 release-v1.1.2 和 win10-evidence-v1.1.2。

## 结果

| 项目 | 证据 | 状态 |
|---|---|---|
| A1、A3 | Release 测试共 502 项通过，0 失败，8 项默认跳过。主题测试已在演练中单独执行。更新链路、构建和打包通过，详见 tests.log 和 build.log。 | 通过 |
| A2、M1-W10 | Windows 10 Pro x64 19045 标准用户会话 1，summary.json 冒烟通过，home.png 首页正常，win10-acceptance.json 记录退出码 0、NotSigned，前后 EXE 哈希一致。 | 通过 |
| R1、R3 | Win10 19045 标准用户会话 1，复验 win10-evidence-main 的 dialog-tests.log 通过。对照 before/after-standard.png 和 before/after-narrow.png，中文浅色和英文深色（125%）均清晰，长说明独立滚动，窄窗口操作换行且可点击。 | 通过 |
| R2 | 未改扫描、解析、内存或结果渲染 | 不适用 |
| M1-W11、M2 至 M6 | 下版复核。未改更新下载、替换与回滚机制 | 顺延 |

## 问题和复跑

[首次演练](https://github.com/DiskGeek/DiskGeekX/actions/runs/52066338320) 的 EXE SHA-256 为 ca8689b848e739751ab94fef3f3a6201d1cb93a172299dac77cc28eb1c13c8ba。自动检查通过，人工复核发现窄窗口示例背景与文字主题不一致。285e58d 将示例改为与正式程序一致的每帧应用主题。[复验](https://github.com/DiskGeek/DiskGeekX/actions/runs/52067622206) 使用独立示例，模拟目标版本 1.1.3，不随包分发。

## 放行

[正式工作流](https://github.com/DiskGeek/DiskGeekX/actions/runs/52068649845) 对应提交 6f9ac0d798f2191afd0a75bb8f548d40ed8190eb。2026-12-27 已公开为 GitHub Latest v1.1.2。已复下载公开更新清单、清单指向的 EXE 和 ZIP，核对版本、大小和 SHA-256。ZIP 内 EXE 与通过 Win10 验收的候选一致。相对 v1.1.1 的 9,889,792 字节增加 17,408 字节。

| 文件 | 字节数 | SHA-256 |
|---|---:|---|
| DiskGeekX.exe | 9907200 | 60a267cf41199bf8148ee2488671229629e5abe1da0ba2389bdd43e0b3f09ae0 |
| DiskGeekX-v1.1.2-win64.zip | 4285540 | 137adf2cc308fb02164582d3a87bb3f8e6c4a0dae94cf8c67fc7ac6d0b476907 |
| latest.json | 932 | 3cfdd515f9ddb10f5e6e3394bcd7a09d03a57ad7240939d120347159eae23d85 |

官网构建成功，部署因未配置 CLOUDFLARE_API_TOKEN 失败，工作流整体标记失败。GitHub Release 已公开。

### 官网恢复（2026-12-27）

原运行的官网产物缺少线上已有的定价和结账资源，不应直接重试旧部署。49cec0d 同步线上静态文件并允许从已通过构建、Win10 验收及发布的标签运行单独重建官网。未移动标签或重发软件。

用上表已校验的公开 EXE 和清单重新生成官网，Cloudflare 部署版本为 `4c0aa3b9-b001-44f6-be71-a44dc6193411`。仅 8 个版本相关文件更新，线上 34 个文件逐字节比对一致，首页 softwareVersion 为 1.1.2。此次为本机授权部署，不作为 Actions 自动部署通过的证据。

配置专用部署令牌后，从 main（e592250）触发 [Actions 官网单独部署](https://github.com/DiskGeek/DiskGeekX/actions/runs/52071943400)，复用原运行 52068649845 的已验收产物。site-build、site-deploy 和线上校验均通过，Cloudflare 版本为 `ba2a322b-3500-4c29-9483-02c8cd730659`。重新下载本次 website 产物，与官网 34 个文件逐字节比对一致，首页及 GitHub Latest 均为 1.1.2。未重新触发软件构建、Win10 验收或发布。
