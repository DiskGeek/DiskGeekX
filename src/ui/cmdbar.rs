//! 命令条（52px）：扫描 / 停止 / 刷新 / 导出 | 分隔 | 单位 | 展开 | 搜索 | Treemap 开关。
//!
//! 视觉基线见 `docs/ARCHITECTURE.md`。整个命令条只画，不做业务；点击回调写入
//! `AppState` / `UiState`，由 `app.rs` 决定后续动作。
//!
//! 2026-11-09 变更：移除「大小/占用/文件数/占比」分段控件（表头列点击已能排序，重复）；
//! 「单位」「展开」由点击循环改为下拉列表、选中才切换。

use egui::{Align, Align2, Color32, Id, Layout, Rect, Rounding, Sense, Stroke, UiBuilder, Vec2};

use crate::app::ViewState;
use crate::scan::ScanMode;
use crate::ui::{icons, theme, ComboId, ExpandLevel, SpaceLensApp};

/// 命令条左右内边距。
const PAD_X: f32 = 10.0;
/// 控件之间的间距（原型 flex gap 6）。
const GAP: f32 = 6.0;
/// 普通命令按钮高度（原型 `.btn{height:30px}`）。
const BTN_H: f32 = 30.0;
/// 下拉框高度。
const COMBO_H: f32 = 30.0;
/// 搜索框宽度。
/// 搜索框宽度。
///
/// 从 190 加宽到 240：多语言后占位文案变长（英文 `Filter name: *.txt / .exe / a;b`
/// 约 31 字符、日文更长），190px 会截断尾部的示例语法。240px 在最小窗口 1024 下仍有余量。
const SEARCH_W: f32 = 240.0;


/// 绘制命令条（由 `ui/mod.rs` 在顶部面板中调用）。
pub fn show(app: &mut SpaceLensApp, ui: &mut egui::Ui) {
    let rect = ui.available_rect_before_wrap();
    let rect = Rect::from_min_size(
        rect.min,
        Vec2::new(rect.width(), theme::CMDBAR_H.min(rect.height())),
    );
    ui.allocate_rect(rect, Sense::hover());
    cmdbar(app, ui, rect);
}

// ---------- 命令条 ----------

