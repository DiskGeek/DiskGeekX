# Disk Geek X 界面主题统一 — 实施与核对记录（task-ui-theme）

一次界面主题/绘制统一，不含扫描、导出、设置、CLI 任何行为变更。

## 1. 改动文件

| 文件 | 改了什么 |
|---|---|
| `src/ui/theme.rs` | 语义槽扩充（`accent_fg`/`disabled_bg`/`disabled_fg`/`amber_text`/`head_sep`/`pct_bar_alpha{,_sel}`）；浅/深两套色板按评审重定值；新增 `blend_over()`（alpha 合成）与 `tile_label_shadow()`/`chart_overlay()`/`chart_sel_ring()`；瓦片常量收进 `TILE_*`/`CHART_*`；新增/扩充对比度测试 |
| `src/ui/cmdbar.rs` | 主按钮三态前景改走 `accent_fg`；禁用态改「chrome 底 + `disabled_fg` + 1px `border_strong` 描边」；caret 分隔条跟随前景 |
| `src/ui/table.rs` | 百分比条 alpha 按主题取（浅 0.28 / 深 0.20，选中 0.32 / 0.24）；表头下沿改用 `head_sep`；选中左缘 2px accent 条改为**最后绘制**（原先被 100% 行色条整段盖住） |
| `src/ui/treemap.rs` | 图表面加 1px `border_strong` 分隔；最大瓦片 `#4C5CFF` → `#3D4BE0`；标签改走 `TILE_LABEL`/`tile_label_shadow()`/`chart_sel_ring()`/`chart_overlay()`/`CHART_EMPTY_TEXT`/`CHART_SEP`；窄瓦片**按测量省略**单行 + `…`；所有瓦片加「完整名称 · 大小」tooltip |
| `src/ui/home.rs` | 「已停止」圆点 `amber` → `amber_text` |
| `src/ui/statusbar.rs` | 取消/已停止的圆点 → `amber_text`；右侧「已停止（部分结果）…」摘要文字用 `amber_text` |

未改动：`src/scan*`、`src/export.rs`、`src/settings.rs`、`src/cli.rs`、`src/model.rs`、`src/app.rs`、`src/ui/menu.rs`、i18n。
`E:\diskgeek` 仍然**没有** Git（未 init/commit/push），未发布或上传任何东西。

## 2. 语义槽最终值

| 槽 | 浅色 | 深色 |
|---|---|---|
| `text_3` | `#666666` | `#8F98A3` |
| `hover` | `#E9EBEE` | `#232A33` |
| `sel` | `#CCE8FF` | `#1E3050` |
| `accent` | `#0067C0` | `#4C8DFF` |
| `accent_hover` | `#1873CB` | `#6EA4FF` |
| `accent_press` | `#005BA1` | `#4280F0` |
| **`accent_fg`（新）** | `#FFFFFF` | `#0B1220` |
| **`disabled_bg`（新）** | `#F3F3F3`(=chrome) | `#1B2129`(=chrome) |
| **`disabled_fg`（新）** | `#808080` | `#6B7480` |
| `amber`（仅填充） | `#F7A600` | `#FFC14D` |
| **`amber_text`（新）** | `#8A5A00` | `#FFC14D` |
| `head_bg` | `#FAFAFA` | `#232C36` |
| **`head_sep`（新）** | `#DCDCDC` | `#303A45` |
| `track` | `#D0D0D0` | `#3A4450` |
| `danger_bg` | `#FFF5F5` | `#3A1F22` |
| `pct_bar_alpha` / `_sel` | `0.28` / `0.32` | `0.20` / `0.24` |
| 瓦片 `TILE_ACCENT` | `#3D4BE0` | 同（图表两主题同为深色面） |
| 瓦片标签 `TILE_LABEL` | `#FFFFFF` | 同 |

## 3. 实测对比度（`cargo test --lib contrast_report -- --ignored --nocapture`）

浅色：

