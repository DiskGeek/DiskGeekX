# Disk Geek X 单版内部验收记录 — 0.9.1

## RC2 — 2026-12-18，按用户指示例外放行

开发与本机验收：Codex。源码 `6de0e95`（构建时尚未提交的四个跟踪文件与该提交一致，未跟踪网站文件等不参与构建）。OpenGL 初始化失败且应用尚未创建时才尝试一次 DX12；正常启动仍用 Glow。未改变 CLI、扫描、排除及删除契约。以前的 RC1 记录仅用于对照。

证据根 `dist/qa091/`（不入库）。工具链 Rust/Cargo 1.99.1 x86_64-pc-windows-gnu，`DGX_UPDATE_URL=https://github.com/DiskGeek/DiskGeekX/releases/latest/download/latest.json`。未签名，沿用 SHA-256 校验。仅分发下列 ZIP、EXE 和清单，勿上传测试目录。

| 文件 | 字节 | SHA-256 |
| --- | ---: | --- |
| `package/DiskGeekX.exe` | 11693568 | `50A05A65C41FF285C70DBB6AC27F661BA1D0FA928F50DE2D4A1D04FC46280285` |
| `DiskGeekX-0.9.1-win64.zip` | 5217021 | `71D13D31641306C4ECE8953E555014073ECFF607DCC68FB62F19097C94BD39BD` |

构建目录 `193323/`、解包、宿主独立目录及来宾 EXE 哈希一致。`package/RELEASE-NOTES.md` 英文在前、`---`、中文在后，`make-update-manifest.ps1` 生成 `package/latest.json`。新候选取代旧 `dist/v0.9.1` 和旧同名 ZIP，不得混用。

| 项目 | 结果与证据（仅 RC2） | 状态 |
| --- | --- | --- |
| A1 | `cargo build --release --locked --offline`、`cargo test --release --locked --offline` 均为 0。466 单元、30 集成通过，忽略 4 库、2 集成、1 示例；忽略项目同下方列表，手工进度及性能另验。`193323/build.log`、`tests.log`。 | 通过 |
| A2 | 对解包 EXE 执行 `verify-release.ps1`，前后哈希一致，`candidate-smoke-20261218T113357Z-fc28044aa910/summary.json` 为 passed。 | 通过 |
| A3 | `193323/a3.log`：update:: 50、update_http 6、update_flow 5 全通过。 | 通过 |
| M1 | 独立断网 Hyper-V `DGX-QA091-W10`，全新 Windows 10 Pro 19045 x64，无开发工具链。交互账户受限令牌，程序显示标准用户，首页、关于 0.9.1、退出正常；未见签名弹窗。`dual.png`、`hiHome.png`、`hiAbout.png`、`exitRC.png`。尚缺 Windows 11 x64。 | 待环境 |
| M2 | 宿主 Win10 19045，非提升。`host/export.csv` 8 列、8 行，`host/cli.json` 与 `cli.csv` 同根对账 3 文件 6144 字节，无跳过或警告。`host/stopped.png` 停于 32567 文件，`complete.png` 重扫 35626 文件。 | 通过 |
| M3 | `host/selected.txt` 确认 E 盘独立解包版定位 C，复制 A 路径正确。`session.png`、`permanent.png`、`restarted.png` 验证表格临时排除 A、树图永久排除 C、重启仅保留 C。`shell.json` 原生菜单，`confirm.json` 确认框取消，`after.csv` 与原夹具 `before.csv` 一致。尚缺用户当场确认的 GUI 回收站正向验收。 | 待人工 |
| M4 | 同一 VM，独立新建 512 MiB 动态盘，NTFS T:。管理员 CLI `T: C:\rc\mft.csv --mode mft` 退出 0，`193323/mft.json` ok/admin/mft，CSV 6 行。12345 B 夹具与两个系统文件 12+76 B 合计 12433 B，分配 16384 B。跳过 223 条记录，可能含空闲或不可解析记录，不推断整卷无遗漏。`mftgui.png` 管理员 GUI 同卷 3 文件、12 KiB、16 KiB、跳过 223。 | 通过 |
| M5 | v0.9.1 已发布为 GitHub Latest（9680f5c），三个资产的 GitHub SHA-256 均与本地一致。官方 0.9.0 `--check-update` 退出 0，返回 update_available / 0.9.1，大小与哈希一致（`online-202210.json`）。尚未完成干净系统 GUI 下载、重启、.old 与便携设置核验。 | 待环境 |
| M6 | 哈希不一致自动测试通过；未验证真实不可写目录与错误哈希 GUI 提示。须使用隔离测试源，不篡改线上资产。 | 待环境 |
| R1 | `candidate/err.txt` 为旧包启动失败 OpenGL 2.0；仅启用 wgpu 未选到适配器，显式 DX12 后运行成功。实际候选 Windows 10 虚拟机启动通过；工作区定位失败原因见下。 | 通过 |
| R2 | `bench-plan.txt` 先定阈值；`bench.csv` 同机同夹具暖缓存各三轮，1100×720，弹窗提交到树图色块可见，0.9.0/RC2 中位数 212/225 ms，峰值工作集 240013312/240504832 B，增幅低于 500 ms 和 32 MiB。此为宿主交互抽样，非大盘性能结论。 | 通过 |
| R3 | `host/zhrules.png`、`single.png` 中文浅色长路径 3→2；`host/rules.png`、`locked.png`、`reset.png`、`pending.png`、`rescanned.png` 英文深色写失败保持 1，解锁重置到 0、主动重扫。`hiRules.png` 来宾 1024×768、125% 缩放短路径及折行减号右对齐，文案正确。 | 通过 |

