# Disk Geek X 原生 Windows 标题栏适配浅色/深色主题 — 实施与取证记录（task-titlebar）

在上一轮 `task-ui-theme`（`src/ui/theme.rs` 语义色板统一）的基础上，把**非客户区（原生标题栏）**也接进同一套主题。不含扫描、导出、设置语义、CLI 任何行为变更。

---

## 1. 现状结论（动手前核实的事实）

### 1.1 窗口边框是谁画的

**Windows 系统画的，不是自绘。** 依据：

| 证据 | 内容 |
|---|---|
| `src/main.rs` | `eframe::NativeOptions { viewport: egui::ViewportBuilder::default().with_title(..).with_icon(..) }`，**没有任何** `with_decorations(false)` / 自定义 Frame 装饰 |
| `src/ui/mod.rs`（update 末尾） | 注释明确写死设计决策：「原生应用**不自绘标题栏**：保留 Windows 系统边框，顶部只有命令条」 |
| `src/ui/winhook.rs` | 应用靠**子类化系统窗口过程**拦截「点击标题栏左上角图标」的 `WM_NCLBUTTONDOWN / HTSYSMENU`；这说明标题栏图标是系统画的（自绘就没有这个区域） |
| 本轮实测（`capture-log-move.txt`） | `GWL_STYLE=0x16CF0000` → `WS_CAPTION,WS_SYSMENU,WS_THICKFRAME,WS_MINIMIZEBOX,WS_MAXIMIZEBOX` 齐全；`WM_NCHITTEST`：标题栏中段→`2 (HTCAPTION)`、左边框→`10 (HTLEFT)`、上边框→`12 (HTTOP)` |

所以「标题栏颜色」只能交给 DWM，**没有**改成自绘（自绘会改变窗口行为，任务明确不允许）。

### 1.2 主题从哪条路径生效

```
%APPDATA%\SpaceLens\settings.json   {"theme":"light"|"dark"|"auto"}
        │
        ├─ main.rs: state.settings.theme (ThemePref) → .resolve()      ← Auto 读注册表 AppsUseLightTheme
        │                                → theme::set_theme(theme)    ← 进程级 AtomicU8
        ▼
   SpaceLensApp::new（窗口已创建、尚未可见）
        ├─ theme::install(&cc.egui_ctx)        ← 字体
        └─ dwm::sync(theme::theme())           ← 【本轮新增】标题栏
   App::update（每帧）
        ├─ winhook::install() / take_home_requested()
        ├─ dwm::sync(theme::theme())           ← 【本轮新增】幂等，主题一变就重设
        ├─ theme::apply(ctx)                   ← 客户区色板
        └─ 绘制命令条/表格/树图（都走 theme::xxx() 取色）
   命令条上的主题开关（cmdbar::theme_toggle）
        └─ app.state.settings.theme = next; theme::set_theme(next.resolve()); settings.save()
           → 下一帧 update 的 dwm::sync 发现主题变了 → 重设 DWM + 触发非客户区重绘
```

### 1.3 本机 Windows / DWM 能力

| 项 | 值 |
|---|---|
| 系统 | Windows 10 Pro 22H2，`10.0.19045`，UBR 6466（x64） |
| 显示 | 1920×1080，工作区 1920×1040，96 DPI |
| 系统主题 | `AppsUseLightTheme=1`（应用浅色）、`SystemUsesLightTheme=0`（任务栏深色） |
| DWM 可用的相关属性 | `DWMWA_USE_IMMERSIVE_DARK_MODE=20`：**可用**（读写都返回 `S_OK`）；旧属性号 `19` 未生效（本机 20 就够，19 仅作为老系统的回退尝试）；`DWMWA_CAPTION_COLOR=35 / TEXT_COLOR=36 / BORDER_COLOR=34` 需 Win11 22H2+，本机不可用也**未使用** |