fn cmdbar(app: &mut SpaceLensApp, ui: &mut egui::Ui, rect: Rect) {
    ui.painter().rect_filled(rect, Rounding::ZERO, theme::chrome());
    theme::hline(
        ui.painter(),
        rect.left()..=rect.right(),
        rect.bottom() - 0.5,
        theme::border(),
    );

    let cy = rect.center().y;
    let scanning = app.state.view == ViewState::Scanning;
    let has_result = app.state.view == ViewState::Result;

    // 右侧先定位：搜索框 240px + 更新 32px + 主题开关 32px + Treemap 开关 32px。
    let tm_rect = Rect::from_min_size(
        egui::pos2(rect.right() - PAD_X - 32.0, cy - COMBO_H / 2.0),
        Vec2::new(32.0, COMBO_H),
    );
    let theme_rect = Rect::from_min_size(
        egui::pos2(tm_rect.left() - GAP - 32.0, cy - COMBO_H / 2.0),
        Vec2::new(32.0, COMBO_H),
    );
    let update_rect = Rect::from_min_size(
        egui::pos2(theme_rect.left() - GAP - 32.0, cy - COMBO_H / 2.0),
        Vec2::new(32.0, COMBO_H),
    );
    let search_rect = Rect::from_min_size(
        egui::pos2(update_rect.left() - GAP - SEARCH_W, cy - COMBO_H / 2.0),
        Vec2::new(SEARCH_W, COMBO_H),
    );

    let mut x = rect.left() + PAD_X;

    // 主按钮：扫描（带下拉箭头）。主区域起扫，箭头区域提示下拉（原型为占位）。
    let scan_label = if scanning { crate::i18n::t(crate::i18n::Key::ScanningNow) } else { crate::i18n::t(crate::i18n::Key::Scan) };
    let scan_width = command_button_width(
        ui.painter(),
        scan_label,
        &theme::semi(theme::FS_BODY),
        true,
        true,
    );
    let scan_rect = Rect::from_min_size(
        egui::pos2(x, cy - BTN_H / 2.0),
        Vec2::new(scan_width, BTN_H),
    );
    let caret_rect = Rect::from_min_size(
        egui::pos2(scan_rect.right() - 24.0, scan_rect.top()),
        Vec2::new(24.0, BTN_H),
    );
    let main_rect = Rect::from_min_max(scan_rect.min, egui::pos2(caret_rect.left(), scan_rect.bottom()));
    let scan_main = ui.interact(
        main_rect,
        Id::new("spacelens-scan-main"),
        if scanning { Sense::hover() } else { Sense::click() },
    );
    let scan_caret = ui.interact(
        caret_rect,
        Id::new("spacelens-scan-caret"),
        if scanning { Sense::hover() } else { Sense::click() },
    );
    paint_primary_button(
        ui,
        scan_rect,
        scan_label,
        !scanning,
        !scanning && (scan_main.hovered() || scan_caret.hovered()),
        scan_main.is_pointer_button_down_on(),
        true,
    );
    if scan_main.clicked() {
        app.rescan_current();
    }
    if scan_caret.clicked() {
        // 扫描下拉 = 分区切换器（2026-11-10 用户反馈：结果页无法换盘扫描）。
        let open = app.ui.open_combo.map(|(id, _)| id) == Some(ComboId::Scan);
        app.ui.open_combo = if open { None } else { Some((ComboId::Scan, scan_rect)) };
    }
    x = scan_rect.right();

    // 停止
    x += GAP;
    let cancel_requested = app.state.runtime.handle.is_some();
    if command_button(ui, x, cy, crate::i18n::t(crate::i18n::Key::Stop), Icon::Stop, false, cancel_requested, false) {
        app.state.request_cancel();
    }
    x += command_button_width(&ui.painter(), crate::i18n::t(crate::i18n::Key::Stop), &theme::body(theme::FS_BODY), false, false);

    // 刷新
    x += GAP;
    let refresh_enabled = !scanning;
    if command_button(ui, x, cy, crate::i18n::t(crate::i18n::Key::Refresh), Icon::Refresh, false, refresh_enabled, false) {
        if app.state.view == ViewState::Home {
            app.state.refresh_drives();
            app.state
                .note(crate::app::ToastKind::Info, crate::i18n::t(crate::i18n::Key::DrivesRefreshed));
        } else {
            app.rescan_current();
        }
    }
    x += command_button_width(
        &ui.painter(),
        crate::i18n::t(crate::i18n::Key::Refresh),
        &theme::body(theme::FS_BODY),
        false,
        false,
    );

    // 导出：单个按钮，直接弹「另存为」导出 CSV（2026-11-18 用户要求去掉无意义的下拉箭头）。
    x += GAP;
    let export_enabled = has_result && !app.state.export_busy;
    let export_w = command_button_width(
        ui.painter(),
        crate::i18n::t(crate::i18n::Key::Export),
        &theme::body(theme::FS_BODY),
        false,
        false,
    );
    let export_rect = Rect::from_min_size(egui::pos2(x, cy - BTN_H / 2.0), Vec2::new(export_w, BTN_H));
    let export_main = ui.interact(
        export_rect,
        Id::new("spacelens-export-main"),
        if export_enabled { Sense::click() } else { Sense::hover() },
    );
    command_button_paint(
        ui,
        export_rect,
        crate::i18n::t(crate::i18n::Key::Export),
        Icon::Export,
        false,
        export_enabled,
        false,
        export_enabled && export_main.hovered(),
        export_main.is_pointer_button_down_on(),
    );
    if export_main.clicked() {
        app.export(crate::export::ExportFormat::Csv);
    }
    x = export_rect.right();

    // 分隔线（`.sep`：1×22，左右各 5px，叠加 flex gap 6）
    x += GAP + 5.0;
    theme::vline(ui.painter(), x, (cy - 11.0)..=(cy + 11.0), theme::border_strong());
    x += 1.0 + 5.0 + GAP;


    // 单位下拉（原型循环：自动 → GB → MB）
    x += GAP;
    x = combo(app, ui, x, cy, ComboId::Unit);

    // 展开级别下拉（1 级 → 2 级 → 全部 → 全部折叠）
    x += GAP;
    x = combo(app, ui, x, cy, ComboId::Expand);

    // 右侧按钮组锚定窗口右边。窄窗口 + 长文案（德语/俄语）时，搜索框会压到左侧控件上；
    // 宁可暂时不画搜索框，也不要两段文字叠在一起。
    let right_overlaps_left = x + GAP > search_rect.left();
    if !right_overlaps_left {
        search_box(app, ui, search_rect);
    }

    // 主题开关（跟随系统 → 浅色 → 深色 循环）
    theme_toggle(app, ui, theme_rect);

    // 检查更新（有更新时亮角标）
    crate::ui::update::button(app, ui, update_rect);

    // Treemap 开关
    treemap_toggle(app, ui, tm_rect);

    // 下拉列表层（单位 / 展开）：选中才切换。
    combo_popup(app, ui.ctx());
}

