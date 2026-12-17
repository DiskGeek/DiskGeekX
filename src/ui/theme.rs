//! 主题与视觉基线常量。
//!
//! 这些常量构成视觉基线，改动时请同步截图与相关单测。

use std::sync::Arc;

use egui::{
    Align2, Color32, FontData, FontDefinitions, FontFamily, FontId, Galley, Painter, Pos2, Rect,
    Rounding, Stroke, TextStyle,
};

// ---------- 尺寸 ----------
/// 原型自绘标题栏高度。
///
/// **原生应用不使用自绘标题栏**（保留 Windows 系统边框，
/// 换取贴边吸附/缩放/多屏/双击最大化等原生行为）。此常量是视觉基线常量，
/// 供日后重启无边框方案时使用，当前没有任何绘制依赖它。
pub const TITLEBAR_H: f32 = 36.0;
pub const CMDBAR_H: f32 = 52.0;
pub const STATUSBAR_H: f32 = 28.0;
pub const TABLE_HEAD_H: f32 = 30.0;
/// 与 Windows 资源管理器 100% DPI 的列表行高一致（9pt 文字 + 16px 小图标）。
pub const ROW_H: f32 = 22.0;
pub const TREEMAP_RATIO: f32 = 0.38;
pub const TREEMAP_MIN_W: f32 = 260.0;
pub const TREEMAP_MAX_RATIO: f32 = 0.6;
pub const SPLITTER_W: f32 = 5.0;

pub const COL_SIZE_W: f32 = 92.0;
pub const COL_ALLOC_W: f32 = 92.0;
pub const COL_FILES_W: f32 = 86.0;
pub const COL_PCT_W: f32 = 72.0;
pub const COL_TIME_W: f32 = 112.0;
pub const COL_NAME_PAD_LEFT: f32 = 12.0;
/// 行首级缩进（`12 + depth * 14`）。
pub const INDENT_BASE: f32 = 12.0;
pub const INDENT_STEP: f32 = 14.0;
/// `.pctnum` 的最小宽度（百分比数字前的固定列位）。
pub const PCTNUM_W: f32 = 44.0;
/// 单元格左右内边距（`.td{padding:0 8px}`）。
pub const CELL_PAD: f32 = 8.0;

// ---------- 主题：浅色 / 深色 ----------
//
// 设计：颜色不再是编译期 `const`，而是「当前主题色板」的运行时取值。
// 原因：`const` 无法在运行时切换主题。
//
// 访问方式：`theme::bg()` 等函数（内部查 [`palette`]）。
// 全局状态用**进程级** `AtomicU8`——v0.4.0 做多语言时实测过：线程局部（`thread_local!`）
// 在主线程设置后，UI 渲染读到的是默认值，改动"看不见"。主题同理。
//
// 初值是 [`Theme::Light`]，与 v0.4.x 视觉一致，使既有测试无需改写；
// 生产代码在 `main` 里调用 [`init`] 按用户偏好/系统主题覆盖。

use std::sync::atomic::{AtomicU8, Ordering};

/// 已解析的主题（运行时）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Theme {
    /// 浅色（默认，等同 v0.4.x 的视觉）。
    #[default]
    Light,
    Dark,
}

impl Theme {
    pub const ALL: [Theme; 2] = [Theme::Light, Theme::Dark];

    pub fn label(self) -> &'static str {
        match self {
            Theme::Light => crate::i18n::t(crate::i18n::Key::ThemeLight),
            Theme::Dark => crate::i18n::t(crate::i18n::Key::ThemeDark),
        }
    }

    fn from_u8(v: u8) -> Self {
        match v {
            1 => Theme::Dark,
            _ => Theme::Light,
        }
    }
}

/// 两套主题的全部可切换颜色。
///
/// **新增字段时两张表都要填**——`palette_entries_differ_between_themes` 单测会强制检查，
/// 漏填一处直接测试失败（不靠肉眼）。
pub struct Palette {
    // 表面
    pub bg: Color32,
    pub surface: Color32,
    pub chrome: Color32,
    pub border: Color32,
    pub border_strong: Color32,
    // 文字
    pub text: Color32,
    pub text_2: Color32,
    pub text_3: Color32,
    pub text_disabled: Color32,
    // 强调
    pub accent: Color32,
    pub accent_hover: Color32,
    pub accent_press: Color32,
    /// 主按钮（accent 底）三态的**专属前景色**。
    ///
    /// 以前主按钮直接写死 `Color32::WHITE`，浅色下尚可、深色下强调蓝偏亮导致对比不足；
    /// 改成随主题取色后，三态前景 vs 实际底色都必须 ≥ 4.5:1（见 `primary_button_states_meet_aa`）。
    pub accent_fg: Color32,
    pub sel: Color32,
    pub hover: Color32,
    /// 禁用主按钮的底色（= `chrome` 的取值：禁用态用「界面底」而不是强调色的暗淡版）。
    pub disabled_bg: Color32,
    /// 禁用主按钮的文字色（浅色 #808080 起步；深色要够亮才在深底上 ≥ 3:1）。
    pub disabled_fg: Color32,
    // 语义色
    pub red: Color32,
    pub amber: Color32,
    /// 警示**文字/前景图标**专用琥珀色（`amber` 只用于填充条，不用于文字）。
    pub amber_text: Color32,
    pub green: Color32,
    // 表格
    pub head_bg: Color32,
    pub head_text: Color32,
    pub head_hover: Color32,
    /// 表头下沿/列分隔的 1px 线（深色用 `#303A45`：比 `border_strong` 更贴合表头底）。
    pub head_sep: Color32,
    pub num_text: Color32,
    pub time_text: Color32,
    pub pct_text: Color32,
    pub pct_text_sel: Color32,
    /// 表格行内百分比条的填充 alpha（浅色更重、深色更轻）。
    pub pct_bar_alpha: f32,
    /// 选中行的百分比条 alpha（选中底色更花，条要更实才看得见）。
    pub pct_bar_alpha_sel: f32,
    // 其它表面
    pub folder_icon: Color32,
    pub menu_sep: Color32,
    pub danger_bg: Color32,
    pub scroll_thumb: Color32,
    pub scroll_thumb_hover: Color32,
    // 半透明叠加（深色下必须换成白 alpha，否则黑 alpha 不可见）
    pub shadow_alpha: u8,
    pub overlay_hover_alpha: u8,
    pub overlay_active_alpha: u8,
    /// 卡片悬停投影 alpha（`box-shadow:0 4px 14px rgba(0,0,0,.10)`）。
    pub card_shadow_alpha: u8,
    // 搜索命中高亮
    pub hit_bg: Color32,
    pub hit_text: Color32,
    /// 进度条/容量条的空槽底色。
    pub track: Color32,
    /// Toast 背景：设计上是**反色**表面（浅色主题=深底，深色主题=浅底）。
    pub toast_bg: Color32,
    /// Toast 文字（与 `toast_bg` 对比）。
    pub toast_text: Color32,
}

/// 浅色色板。
///
/// task-ui-theme 之后的值与 v0.4.x 的差异（都来自界面评审）：
/// - `text_3` 由 `#8A8A8A` 收紧到 `#666666`（浅色三级文字在白底上原来的对比只有 3.0 左右）；
/// - `hover` / `sel` 加深（`#F5F6F7` → `#E9EBEE`、`#E5F1FB` → `#CCE8FF`），行列悬停/选中可辨；
/// - `track` 由 `#EDEDED` 收紧到 `#D0D0D0`（空槽在卡片面上要 ≥ 1.5:1）；
/// - 主按钮三态前景改走 `accent_fg`，hover 略压暗到 `#1873CB` 以满足 4.5:1；
/// - `danger_bg` 由 `#FDECEC` 提亮到 `#FFF5F5`（红字在警示条上要 ≥ 4.5:1）。
pub static LIGHT: Palette = Palette {
    bg: Color32::from_rgb(0xE9, 0xEA, 0xEC),
    surface: Color32::from_rgb(0xFF, 0xFF, 0xFF),
    chrome: Color32::from_rgb(0xF3, 0xF3, 0xF3),
    border: Color32::from_rgb(0xE3, 0xE3, 0xE3),
    border_strong: Color32::from_rgb(0xD6, 0xD6, 0xD6),
    text: Color32::from_rgb(0x1B, 0x1B, 0x1B),
    text_2: Color32::from_rgb(0x5E, 0x5E, 0x5E),
    text_3: Color32::from_rgb(0x66, 0x66, 0x66),
    text_disabled: Color32::from_rgb(0xB0, 0xB0, 0xB0),
    accent: Color32::from_rgb(0x00, 0x67, 0xC0),
    accent_hover: Color32::from_rgb(0x18, 0x73, 0xCB),
    accent_press: Color32::from_rgb(0x00, 0x5B, 0xA1),
    accent_fg: Color32::from_rgb(0xFF, 0xFF, 0xFF),
    sel: Color32::from_rgb(0xCC, 0xE8, 0xFF),
    hover: Color32::from_rgb(0xE9, 0xEB, 0xEE),
    disabled_bg: Color32::from_rgb(0xF3, 0xF3, 0xF3),
    disabled_fg: Color32::from_rgb(0x80, 0x80, 0x80),
    red: Color32::from_rgb(0xD1, 0x34, 0x38),
    amber: Color32::from_rgb(0xF7, 0xA6, 0x00),
    amber_text: Color32::from_rgb(0x8A, 0x5A, 0x00),
    green: Color32::from_rgb(0x10, 0x7C, 0x10),
    head_bg: Color32::from_rgb(0xFA, 0xFA, 0xFA),
    head_text: Color32::from_rgb(0x4C, 0x4C, 0x4C),
    head_hover: Color32::from_rgb(0xF1, 0xF1, 0xF1),
    head_sep: Color32::from_rgb(0xDC, 0xDC, 0xDC),
    num_text: Color32::from_rgb(0x33, 0x33, 0x33),
    time_text: Color32::from_rgb(0x66, 0x66, 0x66),
    pct_text: Color32::from_rgb(0x3B, 0x3B, 0x3B),
    pct_text_sel: Color32::from_rgb(0x0A, 0x4A, 0x8A),
    pct_bar_alpha: 0.28,
    pct_bar_alpha_sel: 0.32,
    folder_icon: Color32::from_rgb(0xE8, 0xA3, 0x3D),
    menu_sep: Color32::from_rgb(0xEF, 0xEF, 0xEF),
    danger_bg: Color32::from_rgb(0xFF, 0xF5, 0xF5),
    scroll_thumb: Color32::from_rgb(0xC9, 0xC9, 0xC9),
    scroll_thumb_hover: Color32::from_rgb(0xA8, 0xA8, 0xA8),
    shadow_alpha: 48,
    overlay_hover_alpha: 12,
    overlay_active_alpha: 20,
    card_shadow_alpha: 26,
    hit_bg: Color32::from_rgb(0xFF, 0xF3, 0xB0),
    hit_text: Color32::from_rgb(0x1B, 0x1B, 0x1B),
    track: Color32::from_rgb(0xD0, 0xD0, 0xD0),
    toast_bg: Color32::from_rgb(0x1B, 0x1B, 0x1B),
    toast_text: Color32::from_rgb(0xFF, 0xFF, 0xFF),
};