**实际用到的 DWM 属性只有 `DWMWA_USE_IMMERSIVE_DARK_MODE`（20，回退 19）**，两端点 `BOOL`（4 字节）。
故意**不用** 34/35/36：它们会把标题栏钉成一个固定颜色、丢掉系统「激活/非激活」的明暗过渡（失焦观感会变差），而本需求只要求"跟随深浅色"。

### 1.4 一个必须先说清的平台坑（本轮最大发现）

Win10 22H2（19045）上，**只调 `DwmSetWindowAttribute` 是不够的**：属性写成功后 `DwmGetWindowAttribute` 立刻读回新值，但标题栏画面仍是旧颜色，直到窗口发生一次真实的尺寸/激活变化（实测"最大化"后才变色）。

我写了一个对照探针（`probe-refresh.ps1`，对着真实运行的窗口逐项试），结果（`refresh-probe.txt`）：

| 尝试 | 标题栏实测 | 结论 |
|---|---|---|
| 只写属性 20=1，不刷新 | `#FFFFFF`（浅） | 不重绘 |
| A `SetWindowPos(SWP_FRAMECHANGED\|NOMOVE\|NOSIZE\|NOZORDER\|NOACTIVATE)` | `#FFFFFF` | **不重绘** |
| B `RedrawWindow(RDW_FRAME\|RDW_INVALIDATE\|RDW_UPDATENOW\|RDW_ALLCHILDREN)` | `#FFFFFF` | 不重绘 |
| C `SetWindowPos(HWND_TOP,…)`（只改 z 序） | `#FFFFFF` | 不重绘 |
| D `SendMessage(WM_NCACTIVATE,FALSE)` → `SendMessage(WM_NCACTIVATE,TRUE)` | `#000000`（深） | **立刻生效** |
| 反向（属性=0 后用 D） | `#FFFFFF` | 双向都灵 |

因此实现里保留 A（对别的 Windows 版本可能有用、无害），并**加上 D**。D 的发送顺序按窗口**真实**前台状态收尾：前台窗口最后发 `TRUE`、后台窗口最后发 `FALSE`，不会把非激活窗口画成激活样式；两条消息同步发送、中间不绘制，合成器只输出最后一帧。

> 第一版实现只做了 A，运行时切换后标题栏**仍是旧色**（有截图证据：当时的 `02-light-to-dark-runtime.png` 是深色客户区 + 白色标题栏）。加上 D 之后重跑，`02/04` 均正确变色。

---

## 2. 改动文件清单与实现方式

| 文件 | 改动 | 行数 |
|---|---|---|
| `src/ui/dwm.rs` | **新增**。DWM 标题栏模块：窗口查找（按 PID + 标题/面积，不用 `FindWindowW` 精确匹配，兼容演示模式改名与多开）、属性写入与回退、非客户区重绘、诊断行、单元测试 | 新增 387 行（含 7 个单测） |
| `src/ui/mod.rs` | `pub mod dwm;` + **两处调用**：`SpaceLensApp::new`（启动）与 `App::update`（每帧幂等同步） | +7 行 |
| `Cargo.toml` | 只给已有的 `windows-sys 0.59` 加一个 feature：`"Win32_Graphics_Dwm"`（`DwmSetWindowAttribute` 所在模块） | +2 行 |

**没有新增依赖**（`windows-sys` 本来就在依赖表里，只是多开一个 feature）；Release EXE 从 5,185,024 B → 5,189,120 B，**+4,096 B（+0.08%）**。

### 2.1 启动时（不接受先白后黑）

`SpaceLensApp::new` 里调 `dwm::sync(theme::theme())`。这里能保证不闪，是因为 **eframe 0.29 建窗时就是隐藏的**：

* `eframe-0.29.1/src/native/glow_integration.rs:159`：`.with_visible(false); // Start hidden until we render the first frame to fix white flash on startup`
* `eframe-0.29.1/src/native/epi_integration.rs:308-313`：`post_rendering()` 里 `if is_first_frame { window.set_visible(true) }`