/// 下拉列表的弹层：点开显示全部选项，选中才应用，点外部关闭。
///
/// 2026-11-09 用户要求：`单位`、`展开` 原来是"点一下循环切换"，改成
/// "点开列表 → 选中才切换"。
fn combo_popup(app: &mut SpaceLensApp, ctx: &egui::Context) {
    let Some((id, chip)) = app.ui.open_combo else {
        return;
    };
    if id == ComboId::Scan {
        scan_popup(app, ctx, chip);
        return;
    }
    const ITEM_H: f32 = 28.0;
    const PAD: f32 = 5.0;
    let options = id.options();
    let width = chip.width().max(132.0);
    let height = PAD * 2.0 + options.len() as f32 * ITEM_H;
    let rect = Rect::from_min_size(
        egui::pos2(chip.left(), chip.bottom() + 2.0),
        Vec2::new(width, height),
    );

    let mut chosen: Option<usize> = None;
    egui::Area::new(Id::new("spacelens-combo-layer"))
        .order(egui::Order::Foreground)
        .fixed_pos(rect.min)
        .interactable(true)
        .show(ctx, |ui| {
            let p = ui.painter();
            p.rect_filled(
                rect.translate(Vec2::new(0.0, 3.0)),
                Rounding::same(theme::RADIUS_MENU),
                Color32::from_black_alpha(28),
            );
            p.rect_filled(rect, Rounding::same(theme::RADIUS_MENU), theme::surface());
            p.rect_stroke(
                rect,
                Rounding::same(theme::RADIUS_MENU),
                Stroke::new(1.0_f32, theme::border_strong()),
            );

            let current = id.selected(&app.state, &app.ui);
            for (i, text) in options.iter().enumerate() {
                let row = Rect::from_min_size(
                    egui::pos2(rect.left() + PAD, rect.top() + PAD + i as f32 * ITEM_H),
                    Vec2::new(rect.width() - PAD * 2.0, ITEM_H),
                );
                let resp = ui.interact(row, Id::new(("spacelens-combo-item", i)), Sense::click());
                if resp.hovered() {
                    ui.painter().rect_filled(
                        row,
                        Rounding::same(3.0),
                        theme::with_alpha(theme::accent(), 0.10),
                    );
                }
                ui.painter().text(
                    egui::pos2(row.left() + 8.0, row.center().y),
                    Align2::LEFT_CENTER,
                    *text,
                    theme::body(theme::FS_TABLE),
                    if i == current {
                        theme::accent()
                    } else {
                        theme::text()
                    },
                );
                if i == current {
                    // 勾选标记（没有专门的 check 图标，直接画两段线）。
                    let c0 = egui::pos2(row.right() - 16.0, row.center().y);
                    let stroke = Stroke::new(1.6_f32, theme::accent());
                    ui.painter().line_segment(
                        [c0, egui::pos2(c0.x + 3.0, c0.y + 3.0)],
                        stroke,
                    );
                    ui.painter().line_segment(
                        [egui::pos2(c0.x + 3.0, c0.y + 3.0), egui::pos2(c0.x + 8.0, c0.y - 4.0)],
                        stroke,
                    );
                }
                if resp.clicked() {
                    chosen = Some(i);
                }
            }
        });

    if let Some(i) = chosen {
        if i < options.len() {
            match id {
                ComboId::Scan => {}
                ComboId::Unit => app.ui.unit = crate::ui::UNIT_CYCLE[i],
                ComboId::Expand => {
                    app.ui.expand_level = match i {
                        0 => ExpandLevel::L1,
                        1 => ExpandLevel::L2,
                        2 => ExpandLevel::All,
                        _ => ExpandLevel::Collapse,
                    };
                    app.apply_expand_level();
                }
            }
        }
        app.ui.open_combo = None;
        return;
    }

    // 点空白处或再点一下按钮本身则关闭（按钮自己会 toggle，这里只管"外部"）。
    if ctx.input(|i| i.pointer.any_click()) {
        if let Some(pos) = ctx.input(|i| i.pointer.interact_pos()) {
            if !rect.contains(pos) && !chip.contains(pos) {
                app.ui.open_combo = None;
            }
        }
    }
}

/// 用「选择文件夹」得到的路径开始扫描（UI 与单测共用）。
///
/// 返回是否真的发起了扫描：空路径或正在扫描时返回 `false`，不改状态。
pub fn start_scan_for_folder(app: &mut SpaceLensApp, path: &str) -> bool {
    let target = crate::ui::folderpick::normalize_folder_target(path);
    if target.is_empty() || app.state.is_scanning() {
        return false;
    }
    app.state.request_scan(target, ScanMode::Auto);
    true
}

/// 「扫描」下拉的行数据：`(盘符, 副文案, 是否当前目标)`。
///
/// 抽成纯函数便于单测：不依赖 egui，只读 `AppState`。
pub fn scan_menu_rows(state: &crate::app::AppState) -> Vec<(String, String, bool)> {
    let cur = state.root_label.trim_end_matches('\\').to_string();
    state
        .drives
        .iter()
        .filter(|d| !d.disabled)
        .map(|d| {
            let letter = d.root_path().trim_end_matches('\\').to_string();
            let mut sub = String::new();
            if !d.volume.is_empty() {
                sub.push_str(&d.volume);
                sub.push_str(" · ");
            }
            sub.push_str(&format!("{} · {:.1} / {:.0} GB", d.fs, d.used_gb(), d.total_gb()));
            let is_cur = !cur.is_empty() && letter.eq_ignore_ascii_case(&cur);
            (letter, sub, is_cur)
        })
        .collect()
}

