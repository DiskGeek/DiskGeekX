# 自动更新实施计划（0.6.0）

## 1. 已确认的需求决策

来源：2026-12-13 会话，用户确认 `1A 2A 3B 4A 5A 6A 7A 8A`。

| # | 决策 | 取值 |
|---|---|---|
| 1 | 更新源 | GitHub Releases 的 `latest.json` 资产（`releases/latest/download/latest.json`） |
| 2 | 联网实现 | WinHTTP（`windows-sys`，不新增 crate），SHA-256 自实现 |
| 3 | 更新能力 | 检查 → 后台下载 → SHA-256 校验 → 重启时自动替换，保留上一版 |
| 4 | 检查时机 | 启动后台检查（24h 节流）+ 命令条手动检查 |
| 5 | 完整性校验 | HTTPS + 清单 SHA-256（无代码签名） |
| 6 | 安装位置 | 目录可写就地更新；不可写提示手动下载 |
| 7 | 验收入口 | 增加 `--check-update <OUT.json>` |
| 8 | 渠道 | 仅稳定版 |

**非目标**：增量/差分更新、静默强制安装、遥测、购买代码签名、安装包化（MSI/NSIS）、Beta 渠道。

## 2. 单文件形态为什么可行

运行中的 EXE 不能被覆盖，但可以被读取和复制。流程：

1. 下载到 `%LOCALAPPDATA%\DiskGeekX\updates\DiskGeekX-<ver>.exe`，校验大小与 SHA-256；
2. 用户点「重启并更新」→ 主进程把**自己**复制到 `%TEMP%\DiskGeekX-updater-<pid>-<tick>.exe`，
   以 `--apply-update <parent_pid> <src> <dst> <sha256>` 启动它，然后退出；
3. 更新器等待父进程结束（此时原 EXE 已无占用），重算 SHA-256，
   把原文件改名为 `<exe>.old`，把新文件移到原位置，启动新版本；
4. 任一步失败：把 `.old` 换回原位并写诊断；成功则保留 `.old` 供手工回滚。

设置、`DiskGeekX.portable` 标记、语言与扫描数据都不参与替换，因此便携模式不受影响。

## 3. 协议

清单 `spacelens.update/1`：

```json
{
  "schema": "spacelens.update/1",
  "version": "0.6.0",
  "published_at": "2026-12-20T00:00:00Z",
  "notes_url": "https://github.com/<owner>/DiskGeekX/releases/tag/v0.6.0",
  "notes": {
    "en": "### What's new\n- …",
    "zh-CN": "### 更新内容\n- …"
  },
  "mandatory": false,
  "asset": {
    "url": "https://github.com/<owner>/DiskGeekX/releases/download/v0.6.0/DiskGeekX.exe",
    "size": 5189120,
    "sha256": "<64 位十六进制>"
  }
}
```

校验规则（清单是不可信输入）：

- `schema` 必须精确匹配；未知字段允许（前向兼容）；
- `version` 必须是数字版本（四段比较，缺失补 0）；
- 资产 URL 必须 https、主机在白名单（`github.com` / `*.githubusercontent.com`）；
- `size` ∈ (0, 64 MiB]；`sha256` 必须 64 位十六进制；
- `notes_url` 若存在必须 https；
- `notes` 可选，按 BCP-47 语言标签（`en`、`zh-CN`、`zh-TW`…）提供发布说明；
  单语言 ≤8 KiB、总大小 ≤32 KiB、语言数 ≤24；空白条目忽略；
- 客户端优先使用当前界面语言的 `notes`；该语言不存在时回退 `en`；再没有则退回
  `notes_url` 链接（兼容 0.8.8 及更早清单）。不会用简体中文顶替繁体中文。
- `channel` 若存在必须是 `stable`。