也就是「`App::new` → 首帧 `update` → 首帧绘制 → 才 `set_visible(true)`」。属性在 `new` 里就写好，窗口第一次可见时标题栏已经是目标色。

**实测时间线**（`startup-probe-light.txt` / `startup-probe-dark.txt`，从进程启动开始每 2 ms 采样 `DwmGetWindowAttribute(20)` 直到首次可见）：

```
深色：
    22 ms  visible=False  属性 dark=0     ← winit 窗口已创建（隐藏）
   116 ms  visible=False  属性 dark=1     ← 应用在 new() 里设好（窗口仍隐藏）
   156 ms  visible=True   属性 dark=1     ← 首帧画完才显示
浅色：
    52 ms  visible=False  属性 dark=0
   154 ms  visible=True   属性 dark=0
```

> 浅色这一档天然"看不出差别"（属性默认就是 0），有说服力的是深色档：**属性在 116 ms 生效、窗口在 156 ms 才可见**。

### 2.2 运行时双向切换（立即生效，不重启）

`App::update` 每帧调 `dwm::sync(theme::theme())`：

* 主题没变 → 只做一次 `AtomicU8` 的 `Relaxed` 读，直接返回（零系统调用）；
* 主题变了 → `DwmSetWindowAttribute` + `SWP_FRAMECHANGED` + `WM_NCACTIVATE` 翻转，随后把结果写进诊断文件。

没有改 `cmdbar::theme_toggle`：它本来就会 `theme::set_theme(next.resolve())` 并保存设置，下一帧 `update` 自然接上（实测点完开关 0.55 s 后的截图已经变色）。

### 2.3 重启后恢复

`main` 里 `settings.theme.resolve() → theme::set_theme()` 是既有逻辑，未改；`new()` 里的 `dwm::sync` 只是跟着同一个已解析主题走。所以"重启恢复"= 启动时路径，`settings.json` 写的是 `dark` 就深色、`light` 就浅色。

### 2.4 `Auto`（跟随系统）策略

既有策略不变：`ThemePref::Auto.resolve()` 在**启动时**与**每次点主题开关到 Auto 时**读注册表 `HKCU\…\Themes\Personalize\AppsUseLightTheme`。标题栏与客户区共用同一个已解析主题（同一次 `set_theme`），所以 Auto 下两者必然一致。

**未做**的是"系统主题在运行中变化时实时跟随"——应用本来就没有监听 `WM_SETTINGCHANGE`/`WM_THEMECHANGED`，这是既有行为，本次没有加（加会改变设置/主题语义，超出任务边界）。

### 2.5 失败容忍

找不到本进程窗口、或 DWM 返回失败（很老的系统）→ `apply()` 返回 `None`，`sync()` **不记录**已应用，下一帧再试；不改标题文字、不改样式、不 panic，窗口仍是正常系统边框。`cargo test` 里有 7 个单测覆盖映射/序列/诊断行/无窗口不 panic。

### 2.6 诊断（GUI 没有 stdout）

每次成功应用追加一行到 `%TEMP%\spacelens-titlebar-diag.txt`（沿用上一轮 `spacelens-i18n-diag.txt` 的做法）：

```
ts_ms=… theme=Dark hwnd=0x124117A attr=20 hr=0x00000000 dark=1
```

本轮 8 条（见 `spacelens-titlebar-diag.app.txt`），与下面 8 张截图的主题一一对应。

---

## 3. 测试与构建

* `cargo test`：**401 passed / 0 failed / 7 ignored**
  * lib：386 个测试（382 passed + 4 ignored）——上一轮 375，本轮新增 7 个 `ui::dwm` 测试
  * 集成测试：`acceptance_cancel` 1 + `acceptance_export` 1 + `cli_contract` 4 + `mft_end_to_end` 5 + `mft_robustness` 8 = **19 passed**
  * `progress_denominator` 2 ignored、doc-test 1 ignored（都是原本就 ignored 的重量级用例）