/// 扫描下拉：列出可用磁盘，点击即切换目标并开始扫描。
///
/// 2026-11-10 用户反馈「结果页无法切换分区扫描」；此前该下拉是
/// `not_implemented` 占位，现改为分区切换器（原型的「选择文件夹/最近/常用」仍后置）。
fn scan_popup(app: &mut SpaceLensApp, ctx: &egui::Context, chip: Rect) {
    const ITEM_H: f32 = 34.0;
    const PAD: f32 = 6.0;
    let rows = scan_menu_rows(&app.state);
    let width = chip.width().max(300.0);
    let empty = rows.is_empty();
    // 列表（无盘时保留一行提示）+ 分隔区 + 「选择文件夹…」动作行
    let list_h = if empty {
        ITEM_H
    } else {
        rows.len() as f32 * ITEM_H + 9.0
    };
    let height = PAD * 2.0 + list_h + ITEM_H;
    let rect = Rect::from_min_size(
        egui::pos2(chip.left(), chip.bottom() + 2.0),
        Vec2::new(width, height),
    );

    let mut chosen: Option<usize> = None;
    let mut pick_folder = false;
    egui::Area::new(Id::new("spacelens-scan-layer"))
        .order(egui::Order::Foreground)
        .fixed_pos(rect.min)
        .interactable(true)
        .show(ctx, |ui| {
            let p = ui.painter();
            p.rect_filled(
                rect.translate(Vec2::new(0.0, 3.0)),
                Rounding::same(theme::RADIUS_MENU),
                Color32::from_black_alpha(28),
            );
            p.rect_filled(rect, Rounding::same(theme::RADIUS_MENU), theme::surface());
            p.rect_stroke(
                rect,
                Rounding::same(theme::RADIUS_MENU),
                Stroke::new(1.0_f32, theme::border_strong()),
            );
            if empty {
                ui.painter().text(
                    egui::pos2(rect.left() + 10.0, rect.top() + PAD + ITEM_H / 2.0),
                    Align2::LEFT_CENTER,
                    crate::i18n::t(crate::i18n::Key::NoDrives),
                    theme::body(theme::FS_TABLE),
                    theme::text_3(),
                );
            }
            for (i, (letter, sub, is_cur)) in rows.iter().enumerate() {
                let row = Rect::from_min_size(
                    egui::pos2(rect.left() + PAD, rect.top() + PAD + i as f32 * ITEM_H),
                    Vec2::new(rect.width() - PAD * 2.0, ITEM_H),
                );
                let resp = ui.interact(row, Id::new(("spacelens-scan-item", i)), Sense::click());
                if resp.hovered() {
                    ui.painter().rect_filled(
                        row,
                        Rounding::same(3.0),
                        theme::with_alpha(theme::accent(), 0.10),
                    );
                }
                let lx = row.left() + 8.0;
                ui.painter().text(
                    egui::pos2(lx, row.top() + 9.0),
                    Align2::LEFT_TOP,
                    letter.as_str(),
                    theme::semi(theme::FS_TABLE),
                    if *is_cur { theme::accent() } else { theme::text() },
                );
                ui.painter().text(
                    egui::pos2(lx + 36.0, row.top() + 9.0),
                    Align2::LEFT_TOP,
                    sub.as_str(),
                    theme::body(theme::FS_TABLE),
                    theme::text_3(),
                );
                if *is_cur {
                    let c0 = egui::pos2(row.right() - 16.0, row.center().y);
                    let stroke = Stroke::new(1.6_f32, theme::accent());
                    ui.painter()
                        .line_segment([c0, egui::pos2(c0.x + 3.0, c0.y + 3.0)], stroke);
                    ui.painter().line_segment(
                        [egui::pos2(c0.x + 3.0, c0.y + 3.0), egui::pos2(c0.x + 8.0, c0.y - 4.0)],
                        stroke,
                    );
                }
                if resp.clicked() {
                    chosen = Some(i);
                }
            }

            // 分隔线 + 「选择文件夹…」：进入目录枚举模式扫描任意目录。
            let sep_y = rect.top() + PAD + list_h - 5.0;
            ui.painter().line_segment(
                [
                    egui::pos2(rect.left() + 8.0, sep_y),
                    egui::pos2(rect.right() - 8.0, sep_y),
                ],
                Stroke::new(1.0_f32, theme::border()),
            );
            let act_row = Rect::from_min_size(
                egui::pos2(rect.left() + PAD, rect.top() + PAD + list_h),
                Vec2::new(rect.width() - PAD * 2.0, ITEM_H),
            );
            let act = ui.interact(
                act_row,
                Id::new("spacelens-scan-pick-folder"),
                Sense::click(),
            );
            if act.hovered() {
                ui.painter().rect_filled(
                    act_row,
                    Rounding::same(3.0),
                    theme::with_alpha(theme::accent(), 0.10),
                );
            }
            ui.painter().text(
                egui::pos2(act_row.left() + 8.0, act_row.top() + 9.0),
                Align2::LEFT_TOP,
                crate::i18n::t(crate::i18n::Key::ChooseFolder),
                theme::body(theme::FS_TABLE),
                theme::text_2(),
            );
            if act.clicked() {
                pick_folder = true;
            }
        });

    if pick_folder {
        app.ui.open_combo = None;
        let initial = app.state.root_label.clone();
        if let Some(path) =
            crate::ui::folderpick::pick_folder(crate::i18n::t(crate::i18n::Key::ChooseFolderTitle), Some(&initial))
        {
            start_scan_for_folder(app, &path);
        }
        return;
    }

    if let Some(i) = chosen {
        if let Some((letter, _, _)) = scan_menu_rows(&app.state).get(i).cloned() {
            app.state.request_scan(format!("{letter}\\"), ScanMode::Auto);
        }
        app.ui.open_combo = None;
        return;
    }
    // 点空白处或再点按钮本身则关闭（按钮自己会 toggle，这里只管"外部"）。
    if ctx.input(|i| i.pointer.any_click()) {
        if let Some(pos) = ctx.input(|i| i.pointer.interact_pos()) {
            if !rect.contains(pos) && !chip.contains(pos) {
                app.ui.open_combo = None;
            }
        }
    }
}
#[derive(Clone, Copy)]
enum Icon {
    Play,
    Stop,
    Refresh,
    Export,
}