更新源地址：编译期 `DGX_UPDATE_URL`，未设置时用 `DEFAULT_MANIFEST_URL`（含 `OWNER` 占位符）。
占位符状态下自动检查静默跳过、手动检查报"尚未配置更新源"。调试构建允许 `SPACELENS_UPDATE_URL`
运行期覆盖，仅用于本地联调。

## 4. 代码边界

| 文件 | 职责 |
|---|---|
| `src/update/mod.rs` | 常量、错误类型、版本、更新源配置、缓存目录 |
| `src/update/version.rs` | 四段版本解析与比较 |
| `src/update/url.rs` | HTTPS 地址解析、主机白名单（调试构建允许回环明文） |
| `src/update/manifest.rs` | 清单解析与严格校验 |
| `src/update/sha256.rs` | 流式 SHA-256（标准向量 + 分块一致性测试） |
| `src/update/http.rs` | WinHTTP GET：超时、代理回退、重定向上限、大小上限、最终主机校验 |
| `src/update/check.rs` | 拉清单、下载、校验、可写性判断、发起替换 |
| `src/update/apply.rs` | 更新器模式、替换/回滚、诊断日志、过期副本清理 |
| `src/ui/update.rs` | 界面状态机、命令条按钮、对话框、启动自动检查 |
| `src/cli.rs` | `--check-update` 与内部 `--apply-update` |
| `src/settings.rs` | `UpdatePrefs { auto_check, last_check_unix, skipped_version }` |

**明确不改**：扫描、模型、导出、只读边界；更新流程不写被扫描卷。

## 5. 安全约束

- 只允许 https；重定向后重新校验最终主机；
- 下载上限 64 MiB、清单上限 256 KiB，超限立即中止；
- 校验不过删除文件，绝不进入替换；
- 更新器替换前重算 SHA-256，不能当任意文件覆盖工具；
- 不自动提权：目录不可写就降级提示；
- 不静默安装：必须用户点「重启并更新」；
- 不上报任何标识，只发一次 GET。

## 6. 验收合同

| ID | 前置条件 | 操作 | 预期 | 验证方式 | 阻塞 |
|---|---|---|---|---|---|
| U1 | 单元测试 | `cargo test --lib update::` | 版本比较、清单校验、SHA-256 向量全绿 | 测试输出 | 是 |
| U2 | 本地回环 HTTP | `cargo test --test update_http` | GET、302 跟随、404、超限、连接失败均符合预期 | 测试输出 | 是 |
| U3 | 本地回环 HTTP | `cargo test --test update_flow` | 清单→下载→校验→缓存复用；篡改内容被拒且文件删除 | 测试输出 | 是 |
| U4 | 临时目录 | 替换/回滚单测 | 替换后字节一致、`.old` 存在、失败可回滚 | 测试输出 | 是 |
| U5 | 只读目录 | 在不可写目录运行替换 | 返回 `NoWriteAccess`，弹窗提供手动下载，原文件不变 | 手工/脚本 | 是 |
| U6 | 便携模式 | 升级后启动 | `settings.json` 与标记文件仍在，设置未丢失 | 手工 | 是 |
| U7 | 真实发布 | 0.6.0 → 0.7.0（或测试仓库） | 端到端自动更新成功，版本号变化 | 真实环境 | 是（待发布） |
| U8 | 真实 TLS | 访问 GitHub Release | TLS 正常、302 到资产域名、哈希一致 | 非沙箱环境 | 是（当前环境 TLS 被拦） |

**当前环境限制**：本会话沙箱禁止访问 TLS 凭据（`https` 报 Schannel
"No credentials are available in the security package"），因此 U7/U8 标"待环境"，
需在非沙箱会话或用户机器上补测；其余项已自动通过。

## 7. 发布流程（需要用户参与）

