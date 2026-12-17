# 架构说明

本文描述 Disk Geek X 的模块划分、扫描路径与数据流，供二次开发与代码审阅使用。

## 总体结构

单个 Rust crate 同时产出 `lib` 与 `bin`：

- `src/lib.rs` 声明全部模块，供集成测试与脚本 `use spacelens::…`；
- `src/main.rs` 只做启动装配：有任意命令行参数走 CLI，零参数启动 egui 窗口。

```text
main.rs ──► cli.rs ──► scan::start() ──► ScanEvent 流 ──► report.rs / export.rs
   │                        │
   └──► app.rs ──► ui/*      └──► model::Tree（entries + parent/child）
```

## 模块职责

| 模块 | 职责 |
|---|---|
| `model.rs` | `Entry`（名称/大小/分配大小/文件数/时间/属性）与 `Tree`（`Vec<Entry>` + 父引用）；后序汇总把子项累加到父项 |
| `scan/mod.rs` | 扫描入口 `start()`、`ScanEvent` 事件契约、`ScanOptions`、错误类型；线程分派与 panic 隔离 |
| `scan/volume.rs` | 卷探测：`GetVolumePathNameW` / `GetDriveTypeW` / `GetVolumeInformationW`；打开卷（`FILE_FLAG_NO_BUFFERING`）；`FSCTL_GET_NTFS_VOLUME_DATA`；`FSCTL_GET_RETRIEVAL_POINTERS` 取 `$MFT` 区间 |
| `scan/mft.rs` | FILE 记录解析：签名校验、USA fixup、在用标志、属性 0x10/0x20/0x30/0x80 遍历（含非驻留 data run 与实际分配大小） |
| `scan/mftscan.rs` | 主扫描循环：按 MFT 区间批量读（每批最多 512 条）、双缓冲、后台解析线程、进度节流 |
| `scan/tree.rs` | 建树：`HashMap<记录号, 下标>` + 父引用挂接；扩展记录（`base_ref != 0`）归并到基础记录；序列号识别记录复用 |
| `scan/fallback.rs` | 目录枚举回退：迭代式遍历（显式栈）、不跟随重解析点、不可访问项计入 `skipped` |
| `scan/ctx.rs` | 扫描会话上下文：事件发送、取消标志、进度节流 |
| `scan/win.rs` | Win32 辅助：宽字符串、句柄 RAII、页对齐缓冲 |
| `app.rs` | 应用状态：驱动器枚举、事件泵（每帧限量消费，避免大卷扫描掉帧）、排除路径剪枝、导出、最近扫描、错误文案 |
| `shell.rs` | Windows Shell 集成：移入回收站（`SHFileOperationW`）、原生右键菜单（`IContextMenu`）；仅界面在用户确认后调用，CLI 不经过此路径 |
| `ui/*` | egui 视图：主题常量、首页、命令条、结果表格（Windows Shell 图标）、treemap、右键菜单、设置窗口（语言/主题/更新/关于）、状态栏、输入与截图钩子 |
| `cli.rs` | 参数解析（位置参数与长选项等价）、CLI 执行、退出码、错误落盘 |
| `export.rs` | CSV/JSON 流式写出（逐条写、按需沿父链构造相对路径，内存与节点总数无关） |
| `report.rs` | Agent 报告（`spacelens.agent-report/1`）与自描述契约（`spacelens.contract/1`） |
| `reclaim.rs` | `reclaim_class` 纯函数分类，无 IO、无系统时间 |
| `settings.rs` | 设置持久化（`%APPDATA%\SpaceLens\settings.json`，便携模式写 EXE 目录）：语言、主题、永久排除、更新偏好 |
| `update/*` | 自动更新：清单校验、WinHTTP 传输、SHA-256、下载、就地替换/回滚、更新器进程 |
| `ui/update.rs` | 更新界面状态机：命令条按钮、对话框、启动时 24h 节流检查 |
| `i18n/*` | 语言键与 15 种语言文案；按系统 UI 语言自动选择，`SPACELENS_LANG` 可覆盖 |