impl Icon {
    fn paint(self, p: &egui::Painter, rect: Rect, color: egui::Color32) {
        match self {
            Icon::Play => icons::play(p, rect, color),
            Icon::Stop => icons::stop(p, rect, color),
            Icon::Refresh => icons::refresh(p, rect, color),
            Icon::Export => icons::export(p, rect, color),
        }
    }
}

/// 命令条按钮宽度（用于把后续控件排在正确位置）。
fn command_button_width(
    painter: &egui::Painter,
    label: &str,
    font: &egui::FontId,
    primary: bool,
    caret: bool,
) -> f32 {
    let pad = if primary { 12.0 } else { PAD_X };
    let caret_w = if caret { 7.0 + 1.0 + 7.0 + 9.0 } else { 0.0 };
    pad + 15.0 + 7.0 + theme::measure(painter, label, &font) + caret_w + pad
}

/// 按钮绘制核心（不含交互）：底、图标、文字、可选 `.caret` 分隔条 + `⌄`。
#[allow(clippy::too_many_arguments)]
fn paint_button(
    ui: &egui::Ui,
    rect: Rect,
    label: &str,
    icon: Icon,
    primary: bool,
    enabled: bool,
    caret: bool,
    hovered: bool,
    down: bool,
) {
    let font = if primary {
        theme::semi(theme::FS_BODY)
    } else {
        theme::body(theme::FS_BODY)
    };
    let pad = if primary { 12.0 } else { PAD_X };
    let icon_w = 15.0;
    let gap = 7.0;
    let cy = rect.center().y;
    let p = ui.painter();

    let bg = if primary {
        if !enabled {
            // 禁用态：中性界面底（**不是**强调色的暗淡版，也不是 `text_disabled()` 当填充色）。
            Some(theme::disabled_bg())
        } else if down {
            Some(theme::accent_press())
        } else if hovered {
            Some(theme::accent_hover())
        } else {
            Some(theme::accent())
        }
    } else if enabled && hovered {
        Some(if down {
            theme::overlay_active()
        } else {
            theme::overlay_hover()
        })
    } else {
        None
    };
    if let Some(color) = bg {
        p.rect_filled(rect, Rounding::same(theme::RADIUS_BUTTON), color);
    }
    // 禁用主按钮：1px `border_strong` 描边，让「不可点」在界面底上仍然成形。
    if primary && !enabled {
        p.rect_stroke(
            rect,
            Rounding::same(theme::RADIUS_BUTTON),
            Stroke::new(1.0_f32, theme::border_strong()),
        );
    }

    let fg = if primary {
        // 三态前景走专属 `accent_fg`（浅色白 / 深色近黑），不再写死纯白。
        if enabled {
            theme::accent_fg()
        } else {
            theme::disabled_fg()
        }
    } else if enabled {
        theme::text()
    } else {
        theme::disabled_fg()
    };

    let icon_rect = Rect::from_center_size(
        egui::pos2(rect.left() + pad + icon_w / 2.0, cy),
        Vec2::splat(icon_w),
    );
    icon.paint(p, icon_rect, fg);

    let text_x = rect.left() + pad + icon_w + gap;
    p.text(egui::pos2(text_x, cy), Align2::LEFT_CENTER, label, font.clone(), fg);

    if caret {
        // 原型 `.caret{border-left:1px solid rgba(255,255,255,.35);padding-left:7px}`
        //
        // 深色主题的主按钮前景是深色（`accent_fg`），分隔条也必须跟前景走，
        // 否则深色下那条「白色分隔」会变成一条刺眼的亮线。
        let text_w = theme::measure(p, label, &font);
        let div_x = text_x + text_w + 7.0;
        theme::vline(
            p,
            div_x,
            (cy - 9.0)..=(cy + 9.0),
            if primary && enabled {
                theme::with_alpha(theme::accent_fg(), 0.35)
            } else {
                theme::border_strong()
            },
        );
        let chev = Rect::from_center_size(egui::pos2(div_x + 1.0 + 7.0 + 4.5, cy), Vec2::splat(9.0));
        icons::chevron_down(p, chev, fg, 1.4);
    }
}

