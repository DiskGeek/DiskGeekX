# Disk Geek X

[English](README.md) | **简体中文**

用 **Rust + egui** 实现的 Windows 原生磁盘占用分析器：直接读取 NTFS `$MFT`，几秒内给出整卷的文件/目录体积排行，并把结果导出成 CSV / JSON 供脚本与 AI Agent 消费。

**[下载最新版本](https://github.com/DiskGeek/DiskGeekX/releases/latest)** — 单文件 `DiskGeekX.exe`（约 5.2 MiB），无需安装、无需运行库。

个人及非商业用途免费；商业或组织使用需获得商业授权：联系 **diskgeekx@gmail.com**，或见[商业授权说明](COMMERCIAL.md)。

> 内部标识仍沿用早期代号 `spacelens`（crate/lib 名、schema `spacelens.*`、设置目录 `%APPDATA%\SpaceLens`、环境变量 `SPACELENS_*`），
> 这样既有的脚本与配置不会因产品改名而失效。

---

## 功能

| 能力 | 说明 |
|---|---|
| **NTFS MFT 快扫** | 直接读 `$MFT`：按 512 条记录批量读取、双缓冲 + 后台解析线程，不遍历目录树。**需要管理员权限** |
| **目录枚举回退** | 非管理员 / 非 NTFS / 网络盘 / 子目录时自动降级，状态栏写明原因 |
| 结果浏览 | 6 列表格（名称 / 大小 / 占用空间 / 文件数 / 占比 / 修改时间），排序、筛选、展开折叠、双击展开 |
| 矩形树图 | squarify 布局，单击选中、双击钻取，含面包屑导航；可拖拽分隔条 |
| 筛选 | 通配符、扩展名、子串，多模式并集；祖先自动展开、命中片段高亮，`Esc` 清空 |
| 导出 | GUI「导出 CSV」和 CLI `--csv` 输出 8 列；需要 `path_abs`、`reclaim_class` 和配套 JSON 报告时，用 CLI `--out`。CSV 为 UTF-8 带 BOM |
| 右键菜单 | 表格和树图共用内置菜单：资源管理器定位、复制路径/名称、本次运行排除/始终排除（始终项写入设置）、删除到回收站（先弹原生确认）、原生 Windows Shell 菜单 |
| 设置 | 命令条齿轮打开统一设置：语言（跟随系统/15 种语言）、主题（跟随系统/深色/浅色）、排除管理（查看/恢复/切换范围）、检查更新、关于（产品、版本、版权、联系邮箱） |
| 多语言 | 15 种界面语言，可在「设置」里选择（跟随系统或指定语言）；`SPACELENS_LANG` 仍用于诊断覆盖 |
| 便携模式 | EXE 同目录放置 `DiskGeekX.portable` 标记文件 → 设置写到 EXE 旁边 |
| 自动更新 | 启动后台检查（24 小时节流）或手动检查 → 下载 → SHA-256 校验 → 重启时就地替换单文件 EXE；旧版本保留为 `.old` 可手工回滚。目录不可写时降级为手动下载 |

**写操作边界**：扫描与浏览不会修改被扫描的条目。**GUI** 右键菜单在用户明确确认后，可把单个条目移入回收站，或执行原生 Windows Shell 菜单里的命令。**CLI / Agent 契约仍是只读**：不提供删除、移动或重命名。导出、设置和诊断仍可写各自的输出文件。

## 构建

前置：Windows 10 1709+ / Windows 11、[Rust](https://rustup.rs)（stable）。

```powershell
cargo build --release      # 产物：target\release\DiskGeekX.exe
cargo test                 # 单元测试 + 集成测试
```

工具链选择：

- **GNU 目标**（`x86_64-pc-windows-gnu`，本项目默认）：需要 mingw-w64 在 `PATH` 上（提供 `x86_64-w64-mingw32-gcc`、`windres`）。`.cargo/config.toml` 会启用静态链接与 `-Wl,--no-insert-timestamp`（可复现构建）。
- **MSVC 目标**（`x86_64-pc-windows-msvc`）：只装 Rust + VS Build Tools 即可，不需要 MinGW；此时 EXE 的图标与 VERSIONINFO 资源会被跳过（`build.rs` 找不到 `windres` 只告警，不失败）。

仓库里若存在 `.toolchain/`（部分开发环境自带的便携工具链），`. .\scripts\env.ps1` 会在当前会话激活它；没有该目录时脚本回退到系统已安装的 Rust。

## 发版验收

每次发布前对实际分发包运行自动检查并完成必验项目。流程、命令和放行条件见[内部发版验收计划](docs/RELEASE-ACCEPTANCE.md)。

## 运行

```powershell
.\target\release\DiskGeekX.exe              # 零参数 = 启动 GUI
```

**任何命令行参数都会进入 CLI 模式**（不弹窗），便于脚本与 AI Agent 调用。

## 命令行

```text
DiskGeekX.exe <TARGET> <OUT.csv> [--top N] [--report R.json] [--mode mft|dir|auto]
DiskGeekX.exe --scan <TARGET> --out <OUT.csv>
DiskGeekX.exe --scan <TARGET> --csv <OUT.csv>        # 旧版 8 列
DiskGeekX.exe --print-contract <OUT.json>            # 只导出契约，不扫描
DiskGeekX.exe --check-update <OUT.json>              # 检查更新（写 JSON，不弹窗）
```

`--check-update` 的退出码：`0` 查询成功（已是最新或可更新，看 JSON 的 `status`）/ `1` 网络、清单或写盘错误 / `2` 参数错误。
`status` 取值 `up_to_date` / `update_available` / `error`，schema 为 `spacelens.update-check/1`。

| 参数 | 说明 |
|---|---|
| `<TARGET>` | 分区 `C:` / `C:\`，或目录（相对路径按启动时的工作目录解析） |
| `<OUT.csv>` | 输出 CSV；默认把扩展名替换为 `.json` 作为报告路径，可用 `--report` 指定。不同输出须使用不同路径，如默认路径与 CSV 冲突，退出码为 `2`。父目录自动创建 |
| `--top N` | 只写体积最大的前 N 行（**N 含根行**）。报告里的总量仍是全量，但截断后 `id/parent` 不完整，不能重建树 |
| `--mode` | `auto`（默认）/ `mft`（需管理员 + 本地 NTFS）/ `dir`（无条件可用） |
| `--include-metafiles` | 保留 NTFS 元文件（`$MFT`、`$Extend` 等，默认剔除） |
| `--progress-trace <tsv>` | 诊断用：把每个进度事件写成 `elapsed_ms<TAB>done<TAB>total` |

退出码：`0` 成功 / `1` 运行期错误 / `2` 参数错误 / `3` 被取消。参数错误的详细原因写在 `%TEMP%\spacelens-cli-error.txt`。

CSV（`--out`）列：`id,parent,name,size,alloc,files,mtime,attrs,path_abs,reclaim_class`。即使用相对目录扫描，`path_abs` 和报告的 `target_abs` 也是绝对路径；`target` 保留原始参数。
`reclaim_class` 是基于路径/文件名的事实分类（`system_protected` / `cache` / `temp` / `log` / `installer` / `large_old` / `unknown`），**仅供清理工具参考，不是删除建议**；CLI 不提供删除能力（仅 GUI 可经确认删除）。

面向 AI Agent 的完整契约（报告字段、`reclaim_class` 语义、父子去重、删除必须由用户确认的硬性闸门）见 **[AGENTS.md](AGENTS.md)**。

## 项目结构

```
src/
  main.rs            启动装配（GUI 入口）
  lib.rs             库入口（同时供 tests/ 使用）
  cli.rs             命令行入口
  app.rs             应用状态、事件泵、驱动器枚举、导出、最近扫描
  model.rs           Entry / Tree 数据模型与后序汇总
  scan/              MFT 解析、卷探测、双缓冲扫描循环、建树、目录枚举回退
  ui/                egui 界面（主题 / 首页 / 命令条 / 表格 / 树图 / 菜单 / 状态栏）
  i18n/              多语言键表与各语言文案
  export.rs          JSON / CSV 导出 + 格式化工具
  reclaim.rs         可回收类别分类（纯函数）
  report.rs          Agent 报告与自描述契约
  settings.rs        设置持久化
  update/            自动更新（清单、WinHTTP、SHA-256、下载、替换/回滚）
scripts/             开发脚本（环境激活、窗口截图、GUI 输入驱动）
tests/               MFT 端到端、健壮性模糊、导出与取消的集成测试
docs/ARCHITECTURE.md 模块职责与数据流
```

## 测试

```powershell
cargo test
```

`tests/mft_end_to_end.rs` 用字节级构造的 MFT 记录跑「解析 → 建树 → 汇总」全链路；`tests/mft_robustness.rs` 用 4000+ 组畸形输入验证解析器永不 panic；另有导出、取消、进度分母等集成测试。

## 可复现构建

`.cargo/config.toml` 带 `-Wl,--no-insert-timestamp`，`build.rs` 会把图标资源的 COFF 时间戳清零。**同一台机器 + 同一套工具链 + 同一份源码**可以逐字节复现出相同的 EXE；跨机器位级复现未验证。

## 已知限制

- **MFT 快扫需要管理员**；普通权限自动走目录枚举（慢一个数量级）。
- 目录枚举路径拿不到真实分配大小，`alloc` 列用逻辑大小近似（`mft` 模式才是真实值）。
- `dir` 模式按目录项统计，硬链接可能重复计量；它标记但不进入 junction 等重解析点。扫描汇总与 Windows 卷已用空间口径不同，差异随卷而变，不应据此承诺可回收空间。
- 未实现 `FSCTL_GET_NTFS_FILE_RECORD` 单记录回退：MFT 区间定位失败的记录计入 `skipped`。
- 扫描是时间点近似，不保证与并发写入一致；无快照机制。
- 依赖 Windows 10 1709+ / Windows 11 的 UCRT（`api-ms-win-crt-*`）；Windows 7 / 8.1 需先装 UCRT 更新包。
- 大规模卷的全量 CSV 可能很大（约 67 万行 / ~237 MB），请先确认目标盘空间，或先用 `--top` 探索。
- **自动更新的更新源需在构建时配置**（`DGX_UPDATE_URL`）；未配置时自动检查静默跳过，手动检查提示"尚未配置更新源"。
- 0.6.0 之前的版本没有更新器，无法被本功能自动升级；首个可用链路是 0.6.0 → 后续版本。
- 更新包未做代码签名（只有 HTTPS + SHA-256），首次运行可能触发 SmartScreen/杀软提示。

## 许可

个人及非商业用途依据 [PolyForm Noncommercial 1.0.0](LICENSE) 免费使用。商业或组织使用需单独的商业授权：联系 **diskgeekx@gmail.com**，覆盖范围与申请方式见[商业授权说明](COMMERCIAL.md)。