/// 深色色板。
///
/// 色相家族刻意向已定稿的 Treemap 深色系靠拢（`#0D1219` 底、`#4C5CFF` 强调），
/// 让「图表区」与「周边界面」同屏不打架。
///
/// task-ui-theme 之后的调整（界面评审）：
/// - `head_bg` 由 `#202730` 提到 `#232C36`，表头与内容面分层；另加 `head_sep = #303A45` 分隔线；
/// - `track` 由 `#2A323C` 提到 `#3A4450`（空槽在卡片面要 ≥ 1.5:1）；
/// - `accent_press` 由 `#3A74D8` 提到 `#4280F0`：深色主按钮前景是深色 `accent_fg`，
///   底色再压暗就会掉到 4.5:1 以下（实测 `#3A74D8` 只有 4.16）；
/// - 新增 `disabled_*` / `amber_text` / `accent_fg` 等语义槽。
pub static DARK: Palette = Palette {
    bg: Color32::from_rgb(0x0F, 0x13, 0x19),
    surface: Color32::from_rgb(0x17, 0x1C, 0x23),
    chrome: Color32::from_rgb(0x1B, 0x21, 0x29),
    border: Color32::from_rgb(0x2B, 0x33, 0x3D),
    border_strong: Color32::from_rgb(0x3A, 0x44, 0x50),
    text: Color32::from_rgb(0xE7, 0xEA, 0xEC),
    text_2: Color32::from_rgb(0xA8, 0xB0, 0xBA),
    text_3: Color32::from_rgb(0x8F, 0x98, 0xA3),
    text_disabled: Color32::from_rgb(0x5A, 0x62, 0x6C),
    accent: Color32::from_rgb(0x4C, 0x8D, 0xFF),
    accent_hover: Color32::from_rgb(0x6E, 0xA4, 0xFF),
    accent_press: Color32::from_rgb(0x42, 0x80, 0xF0),
    accent_fg: Color32::from_rgb(0x0B, 0x12, 0x20),
    sel: Color32::from_rgb(0x1E, 0x30, 0x50),
    hover: Color32::from_rgb(0x23, 0x2A, 0x33),
    disabled_bg: Color32::from_rgb(0x1B, 0x21, 0x29),
    disabled_fg: Color32::from_rgb(0x6B, 0x74, 0x80),
    red: Color32::from_rgb(0xFF, 0x6B, 0x6B),
    amber: Color32::from_rgb(0xFF, 0xC1, 0x4D),
    amber_text: Color32::from_rgb(0xFF, 0xC1, 0x4D),
    green: Color32::from_rgb(0x4A, 0xD1, 0x7A),
    head_bg: Color32::from_rgb(0x23, 0x2C, 0x36),
    head_text: Color32::from_rgb(0xB8, 0xC0, 0xC9),
    head_hover: Color32::from_rgb(0x2A, 0x32, 0x3C),
    head_sep: Color32::from_rgb(0x30, 0x3A, 0x45),
    num_text: Color32::from_rgb(0xD5, 0xDA, 0xDF),
    time_text: Color32::from_rgb(0xA0, 0xA8, 0xB2),
    pct_text: Color32::from_rgb(0xC2, 0xC9, 0xD1),
    pct_text_sel: Color32::from_rgb(0x8C, 0xBC, 0xFF),
    pct_bar_alpha: 0.20,
    pct_bar_alpha_sel: 0.24,
    folder_icon: Color32::from_rgb(0xF0, 0xB0, 0x50),
    menu_sep: Color32::from_rgb(0x2B, 0x33, 0x3D),
    danger_bg: Color32::from_rgb(0x3A, 0x1F, 0x22),
    scroll_thumb: Color32::from_rgb(0x3C, 0x45, 0x51),
    scroll_thumb_hover: Color32::from_rgb(0x4E, 0x58, 0x66),
    shadow_alpha: 110,
    overlay_hover_alpha: 22,
    overlay_active_alpha: 40,
    card_shadow_alpha: 90,
    hit_bg: Color32::from_rgb(0x5A, 0x48, 0x12),
    hit_text: Color32::from_rgb(0xFF, 0xE9, 0xA8),
    track: Color32::from_rgb(0x3A, 0x44, 0x50),
    toast_bg: Color32::from_rgb(0xDF, 0xE4, 0xE9),
    toast_text: Color32::from_rgb(0x12, 0x16, 0x1C),
};

/// 当前已解析主题（进程级）。`0 = Light`，`1 = Dark`。
static CURRENT: AtomicU8 = AtomicU8::new(0);

/// 当前主题色板。
pub fn palette() -> &'static Palette {
    palette_of(theme())
}

/// 当前主题。
pub fn theme() -> Theme {
    Theme::from_u8(CURRENT.load(Ordering::Relaxed))
}

/// 设置当前主题（`main` 启动时与用户切换时调用）。
pub fn set_theme(t: Theme) {
    CURRENT.store(
        match t {
            Theme::Light => 0,
            Theme::Dark => 1,
        },
        Ordering::Relaxed,
    );
}

// ---------- 颜色访问器（随主题变化） ----------
// 说明：这些原先是 `pub const`，改为函数以便运行时切换。调用点写作 `theme::bg()`。

/// 应用底（`.app{background:#E9EAEC}`）。
pub fn bg() -> Color32 {
    palette().bg
}
/// 内容面（表格/面板底）。
pub fn surface() -> Color32 {
    palette().surface
}
/// 命令条/状态栏底。
pub fn chrome() -> Color32 {
    palette().chrome
}
pub fn border() -> Color32 {
    palette().border
}
pub fn border_strong() -> Color32 {
    palette().border_strong
}
pub fn text() -> Color32 {
    palette().text
}
pub fn text_2() -> Color32 {
    palette().text_2
}
pub fn text_3() -> Color32 {
    palette().text_3
}
pub fn text_disabled() -> Color32 {
    palette().text_disabled
}
pub fn accent() -> Color32 {
    palette().accent
}
pub fn accent_hover() -> Color32 {
    palette().accent_hover
}
pub fn accent_press() -> Color32 {
    palette().accent_press
}
/// 主按钮三态（正常/hover/press）的专属前景色。**不要**再用 `Color32::WHITE`。
pub fn accent_fg() -> Color32 {
    palette().accent_fg
}
pub fn sel() -> Color32 {
    palette().sel
}
pub fn hover() -> Color32 {
    palette().hover
}
/// 禁用主按钮的底色（中性界面底，不用强调色）。
pub fn disabled_bg() -> Color32 {
    palette().disabled_bg
}
/// 禁用主按钮的文字色（与 [`disabled_bg`] ≥ 3:1）。
pub fn disabled_fg() -> Color32 {
    palette().disabled_fg
}
pub fn red() -> Color32 {
    palette().red
}
/// 警示**填充**色（容量条等），不用于文字。
pub fn amber() -> Color32 {
    palette().amber
}
/// 警示**文字/前景图标**色（home / statusbar / menu 的警告文案与同类图标）。
pub fn amber_text() -> Color32 {
    palette().amber_text
}
pub fn green() -> Color32 {
    palette().green
}
/// 表头下沿/列分隔的 1px 线色。
pub fn head_sep() -> Color32 {
    palette().head_sep
}
/// 行内百分比条填充 alpha（浅色 0.28 / 深色 0.20 起步）。
pub fn pct_bar_alpha() -> f32 {
    palette().pct_bar_alpha
}
/// 选中行的百分比条 alpha（选中的底色更花，条要更实才看得见）。
pub fn pct_bar_alpha_sel() -> f32 {
    palette().pct_bar_alpha_sel
}
/// 表头背景（`.thead{background:#FAFAFA}`）。
pub fn head_bg() -> Color32 {
    palette().head_bg
}
/// 表头文字（`.thead{color:#4C4C4C}`）。
pub fn head_text() -> Color32 {
    palette().head_text
}
/// 表头悬停（`.thead .th:hover{background:#F1F1F1}`）。
pub fn head_hover() -> Color32 {
    palette().head_hover
}
/// 数值列文字（`.row .td.num{color:#333}`）。
pub fn num_text() -> Color32 {
    palette().num_text
}
/// 时间列文字（`.row .c-time{color:#666}`）。
pub fn time_text() -> Color32 {
    palette().time_text
}
/// 百分比数字（`.pctnum{color:#3B3B3B}`）。
pub fn pct_text() -> Color32 {
    palette().pct_text
}
/// 选中行的百分比数字（`.row.sel .pctnum{color:#0A4A8A}`）。
pub fn pct_text_sel() -> Color32 {
    palette().pct_text_sel
}
/// 文件夹图标（`.ficon.folder{color:#E8A33D}`）。
pub fn folder_icon() -> Color32 {
    palette().folder_icon
}
/// 菜单分隔线（`.msep{background:#EFEFEF}`）。
pub fn menu_sep() -> Color32 {
    palette().menu_sep
}
/// 危险菜单项悬停底（`.mi.danger:hover{background:#FDECEC}`）。
pub fn danger_bg() -> Color32 {
    palette().danger_bg
}
/// 滚动条滑块。
pub fn scroll_thumb() -> Color32 {
    palette().scroll_thumb
}
/// 滚动条滑块悬停。
pub fn scroll_thumb_hover() -> Color32 {
    palette().scroll_thumb_hover
}