/// 主按钮（扫描）：由 `cmdbar` 拆成主区/箭头两个命中区，这里只负责画。
fn paint_primary_button(
    ui: &egui::Ui,
    rect: Rect,
    label: &str,
    enabled: bool,
    hovered: bool,
    down: bool,
    caret: bool,
) {
    paint_button(ui, rect, label, Icon::Play, true, enabled, caret, hovered, down);
}

/// 普通按钮绘制入口（导出按钮用；交互由调用方分别绑定主区/箭头）。
#[allow(clippy::too_many_arguments)]
fn command_button_paint(
    ui: &egui::Ui,
    rect: Rect,
    label: &str,
    icon: Icon,
    primary: bool,
    enabled: bool,
    caret: bool,
    hovered: bool,
    down: bool,
) {
    paint_button(ui, rect, label, icon, primary, enabled, caret, hovered, down);
}

/// 一体式命令条按钮；返回是否被点击。
fn command_button(
    ui: &mut egui::Ui,
    x: f32,
    cy: f32,
    label: &str,
    icon: Icon,
    primary: bool,
    enabled: bool,
    caret: bool,
) -> bool {
    let font = if primary {
        theme::semi(theme::FS_BODY)
    } else {
        theme::body(theme::FS_BODY)
    };
    let w = command_button_width(ui.painter(), label, &font, primary, caret);
    let rect = Rect::from_min_size(egui::pos2(x, cy - BTN_H / 2.0), Vec2::new(w, BTN_H));
    let resp = ui.interact(
        rect,
        Id::new(("spacelens-cmdbtn", label)),
        if enabled { Sense::click() } else { Sense::hover() },
    );
    paint_button(
        ui,
        rect,
        label,
        icon,
        primary,
        enabled,
        caret,
        resp.hovered(),
        resp.is_pointer_button_down_on(),
    );
    resp.clicked()
}



/// 下拉组合框（`.combo`：高 30、padding 0 8、gap 6 + `⌄`）。
/// 点击打开下拉：单位（自动 → GB → MB → KB）、展开级别（1 级 → 2 级 → 全部 → 全部折叠）。
/// 选中某项才切换，不再「点一下循环切换」。
fn combo(app: &mut SpaceLensApp, ui: &mut egui::Ui, x: f32, cy: f32, kind: ComboId) -> f32 {
    let label = match kind {
        ComboId::Scan => crate::i18n::t(crate::i18n::Key::Scan).to_string(),
        ComboId::Unit => crate::tf!(crate::i18n::Key::Unit, unit = app.ui.unit.label()),
        ComboId::Expand => crate::tf!(crate::i18n::Key::ExpandLabel, level = app.ui.expand_level.label()),
    };
    let font = theme::body(theme::FS_TABLE);
    let text_w = theme::measure(ui.painter(), &label, &font);
    let w = 8.0 + text_w + 6.0 + 8.0 + 8.0;
    let rect = Rect::from_min_size(egui::pos2(x, cy - COMBO_H / 2.0), Vec2::new(w, COMBO_H));
    let resp = ui.interact(rect, Id::new(("spacelens-combo", label.as_str())), Sense::click());
    let p = ui.painter();
    if resp.hovered() {
        p.rect_filled(
            rect,
            Rounding::same(theme::RADIUS_BUTTON),
            theme::overlay_hover(),
        );
    }
    p.text(
        egui::pos2(rect.left() + 8.0, cy),
        Align2::LEFT_CENTER,
        &label,
        font,
        theme::text(),
    );
    let chev = Rect::from_center_size(
        egui::pos2(rect.left() + 8.0 + text_w + 6.0 + 4.0, cy),
        Vec2::splat(8.0),
    );
    icons::chevron_down(p, chev, theme::text_2(), 1.4);

    if resp.clicked() {
        // 用户要求：点一下只**打开列表**，选中才切换（不再循环切换）。
        let already = matches!(app.ui.open_combo, Some((id, _)) if id == kind);
        app.ui.open_combo = if already { None } else { Some((kind, rect)) };
    }
    rect.right()
}