* `cargo build --release`：成功，**无编译警告**（第一版遗留的 `unused import: WPARAM` 已清掉）
* 工具链（系统 PATH 里没有 Rust，借 `E:\AI-code\spacelens_deepseek\.toolchain`）：

  | 组件 | 版本 / 路径 |
  |---|---|
  | `cargo` | 1.99.1 (5f94df478 2026-08-27) ← `.toolchain\cargo\bin` |
  | `rustc` | 1.99.1 (58cf8f9c3 2026-10-13) ← 同上 |
  | 目标 | `x86_64-pc-windows-gnu`（`.cargo/config.toml` 的静态链接参数生效） |
  | MinGW | `x86_64-w64-mingw32-gcc` 16.2.0 (MinGW-W64 x86_64-ucrt-posix-seh, r3) ← `.toolchain\mingw\mingw64\bin` |

  > 仓库自带的 `scripts\env.ps1` 找的是 `E:\diskgeek\.toolchain`（不存在），所以本轮直接用上面这套外置工具链并手工设 `CARGO_HOME/RUSTUP_HOME/PATH`。

---

## 4. Release EXE

```
路径   : E:\diskgeek\target\release\DiskGeekX.exe
版本   : 0.5.0（FileVersion 0.5.0 / ProductVersion 0.5.0，窗口标题 "Disk Geek X (0.5.0)"）
大小   : 5,189,120 bytes
SHA-256: D7D83BCBCEB2B1D6C99BE1A924D52FC14BC496A13EE58B7D798F42E633FFBB26
构建时间: 2026-12-10 12:55:38
```

CLI 行为未变（同一 EXE 直接跑 CLI 冒烟）：

```
DiskGeekX.exe --print-contract <temp>\dgx-contract.json   → exit 0
schema="spacelens.contract/1"  tool_version="0.5.0"
```

---

## 5. 证据（`E:\diskgeek\artifacts\titlebar\`）

所有截图都是**整窗**（`DWMWA_EXTENDED_FRAME_BOUNDS`，含原生标题栏 + 边框），不是只截客户区。
标题栏底色是直接从 PNG 采样：`x∈[32%,62%]`（标题文字在左上、系统按钮在右上，这段是空白标题栏）、`y∈[5,24]` 求均值。

| 文件 | 场景 | 时间点 | 标题栏实测 | 属性 |
|---|---|---|---|---|
| `01-light-startup.png` | **启动时浅色**（`settings.json` theme=light，冷启动） | 12:57:04 | `#FFFFFF` | dark=0 |
| `02-light-to-dark-runtime.png` | **运行时切深色**（同一进程点主题开关，未重启，0.55 s 后） | 12:57:06 | `#000000` | dark=1 |
| `03-dark-startup-after-restart.png` | **重启后恢复深色**（上一步已把 `theme=dark` 写回 settings.json，进程重启） | 12:57:10 | `#000000` | dark=1 |
| `04-dark-to-light-runtime.png` | **运行时切回浅色**（深→跟随系统→浅色，未重启） | 12:57:13 | `#FFFFFF` | dark=0 |
| `05-dark-maximized.png` | 深色 + **最大化**（1920×1040 整屏，标题栏在顶部） | 12:57:15 | `#030304` | dark=1 |
| `06-dark-restored.png` | 深色 + **最大化后还原** | 12:57:17 | `#000000` | dark=1 |
| `07-dark-inactive.png` | 深色 + **失焦**（前台换成探针窗口，`app_is_foreground=False`） | 12:57:18 | `#2B2B2B`（深色非激活标题栏，系统自带的稍亮档） | dark=1 |
| `08-light-inactive.png` | 浅色 + **失焦** | 12:57:21 | `#FFFFFF` | dark=0 |
| `09-dark-minimize-restore.png` | 深色 + **最小化→还原**（`is_iconic_after_minimize=True`） | 13:07:38 | `#2B2B2B`（非激活档） | dark=1 |
| `10-dark-caption-hittest.png` | 深色 + 原生标题栏**命中测试/样式位**（见 §5.2） | 13:07:39 | `#2B2B2B` | dark=1 |
| `11-dark-caption-icon-home.png` | 深色 + **点标题栏图标回首页**（结果页→首页，winhook 仍在工作） | 13:07:41 | `#2B2B2B` | dark=1 |