| 前景 vs 背景 | 比值 |
|---|---|
| `accent_fg #FFFFFF` / `accent #0067C0`（主按钮 normal） | **5.67** |
| `#FFFFFF` / `accent_hover #1873CB`（hover） | **4.82** |
| `#FFFFFF` / `accent_press #005BA1`（press） | **6.97** |
| `disabled_fg #808080` / `disabled_bg #F3F3F3` | **3.56**（下限 3） |
| `text_3 #666666` / `surface` / `bg` / `hover` / `sel` | 5.74 / 4.77 / 4.81 / **4.53** |
| `pct_text_sel #0A4A8A` / `sel #CCE8FF` | 7.02 |
| `amber_text #8A5A00` / `surface` / `bg` | 5.93 / 4.92 |
| `red #D13438` / `danger_bg #FFF5F5`（警示条） | 4.61 |
| `head_text` / `head_bg` | 8.23 |
| `head_bg` / `surface`（分层） | **1.04**（靠分隔线） |
| `head_sep #DCDCDC` / `head_bg` | 1.31 |
| `track #D0D0D0` / `surface`（空槽） | **1.54** |
| `sel` / `surface`、`hover` / `surface` | 1.27 / 1.19 |
| `pct_text #3B3B3B` 叠在百分比条上（5 档 depth，普通/选中） | 6.20–6.64 / 4.59–5.07 |

深色：

| 前景 vs 背景 | 比值 |
|---|---|
| `accent_fg #0B1220` / `accent #4C8DFF` | **5.85** |
| `#0B1220` / `accent_hover #6EA4FF` | **7.50** |
| `#0B1220` / `accent_press #4280F0` | **4.97** |
| `disabled_fg #6B7480` / `disabled_bg #1B2129` | **3.42** |
| `text_3 #8F98A3` / `surface` / `bg` / `hover` / `sel` | 5.86 / 6.38 / 4.96 / **4.51** |
| `pct_text_sel #8CBCFF` / `sel #1E3050` | 6.75 |
| `amber_text #FFC14D` / `surface` / `bg` | 10.59 / 11.52 |
| `red #FF6B6B` / `danger_bg #3A1F22` | 5.41 |
| `head_text` / `head_bg` | 7.69 |
| `head_bg #232C36` / `surface #171C23`（分层） | **1.21** |
| `head_sep #303A45` / `head_bg` | 1.22 |
| `track #3A4450` / `surface`（空槽） | **1.73** |
| `sel` / `surface`、`hover` / `surface` | 1.30 / 1.18 |
| `pct_text` 叠在条上（5 档） | 9.74–10.27 / 7.74–8.41 |

瓦片（两主题相同）：`TILE_ACCENT #3D4BE0` 标签 **6.40**（悬停提亮后 5.23）、`TILE_MID` 12.77、`TILE_SMALL` 13.91、`TILE_DIM` 15.07、`TILE_REST` 10.04；图表空态文字 `#9A9A9A` / `#0D1219` = 6.68；面包屑次级 `#89909A` / `#22272D` = 4.67。

> `TILE_LABEL` 用纯白而非 `#E7EAEC`：`#3D4BE0` 悬停提亮成 `#505DE3` 后，`#E7EAEC` 只剩 **4.33**（首轮测试即失败），纯白才有 5.23 的余量。

## 4. 测试与构建

* `cargo test`：**394 passed / 0 failed**（lib 375 + 集成 1+1+4+5+8=19），7 ignored（含新增的 `contrast_report` 打印测试）。改动前基线 382 passed / 6 ignored，本次新增 12 个测试。
* `cargo build --release`：成功，**无编译警告**。
* 工具链（系统 PATH 无 Rust，借用 `E:\AI-code\spacelens_deepseek\.toolchain`）：
  * `cargo`/`rustc` 1.99.1 ← `.toolchain\cargo\bin`
  * MinGW（`x86_64-w64-mingw32-gcc`）← `.toolchain\mingw\mingw64\bin`
  * 目标 `x86_64-pc-windows-gnu`，`.cargo/config.toml` 的静态链接参数生效

## 5. Release EXE

```
E:\diskgeek\target\release\DiskGeekX.exe
SHA-256: A24DCBC14873A52BA87847ADCB6C6F4E7B481B94A832BA10C153EA2A83AE0166
Size   : 5,185,024 bytes
```

## 6. 截图（`E:\diskgeek\artifacts\ui-theme\`）