/// 卡片/弹层阴影色（浅色用较轻黑 alpha，深色用更重黑 alpha）。
pub fn shadow() -> Color32 {
    Color32::from_black_alpha(palette().shadow_alpha)
}

/// 悬停叠加（浅色 = 黑 alpha；深色 = 白 alpha，否则黑 alpha 在深底不可见）。
pub fn overlay_hover() -> Color32 {
    overlay_hover_in(theme())
}

/// 按下/强悬停叠加。
pub fn overlay_active() -> Color32 {
    overlay_active_in(theme())
}

/// 指定主题下的悬停叠加（纯函数，供单测用；不读写全局）。
pub fn overlay_hover_in(t: Theme) -> Color32 {
    let a = palette_of(t).overlay_hover_alpha;
    match t {
        Theme::Dark => Color32::from_white_alpha(a),
        Theme::Light => Color32::from_black_alpha(a),
    }
}

/// 指定主题下的按下叠加（纯函数）。
pub fn overlay_active_in(t: Theme) -> Color32 {
    let a = palette_of(t).overlay_active_alpha;
    match t {
        Theme::Dark => Color32::from_white_alpha(a),
        Theme::Light => Color32::from_black_alpha(a),
    }
}

/// 取指定主题的色板（纯函数，不依赖全局）。
pub fn palette_of(t: Theme) -> &'static Palette {
    match t {
        Theme::Light => &LIGHT,
        Theme::Dark => &DARK,
    }
}

/// 搜索命中高亮底色。
pub fn hit_bg() -> Color32 {
    palette().hit_bg
}

/// 搜索命中高亮文字色。
pub fn hit_text() -> Color32 {
    palette().hit_text
}

/// 卡片悬停投影色。
pub fn card_shadow() -> Color32 {
    Color32::from_black_alpha(palette().card_shadow_alpha)
}

/// 进度条/容量条空槽底色。
pub fn track() -> Color32 {
    palette().track
}

/// Toast 背景（反色表面）。
pub fn toast_bg() -> Color32 {
    palette().toast_bg
}

/// Toast 文字。
pub fn toast_text() -> Color32 {
    palette().toast_text
}
/// 深色主题的 Treemap 画布背景（深藏蓝 `#0D1219`）。
///
/// 浅色主题改用 [`chart_bg`] 的浅色画布；瓦片仍保留高对比深色块。
pub const CHART_BG: Color32 = Color32::from_rgb(0x0D, 0x12, 0x19);

// ---------------------------------------------------------------- Treemap 色板
//
// 设计稿（`Icon_Black` 同源风格）的取色规律：
//   - 大面积瓦片 → 高饱和鲜亮靛蓝 `#4C5CFF`（H235 S100 L65）
//   - 中等瓦片   → 深板岩蓝 `#283343`（H216 S25 L21）
//   - 小瓦片     → 更深 `#232D3B` / `#1E2733`（H215 S26 L18 / 16）
// 即：**占比越大越亮越饱和**，整体保持同一色相家族（215~235°）。

/// 强调瓦片色（最大块）：靛蓝。
///
/// task-ui-theme：由 `#4C5CFF` 收深到 `#3D4BE0`——`#4C5CFF` 与品牌/图标主色太接近，
/// 图表里「最大块」应该是独立的一档，不能和 UI 强调色 `accent()` 混用。
pub const TILE_ACCENT: Color32 = Color32::from_rgb(0x3D, 0x4B, 0xE0);
/// 次大瓦片色（中板岩）。
pub const TILE_MID: Color32 = Color32::from_rgb(0x28, 0x33, 0x43);
/// 小瓦片色（深板岩）。
pub const TILE_SMALL: Color32 = Color32::from_rgb(0x23, 0x2D, 0x3B);
/// 最小瓦片色（更深，接近背景但有区分度）。
pub const TILE_DIM: Color32 = Color32::from_rgb(0x1E, 0x27, 0x33);
/// 「其余文件」聚合块（Rest）——中性灰，与分类块区分。
pub const TILE_REST: Color32 = Color32::from_rgb(0x39, 0x43, 0x50);
/// 深色图表上的瓦片标签文字（每个瓦片色 × 每种交互变体都要 ≥ 4.5:1，见 `tile_label_contrast`）。
///
/// 用**纯白**而不是 `#E7EAEC`：最大瓦片 `#3D4BE0` 悬停提亮（`lighten 0.1`）后是 `#505DE3`，
/// `#E7EAEC` 只剩 4.33:1，纯净白才有 5.70:1 的余量（实测值见报告）。
pub const TILE_LABEL: Color32 = Color32::from_rgb(0xFF, 0xFF, 0xFF);
/// 瓦片标签的 1px 投影 alpha（深色方块上的白字用它压出边缘）。
pub const TILE_LABEL_SHADOW_ALPHA: u8 = 90;
/// 深色图表空态提示文字（原先在 `treemap.rs` 里写死 `#9A9A9A`）。
pub const CHART_EMPTY_TEXT: Color32 = Color32::from_rgb(0x9A, 0x9A, 0x9A);
/// 深色图表面包屑分隔符 `›`（原先写死 `#5A6472`）。
pub const CHART_SEP: Color32 = Color32::from_rgb(0x5A, 0x64, 0x72);
/// 深色图表的悬停叠加 alpha（白 10%）；浅色图表改用黑 alpha，见 [`chart_overlay`]。
pub const CHART_OVERLAY_ALPHA: u8 = 26;

/// 图表悬停叠加色（面包屑项 hover）：深色底用白 alpha，浅色底用黑 alpha。
pub fn chart_overlay() -> Color32 {
    if theme() == Theme::Dark {
        Color32::from_white_alpha(CHART_OVERLAY_ALPHA)
    } else {
        Color32::from_black_alpha(18)
    }
}

/// Treemap 画布背景：深色主题保持深藏蓝，浅色主题改为浅灰白。
pub fn chart_bg() -> Color32 {
    if theme() == Theme::Dark {
        CHART_BG
    } else {
        Color32::from_rgb(0xF7, 0xF8, 0xFA)
    }
}

/// Treemap 面包屑栏背景。
pub fn chart_head_bg() -> Color32 {
    if theme() == Theme::Dark {
        CHART_HEAD_BG
    } else {
        Color32::from_rgb(0xEE, 0xF0, 0xF3)
    }
}

/// Treemap 面包屑栏下边线。
pub fn chart_head_border() -> Color32 {
    if theme() == Theme::Dark {
        CHART_HEAD_BORDER
    } else {
        palette().border_strong
    }
}

/// 图表一级文字（面包屑当前项）。
pub fn chart_text() -> Color32 {
    if theme() == Theme::Dark {
        CHART_TEXT
    } else {
        palette().text
    }
}

/// 图表次级文字（面包屑祖先项）。
pub fn chart_text_2() -> Color32 {
    if theme() == Theme::Dark {
        CHART_TEXT_2
    } else {
        palette().text_3
    }
}

/// 图表分隔符/空态提示文字。
pub fn chart_empty_text() -> Color32 {
    if theme() == Theme::Dark {
        CHART_EMPTY_TEXT
    } else {
        palette().text_3
    }
}

/// 图表面包屑分隔符。
pub fn chart_sep() -> Color32 {
    if theme() == Theme::Dark {
        CHART_SEP
    } else {
        palette().text_3
    }
}

/// 选中瓦片的内描边色（白 2px 环，原型 `.tile.sel{outline:2px solid #fff}`）。
pub fn chart_sel_ring() -> Color32 {
    TILE_LABEL
}

/// Treemap 面包屑栏背景（设计稿顶部条 `#22272D`）。
pub const CHART_HEAD_BG: Color32 = Color32::from_rgb(0x22, 0x27, 0x2D);
/// Treemap 面包屑栏下边线（深色图表里的分隔线 `#394350`）。
pub const CHART_HEAD_BORDER: Color32 = Color32::from_rgb(0x39, 0x43, 0x50);
/// 深色图表上的一级文字（近白）。
pub const CHART_TEXT: Color32 = Color32::from_rgb(0xE7, 0xEA, 0xEC);
/// 深色图表上的次级文字（灰）。
pub const CHART_TEXT_2: Color32 = Color32::from_rgb(0x89, 0x90, 0x9A);