/// 搜索框（`.search`：190px、白底、1px 边框；聚焦时 accent + 2px halo）。
fn search_box(app: &mut SpaceLensApp, ui: &mut egui::Ui, rect: Rect) {
    // 先铺底与边框，再放输入框，最后补图标与聚焦光晕（保证文字不被覆盖）。
    let focused_before = ui.memory(|m| m.has_focus(Id::new("spacelens-filter")));
    {
        let p = ui.painter();
        if focused_before {
            p.rect_stroke(
                rect.expand(2.0),
                Rounding::same(theme::RADIUS_BUTTON),
                Stroke::new(2.0_f32, theme::with_alpha(theme::accent(), 0.14)),
            );
        }
        p.rect_filled(rect, Rounding::same(theme::RADIUS_BUTTON), theme::surface());
        p.rect_stroke(
            rect,
            Rounding::same(theme::RADIUS_BUTTON),
            Stroke::new(
                1.0_f32,
                if focused_before {
                    theme::accent()
                } else {
                    theme::border_strong()
                },
            ),
        );
    }

    let edit_rect = Rect::from_min_max(
        egui::pos2(rect.left() + 28.0, rect.top() + 2.0),
        egui::pos2(rect.right() - 9.0, rect.bottom() - 2.0),
    );
    let resp = ui
        .allocate_new_ui(
            UiBuilder::new()
                .max_rect(edit_rect)
                .layout(Layout::left_to_right(Align::Center)),
            |ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut app.ui.filter)
                        .id(Id::new("spacelens-filter"))
                        .frame(false)
                        .desired_width(edit_rect.width())
                        .font(theme::body(theme::FS_TABLE))
                        .text_color(theme::text())
                        .margin(egui::Margin::ZERO)
                        .hint_text(
                            egui::RichText::new(crate::i18n::t(crate::i18n::Key::FilterHint))
                                .size(theme::FS_TABLE)
                                .color(theme::text_3()),
                        ),
                )
            },
        )
        .inner;
    let _ = resp;

    let icon = Rect::from_center_size(
        egui::pos2(rect.left() + 9.0 + 6.5, rect.center().y),
        Vec2::splat(13.0),
    );
    icons::search(
        ui.painter(),
        icon,
        theme::text_3(),
    );
}

/// 主题开关：点击在「跟随系统 → 浅色 → 深色」之间循环。
///
/// 切换后立即 `theme::set_theme` + 写回设置（持久化），并以 toast 反馈当前值。
/// 图标随状态变化：跟随系统=半圆、浅色=太阳、深色=月亮。
fn theme_toggle(app: &mut SpaceLensApp, ui: &mut egui::Ui, rect: Rect) {
    let resp = ui
        .interact(rect, Id::new("spacelens-theme-toggle"), Sense::click())
        .on_hover_text(format!(
            "{}: {}",
            crate::i18n::t(crate::i18n::Key::Theme),
            app.state.settings.theme.label()
        ));

    if resp.clicked() {
        let next = app.state.settings.theme.next();
        app.state.settings.theme = next;
        theme::set_theme(next.resolve());
        // 立即持久化；失败不阻断交互，只提示。
        if let Err(e) = app.state.settings.save() {
            app.state.note(crate::app::ToastKind::Error, format!("{e}"));
        }
        app.state.note(
            crate::app::ToastKind::Info,
            crate::tf!(crate::i18n::Key::ThemeSwitched, theme = next.label()),
        );
    }

    if resp.hovered() {
        ui.painter().rect_filled(
            rect,
            Rounding::same(theme::RADIUS_BUTTON),
            theme::overlay_hover(),
        );
    }

    let color = theme::text_2();
    let icon_rect = Rect::from_center_size(rect.center(), Vec2::splat(15.0));
    match app.state.settings.theme {
        crate::settings::ThemePref::Auto => icons::theme_auto(ui.painter(), icon_rect, color),
        crate::settings::ThemePref::Light => icons::sun(ui.painter(), icon_rect, color),
        crate::settings::ThemePref::Dark => icons::moon(ui.painter(), icon_rect, color),
    }
}