配套机器可读记录：

* `titlebar-samples.csv` —— 01–08 每张图一行：`Pref / Foreground / DiagDwm / DwmAttr / TitleRGB / EdgeRGB / Size / Method`
* `capture-log.txt` —— 01–08 的逐步日志（含点击位置、`settings.json` 当时的值、诊断行）
* `capture-log-move.txt` —— 09–11 的日志（含焦点、样式位、命中测试数值）
* `startup-probe-light.txt` / `startup-probe-dark.txt` —— 启动时序（§2.1）
* `refresh-probe.txt` —— 刷新手段对照（§1.4）
* `spacelens-titlebar-diag.app.txt` —— 应用写的 8 条 DWM 诊断行
* `spacelens-i18n-diag.app.txt` —— 启动时 `theme_pref=dark / theme=Dark`（与设置一致）
* `settings.original.json` —— 跑之前的 `settings.json`；结束后已**逐字节**恢复（哈希一致）

### 5.1 三处触发点的现场对应

| 需求 | 触发点 | 证据 |
|---|---|---|
| 启动时正确（不闪） | `SpaceLensApp::new → dwm::sync` | `01`（浅）、`03`（深）、两个 `startup-probe-*.txt`（属性早于可见） |
| 运行时双向切换 | `App::update → dwm::sync`（主题变了才调 DWM） | `02`（浅→深）、`04`（深→浅）、`05`（浅→深后最大化） |
| 重启后恢复 | `main` 读 `settings.json` → 同一启动路径 | `03`（`settings.json` 由运行时切换写成 dark 后重启） |
| 失焦/最大化状态不错乱 | DWM 自带 active/inactive 配色（未钉死颜色） | `05/06/07/08/09` |

### 5.2 窗口行为仍然正常（消息级证据）

前台被桌面上另一个应用反复抢占（`SetForegroundWindow` 成功 0.3 s 内被抢回，`capture-log-move.txt` 里有记录），真实鼠标拖拽没法稳定驱动，所以改用**消息级**证据：

```
GWL_STYLE=0x16CF0000 → WS_CAPTION, WS_SYSMENU, WS_THICKFRAME, WS_MINIMIZEBOX, WS_MAXIMIZEBOX
WM_NCHITTEST: 标题栏中段 (896,223) -> 2 (HTCAPTION) | 左边框 -> 10 (HTLEFT) | 上边框 -> 12 (HTTOP)
```

即：系统边框/标题栏**没被去掉**（不是无边框窗口），标题栏仍然是可拖动区域、边框仍然是可缩放区域；这些都不是本应用自绘的，`dwm.rs` 也只碰颜色属性。
另外 `11` 证明标题栏左上角图标点击仍会回首页（`winhook` 子类化未受影响），`09` 证明最小化→还原后标题栏颜色不变。

---

## 6. 未验证 / 未做（如实）