// （`FOLDER_ICON` / `MENU_SEP` / `DANGER_BG` / `TEXT_DISABLED` / `SCROLL_THUMB` /
//  `SCROLL_THUMB_HOVER` 已改为随主题变化的函数，见文件上方「颜色访问器」段。）

// ---------- 字号 ----------
pub const FS_BODY: f32 = 13.0;
/// 表格正文：Windows 资源管理器 100% DPI 下默认 9pt Segoe UI = 12px。
pub const FS_TABLE: f32 = 12.0;
pub const FS_HEAD: f32 = 12.0;
pub const FS_SMALL: f32 = 11.5;
pub const FS_HOME_TITLE: f32 = 19.0;

// ---------- 圆角 ----------
pub const RADIUS_WINDOW: f32 = 8.0;
pub const RADIUS_BUTTON: f32 = 4.0;
pub const RADIUS_CARD: f32 = 8.0;
pub const RADIUS_MENU: f32 = 6.0;
pub const RADIUS_TILE: f32 = 2.0;

/// 半粗字族（`.strong` / `font-weight:600` 的等价物）。
pub const FAMILY_SEMIBOLD: &str = "SpaceLens-Semibold";

// ---------- 字体 ----------

/// 系统字体候选（按原型 `font-family` 顺序：Segoe UI → Microsoft YaHei）。
const LATIN_FONTS: &[&str] = &[
    "C:\\Windows\\Fonts\\segoeui.ttf",
    "C:\\Windows\\Fonts\\SegoeUI.ttf",
];
const LATIN_BOLD_FONTS: &[&str] = &[
    "C:\\Windows\\Fonts\\segoeuib.ttf",
    "C:\\Windows\\Fonts\\SegoeUIb.ttf",
];
/// `msyh.ttc` 是字体集合（face 0 = Microsoft YaHei）。
const CJK_FONTS: &[&str] = &[
    "C:\\Windows\\Fonts\\msyh.ttc",
    "C:\\Windows\\Fonts\\msyh.ttf",
    "C:\\Windows\\Fonts\\simhei.ttf",
    "C:\\Windows\\Fonts\\Deng.ttf",
];
const CJK_BOLD_FONTS: &[&str] = &[
    "C:\\Windows\\Fonts\\msyhbd.ttc",
    "C:\\Windows\\Fonts\\msyhbd.ttf",
    "C:\\Windows\\Fonts\\simhei.ttf",
];

fn looks_like_font(bytes: &[u8]) -> bool {
    if bytes.len() < 16 {
        return false;
    }
    matches!(
        &bytes[0..4],
        b"\x00\x01\x00\x00" | b"OTTO" | b"true" | b"typ1" | b"ttcf"
    )
}

/// 从候选路径里读第一个可用字体并注册；返回注册的字体键名。
fn load_font(
    fonts: &mut FontDefinitions,
    key: &str,
    candidates: &[&str],
    index: u32,
) -> Option<String> {
    for path in candidates {
        let Ok(bytes) = std::fs::read(path) else {
            continue;
        };
        if !looks_like_font(&bytes) {
            continue;
        }
        let mut data = FontData::from_owned(bytes);
        data.index = index;
        fonts.font_data.insert(key.to_owned(), data);
        return Some(key.to_owned());
    }
    None
}

/// 安装字体：西文用 Segoe UI，中文用微软雅黑（`msyh.ttc`），
/// 两者都缺失时保留 egui 内置字体（中文会缺字，但不会崩溃）。
pub fn install(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();

    let latin = load_font(&mut fonts, "SegoeUI", LATIN_FONTS, 0);
    let latin_bold = load_font(&mut fonts, "SegoeUI-Semibold", LATIN_BOLD_FONTS, 0);
    let cjk = load_font(&mut fonts, "MicrosoftYaHei", CJK_FONTS, 0);
    let cjk_bold = load_font(&mut fonts, "MicrosoftYaHei-Bold", CJK_BOLD_FONTS, 0);

    let builtin = |fonts: &FontDefinitions, fam: FontFamily| {
        fonts.families.get(&fam).cloned().unwrap_or_default()
    };
    let builtin_prop = builtin(&fonts, FontFamily::Proportional);
    let builtin_mono = builtin(&fonts, FontFamily::Monospace);

    // 正文字族：西文 → 中文 → 内置兜底（图标字符由内置 emoji 字体兜底）。
    let mut proportional = Vec::with_capacity(4 + builtin_prop.len());
    proportional.extend(latin.clone());
    proportional.extend(cjk.clone());
    proportional.extend(builtin_prop.iter().cloned());
    fonts
        .families
        .insert(FontFamily::Proportional, proportional);

    // 等宽字族：内置等宽在前，中文兜底在后。
    let mut monospace = builtin_mono;
    monospace.extend(cjk.clone());
    fonts.families.insert(FontFamily::Monospace, monospace);

    // 半粗字族：粗体西文 → 粗体中黑 → 正文字族兜底。
    let mut semibold = Vec::with_capacity(4 + builtin_prop.len());
    semibold.extend(latin_bold.clone());
    semibold.extend(cjk_bold.clone());
    semibold.extend(cjk.clone());
    semibold.extend(latin.clone());
    semibold.extend(builtin_prop.iter().cloned());
    fonts
        .families
        .insert(FontFamily::Name(FAMILY_SEMIBOLD.into()), semibold);

    ctx.set_fonts(fonts);
}

// ---------- 字族助手 ----------

/// 正文字体。
pub fn body(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}

/// 半粗字体（等价 CSS `font-weight:600/650`）。
pub fn semi(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(FAMILY_SEMIBOLD.into()))
}

/// 等宽字体。
pub fn mono(size: f32) -> FontId {
    FontId::new(size, FontFamily::Monospace)
}

// ---------- 颜色助手 ----------

fn to255(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0).round() as u8
}

/// HSL → sRGB（原型 treemap 用 `hsl(h s% l%)`）。
pub fn hsl(h: f32, s: f32, l: f32) -> Color32 {
    let h = h.rem_euclid(360.0) / 360.0;
    let s = s.clamp(0.0, 1.0);
    let l = l.clamp(0.0, 1.0);
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let hp = h * 6.0;
    let x = c * (1.0 - (hp % 2.0 - 1.0).abs());
    let (r1, g1, b1) = if hp < 1.0 {
        (c, x, 0.0)
    } else if hp < 2.0 {
        (x, c, 0.0)
    } else if hp < 3.0 {
        (0.0, c, x)
    } else if hp < 4.0 {
        (0.0, x, c)
    } else if hp < 5.0 {
        (x, 0.0, c)
    } else {
        (c, 0.0, x)
    };
    let m = l - c / 2.0;
    Color32::from_rgb(to255(r1 + m), to255(g1 + m), to255(b1 + m))
}

/// 给颜色加不透明度（用于 `.pctbar{opacity:.16}`、`rgba(0,0,0,.045)` 等）。
pub fn with_alpha(color: Color32, a: f32) -> Color32 {
    Color32::from_rgba_unmultiplied(
        color.r(),
        color.g(),
        color.b(),
        (a.clamp(0.0, 1.0) * 255.0).round() as u8,
    )
}

/// 把**带 alpha 的前景**叠加到不透明底色上，返回实际合成色。
///
/// 与 [`with_alpha`] 配用：`with_alpha(c, a)` 只是准备好带透明度的画笔，
/// 真正落到屏幕上时颜色是 `blend_over(with_alpha(c, a), 底)`。
/// 对比度核对必须针对**合成后**的色值，否则会算出虚高的比例
/// （例如百分比条 `alpha=0.28` 的蓝，实际只有叠在行底色上之后的那一层）。
pub fn blend_over(fg: Color32, bg: Color32) -> Color32 {
    let a = fg.a() as f32 / 255.0;
    let mix = |f: u8, b: u8| -> u8 { (f as f32 * a + b as f32 * (1.0 - a)).round() as u8 };
    Color32::from_rgb(
        mix(fg.r(), bg.r()),
        mix(fg.g(), bg.g()),
        mix(fg.b(), bg.b()),
    )
}

/// 瓦片标签投影色（深色方块上白字的 1px 边缘）。
pub fn tile_label_shadow() -> Color32 {
    Color32::from_black_alpha(TILE_LABEL_SHADOW_ALPHA)
}

/// 朝白色插值（Treemap 悬停 `filter:brightness(1.1)` 的近似）。
pub fn lighten(color: Color32, f: f32) -> Color32 {
    let mix = |v: u8| -> u8 { (v as f32 + (255.0 - v as f32) * f.clamp(0.0, 1.0)).round() as u8 };
    Color32::from_rgb(mix(color.r()), mix(color.g()), mix(color.b()))
}

/// 隐藏项淡化比例（A15）：隐藏项文字保留 68% 对比度。
///
/// 45% 时浅色主题的黑字会淡到 `#8C8C8C`，12px 正文在选中蓝底上几乎看不清；
/// 68% 对应 `#646464`（文字基色是 `#1B1B1B`），比资源管理器隐藏项的灰度略深，保证白底可读。
pub const HIDDEN_TEXT_ALPHA: f32 = 0.68;

/// 把前景色按 [`HIDDEN_TEXT_ALPHA`] 叠到**指定底色**上。
///
/// `rgb = fg * 0.68 + bg * 0.32` —— 即「前景以 68% 不透明度画在 `bg` 上」。
///
/// 为什么要指定底色：Treemap 的标签是**白色**文字画在**深色方块**上。
/// 若向 `surface()`（白）混合，白色文字不变 → 淡化是 no-op（A15 真机取色 255 vs 254）。
/// 淡化必须相对于**文字自己的底色**，才能产生可见差异。
pub fn dimmed_over(fg: Color32, bg: Color32) -> Color32 {
    let a = HIDDEN_TEXT_ALPHA;
    let mix = |f: u8, b: u8| -> u8 { (f as f32 * a + b as f32 * (1.0 - a)).round() as u8 };
    Color32::from_rgb(
        mix(fg.r(), bg.r()),
        mix(fg.g(), bg.g()),
        mix(fg.b(), bg.b()),
    )
}