定位复验：工作区解包路径继承 Low Mandatory Level，普通 E 盘独立目录无此标签（`workspace-acl.txt`、`standalone-acl.txt`）。RC1 同一 EXE 移到普通目录后选中正确目标；RC2 也验证成功。与启动目录限制相关，不是盘符差异。未降低权限保护，未采用只启动 Explorer 就报告成功的实验方案。VM 已正常关闭，安装介质已卸载；未修改其他测试机。

**放行结论：用户知悉上述缺口后指示「先发布吧，下个版本在验收win 11」。本次例外放行，不等同于全部通过。** Windows 11 x64 列入下一版本必验项。M3、M5、M6 未闭环部分仍保留，发布后补验。2026-12-18 由 Codex 代发布，上传前已核对以上两项哈希和清单。仅适用于本次 RC2，候选变更须重新验收。

---

## 历史 RC1（已作废，以下结果不计入 RC2）
## 候选包

| 字段 | 本版记录 |
| --- | --- |
| 版本 / 日期 | 0.9.1 / 2026-12-18 |
| 候选文件名与内部路径 | `dist\v0.9.1\DiskGeekX.exe`；外层 `dist\DiskGeekX-0.9.1-win64.zip` |
| 分发文件 SHA-256 / 字节数 | EXE `E387B8BA301D6EE375BBF24DC7A24A3CE799C48999AF972DA891BCDA5B66A499` / 5,660,672；ZIP `C830A258F9EE2F70FEF3D2AB626BC270B23FA2A21FE09C7481202FCA0476F636` / 2,836,713 |
| 内含 EXE SHA-256（如适用） | ZIP 内 EXE 与上表一致 |
| 源码提交 / 工作区 | `520e3e5` + `src/ui/settings.rs` 仅测试改动，复构哈希不变。未跟踪的站点、脚本、验收文档及截图未参与构建。 |
| 工具链 / 构建目标与命令 | rustc/cargo 1.99.1，`x86_64-pc-windows-gnu`；`$env:DGX_UPDATE_URL='https://github.com/DiskGeek/DiskGeekX/releases/latest/download/latest.json'; cargo build --release --locked --offline` |
| Authenticode 状态 / 签名决定 | `NotSigned`（沿用 SHA-256 校验与无签名策略） |
| 影响范围 / 修复项 / 对照版本 | 排除管理行内减号右对齐并垂直居中；批量按钮改为「全部重置 / Reset all」；对照 0.9.0 |
| 发布说明语言 | 中英双语，英文在前 |
| 开发 / 验收 / 发布 | 自动化代理 / 本机自动项复验 / 尚未放行 |
| 内部证据位置 | `dist/evidence/layout-091.log`、`dist/evidence/gnu-091.log`、`dist/evidence/candidate-smoke-20261218T093720Z-2824c7db71a8/summary.json`、`artifacts/exclusion-ui3/fixed.png`（此前截图） |

## 结果