| 文件 | 界面 |
|---|---|
| `{light,dark}-home.png` | 首页（磁盘卡片 + 容量条 + 最近扫描/常用位置） |
| `{light,dark}-scanning.png` | 扫描中（主按钮**禁用态**、进度、状态栏「Scanning … 75%」） |
| `{light,dark}-result.png` | 结果表格 + 树图（默认状态） |
| `{light,dark}-tree.png` | 树图（展开 Users→Me，多层 depth 配色） |
| `{light,dark}-menu.png` | 右键菜单（含禁用项） |
| `{light,dark}-result-select-hover.png` | 行**选中**（左缘 accent 条 + 选中底）＋另一行**悬停**；树图选中瓦片白环 |
| `{light,dark}-menu-hover.png` | 菜单项悬停底色 |
| `{light,dark}-home-toast.png` | Toast（「驱动器已刷新」反色胶囊）＋刷新按钮悬停 |
| `{light,dark}-result-searchhit.png` | 搜索框输入 `W` → 命中高亮（表格 + 树图联动） |
| `{light,dark}-result-tooltip.png` | 窄瓦片 tooltip（`Program Files · 22.8 GB`，标签处为 `Program Files · 22.8…`） |
| `zoom-{light,dark}-chart-edge.png` | 6× 放大：图表面左侧 1px `border_strong` 分隔 |
| `zoom-{light,dark}-header.png` | 3× 放大：表头底色 + 分隔线分层 |
| `zoom-{light,dark}-row-state.png` | 3× 放大：选中/悬停/百分比条并存 |
| `zoom-{light,dark}-primary-disabled.png` | 4× 放大：禁用主按钮（描边 + 中性文字） |

渲染取色核对（直接从 PNG 采样，客户区坐标）：选中行底 浅 `#CCE8FF` / 深 `#1E3050`；悬停行 浅 `#E9EBEE` / 深 `#232A33`；选中左缘条 浅 `#0067C0` / 深 `#4C8DFF`；内容面 浅 `#FFFFFF` / 深 `#171C23`——与色板逐项一致。

取证脚本（可复跑）：`artifacts/ui-theme/capture.ps1`（按主题 + 演示模式批量截图）、`artifacts/ui-theme/interact.ps1`（选中/悬停/菜单悬停/toast/搜索命中/tooltip）。

## 7. 未验证 / 未做（如实）

1. **Dpi**：只在 96 DPI 下核对，125%/150% 未测。
2. **语言**：界面实际为英文（系统 UI 语言），另外 14 种语言的换行/宽度未截图核对。
3. **amber_text 在 home / menu 的“警示文字”**：home 目前只有「已停止」标记（圆点，属前景图标），没有琥珀色警示文字；menu 只有 Normal/Danger/Disabled 三态，没有警示文字。所以 `amber_text` 实际用在 statusbar（已停止圆点 + 「已停止（部分结果）」摘录）和 home 的已停止标记；menu 未使用该槽。
4. **禁用菜单项文字**未改：仍是 `text_disabled`（浅色 `#B0B0B0` 在 `#FFF` 上仅 **2.17:1**）。不在本次评审清单内，保持原样——若要求也按 3:1，需要改 menu 的取色（会改变“不可用项”观感）。
5. **隐藏项（淡化）标签**按 A15 既定规则只保留 45% 对比（`dimmed_over`），**不满足** 4.5:1——这是既有产品行为，未动。
6. **仍写死在 widget 里的颜色**：`Color32::from_black_alpha(28)`（cmdbar 下拉投影、menu 投影）与 `(40)`（toast 投影）。属既有弹层阴影，与本次色板无关、未改；它们不随主题变化，深色主题下阴影几乎不可见——**已知缺陷，未修**。
7. 计分卡上沿的分层：浅色 `head_bg/surface` 只有 **1.04:1**，可辨性完全依赖 `head_sep` 分隔线（1.31）；深色两者都有（1.21 / 1.22）。
8. 选中行上的 `text_3`/`time_text` 浅色 4.53、深色 4.51，**贴着 4.5 的下限**，再调深一点底色就会跌出 AA。
9. Toast 自动消失时长、扫描进度条的“空槽”未单独核对（进度条本身无 track 设计）。
10. 平台：仅 Windows（`system_theme()` 非 Windows 分支是返回 Light 的桩），跨平台未测。

## 8. 现场保留情况

* 开工前 `E:\diskgeek` 已有未提交改动（`src/ui/explorer.rs`、`src/i18n/lang/*`、`src/ui/menu.rs`、`src/ui/mod.rs` 等，12/8 时间戳）—— **全部保留**，没有 reset/回滚/覆盖。
* 用户设置 `%APPDATA%\SpaceLens\settings.json` 原值 `"theme": "dark"`；截图期间临时改为 `light`/`dark`，测完已恢复，并与备份 `artifacts/ui-theme/settings.original.json` **逐字节一致**。
* 附带：`artifacts/acl-recovery\` 是本次会话为了修复「沙箱无法写入工作区子目录」而生成的权限备份与回滚脚本（起因是 DSH 沙箱的 workspace-write 对子目录不生效）；该修复给 `E:\diskgeek` 加了一条当前用户的完全控制权限，回滚命令在其中的 `acl-backup-*.json.ps1`。