/// Treemap 显隐开关（`.icon-toggle`：32×30；开启时白底 + 边框 + accent 图标）。
fn treemap_toggle(app: &mut SpaceLensApp, ui: &mut egui::Ui, rect: Rect) {
    let resp = ui.interact(rect, Id::new("spacelens-treemap-toggle"), Sense::click());
    let on = app.ui.show_treemap;
    // 修复：此前本函数只绘制不处理点击，
    // `show_treemap` 全仓无任何赋值语句 → 开关是死的。补上切换即可。
    if resp.clicked() {
        app.ui.show_treemap = !on;
    }
    let p = ui.painter();
    if on {
        p.rect_filled(rect, Rounding::same(theme::RADIUS_BUTTON), theme::surface());
        p.rect_stroke(
            rect,
            Rounding::same(theme::RADIUS_BUTTON),
            Stroke::new(1.0_f32, theme::border_strong()),
        );
    } else if resp.hovered() {
        p.rect_filled(
            rect,
            Rounding::same(theme::RADIUS_BUTTON),
            theme::overlay_hover(),
        );
    }
    let color = if on {
        theme::accent()
    } else {
        theme::text_2()
    };
    icons::grid_tiles(
        p,
        Rect::from_center_size(rect.center(), Vec2::splat(16.0)),
        color,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{AppState, Drive, DrivesProvider, Scanner};
    use crate::scan::{ScanHandle, ScanOptions};
    use std::sync::Arc;

    struct NoScan;
    impl Scanner for NoScan {
        fn start(&self, _opts: ScanOptions) -> ScanHandle {
            let (tx, rx) = crossbeam_channel::unbounded();
            drop(tx);
            ScanHandle::new(rx, Arc::new(std::sync::atomic::AtomicBool::new(false)))
        }
    }

    struct FixedDrives(Vec<Drive>);
    impl DrivesProvider for FixedDrives {
        fn list(&self) -> Vec<Drive> {
            self.0.clone()
        }
    }

    fn drive(letter: &str, used: u64, total: u64, disabled: bool) -> Drive {
        Drive {
            letter: letter.to_string(),
            volume: String::new(),
            fs: "NTFS".to_string(),
            total_bytes: total,
            used_bytes: used,
            disabled,
            ..Default::default()
        }
    }

    fn state_with(drives: Vec<Drive>) -> AppState {
        AppState::with_drives(Arc::new(NoScan), Arc::new(FixedDrives(drives)))
    }

    #[test]
    fn scan_rows_lists_enabled_drives_with_usage() {
        let state = state_with(vec![
            drive("C:", 70 * 1024 * 1024 * 1024, 150 * 1024 * 1024 * 1024, false),
            drive("D:", 0, 0, true), // 无介质：应被过滤
        ]);
        let rows = scan_menu_rows(&state);
        assert_eq!(rows.len(), 1, "禁用的磁盘不应出现在下拉里");
        assert_eq!(rows[0].0, "C:");
        assert!(rows[0].1.contains("NTFS"), "副文案应含文件系统：{}", rows[0].1);
        assert!(rows[0].1.contains("GB"), "副文案应含容量：{}", rows[0].1);
    }

    #[test]
    fn scan_rows_marks_current_target() {
        let mut state = state_with(vec![
            drive("C:", 1, 2, false),
            drive("E:", 1, 2, false),
        ]);
        state.root_label = "E:\\".to_string();
        let rows = scan_menu_rows(&state);
        let cur: Vec<&str> = rows
            .iter()
            .filter(|(_, _, is_cur)| *is_cur)
            .map(|(l, _, _)| l.as_str())
            .collect();
        assert_eq!(cur, vec!["E:"], "应且仅应标记当前扫描目标");
    }

    #[test]
    fn scan_rows_empty_when_no_drives() {
        let state = state_with(Vec::new());
        assert!(scan_menu_rows(&state).is_empty());
    }

    #[test]
    fn start_scan_for_folder_sets_target_and_enters_scanning() {
        let mut app = crate::ui::SpaceLensApp {
            state: state_with(Vec::new()),
            ui: crate::ui::UiState::default(),
        };
        app.state.view = crate::app::ViewState::Home;

        assert!(start_scan_for_folder(&mut app, "D:\\AI-code\\"));

        assert_eq!(app.state.root_label, "D:\\AI-code", "应去掉末尾分隔符");
        assert_eq!(
            app.state.view,
            crate::app::ViewState::Scanning,
            "应进入扫描中状态"
        );
    }

    #[test]
    fn start_scan_for_folder_rejects_empty_path() {
        let mut app = crate::ui::SpaceLensApp {
            state: state_with(Vec::new()),
            ui: crate::ui::UiState::default(),
        };
        app.state.view = crate::app::ViewState::Home;
        assert!(!start_scan_for_folder(&mut app, "   "));
        assert_eq!(app.state.view, crate::app::ViewState::Home, "空路径不应起扫");
    }

    #[test]
    fn start_scan_for_folder_is_noop_while_scanning() {
        let mut app = crate::ui::SpaceLensApp {
            state: state_with(Vec::new()),
            ui: crate::ui::UiState::default(),
        };
        app.state.view = crate::app::ViewState::Scanning;
        let before = app.state.root_label.clone();
        assert!(!start_scan_for_folder(&mut app, "D:\\Work"));
        assert_eq!(app.state.root_label, before, "扫描中不应改写目标");
    }
}