## 扫描路径选择

`scan::start()` 依据选项与运行环境决定实际模式：

1. `--mode mft`：要求本地 NTFS、整卷、能打开卷并读到卷参数与 MFT 区间，且进程有管理员权限；否则报错。
2. `--mode dir`：无条件可用，走目录枚举。
3. `--mode auto`（默认）：能走 MFT 就走，否则自动回退并在报告/状态栏写明 `fallback_reason`。

非管理员会话下 `mft` 请求会在打开卷阶段失败；这些告警会写入报告的 `warnings`，因此"退出码 0"不等于"数据完整"。

## 数据流

1. `scan/volume.rs` 定位卷与 `$MFT` 数据区间；
2. `scan/mftscan.rs` 批量读取并交给解析线程；
3. `scan/mft.rs::parse_record` 把一条 FILE 记录解析成 `ParsedRecord`；任何越界/损坏返回 `None`，由调用方计入 `skipped`；
4. `scan/tree.rs` 把记录挂到父节点，形成 `model::Tree`；
5. 扫描结束后做后序汇总：父项的 `size` / `alloc` / `files` 累加子项；
6. 消费方：GUI 表格与 treemap，或 CLI 的 CSV / JSON 报告。

`mft` 模式的 `alloc` 来自 `$DATA` 非驻留头，是真实分配大小；`dir` 模式拿不到，用逻辑大小近似。

## 线程模型与 panic 隔离

- 读取线程与解析线程通过 `crossbeam_channel` 传递缓冲区所有权（双缓冲，读取与解析重叠）；
- `scan::start()` 用 `std::panic::catch_unwind` 隔离解析线程：MFT 记录来自可能损坏的卷，属不可信输入；
- 因此 `Cargo.toml` **刻意不设置** `panic = "abort"`——否则 `catch_unwind` 失效，单条坏记录会终止整个进程。代价是约 250 KiB 的体积增量。

## 导出

- CSV（`--out`）：10 列，含 `path_abs` 与 `reclaim_class`；GUI 和 `--csv` 使用旧 8 列格式；
- JSON：CLI 专属（`--json` 旧报告 / 同名 `.json` Agent 报告）；
- CSV 为 UTF-8 带 BOM、CRLF，字段按 RFC4180 转义；GUI 导出在后台线程写文件；
- 导出的是整棵扫描结果（永久/临时排除的子树已剪掉），不受界面展开/筛选影响。

## 设置与便携模式

默认写 `%APPDATA%\SpaceLens\settings.json`。若 EXE 同目录存在 `DiskGeekX.portable` 标记文件，则设置写到 EXE 同目录的 `settings.json`，便于 U 盘携带。

## 自动更新

单文件 EXE 不能覆盖自身，因此更新分成"下载"和"替换"两段：

1. `update/check.rs` 拉取 `latest.json`（`spacelens.update/1`），严格校验 schema、版本、https、主机白名单、大小与 SHA-256 格式；
2. WinHTTP 下载到 `%LOCALAPPDATA%\DiskGeekX\updates\`，边下边算校验，大小或哈希不符立即删除；
3. 用户点「重启并更新」后，`update/apply.rs` 把当前进程复制成 `%TEMP%\DiskGeekX-updater-*.exe` 并启动，
   主进程退出；更新器等待父进程结束，重算哈希，把原文件改名为 `.old`、新文件移入原位、启动新版本；
4. 替换失败时用 `.old` 恢复；成功后 `.old` 保留到下一次更新。

只有"用户确认"才替换；目录不可写（如 Program Files）直接降级为手动下载，不尝试提权。
更新源地址在构建时通过 `DGX_UPDATE_URL` 注入；未配置时自动检查静默跳过。

## 可复现构建

`.cargo/config.toml` 的 `-Wl,--no-insert-timestamp` 去掉 PE 头里的构建时间；`build.rs` 在生成 `version.o` 后把 COFF 时间戳字段清零。同一机器、同一工具链、同一源码可逐字节复现产物；跨机器未验证。