| 编号 | 项目 | 系统 build / 权限 | 实际结果与证据 | 状态 |
| --- | --- | --- | --- | --- |
| A1 | Release 测试与构建 | Windows 10 19045 / 当前用户 | GNU 工具链 `cargo test --release --locked --offline` 和同参数 build 均通过，466 库测试、30 集成测试通过。忽略项为导出样本、表格及树图基准、对比度报告、两项真实目录进度和文档示例，无排除管理测试被忽略。系统 MSVC 离线缓存缺失见 `dist/evidence/recheck-091.log`，已换回原 GNU 工具链。 | 通过 |
| A2 | 候选 EXE 自动检查 | Windows 10 19045 / 当前用户 | 在 `dist/verify/ui091-recheck` 对 ZIP 解包所得 EXE 运行 verify-release.ps1，automaticResult=passed，前后哈希与独立 EXE、复构产物一致。 | 通过 |
| A3 | 更新链路（自动） | 本机 | update:: 50 项、update_http 6 项、update_flow 5 项通过；本地清单含中英说明，大小及哈希匹配。 | 通过 |
| M1 | 干净 Windows 10 / 11 启动退出 | — | 本机非干净环境，未执行 | 待环境 |
| M2 | 非提升 GUI 扫描、浏览、导出、取消、重扫 | Windows 10 19045 / 中完整性 | 中文空格样本、表格与树图、8 列导出、取消与重扫通过，见下。 | 通过 |
| M3 | GUI 右键菜单与夹具核对 | 同上 | E 盘运行时定位报错 5，C 盘副本通过；复制、临时/永久排除、原生菜单、取消删除通过。尚未确认执行实际 GUI 删除。 | 失败 |
| M4 | 管理员 NTFS 整卷 MFT | — | 当前会话标准用户，未执行 | 待环境 |
| M5 | 前版更新至候选版 | — | GitHub 未找到 v0.9.1，尚不能验证线上升级。待受控更新源可用后核对下载、替换、重启与回滚文件。 | 待环境 |
| M6 | 反例：哈希不一致、目录不可写 | — | 哈希不一致自动测试通过；不可写 GUI 提示未手工 | 待人工 |
| R1 | 原问题回归 | egui 离屏 | `exclusion_reset_labels_and_minus_alignment` 验证单行、长路径换行、右端对齐、垂直居中、临时项隐藏与中英按钮文案。 | 通过 |
| R2 | 性能 | — | 未修改扫描、解析或结果渲染性能。 | 不适用 |
| R3 | 界面与交互 | Windows 10 19045 / 96 DPI | 解包版中文浅色、英文深色、长路径、单项恢复、批量重置、写入失败恢复通过。离屏覆盖 480pt/100% 和 330pt/150%，待补实机高 DPI。 | 待人工 |

### 2026-12-18 本机复验

证据目录 `dist/verify/ui091-recheck/`。ZIP 解包 EXE 使用独立便携设置，未改用户设置。Shell 启动曾提示安全警告并取消；直接创建进程后完成以下测试。当前账户管理员组仅用于拒绝，CLI `is_admin=false`，不视为干净系统。

- `results.png`、`export.csv`、`control2.json`、`control2.csv`：`中文 样本` 含 A/sub、B、C，3 个文件共 6144 B。GUI 8 列与 CLI 10 列各 8 行，逐行名称、大小、文件数、属性一致。CLI 退出 0，dir，跳过 0，无告警。扫描仓库 target，`progress.png` → `cancel4.png`（部分结果 31290 项）→ `complete.png`（重扫 33424 个文件、跳过 0）。前几次点击未赶上取消窗口，不计为通过。
- `rules.png`、`locked.png`、`single.png`、`reset.png`：锁定便携设置时移除长路径失败，仍为 3 条；解锁后重试仅剩 A、C，再重置为 0。`context.png`、`session.png`、`tree.png`、`perm.png`：复制 A 路径匹配，表格临时排除 A，树图永久排除 C。原生菜单观察到同进程 `#32768`，Esc 关闭。B 的删除确认框显示准确路径，选择 No。`before.csv`、`after.csv`、`final.csv` 文件哈希清单一致。
- `dark.png`、`persisted.png`：重启后仅 C 仍排除，A 恢复，合计 3072 B。`pending.png`、`banner.png`、`rescan.png`：Reset all 后保留旧结果，点击 Rescan now 才恢复 6144 B。
- `reveal.png`、`reveal2.png`：从 E 盘解包目录运行，右键 C → 在资源管理器中打开，两次返回 Access is denied。`shell-control.json`：同一目标独立 STA 调用解析和定位均返回 0。相同 SHA-256 EXE 从 C 盘临时目录运行成功选中同一 C 文件夹（`local-reveal.png`、`local-selected.txt`）。尚不能确定拒绝访问的原因，保留失败记录，需在隔离环境对照复测。

## 问题和复跑

| 项目 | 首次失败的产物哈希 / 证据 | 修复或补验 | 复跑产物哈希 / 证据与结果 |
| --- | --- | --- | --- |
| 减号紧贴路径、未靠右/居中；按钮文案过长 | 用户截图 | 按换行路径高度分配整行，路径左中、减号右中；文案改「全部重置」 | `fixed.png`；EXE `E387…A499` |

## 放行

| 字段 | 记录 |
| --- | --- |
| 结论 | A1–A3、M2 和 R1 通过；M3 存在可复现失败，暂停推送和发布。 |
| 未通过的必需项及后续动作 | 补齐 M1、M3–M6、R3 后重新核对分发包。M5 依赖已发布更新源，需明确预发布验证安排。 |
| 本地候选哈希 | 见上表；未上传，发布前须再次核对。 |
| 发布负责人 / 日期 | 尚未放行 |