/// 隐藏项淡化：把文字色按 [`HIDDEN_TEXT_ALPHA`] 压向**当前主题的** `surface()`。
///
/// 浅色下 `rgb = color * 0.68 + 255 * 0.32`（白不变、黑 → 82）；
/// 深色下压向深底，白字 → 变暗，同样产生可见差异。
/// 深色底上的图表标签请用 [`dimmed_over`] 显式指定底色。
pub fn dimmed(color: Color32) -> Color32 {
    dimmed_in(theme(), color)
}

/// 指定主题下的淡化（纯函数，供单测用）。
pub fn dimmed_in(t: Theme, color: Color32) -> Color32 {
    dimmed_over(color, palette_of(t).surface)
}

/// 层级着色（原型 `colorFor(depth)`）。
pub fn depth_color(depth: usize) -> Color32 {
    const DEPTH: [Color32; 5] = [
        Color32::from_rgb(0x2B, 0x57, 0x97),
        Color32::from_rgb(0x1B, 0x7A, 0x8C),
        Color32::from_rgb(0x5C, 0x2D, 0x91),
        Color32::from_rgb(0x2F, 0x6B, 0x3F),
        Color32::from_rgb(0x8A, 0x5A, 0x1B),
    ];
    DEPTH[depth % DEPTH.len()]
}

// ---------- 文本助手 ----------

/// 单行文本（按需省略号），左上角对齐到 `rect`。
pub fn text_elided(
    painter: &Painter,
    rect: Rect,
    text: &str,
    font: FontId,
    color: Color32,
) -> Arc<Galley> {
    let mut job = egui::text::LayoutJob::single_section(
        text.to_owned(),
        egui::TextFormat {
            font_id: font,
            color,
            ..Default::default()
        },
    );
    job.wrap.max_width = rect.width().max(0.0);
    job.wrap.max_rows = 1;
    let galley = painter.layout_job(job);
    let pos = egui::pos2(rect.left(), rect.center().y - galley.size().y * 0.5);
    painter.galley(pos, galley.clone(), color);
    galley
}

/// 单行文本，垂直居中，水平右对齐到 `rect.right()`。
pub fn text_right(painter: &Painter, rect: Rect, text: &str, font: FontId, color: Color32) {
    painter.text(
        egui::pos2(rect.right(), rect.center().y),
        Align2::RIGHT_CENTER,
        text,
        font,
        color,
    );
}

/// 单行文本，垂直居中，水平左对齐到 `rect.left()`。
pub fn text_left(painter: &Painter, rect: Rect, text: &str, font: FontId, color: Color32) {
    painter.text(
        egui::pos2(rect.left(), rect.center().y),
        Align2::LEFT_CENTER,
        text,
        font,
        color,
    );
}

/// 测量单行文本宽度。
pub fn measure(painter: &Painter, text: &str, font: &FontId) -> f32 {
    painter
        .layout_no_wrap(text.to_owned(), font.clone(), Color32::PLACEHOLDER)
        .size()
        .x
}

/// 在水平方向依次绘制若干带样式的文本片段，返回结束 x 坐标。
pub fn text_runs(
    painter: &Painter,
    start_x: f32,
    center_y: f32,
    runs: &[(&str, FontId, Color32)],
) -> f32 {
    let mut x = start_x;
    for (text, font, color) in runs {
        painter.text(
            egui::pos2(x, center_y),
            Align2::LEFT_CENTER,
            *text,
            font.clone(),
            *color,
        );
        x += measure(painter, text, font);
    }
    x
}

// ---------- 样式 ----------

/// 每帧应用样式（主题色、间距、字号）。
pub fn apply(ctx: &egui::Context) {
    let mut style = (*ctx.style()).clone();
    {
        let v = &mut style.visuals;
        // `dark_mode` 影响 egui 内部组件（tooltip、滚动条、未自绘的弹层）的默认取色。
        v.dark_mode = theme() == Theme::Dark;
        v.panel_fill = chrome();
        v.window_fill = surface();
        v.extreme_bg_color = surface();
        v.faint_bg_color = head_bg();
        v.window_stroke = Stroke::new(1.0_f32, border());
        v.window_rounding = Rounding::same(RADIUS_WINDOW);
        v.menu_rounding = Rounding::same(RADIUS_MENU);
        v.window_shadow = egui::epaint::Shadow {
            offset: egui::vec2(0.0, 8.0),
            blur: 24.0,
            spread: 0.0,
            color: shadow(),
        };
        v.popup_shadow = v.window_shadow;

        v.widgets.noninteractive.bg_fill = chrome();
        v.widgets.noninteractive.weak_bg_fill = chrome();
        v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, border());
        v.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, text());

        // egui `Window` 的标题栏取 `widgets.open.weak_bg_fill`，标题文字取 `text()`。
        // 不显式设置时深色模式会复用到浅灰的默认 open 底色 → 浅字压浅灰、标题与关闭按钮
        // 都看不清。这里统一用表头色，使深色弹窗标题栏与内容面同属深色系。
        v.widgets.open.bg_fill = head_bg();
        v.widgets.open.weak_bg_fill = head_bg();
        v.widgets.open.bg_stroke = Stroke::new(1.0_f32, border());
        v.widgets.open.fg_stroke = Stroke::new(1.0_f32, text());

        v.widgets.inactive.bg_fill = scroll_thumb();
        // 标准 egui 控件（设置/更新弹窗里的按钮、下拉框）需要可见的底色与描边；
        // 自绘控件不受影响。表头色比内容面略亮，深色下能看出可点击区域。
        v.widgets.inactive.weak_bg_fill = head_bg();
        v.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, border());
        v.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, text());

        v.widgets.hovered.bg_fill = scroll_thumb_hover();
        v.widgets.hovered.weak_bg_fill = head_hover();
        v.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, border_strong());
        v.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, text());

        v.widgets.active.bg_fill = scroll_thumb_hover();
        v.widgets.active.weak_bg_fill = head_hover();
        v.widgets.active.bg_stroke = Stroke::new(1.0_f32, accent());
        v.widgets.active.fg_stroke = Stroke::new(1.0_f32, text());

        v.selection.bg_fill = sel();
        v.selection.stroke = Stroke::new(1.0_f32, accent());
        v.hyperlink_color = accent();
        v.clip_rect_margin = 0.0;
    }

    style.spacing.item_spacing = egui::vec2(6.0, 4.0);
    style.spacing.button_padding = egui::vec2(10.0, 5.0);
    style.spacing.interact_size = egui::vec2(32.0, 30.0);
    style.animation_time = 0.12;

    // 滚动条：原型 `.tbody::-webkit-scrollbar{width:12px}`，滑块 #C9C9C9、圆角、白底。
    let mut scroll = egui::style::ScrollStyle::solid();
    scroll.bar_width = 12.0;
    scroll.bar_inner_margin = 3.0;
    scroll.bar_outer_margin = 0.0;
    scroll.handle_min_length = 20.0;
    scroll.dormant_handle_opacity = 1.0;
    scroll.active_handle_opacity = 1.0;
    scroll.interact_handle_opacity = 1.0;
    style.spacing.scroll = scroll;
    style.text_styles = [
        (TextStyle::Small, body(FS_SMALL)),
        (TextStyle::Body, body(FS_BODY)),
        (TextStyle::Button, body(FS_BODY)),
        (TextStyle::Heading, semi(FS_HOME_TITLE)),
        (TextStyle::Monospace, mono(FS_TABLE)),
    ]
    .into();

    ctx.set_style(style);
}

/// 菜单/卡片的圆角助手。
pub fn rounding(r: f32) -> Rounding {
    Rounding::same(r)
}

/// 画一条水平分隔线（1px）。
pub fn hline(painter: &Painter, x: std::ops::RangeInclusive<f32>, y: f32, color: Color32) {
    painter.hline(x, y, Stroke::new(1.0_f32, color));
}

/// 画一条垂直分隔线（1px，落在 `x` 上）。
pub fn vline(painter: &Painter, x: f32, y: std::ops::RangeInclusive<f32>, color: Color32) {
    painter.vline(x, y, Stroke::new(1.0_f32, color));
}