1. **Windows 版本覆盖**：只在 **Win10 22H2 (19045.6466)** 实测。属性 20 的理论下限是 1809（17763），1809/1903 的旧属性号 19 回退路径**没有真机验证**；Win11 22H2+ 也没验证（那边 20 同样有效，但深色标题栏的具体色值会随 22H2/23H2 的系统配色变化）。
2. **"跟随系统"的实时性**：`Auto` 只在启动与切到 Auto 时解析；系统主题在运行中改变时，客户区与标题栏都**不会**跟着变（既有行为，未改）。本机系统是浅色（`AppsUseLightTheme=1`），所以 `Auto` 与 `Light` 渲染完全相同，只能证明"标题栏跟随已解析主题"，无法用截图区分 Auto 与 Light 的差异。
3. **高 DPI**：只在 96 DPI / 1920×1080 单显示器下核对；125%/150%、多显示器混合 DPI 未测（标题栏高度/取色带位置会变，但 DWM 属性与 DPI 无关）。
4. **真实鼠标拖拽/缩放未取证**：本机前台被其它应用持续抢占（见 §5.2），只做到 `WM_NCHITTEST=HTCAPTION/HTLEFT/HTTOP` + 样式位完整的消息级证据。
5. **启动"零闪烁"**：用「属性生效时间早于窗口首次可见」+ eframe 隐藏建窗的源码路径证明；没有用高速摄像机逐帧录屏。理论上仍有一个极窄窗口：窗口对象创建（22 ms）到属性写入（116 ms）之间约 94 ms，但这段时间窗口是隐藏的，不可见。
6. **`DWMWA_CAPTION_COLOR/TEXT_COLOR/BORDER_COLOR`（Win11 22H2+）未使用**：会让标题栏失去系统激活/非激活过渡，本需求不需要精确同色。若以后要求"标题栏底色和客户区完全一致"，再评估。
7. **任务栏/Alt-Tab 缩略图、系统菜单（右键标题栏）** 未单独截图核对；但任务栏图标与窗口图标未改（`assets/window-icon-128.rgba` 路径未动）。
8. **沙箱写入限制（环境事实，不是产品问题）**：本会话的 `workspace-write` 沙箱只对**工作区根目录**可写（`E:\diskgeek\debug.log` 能写），所有**子目录**（`target\`、`artifacts\titlebar\`、`%APPDATA%\SpaceLens\`）对沙箱内 `pwsh` 一律 `Access is denied (os error 5)`，即使目录是新建的也不继承。因此 `cargo build/test` 与截图脚本都是按机制用「更宽访问（`danger-full-access`）**逐条重试**」执行的，**没有修改任何 ACL 或系统设置**（详见 §7）。

---

## 7. 现场与边界确认

* **没有触碰 ACL / 系统设置**：没有执行 `icacls`/`Set-Acl`/`takeown`，没有改注册表、系统主题、DPI、组策略。上一轮给 `E:\diskgeek` 加的那条权限条目本轮**没有改、没有删、也没有新增**（`icacls` 只用于只读查看，输出见会话记录）。唯一的写权限动作是上面 §6.8 说的"用更宽访问重试被拒的同一条命令"。
* **没有 Git 操作**：`E:\diskgeek\.git` 不存在；未 `init`/`commit`/`push`；未发布任何东西。
* **没有回滚别人的改动**：工作区里上一轮已存在的改动（`src/ui/theme.rs`、`table.rs`、`treemap.rs`、`statusbar.rs`、`cmdbar.rs`、i18n 等）全部保留。本轮只动了 `src/ui/dwm.rs`（新增）、`src/ui/mod.rs`（+7 行）、`Cargo.toml`（+2 行）。`Cargo.lock` 未变。
* **用户设置已还原**：`%APPDATA%\SpaceLens\settings.json` 在取证期间被反复改过 theme，结束后从备份**逐字节**恢复（`theme=dark`，SHA-256 与备份一致）。
* **一处自找的误改已复原**：排查沙箱写权限时对 `debug.log` 追加过一个空行（264→266 B），已截断回 **264 B**（尾部字节 `... (0x5)\n` 与原始一致）。
* 取证脚本可复跑：`artifacts/titlebar/capture-titlebar.ps1`（01–08 + 两个启动探针）、`capture-move.ps1`（09–11）、`probe-refresh.ps1`（刷新手段对照）。它们都需要非沙箱权限。