1. 配置提交者身份，创建首次提交（已完成）；
2. 建公开仓库并推送 `main`；
3. 构建 0.6.0：`DGX_UPDATE_URL=https://github.com/<owner>/DiskGeekX/releases/latest/download/latest.json`；
4. 生成 `latest.json`（`scripts/make-update-manifest.ps1`：自动核对 EXE 版本、大小与 SHA-256，
   并从 `RELEASE-NOTES.md` 的 `## English` / `## 中文` 段落生成 `notes`），与 EXE 一起上传为 release 资产；
5. 用 0.5.0 或 0.6.0 的前一候选包实测一次（U7），把结果填入单版验收记录。

```powershell
$env:DGX_UPDATE_URL = 'https://github.com/<owner>/DiskGeekX/releases/latest/download/latest.json'
cargo build --release --locked
.\scripts\make-update-manifest.ps1 -Exe .\target\release\DiskGeekX.exe -Version 0.6.0 `
    -Url https://github.com/<owner>/DiskGeekX/releases/download/v0.6.0/DiskGeekX.exe `
    -NotesUrl https://github.com/<owner>/DiskGeekX/releases/tag/v0.6.0
```

## 8. 本轮实施结果（2026-12-13）

| 项 | 结果 |
|---|---|
| 单元测试（debug） | 433 通过 / 0 失败 / 4 忽略（另过滤 1 项环境相关，见下） |
| 集成测试 | `update_flow` 5/5、`update_http` 6/6；其余既有集成测试 20/20 通过 |
| Release 构建 | `cargo build --release --locked` 成功，产物 `build-target\release\DiskGeekX.exe`，5,456,384 B，`tool_version=0.6.0` |
| Release 测试 | 433 通过 / 1 失败（环境）/ 4 忽略；`update_http` 在 release 下按设计跳过（仅调试构建允许回环明文） |
| `--check-update` 未配置更新源 | 退出码 1，JSON `status=error`，原因"尚未配置更新源"，符合预期 |
| 唯一失败项 | `app::tests::export_result_writes_desktop_file_and_toasts`：把文件写到桌面，被本会话沙箱拒绝（`Access is denied`）。与本次改动无关，属环境限制 |
| U7 真实升级 / U8 真实 TLS | 待环境：本会话沙箱无法访问 TLS 凭据（HTTPS 报 "No credentials are available in the security package"），需在非沙箱会话或用户机器补测 |
| UI 视觉确认 | 待人工：本会话窗口截图（PrintWindow/CopyFromScreen）会卡住，未能取得截图；命令条新增 32px 更新按钮、有更新时右上角圆点，对话框居中 |

## 9. 0.7.0 实测记录（2026-12-16）

- 发布物：GitHub Release `v0.7.0`，资产 `DiskGeekX.exe`、`latest.json`、`DiskGeekX-0.7.0-win64.zip`；
  EXE SHA-256 `a8f86648065034332ac877c1e3f1bffc3f539443d397161a4cc7589052bc8f55`，5,505,536 B。
- 官方 0.6.2 运行 `--check-update`：`status=update_available`、`latest_version=0.7.0`，
  清单 URL 与哈希均正确（U7 的检查与下载部分）。
- 真实 TLS：WinHTTP 经 `github.com` 重定向到 `release-assets.githubusercontent.com` 成功（U8 通过）。
- 在隔离副本上以 `--apply-update` 执行 0.6.2→0.7.0：新 EXE 哈希与清单一致，`DiskGeekX.exe.old`
  保留为 0.6.2 哈希，启动后版本号为 0.7.0。
- 待用户本机：0.6.2 GUI 点击「检查更新 → 下载 → 重启并更新」的完整界面流程（M5）。

### 0.7.1 补充

- 深色模式更新对话框标题栏改用主题表头色（`widgets.open`），标题与关闭按钮恢复可读。
- 已发布 `v0.7.1`；0.7.0 运行 `--check-update` 返回 `update_available`、`latest_version=0.7.1`，
  资产大小/哈希/版本与 `latest.json` 一致。

### 0.8.0 补充

- 检查更新入口并入命令条齿轮「设置」；设置页仍调用同一更新对话框与状态机。
- 已发布 `v0.8.0`；0.7.1 运行 `--check-update` 返回 `update_available`、`latest_version=0.8.0`，
  资产大小/哈希/版本与 `latest.json` 一致。

### 0.8.1 补充

- 删除到回收站成功后原地剪枝结果树，不再自动重扫；更新链路不变。
- 已发布 `v0.8.1`；0.8.0 在 CDN 刷新后运行 `--check-update` 返回 `update_available`、
  `latest_version=0.8.1`，资产大小/哈希/版本与 `latest.json` 一致。

### 0.8.2 补充

- 窗口标题去掉版本号，版本只在「设置 → 关于」展示；GitHub Release 说明固定中英双语、英文在前。
- 已发布 `v0.8.2`；0.8.1 运行 `--check-update` 返回 `update_available`、`latest_version=0.8.2`，
  资产大小/哈希/版本与 `latest.json` 一致。

### 0.8.3 补充

- 浅色主题的 Treemap 画布/面包屑/空态文字改为浅色，深色主题不变。
- 已发布 `v0.8.3`；0.8.2 运行 `--check-update` 返回 `update_available`、`latest_version=0.8.3`，
  资产大小/哈希/版本与 `latest.json` 一致。

### 0.8.4 补充

- 设置窗口与检查更新窗口支持拖拽标题栏移动；后续子窗口必须可拖动（禁止 anchor）。
- 已发布 `v0.8.4`；0.8.3 运行 `--check-update` 返回 `update_available`、`latest_version=0.8.4`，
  资产大小/哈希/版本与 `latest.json` 一致。

### 0.8.5 补充

- 原生确认框/文件夹选择/另存为/Shell 菜单增加模态重入保护，避免消息泵递归耗尽主线程栈。
- 已发布 `v0.8.5`；0.8.4 运行 `--check-update` 返回 `update_available`、`latest_version=0.8.5`，
  资产大小/哈希/版本与 `latest.json` 一致。

### 0.8.6 补充

- 默认隐藏结果表格「% parent」独立列，名称列百分比条与行内百分比保留；`SHOW_PCT_COLUMN=true` 恢复。
- 已发布 `v0.8.6`；0.8.5 运行 `--check-update` 返回 `update_available`、`latest_version=0.8.6`，
  资产大小/哈希/版本与 `latest.json` 一致。

### 0.8.7 补充

- 结果表格使用 Windows Shell 默认文件夹/文件图标，正文 12px、行高 22px；失败回退自绘。
- 已发布 `v0.8.7`；0.8.6 运行 `--check-update` 返回 `update_available`、`latest_version=0.8.7`，
  资产大小/哈希/版本与 `latest.json` 一致。

### 0.8.8 补充

- 隐藏项文字灰度提高到 68%，选中时使用正文色；隐藏项图标保持 Windows 原色。
- 已发布 `v0.8.8`；0.8.7 运行 `--check-update` 返回 `update_available`、`latest_version=0.8.8`，
  资产大小/哈希/版本与 `latest.json` 一致。

### 0.8.9 补充

- 更新对话框直接显示按界面语言选择的发布说明；清单新增可选 `notes`，缺失语言回退英文，
  旧的 `notes_url` 清单继续兼容。
- 已发布 `v0.8.9`；0.8.8 运行 `--check-update` 返回 `update_available`、`latest_version=0.8.9`，
  资产大小/哈希/版本与 `latest.json` 一致，清单含 `notes.en`/`notes.zh-CN`。

### 0.9.0 补充

- 新增 GUI 排除管理（仅永久规则、单项减号、恢复全部）；更新清单仍包含中英发布说明。
- 已发布 `v0.9.0`；0.8.9 运行 `--check-update` 返回 `update_available`、`latest_version=0.9.0`，
  资产大小/哈希/版本与 `latest.json` 一致。