/// 圆心 + 半径处的文字位置助手（Treemap 标签等）。
pub fn pos(x: f32, y: f32) -> Pos2 {
    egui::pos2(x, y)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gray(v: u8) -> Color32 {
        Color32::from_rgb(v, v, v)
    }

    /// A15：白色淡化后仍是白色（surface() 不变）。
    #[test]
    fn dimmed_white_unchanged() {
        assert_eq!(dimmed(Color32::WHITE), Color32::WHITE);
        assert_eq!(dimmed(surface()), surface());
    }

    /// A15：黑色按 68% 不透明度叠加在白底上 → 82（约）。
    #[test]
    fn dimmed_black_is_about_82() {
        let d = dimmed(Color32::BLACK);
        let sum = d.r() as i32 + d.g() as i32 + d.b() as i32;
        assert_eq!(sum, 246, "黑色应淡化到 82 附近，实得 {d:?}");
        for c in [d.r(), d.g(), d.b()] {
            assert!((c as i32 - 82).abs() <= 1, "黑 → 约 82，实得 {c}");
        }
    }

    /// A15：单调性——越亮的颜色淡化后越亮，且必在原色与白之间。
    #[test]
    fn dimmed_is_monotone() {
        let mut prev = 0u8;
        for v in [0u8, 32, 64, 96, 128, 160, 192, 224, 255] {
            let d = dimmed(gray(v)).r();
            assert!(d >= prev, "单调不减：v={v} d={d} prev={prev}");
            assert!(d >= v, "只会变浅：v={v} d={d}");
            prev = d;
        }
        assert_eq!(dimmed(gray(255)).r(), 255);
    }

    /// 回归（task-14）：`dimmed(c)` 必须等价于 `dimmed_over(c, surface())`——
    /// 表格侧行为不能因为引入按底色淡化而改变。
    #[test]
    fn dimmed_matches_dimmed_over_surface() {
        for c in [
            Color32::BLACK,
            Color32::WHITE,
            Color32::from_rgb(0x1B, 0x1B, 0x1B),
            Color32::from_rgb(0x66, 0x66, 0x66),
            Color32::from_rgb(0xE8, 0xA3, 0x3D),
            Color32::from_rgb(0x2B, 0x57, 0x97),
        ] {
            assert_eq!(dimmed(c), dimmed_over(c, surface()), "dimmed({c:?}) 必须等于 dimmed_over(c, surface())");
        }
    }

    /// task-14 根因回归：白字画在**深色方块**上时，向白底混合是 no-op（255 仍是 255），
    /// 必须按方块自身底色淡化才能产生可见差异。
    #[test]
    fn dimmed_over_white_on_dark_bg_changes_color() {
        // Treemap 方块底色是深蓝（theme::hsl 210°，亮度约 0.32~0.49）。
        let dark = Color32::from_rgb(0x2E, 0x52, 0x7A);
        let d = dimmed_over(Color32::WHITE, dark);
        assert_ne!(d, Color32::WHITE, "白字在深色底上淡化后必须不再是纯白");
        for c in [d.r(), d.g(), d.b()] {
            assert!(c < 255, "每通道都应低于 255，实得 {d:?}");
        }
        // 介于前景（255）与底色之间：不发白也不至于沉进底色。
        assert!(d.r() >= dark.r(), "R 应不低于底色：{d:?}");
        assert!(d.g() >= dark.g(), "G 应不低于底色：{d:?}");
        assert!(d.b() >= dark.b(), "B 应不低于底色：{d:?}");
        // 与真实亮度对比度：普通块标签最亮值 255，隐藏块明显更低（目标差 ≥40）。
        let brightest = d.r().max(d.g()).max(d.b());
        assert!(
            i32::from(brightest) <= 215,
            "隐藏块标签最亮通道应显著低于 255（目标差 ≥40），实得 {brightest}"
        );
    }

    /// `bg == fg` 时淡化是恒等变换（任何颜色与自身混合仍是自身）。
    #[test]
    fn dimmed_over_is_identity_when_bg_equals_fg() {
        for c in [
            Color32::WHITE,
            Color32::BLACK,
            Color32::from_rgb(0x2B, 0x57, 0x97),
            Color32::from_rgb(0xB9, 0xC0, 0xC7),
        ] {
            assert_eq!(dimmed_over(c, c), c, "dimmed_over({c:?}, {c:?}) 应为恒等");
        }
    }
    // ---------------------------------------------------------------- 主题

    /// WCAG 相对亮度。
    fn luminance(c: Color32) -> f32 {
        fn ch(v: u8) -> f32 {
            let s = v as f32 / 255.0;
            if s <= 0.039_28 {
                s / 12.92
            } else {
                ((s + 0.055) / 1.055).powf(2.4)
            }
        }
        0.2126 * ch(c.r()) + 0.7152 * ch(c.g()) + 0.0722 * ch(c.b())
    }

    /// WCAG 对比度（1..21）。
    fn contrast(a: Color32, b: Color32) -> f32 {
        let (la, lb) = (luminance(a), luminance(b));
        let (hi, lo) = if la > lb { (la, lb) } else { (lb, la) };
        (hi + 0.05) / (lo + 0.05)
    }

    /// 两张色板**不应该有任何相同的颜色值**（防止漏改某个字段后"看起来没变"）。
    ///
    /// 这是"新增颜色忘了填第二张表"的防线：不靠肉眼比对，值相同直接失败。
    #[test]
    fn palettes_differ_for_every_color_field() {
        macro_rules! check {
            ($($f:ident),* $(,)?) => {
                $(
                    assert_ne!(
                        LIGHT.$f, DARK.$f,
                        concat!("字段 ", stringify!($f), " 在两套主题里颜色相同——深色表漏改？")
                    );
                )*
            };
        }
        check!(
            bg, surface, chrome, border, border_strong,
            text, text_2, text_3, text_disabled,
            accent, accent_hover, accent_press, accent_fg, sel, hover,
            disabled_bg, disabled_fg,
            red, amber, amber_text, green,
            head_bg, head_text, head_hover, head_sep,
            num_text, time_text, pct_text, pct_text_sel,
            folder_icon, menu_sep, danger_bg,
            scroll_thumb, scroll_thumb_hover,
            hit_bg, hit_text, track,
            toast_bg, toast_text
        );
        assert_ne!(LIGHT.shadow_alpha, DARK.shadow_alpha);
        assert_ne!(LIGHT.card_shadow_alpha, DARK.card_shadow_alpha);
        assert_ne!(LIGHT.pct_bar_alpha, DARK.pct_bar_alpha);
        assert_ne!(LIGHT.pct_bar_alpha_sel, DARK.pct_bar_alpha_sel);
    }

    /// 两套主题的文字对比度都要达到 WCAG AA（正文 4.5:1）。
    #[test]
    fn text_contrast_meets_wcag_aa_in_both_themes() {
        for (name, p) in [("浅色", &LIGHT), ("深色", &DARK)] {
            for (label, fg) in [
                ("text", p.text),
                ("text_2", p.text_2),
                ("text_3", p.text_3),
                ("num_text", p.num_text),
                ("time_text", p.time_text),
                ("pct_text", p.pct_text),
                ("head_text", p.head_text),
                ("amber_text", p.amber_text),
            ] {
                for (bname, bgc) in [
                    ("surface", p.surface),
                    ("chrome", p.chrome),
                    ("bg", p.bg),
                    // egui 弹窗标题栏底色（`widgets.open.weak_bg_fill`）。
                    ("head_bg", p.head_bg),
                ] {
                    let ratio = contrast(fg, bgc);
                    assert!(
                        ratio >= 4.5,
                        "{name}主题 {label}/{bname} 对比度 {ratio:.2} < 4.5（WCAG AA）"
                    );
                }
            }
        }
    }

    /// 主按钮三态：`accent_fg` 对**三种状态各自的实际底色**都必须 ≥ 4.5:1。
    ///
    /// 这是评审里最核心的一条：以前前景写死纯白，hover 的 `#1A7CD6` 只有 4.29:1。
    #[test]
    fn primary_button_states_meet_aa() {
        for (name, p) in [("浅色", &LIGHT), ("深色", &DARK)] {
            for (state, bgc) in [
                ("normal", p.accent),
                ("hover", p.accent_hover),
                ("press", p.accent_press),
            ] {
                let ratio = contrast(p.accent_fg, bgc);
                assert!(
                    ratio >= 4.5,
                    "{name}主题 主按钮 {state}: accent_fg vs 底色 对比度 {ratio:.2} < 4.5"
                );
            }
        }
        // 前景不能和任一状态底色撞色（否则等于没画字）。
        for (name, p) in [("浅色", &LIGHT), ("深色", &DARK)] {
            assert_ne!(p.accent_fg, p.accent, "{name}主题 accent_fg 与 accent 同色");
        }
    }

    /// 禁用主按钮：中性文字在 chrome 底上 ≥ 3:1，且不能靠强调色的暗淡版冒充禁用态。
    #[test]
    fn disabled_primary_button_meets_3_to_1() {
        for (name, p) in [("浅色", &LIGHT), ("深色", &DARK)] {
            let ratio = contrast(p.disabled_fg, p.disabled_bg);
            assert!(
                ratio >= 3.0,
                "{name}主题 禁用主按钮 文字/底色 对比度 {ratio:.2} < 3.0"
            );
            // 禁用底必须是中性界面底（= chrome），不能是强调色系。
            assert_eq!(
                p.disabled_bg, p.chrome,
                "{name}主题 禁用主按钮底色应为 chrome（中性界面底）"
            );
        }
        // 评审给的坑：`#8C8C8C` 在 `#E9EAEC` 上只有 2.79:1，不能当浅色禁用字。
        let bad = contrast(Color32::from_rgb(0x8C, 0x8C, 0x8C), LIGHT.bg);
        assert!(bad < 3.0, "反例校验：实得 {bad:.2}");
        // 浅色禁用字以 #808080 起步。
        assert!(
            LIGHT.disabled_fg.r() <= 0x80 && LIGHT.disabled_fg.g() <= 0x80,
            "浅色禁用字不得浅于 #808080：{:?}",
            LIGHT.disabled_fg
        );
    }

    /// 进度/容量空槽在卡片面（`surface`）上要 ≥ 1.5:1，否则进度条看不见。
    #[test]
    fn track_is_visible_on_surface() {
        for (name, p) in [("浅色", &LIGHT), ("深色", &DARK)] {
            let ratio = contrast(p.track, p.surface);
            assert!(
                ratio >= 1.5,
                "{name}主题 track/surface 对比度 {ratio:.2} < 1.5"
            );
        }
    }

    /// 表头「真的可辨」：填充与分隔线至少要有一项和内容面拉开差距（≥ 1.15:1）。
    #[test]
    fn header_layer_is_distinguishable() {
        for (name, p) in [("浅色", &LIGHT), ("深色", &DARK)] {
            let fill = contrast(p.head_bg, p.surface);
            let sep = contrast(p.head_sep, p.surface);
            assert!(
                fill.max(sep) >= 1.15,
                "{name}主题 表头既没有底色差（{fill:.2}）也没有分隔线差（{sep:.2}）"
            );
            // 分隔线相对表头自身也要可见。
            let sep_on_head = contrast(p.head_sep, p.head_bg);
            assert!(
                sep_on_head >= 1.1,
                "{name}主题 表头分隔线在表头底上不可见：{sep_on_head:.2}"
            );
        }
        // 深色必须靠**底色**分层（评审点名「深色表头分层不足」）。
        let dark_fill = contrast(DARK.head_bg, DARK.surface);
        assert!(dark_fill >= 1.15, "深色表头底色分层不足：{dark_fill:.2}");
    }

    /// 警示文字色（`amber_text`）在三处底色上都要 AA，且**不能**拿填充色 `amber` 当文字。
    #[test]
    fn amber_text_is_readable_and_distinct_from_fill() {
        // 浅色：填充用的 `#F7A600` 当文字只有 2.0:1，这正是要单开 `amber_text` 的原因。
        let fill_as_text = contrast(LIGHT.amber, LIGHT.surface);
        assert!(
            fill_as_text < 4.5,
            "浅色 amber 填充色若已能当文字（{fill_as_text:.2}），请更新本断言与语义槽说明"
        );
        // 换 `amber_text` 后必须达标（AA 主表也覆盖一遍，这里给出具体数值口径）。
        for (name, p) in [("浅色", &LIGHT), ("深色", &DARK)] {
            for (bname, bgc) in [("surface", p.surface), ("chrome", p.chrome), ("bg", p.bg)] {
                let ratio = contrast(p.amber_text, bgc);
                assert!(
                    ratio >= 4.5,
                    "{name}主题 amber_text/{bname} 对比度 {ratio:.2} < 4.5"
                );
            }
        }
    }

    /// 警示条：`red` 文字在 `danger_bg` 填充上 ≥ 4.5:1（提示条不是描边）。
    #[test]
    fn danger_banner_text_meets_aa() {
        for (name, p) in [("浅色", &LIGHT), ("深色", &DARK)] {
            let ratio = contrast(p.red, p.danger_bg);
            assert!(
                ratio >= 4.5,
                "{name}主题 警示条文字/底色 对比度 {ratio:.2} < 4.5"
            );
        }
    }

    /// 百分比条按主题调权重；选中行要比普通行更实（选中底色本来就花）。
    #[test]
    fn pct_bar_weights_are_per_theme() {
        assert!(
            (LIGHT.pct_bar_alpha - 0.28).abs() < 1e-6,
            "浅色百分比条 alpha 应从 0.28 起步，实得 {}",
            LIGHT.pct_bar_alpha
        );
        assert!(
            (DARK.pct_bar_alpha - 0.20).abs() < 1e-6,
            "深色百分比条 alpha 应从 0.20 起步，实得 {}",
            DARK.pct_bar_alpha
        );
        for (name, p) in [("浅色", &LIGHT), ("深色", &DARK)] {
            assert!(
                p.pct_bar_alpha_sel > p.pct_bar_alpha,
                "{name}主题 选中行条要更实：{} vs {}",
                p.pct_bar_alpha_sel,
                p.pct_bar_alpha
            );
            // 底纹（合成后的条）上，行文字仍要可读。
            // 条的**真实颜色**是 `depth_color(depth)`（5 档），不是 `accent`——逐档验证。
            for (label, fg) in [("pct_text", p.pct_text), ("num_text", p.num_text)] {
                for (bname, row_bg) in [("surface", p.surface), ("sel", p.sel)] {
                    let a = if bname == "sel" { p.pct_bar_alpha_sel } else { p.pct_bar_alpha };
                    for depth in 0..5 {
                        let bar = blend_over(with_alpha(depth_color(depth), a), row_bg);
                        let ratio = contrast(fg, bar);
                        assert!(
                            ratio >= 4.5,
                            "{name}主题 {label} 叠在百分比条（{bname}, depth={depth}, a={a}）上对比度 {ratio:.2} < 4.5（条色 {bar:?}）"
                        );
                    }
                }
            }
        }
    }

    /// 选中行：除百分比色条外，选中底色 + 左缘 accent 条都要能分辨。
    #[test]
    fn selection_and_hover_are_distinguishable() {
        for (name, p) in [("浅色", &LIGHT), ("深色", &DARK)] {
            let sel_vs_surface = contrast(p.sel, p.surface);
            assert!(
                sel_vs_surface >= 1.15,
                "{name}主题 选中底色/内容面 对比度 {sel_vs_surface:.2} < 1.15（看不出来）"
            );
            let hover_vs_surface = contrast(p.hover, p.surface);
            assert!(
                hover_vs_surface >= 1.08,
                "{name}主题 悬停底色/内容面 对比度 {hover_vs_surface:.2} < 1.08"
            );
            // 行文字在选中/悬停底色上仍要 AA。
            for (label, fg) in [
                ("text", p.text),
                ("text_2", p.text_2),
                ("text_3", p.text_3),
                ("time_text", p.time_text),
            ] {
                for (bname, row_bg) in [("sel", p.sel), ("hover", p.hover)] {
                    let ratio = contrast(fg, row_bg);
                    assert!(
                        ratio >= 4.5,
                        "{name}主题 {label}/{bname} 对比度 {ratio:.2} < 4.5"
                    );
                }
            }
        }
    }

    /// 瓦片：实际用到的每一种瓦片底色，标签文字都要 ≥ 4.5:1。
    ///
    /// 覆盖 `draw_tile` 的真实取色路径：基础色 + 相邻抖动（`lighten 0.06`）+ 悬停提亮（`0.1`）。
    #[test]
    fn tile_label_contrast() {
        let base = [
            ("TILE_ACCENT", TILE_ACCENT),
            ("TILE_MID", TILE_MID),
            ("TILE_SMALL", TILE_SMALL),
            ("TILE_DIM", TILE_DIM),
            ("TILE_REST", TILE_REST),
        ];
        for (name, c) in base {
            for (variant, v) in [
                ("flat", c),
                ("jitter", lighten(c, 0.06)),
                ("hover", lighten(c, 0.1)),
            ] {
                let ratio = contrast(TILE_LABEL, v);
                assert!(
                    ratio >= 4.5,
                    "瓦片 {name}/{variant} 标签对比度 {ratio:.2} < 4.5（底色 {v:?}）"
                );
            }
            // 瓦片之间也不能糊成一片（相邻档要能分出块）。
            assert!(
                contrast(c, CHART_BG) >= 1.15,
                "瓦片 {name} 与图表底对比度不足：{:.2}",
                contrast(c, CHART_BG)
            );
        }
        // 最大瓦片是「#3D4BE0 附近」的蓝，且与 UI 强调色分属不同色相
        //（对比度不能用来判「像不像」，这里比色相角）。
        assert!(
            (TILE_ACCENT.r() as i32 - 0x3D).abs() <= 8
                && (TILE_ACCENT.g() as i32 - 0x4B).abs() <= 8
                && (TILE_ACCENT.b() as i32 - 0xE0).abs() <= 8,
            "最大瓦片应接近 #3D4BE0，实得 {:?}",
            TILE_ACCENT
        );
        for (name, p) in [("浅色", &LIGHT), ("深色", &DARK)] {
            let d = hue_gap(TILE_ACCENT, p.accent);
            assert!(
                d >= 10.0,
                "{name}主题 图表强调色与 UI accent 色相只差 {d:.1}°，应各用一套"
            );
        }
    }

    /// 色相角（0..360）。灰阶（chroma=0）返回 0。
    fn hue_deg(c: Color32) -> f32 {
        let (r, g, b) = (c.r() as f32 / 255.0, c.g() as f32 / 255.0, c.b() as f32 / 255.0);
        let max = r.max(g).max(b);
        let min = r.min(g).min(b);
        let d = max - min;
        if d <= 1e-6 {
            return 0.0;
        }
        let h = if max == r {
            60.0 * (((g - b) / d) % 6.0)
        } else if max == g {
            60.0 * ((b - r) / d + 2.0)
        } else {
            60.0 * ((r - g) / d + 4.0)
        };
        h.rem_euclid(360.0)
    }

    /// 两个色相角之间的最短差（0..180）。
    fn hue_gap(a: Color32, b: Color32) -> f32 {
        let d = (hue_deg(a) - hue_deg(b)).abs();
        d.min(360.0 - d)
    }

    /// 图表上的文字（面包屑/空态）在深色图表底上可读。
    #[test]
    fn chart_text_is_readable_on_chart_background() {
        for (label, fg) in [
            ("CHART_TEXT", CHART_TEXT),
            ("CHART_TEXT_2", CHART_TEXT_2),
            ("CHART_EMPTY_TEXT", CHART_EMPTY_TEXT),
        ] {
            let ratio = contrast(fg, CHART_BG);
            assert!(ratio >= 4.5, "图表 {label} 对比度 {ratio:.2} < 4.5");
        }
        // 面包屑当前项画在 CHART_HEAD_BG 上，也要达标。
        let ratio = contrast(CHART_TEXT, CHART_HEAD_BG);
        assert!(ratio >= 4.5, "面包屑当前项对比度 {ratio:.2} < 4.5");
    }

    /// 浅色主题的图表面也必须是浅色，且上面的文字达到 AA。
    #[test]
    fn light_chart_surface_and_text_are_readable() {
        assert_eq!(theme(), Theme::Light, "测试进程默认应是浅色");
        let bg = chart_bg();
        let head = chart_head_bg();
        // 画布明显比深色图表面亮（不是把深色编译器常量误用回来）。
        assert!(
            luminance(bg) > 0.8,
            "浅色图表面应接近白色，实际 {bg:?}"
        );
        for (label, fg) in [
            ("chart_text", chart_text()),
            ("chart_text_2", chart_text_2()),
            ("chart_empty_text", chart_empty_text()),
        ] {
            let ratio = contrast(fg, bg);
            assert!(ratio >= 4.5, "浅色图表 {label} 对比度 {ratio:.2} < 4.5");
        }
        let ratio = contrast(chart_text(), head);
        assert!(ratio >= 4.5, "浅色面包屑当前项对比度 {ratio:.2} < 4.5");
    }

    /// 打印所有关键组合的实测对比度（人工核对 / 交付报告取数用）。
    ///
    /// `cargo test --lib contrast_report -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn contrast_report() {
        fn hex(c: Color32) -> String {
            format!("#{:02X}{:02X}{:02X}", c.r(), c.g(), c.b())
        }
        for (name, p) in [("浅色", &LIGHT), ("深色", &DARK)] {
            println!("=== {name} ===");
            let rows: Vec<(&str, Color32, Color32, f32)> = vec![
                ("主按钮 normal accent_fg/accent", p.accent_fg, p.accent, 4.5),
                ("主按钮 hover accent_fg/accent_hover", p.accent_fg, p.accent_hover, 4.5),
                ("主按钮 press accent_fg/accent_press", p.accent_fg, p.accent_press, 4.5),
                ("禁用主按钮 disabled_fg/disabled_bg", p.disabled_fg, p.disabled_bg, 3.0),
                ("text/surface", p.text, p.surface, 4.5),
                ("text_2/surface", p.text_2, p.surface, 4.5),
                ("text_3/surface", p.text_3, p.surface, 4.5),
                ("text_3/bg", p.text_3, p.bg, 4.5),
                ("text_3/hover", p.text_3, p.hover, 4.5),
                ("text_3/sel", p.text_3, p.sel, 4.5),
                ("time_text/sel", p.time_text, p.sel, 4.5),
                ("pct_text_sel/sel", p.pct_text_sel, p.sel, 4.5),
                ("amber_text/surface", p.amber_text, p.surface, 4.5),
                ("amber_text/bg", p.amber_text, p.bg, 4.5),
                ("红字/danger_bg", p.red, p.danger_bg, 4.5),
                ("head_text/head_bg", p.head_text, p.head_bg, 4.5),
                ("head_bg/surface（分层）", p.head_bg, p.surface, 1.15),
                ("head_sep/head_bg（分隔线）", p.head_sep, p.head_bg, 1.10),
                ("track/surface（空槽）", p.track, p.surface, 1.5),
                ("sel/surface（选中可辨）", p.sel, p.surface, 1.15),
                ("hover/surface（悬停可辨）", p.hover, p.surface, 1.08),
                ("hit_text/hit_bg", p.hit_text, p.hit_bg, 4.5),
                ("toast_text/toast_bg", p.toast_text, p.toast_bg, 4.5),
            ];
            for (label, fg, bgc, min) in rows {
                let r = contrast(fg, bgc);
                println!(
                    "  {label:<34} {} vs {} = {r:5.2}:1（下限 {min}）",
                    hex(fg),
                    hex(bgc)
                );
            }
            // 百分比条：真实条色 = depth_color(depth) 以主题 alpha 叠在行底上。
            for depth in 0..5 {
                let bar_n = blend_over(with_alpha(depth_color(depth), p.pct_bar_alpha), p.surface);
                let bar_s = blend_over(with_alpha(depth_color(depth), p.pct_bar_alpha_sel), p.sel);
                println!(
                    "  条 depth={depth} 普通 {} 合成 {} → pct_text {:.2}:1 ; 选中合成 {} → pct_text {:.2}:1",
                    hex(depth_color(depth)),
                    hex(bar_n),
                    contrast(p.pct_text, bar_n),
                    hex(bar_s),
                    contrast(p.pct_text, bar_s)
                );
            }
        }
        for (name, c) in [
            ("TILE_ACCENT", TILE_ACCENT),
            ("TILE_MID", TILE_MID),
            ("TILE_SMALL", TILE_SMALL),
            ("TILE_DIM", TILE_DIM),
            ("TILE_REST", TILE_REST),
        ] {
            println!(
                "瓦片 {name} {} 标签 {:.2}:1（悬停提亮后 {:.2}:1）vs 图表底 {:.2}:1",
                hex(c),
                contrast(TILE_LABEL, c),
                contrast(TILE_LABEL, lighten(c, 0.1)),
                contrast(c, CHART_BG)
            );
        }
        println!(
            "瓦片标签色 {} / 空态文字 {} vs 图表底 {:.2}:1 / 面包屑次级 {} vs 表头底 {:.2}:1",
            hex(TILE_LABEL),
            hex(CHART_EMPTY_TEXT),
            contrast(CHART_EMPTY_TEXT, CHART_BG),
            hex(CHART_TEXT_2),
            contrast(CHART_TEXT_2, CHART_HEAD_BG)
        );
    }

    /// `blend_over` 与「预乘 alpha」自洽：全不透明 → 前景；全透明 → 底色。
    #[test]
    fn blend_over_endpoints() {
        let fg = Color32::from_rgb(0x10, 0x20, 0x30);
        let bg = Color32::from_rgb(0xF0, 0xE0, 0xD0);
        assert_eq!(blend_over(with_alpha(fg, 1.0), bg), fg);
        assert_eq!(blend_over(with_alpha(fg, 0.0), bg), bg);
        let half = blend_over(with_alpha(Color32::BLACK, 0.5), Color32::WHITE);
        assert!((half.r() as i32 - 128).abs() <= 1, "黑 50% 叠白应约 128，实得 {half:?}");
    }

    /// 选中的百分比数字必须与选中底色有足够对比（否则看不出来）。
    #[test]
    fn selected_pct_text_is_readable_on_selection() {
        for (name, p) in [("浅色", &LIGHT), ("深色", &DARK)] {
            let ratio = contrast(p.pct_text_sel, p.sel);
            assert!(ratio >= 3.0, "{name}主题 选中百分比对比度 {ratio:.2} < 3.0");
        }
    }

    /// 搜索命中高亮的文字在命中底色上可读。
    #[test]
    fn hit_text_is_readable_on_hit_background() {
        for (name, p) in [("浅色", &LIGHT), ("深色", &DARK)] {
            let ratio = contrast(p.hit_text, p.hit_bg);
            assert!(ratio >= 4.5, "{name}主题 命中文字对比度 {ratio:.2} < 4.5");
        }
    }

    /// 未调用 `init` 前默认是浅色——这是既有 369 个测试能通过的前提。
    #[test]
    fn theme_defaults_to_light() {
        assert_eq!(theme(), Theme::Light, "测试进程不应被 `init` 改成深色");
    }

    /// 深色下悬停叠加必须是**亮**的叠加（黑 alpha 在黑底上不可见）。
    ///
    /// 用 `overlay_hover_in` 显式传入主题：**绝不写全局**，
    /// 否则会与本进程内并行运行的其它 UI 测试产生竞态。
    ///
    /// 不断言具体数值：egui 的 `from_white_alpha` 内部换算与"预乘/非预乘"命名不完全一致，
    /// 断言精确 RGB 会把测试绑死在实现细节上。这里只断言**语义**：
    /// 浅色主题的叠加是暗色（RGB 全 0），深色主题的叠加是亮色（RGB 明显 > 0）。
    #[test]
    fn overlay_flips_to_light_color_in_dark_theme() {
        let light = overlay_hover_in(Theme::Light);
        assert_eq!(
            (light.r(), light.g(), light.b()),
            (0, 0, 0),
            "浅色主题叠加应为纯黑 alpha"
        );
        assert!(light.a() > 0, "叠加必须可见（alpha > 0）");

        let dark = overlay_hover_in(Theme::Dark);
        assert!(
            dark.r() > 0 && dark.g() > 0 && dark.b() > 0,
            "深色主题叠加应为亮色（否则在黑底上看不见），实际 {:?}",
            dark
        );
        assert!(dark.a() > 0, "叠加必须可见（alpha > 0）");
        // 中性灰：三分量相等，不引入色偏
        assert!(
            dark.r() == dark.g() && dark.g() == dark.b(),
            "叠加应为中性色，实际 {:?}",
            dark
        );

        // 按下态同理
        assert_eq!(overlay_active_in(Theme::Light).r(), 0);
        assert!(overlay_active_in(Theme::Dark).r() > 0);
    }

    /// Toast 是反色表面：两套主题下文字都要在自身底色上可读。
    #[test]
    fn toast_text_is_readable_on_toast_background() {
        for (name, p) in [("浅色", &LIGHT), ("深色", &DARK)] {
            let ratio = contrast(p.toast_text, p.toast_bg);
            assert!(
                ratio >= 4.5,
                "{name}主题 toast 文字对比度 {ratio:.2} < 4.5"
            );
        }
    }

    /// 深色下 `dimmed` 会压向深底（白字变暗），浅色下压向白底（白字不变）。
    #[test]
    fn dimmed_pushes_toward_each_theme_surface() {
        assert_eq!(dimmed_in(Theme::Light, Color32::WHITE), Color32::WHITE);
        let d = dimmed_in(Theme::Dark, Color32::WHITE);
        assert!(d.r() < 255, "深色主题下白字淡化后应变暗，实际 {:?}", d);
    }
}
