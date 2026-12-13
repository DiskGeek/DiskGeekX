//! 首页：磁盘卡片 + 最近扫描 + 常用位置。
//!
//! 布局：#home 区块（`.cards` / `.sec` / `.li`）。
//! 卡片网格 `repeat(auto-fill, minmax(232px,1fr))`、gap 12、内边距 `26px 30px 30px`。
//!
//! 数据来源：**真实驱动器**由 [`crate::app::AppState::drives`] 提供（UI 不读 Win32）；
//! `src/ui/mock.rs` 的示例数据只在 `SPACELENS_DEMO` 演示模式下使用（S4-07：
//! 真实磁盘为空时显示空态，不再回退示例卡片）。

use egui::{Align2, Color32, Id, Rect, Rounding, Sense, Stroke, Vec2};

use crate::export::fmt;
use crate::scan::ScanMode;
use crate::ui::{icons, mock, theme, SpaceLensApp};

/// 卡片高度（padding 14+13 + 标题行 23 + 容量条 6 + 上间距 12 + 下间距 9 + 脚注 15）。
const CARD_H: f32 = 92.0;
const CARD_GAP: f32 = 12.0;
const CARD_MIN_W: f32 = 232.0;
/// 列表项高度（padding 8+8 + 行高 ~15）。
const LI_H: f32 = 31.0;
const GIB: f64 = 1024.0 * 1024.0 * 1024.0;

/// 首页副标题（S4-06）。
///
/// 命令条上已有「扫描」下拉里的「选择文件夹…」，所以这里**不能**写「无需再选择目录」；
/// 两句话必须描述同一个事实：卡片 = 整卷扫描，选目录走下拉。
///
/// 注意：这里刻意用纯中文描述下拉位置。命令条的下拉箭头是 `icons::caret` 画出来的图标，
/// 字体里没有 `▾`/`⌄` 字形，写进文案会渲染成方块（截图已复现）。
/// 首页副标题（i18n）。
pub(crate) fn home_subtitle() -> &'static str {
    crate::i18n::t(crate::i18n::Key::HomeHint)
}

/// 演示模式横幅（S4-15）：不暴露内部环境变量名，用户只需要知道这不是真实数据。
pub(crate) fn demo_banner() -> &'static str {
    crate::i18n::t(crate::i18n::Key::DemoData)
}

/// 没有任何磁盘时的唯一空态（S4-07）。
///
/// 这条文案与示例卡片**互斥**：为空时只画这句话，绝不再补一屏示例磁盘。
pub(crate) fn no_drives_tip() -> &'static str {
    crate::i18n::t(crate::i18n::Key::NoLocalDisks)
}

/// 首页卡片的数据来源（S4-07：三种情况互斥，避免「未检测到磁盘」与示例卡片同屏）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CardsSource {
    /// 有真实驱动器：只画卡片。
    Real,
    /// 演示模式：示例卡片 + 演示横幅。
    Demo,
    /// 没有任何磁盘：只画 [`no_drives_tip()`]。
    Empty,
}

/// 纯决策函数（S4-07）：演示模式优先；否则真实磁盘为空 → 空态；有磁盘 → 真实卡片。
pub(crate) fn cards_source(is_demo: bool, real_drives: usize) -> CardsSource {
    if is_demo {
        CardsSource::Demo
    } else if real_drives == 0 {
        CardsSource::Empty
    } else {
        CardsSource::Real
    }
}

/// 一张卡片要显示的数据（真实驱动器与示例数据统一到此形状）。
struct CardData {
    letter: String,
    /// 卷标（空卷标已回退为驱动器类型标签）。
    volume: String,
    fs: String,
    total_bytes: u64,
    used_bytes: u64,
    disabled: bool,
    reason: String,
    /// 点击卡片后的扫描目标（`C:\`）。
    target: String,
}

impl CardData {
    fn pct(&self) -> f64 {
        if self.total_bytes == 0 {
            0.0
        } else {
            self.used_bytes as f64 / self.total_bytes as f64 * 100.0
        }
    }

    fn used_gb(&self) -> f64 {
        self.used_bytes as f64 / GIB
    }

    fn total_gb(&self) -> f64 {
        self.total_bytes as f64 / GIB
    }

    fn free_gb(&self) -> f64 {
        self.total_bytes.saturating_sub(self.used_bytes) as f64 / GIB
    }
}

/// 绘制首页。
pub fn show(app: &mut SpaceLensApp, ui: &mut egui::Ui) {
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            egui::Frame::none()
                .inner_margin(egui::Margin {
                    left: 30.0,
                    right: 30.0,
                    top: 26.0,
                    bottom: 30.0,
                })
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing = Vec2::ZERO;
                    ui.vertical(|ui| {
                        ui.label(
                            egui::RichText::new(crate::i18n::t(crate::i18n::Key::ChooseDisk))
                                .font(theme::semi(theme::FS_HOME_TITLE))
                                .color(theme::text()),
                        );
                        ui.add_space(5.0);
                        ui.label(
                            egui::RichText::new(home_subtitle())
                                .font(theme::body(12.5))
                                .color(theme::text_2()),
                        );
                        ui.add_space(18.0);
                        cards(app, ui);
                        ui.add_space(30.0);
                        sections(app, ui);
                    });
                });
        });
}

/// 取卡片数据：真实驱动器优先；演示模式用示例数据；**没有磁盘时返回空表**（S4-07）。
fn card_data(app: &SpaceLensApp) -> (Vec<CardData>, CardsSource) {
    let real = app.state.drives();
    match cards_source(app.ui.demo, real.len()) {
        CardsSource::Real => {
            let data = real
                .iter()
                .map(|d| CardData {
                    letter: d.letter.clone(),
                    volume: d.display_volume().to_string(),
                    fs: d.display_fs().to_string(),
                    total_bytes: d.total_bytes,
                    used_bytes: d.used_bytes,
                    disabled: d.disabled,
                    reason: if d.reason.is_empty() {
                        crate::i18n::t(crate::i18n::Key::DeviceNotReady).to_string()
                    } else {
                        d.reason.clone()
                    },
                    target: d.root_path(),
                })
                .collect();
            (data, CardsSource::Real)
        }
        CardsSource::Empty => (Vec::new(), CardsSource::Empty),
        // 演示模式：原型示例数据，横幅已明确标注「演示数据」。
        CardsSource::Demo => {
            let data = mock::DRIVES
                .iter()
                .map(|d| CardData {
                    letter: d.letter.to_string(),
                    volume: d.volume.to_string(),
                    fs: d.fs.to_string(),
                    total_bytes: (d.total_gb * GIB).round() as u64,
                    used_bytes: (d.used_gb * GIB).round() as u64,
                    disabled: d.disabled,
                    reason: d.reason.to_string(),
                    target: format!("{}\\", d.letter),
                })
                .collect();
            (data, CardsSource::Demo)
        }
    }
}

/// 磁盘卡片网格。
fn cards(app: &mut SpaceLensApp, ui: &mut egui::Ui) {
    let (drives, source) = card_data(app);
    match source {
        // S4-07：没有磁盘时**只**画空态，不再同时展示示例卡片。
        CardsSource::Empty => {
            ui.label(
                egui::RichText::new(no_drives_tip())
                    .font(theme::body(13.0))
                    .color(theme::text_2()),
            );
            return;
        }
        // S4-15：演示横幅不提环境变量名。
        CardsSource::Demo => {
            ui.label(
                egui::RichText::new(demo_banner())
                    .font(theme::body(11.5))
                    .color(theme::text_3()),
            );
            ui.add_space(8.0);
        }
        CardsSource::Real => {}
    }
    if drives.is_empty() {
        // 真实磁盘列表为空却走到这里（理论上不会）：保持安全的空态，绝不画半屏卡片。
        ui.label(
            egui::RichText::new(no_drives_tip())
                .font(theme::body(13.0))
                .color(theme::text_2()),
        );
        return;
    }

    let avail = ui.available_width();
    let cols = (((avail + CARD_GAP) / (CARD_MIN_W + CARD_GAP)).floor() as usize).max(1);
    let card_w = (avail - CARD_GAP * (cols.saturating_sub(1)) as f32) / cols as f32;
    let rows = drives.len().div_ceil(cols);
    let grid_h = rows as f32 * CARD_H + rows.saturating_sub(1) as f32 * CARD_GAP;
    let (grid, _) = ui.allocate_exact_size(Vec2::new(avail, grid_h), Sense::hover());

    let mut scan_target: Option<String> = None;
    for (i, drive) in drives.iter().enumerate() {
        let (r, c) = (i / cols, i % cols);
        let rect = Rect::from_min_size(
            egui::pos2(
                grid.left() + c as f32 * (card_w + CARD_GAP),
                grid.top() + r as f32 * (CARD_H + CARD_GAP),
            ),
            Vec2::new(card_w, CARD_H),
        );
        let sense = if drive.disabled {
            Sense::hover()
        } else {
            Sense::click()
        };
        let resp = ui.interact(rect, Id::new(("spacelens-home-drive", i)), sense);
        draw_card(ui, rect, drive, resp.hovered());
        if resp.clicked() {
            scan_target = Some(drive.target.clone());
        }
    }
    if let Some(target) = scan_target {
        app.state.request_scan(target, ScanMode::Auto);
    }
}

fn draw_card(ui: &mut egui::Ui, rect: Rect, drive: &CardData, hovered: bool) {
    let p = ui.painter();
    let dim = drive.disabled;
    let dim_color = |c: Color32| -> Color32 { theme::lighten(c, 0.45) };

    if hovered && !dim {
        // `.card:hover{box-shadow:0 4px 14px rgba(0,0,0,.10)}` 的近似：底部投影色带。
        p.rect_filled(
            rect.translate(Vec2::new(0.0, 2.0)),
            Rounding::same(theme::RADIUS_CARD),
            theme::card_shadow(),
        );
    }
    p.rect_filled(rect, Rounding::same(theme::RADIUS_CARD), theme::surface());
    let border = if hovered && !dim {
        theme::border_strong()
    } else {
        theme::border()
    };
    p.rect_stroke(
        rect,
        Rounding::same(theme::RADIUS_CARD),
        Stroke::new(1.0_f32, border),
    );

    let pad_x = 15.0;
    let inner = Rect::from_min_max(
        egui::pos2(rect.left() + pad_x, rect.top() + 14.0),
        egui::pos2(rect.right() - pad_x, rect.bottom() - 13.0),
    );

    // ---- 卡片头：盘符 + 卷标/文件系统 + 「空间不足」旗标 ----
    let head_cy = inner.top() + 11.5;
    let drive_color = if dim {
        dim_color(theme::text())
    } else {
        theme::text()
    };
    let drive_w = theme::measure(p, &drive.letter, &theme::semi(17.0));
    p.text(
        egui::pos2(inner.left(), head_cy),
        Align2::LEFT_CENTER,
        &drive.letter,
        theme::semi(17.0),
        drive_color,
    );

    let (vol_text, vol_color) = if dim {
        (drive.reason.clone(), dim_color(theme::text_3()))
    } else {
        (format!("{} · {}", drive.volume, drive.fs), theme::text_3())
    };
    let vol_rect = Rect::from_min_max(
        egui::pos2(inner.left() + drive_w + 8.0, inner.top()),
        egui::pos2(inner.right(), inner.top() + 23.0),
    );
    theme::text_elided(p, vol_rect, &vol_text, theme::body(11.5), vol_color);

    let pct = drive.pct();
    if !dim && pct > 90.0 {
        // `.flag{font-size:10.5px;padding:2px 6px;border-radius:9px;background:#FDECEC;color:red;font-weight:600}`
        let font = theme::semi(10.5);
        let tw = theme::measure(p, crate::i18n::t(crate::i18n::Key::SpaceLow), &font);
        let flag = Rect::from_min_size(
            egui::pos2(rect.right() - pad_x - (tw + 12.0), head_cy - 9.0),
            Vec2::new(tw + 12.0, 18.0),
        );
        p.rect_filled(flag, Rounding::same(9.0), theme::danger_bg());
        p.text(flag.center(), Align2::CENTER_CENTER, crate::i18n::t(crate::i18n::Key::SpaceLow), font, theme::red());
    }

    // ---- 容量条 ----
    let bar = Rect::from_min_size(
        egui::pos2(inner.left(), inner.top() + 23.0 + 12.0),
        Vec2::new(inner.width(), 6.0),
    );
    p.rect_filled(bar, Rounding::same(3.0), theme::track());
    if !dim && pct > 0.0 {
        let color = if pct > 85.0 {
            theme::red()
        } else if pct > 70.0 {
            theme::amber()
        } else {
            theme::green()
        };
        let used = Rect::from_min_size(
            bar.min,
            Vec2::new(bar.width() * (pct as f32 / 100.0).clamp(0.0, 1.0), 6.0),
        );
        p.rect_filled(used, Rounding::same(3.0), color);
    }

    // ---- 脚注 ----
    let foot = Rect::from_min_size(
        egui::pos2(inner.left(), inner.bottom() - 15.0),
        Vec2::new(inner.width(), 15.0),
    );
    let normal = if dim {
        dim_color(theme::text_2())
    } else {
        theme::text_2()
    };
    let bold = if dim {
        dim_color(theme::text())
    } else {
        theme::text()
    };

    if dim {
        theme::text_left(p, foot, crate::i18n::t(crate::i18n::Key::Unreadable), theme::body(11.5), normal);
        p.text(
            egui::pos2(foot.right(), foot.center().y),
            Align2::RIGHT_CENTER,
            "—",
            theme::body(11.5),
            normal,
        );
        return;
    }

    let used_text = format!("{:.1} GB", drive.used_gb());
    let total_text = format!("{} GB", drive.total_gb().round() as u64);
    theme::text_runs(
        p,
        foot.left(),
        foot.center().y,
        &[
            (crate::i18n::t(crate::i18n::Key::UsedPrefix), theme::body(11.5), normal),
            (&used_text, theme::semi(11.5), bold),
            (" / ", theme::body(11.5), normal),
            (&total_text, theme::body(11.5), normal),
        ],
    );

    let free_text = format!("{:.1} GB", drive.free_gb());
    let w_label = theme::measure(p, crate::i18n::t(crate::i18n::Key::FreePrefix), &theme::body(11.5));
    let w_value = theme::measure(p, &free_text, &theme::semi(11.5));
    theme::text_runs(
        p,
        foot.right() - w_label - w_value,
        foot.center().y,
        &[
            (crate::i18n::t(crate::i18n::Key::FreePrefix), theme::body(11.5), normal),
            (&free_text, theme::semi(11.5), bold),
        ],
    );
}

/// 「最近扫描」+「常用位置」两栏（`.sec`：margin-top 30、grid 1fr 1fr、gap 34）。
///
/// - 最近扫描：真实数据来自 [`crate::app::AppState::recent_scans`]（本次会话内存记录，不写盘）；
///   为空时显示「尚无扫描记录」，**不回退 mock**。
/// - 常用位置：系统已知文件夹的纯路径拼接（不读盘），无真实大小时不编数字，显示「点击扫描」。
fn sections(app: &mut SpaceLensApp, ui: &mut egui::Ui) {
    let recent: Vec<ListItem> = if app.ui.demo {
        mock::RECENT
            .iter()
            .map(|(path, size, time)| ListItem {
                label: (*path).to_string(),
                meta: format!("{size} · {time}"),
                target: "C:\\".to_string(),
                cancelled: false,
            })
            .collect()
    } else {
        app.state
            .recent_scans()
            .iter()
            .map(|r| ListItem {
                label: r.root.clone(),
                meta: format!(
                    "{} · {} · {}",
                    fmt::format_bytes(r.bytes, app.ui.unit),
                    fmt::format_count(r.files),
                    r.relative_label()
                ),
                target: r.root.clone(),
                cancelled: r.cancelled,
            })
            .collect()
    };

    let quick: Vec<ListItem> = if app.ui.demo {
        mock::QUICK
            .iter()
            .map(|(name, size)| ListItem {
                label: (*name).to_string(),
                meta: (*size).to_string(),
                target: "C:\\".to_string(),
                cancelled: false,
            })
            .collect()
    } else {
        known_folders(app)
    };

    let gap = 34.0;
    let avail = ui.available_width();
    let col_w = ((avail - gap) / 2.0).max(160.0);
    // 空态也保留一行高度，避免标题与列表错位。
    let recent_rows = recent.len().max(1);
    let quick_rows = quick.len().max(1);
    let recent_h = 26.0 + recent_rows as f32 * LI_H + 2.0;
    let quick_h = 26.0 + quick_rows as f32 * LI_H + 2.0;
    let block_h = recent_h.max(quick_h);
    let (block, _) = ui.allocate_exact_size(Vec2::new(avail, block_h), Sense::hover());

    let left = Rect::from_min_size(block.min, Vec2::new(col_w, block_h));
    let right = Rect::from_min_size(
        egui::pos2(block.left() + col_w + gap, block.top()),
        Vec2::new(col_w, block_h),
    );

    section_title(ui, left, crate::i18n::t(crate::i18n::Key::RecentScans));
    section_title(ui, right, crate::i18n::t(crate::i18n::Key::CommonPlaces));

    let recent_list = Rect::from_min_size(
        egui::pos2(left.left(), left.top() + 26.0),
        Vec2::new(left.width(), recent_h - 26.0),
    );
    let recent_click = list_box(
        ui,
        recent_list,
        recent_rows,
        recent.is_empty(),
        crate::i18n::t(crate::i18n::Key::NoHistory),
        |ui, i, row, hovered| {
            let Some(item) = recent.get(i) else {
                return false;
            };
            draw_li(ui, row, &item.label, &item.meta, hovered, item.cancelled);
            true
        },
    );

    let quick_list = Rect::from_min_size(
        egui::pos2(right.left(), right.top() + 26.0),
        Vec2::new(right.width(), quick_h - 26.0),
    );
    let quick_click = list_box(
        ui,
        quick_list,
        quick_rows,
        quick.is_empty(),
        crate::i18n::t(crate::i18n::Key::NoPlaces),
        |ui, i, row, hovered| {
            let Some(item) = quick.get(i) else {
                return false;
            };
            draw_li(ui, row, &item.label, &item.meta, hovered, item.cancelled);
            true
        },
    );

    // 点击即扫描该路径（最近扫描 / 常用位置都不伪造大小）。
    let mut target: Option<String> = None;
    if let Some(i) = recent_click {
        target = recent.get(i).map(|item| item.target.clone());
    }
    if let Some(i) = quick_click {
        target = quick.get(i).map(|item| item.target.clone());
    }
    if let Some(path) = target {
        app.state.request_scan(path, ScanMode::Auto);
    }
}

/// 首页列表项（最近扫描 / 常用位置共用）。
struct ListItem {
    label: String,
    meta: String,
    /// 点击后的扫描目标。
    target: String,
    /// 该次扫描是否被用户取消（原型无此态；用于「已停止」提示）。
    cancelled: bool,
}

/// 常用位置：系统已知文件夹的**纯路径拼接**（不读盘、不校验存在性）。
fn known_folders(app: &SpaceLensApp) -> Vec<ListItem> {
    let profile = std::env::var("USERPROFILE").unwrap_or_default();
    let temp = std::env::var("TEMP").unwrap_or_default();
    let join = |base: &str, sub: &str| -> String {
        if base.is_empty() {
            String::new()
        } else {
            format!("{}\\{}", base.trim_end_matches('\\'), sub)
        }
    };
    // 回收站按第一个固定盘拼（`C:\$Recycle.Bin`），没有固定盘时省略。
    let recycle = app
        .state
        .drives()
        .iter()
        .find(|d| !d.disabled && d.kind.is_fixed())
        .map(|d| format!("{}\\$Recycle.Bin", d.letter))
        .unwrap_or_default();

    let mut out = Vec::with_capacity(5);
    let mut push = |label: &str, path: String| {
        if !path.is_empty() {
            out.push(ListItem {
                label: label.to_string(),
                meta: crate::i18n::t(crate::i18n::Key::ClickToScan).to_string(),
                target: path,
                cancelled: false,
            });
        }
    };
    push(crate::i18n::t(crate::i18n::Key::Downloads), join(&profile, "Downloads"));
    push(crate::i18n::t(crate::i18n::Key::Desktop), join(&profile, "Desktop"));
    push(crate::i18n::t(crate::i18n::Key::Documents), join(&profile, "Documents"));
    if !temp.is_empty() {
        push(crate::i18n::t(crate::i18n::Key::TempFiles), temp.clone());
    }
    if !recycle.is_empty() {
        push(crate::i18n::t(crate::i18n::Key::RecycleBin), recycle);
    }
    out
}

fn section_title(ui: &mut egui::Ui, block: Rect, text: &str) {
    ui.painter().text(
        egui::pos2(block.left(), block.top() + 8.5),
        Align2::LEFT_CENTER,
        text,
        theme::semi(13.0),
        theme::num_text(),
    );
}

/// 带 1px 边框、8px 圆角的列表容器；返回被点击的行号。
///
/// `empty_tip` 非空且 `rows` 为占位行（列表为空）时，在容器中央画空态文案且不响应点击。
fn list_box(
    ui: &mut egui::Ui,
    rect: Rect,
    rows: usize,
    is_empty: bool,
    empty_tip: &str,
    mut draw: impl FnMut(&mut egui::Ui, usize, Rect, bool) -> bool,
) -> Option<usize> {
    {
        let p = ui.painter();
        p.rect_filled(rect, Rounding::same(theme::RADIUS_CARD), theme::surface());
        p.rect_stroke(
            rect,
            Rounding::same(theme::RADIUS_CARD),
            Stroke::new(1.0_f32, theme::border()),
        );
    }
    if is_empty {
        ui.painter().text(
            rect.center(),
            Align2::CENTER_CENTER,
            empty_tip,
            theme::body(12.5),
            theme::text_3(),
        );
        return None;
    }
    let mut clicked = None;
    for i in 0..rows {
        let r = Rect::from_min_size(
            egui::pos2(rect.left() + 1.0, rect.top() + 1.0 + i as f32 * LI_H),
            Vec2::new(rect.width() - 2.0, LI_H),
        );
        let resp = ui.interact(
            r,
            Id::new(("spacelens-li", rect.left() as i32, rect.top() as i32, i)),
            Sense::click(),
        );
        if resp.hovered() {
            ui.painter().rect_filled(r, Rounding::ZERO, theme::hover());
        }
        if i + 1 < rows {
            // `.li{border-bottom:1px solid #F0F0F0}`
            theme::hline(
                ui.painter(),
                r.left()..=r.right(),
                r.bottom() - 0.5,
                theme::menu_sep(),
            );
        }
        let has_item = draw(ui, i, r, resp.hovered());
        if resp.clicked() && has_item {
            clicked = Some(i);
        }
    }
    clicked
}

/// 单个列表项（文件夹图标 + 主文本 + 右侧 meta）。
///
/// `cancelled` 为真时在名称前加一个琥珀色圆点（「已停止」的视觉提示，原型无此态）。
fn draw_li(
    ui: &mut egui::Ui,
    rect: Rect,
    label: &str,
    meta: &str,
    hovered: bool,
    cancelled: bool,
) {
    let p = ui.painter();
    if hovered {
        p.rect_filled(rect, Rounding::ZERO, theme::hover());
    }
    let icon = Rect::from_min_size(
        egui::pos2(rect.left() + 12.0, rect.center().y - 6.5),
        Vec2::splat(13.0),
    );
    icons::folder(p, icon, theme::text_3());

    let mut text_left = icon.right() + 9.0;
    if cancelled {
        // 警示**前景**用 `amber_text`（浅色 #8A5A00 / 深色 #FFC14D）：
        // `amber` 是填充色（容量条），当小圆点放在白卡片上只有 2.0:1，几乎看不见。
        p.circle_filled(
            egui::pos2(text_left + 3.0, rect.center().y),
            3.0,
            theme::amber_text(),
        );
        text_left += 12.0;
    }

    let meta_w = theme::measure(p, meta, &theme::body(11.5));
    let text_rect = Rect::from_min_max(
        egui::pos2(text_left, rect.top()),
        egui::pos2(rect.right() - 12.0 - meta_w - 9.0, rect.bottom()),
    );
    theme::text_elided(p, text_rect, label, theme::body(12.5), theme::text());
    p.text(
        egui::pos2(rect.right() - 12.0, rect.center().y),
        Align2::RIGHT_CENTER,
        meta,
        theme::body(11.5),
        theme::text_3(),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    /// S4-06：副标题必须与命令条「选择文件夹…」共存，不能声称「无需再选择目录」。
    #[test]
    fn subtitle_mentions_folder_picker() {
        assert!(
            home_subtitle().contains("选择文件夹"),
            "副标题应指向「扫描」下拉里的「选择文件夹…」：{}'", home_subtitle()
        );
        assert!(
            !home_subtitle().contains("无需"),
            "不能再说「无需再选择目录」（与现有下拉入口矛盾）：{}'", home_subtitle()
        );
        assert!(
            !home_subtitle().contains('▾') && !home_subtitle().contains('⌄'),
            "字体没有下拉箭头字形，文案里不能写（会渲染成方块）：{}'", home_subtitle()
        );
        assert!(
            home_subtitle().contains("磁盘卡片"),
            "仍要说清卡片能做什么：{}'", home_subtitle()
        );
    }

    /// S4-07：三种来源互斥——没有磁盘时是 `Empty`，**不再**回退成示例卡片。
    #[test]
    fn cards_source_is_exclusive() {
        assert_eq!(cards_source(false, 3), CardsSource::Real);
        assert_eq!(cards_source(false, 0), CardsSource::Empty);
        assert_eq!(cards_source(true, 0), CardsSource::Demo);
        assert_eq!(cards_source(true, 3), CardsSource::Demo, "演示模式优先");
        // 空态与示例卡片不可能同时出现：Empty 只可能来自非演示模式。
        assert_ne!(cards_source(false, 0), CardsSource::Demo);
    }

    /// S4-15：演示横幅不暴露内部环境变量名。
    #[test]
    fn demo_banner_hides_env_var() {
        assert!(demo_banner().contains("演示数据"), "应明确是演示数据：{}'", demo_banner());
        assert!(
            !demo_banner().contains("SPACELENS_DEMO"),
            "横幅不得出现环境变量名：{}'", demo_banner()
        );
        assert!(!demo_banner().contains('_'), "不要暴露内部标识：{}'", demo_banner());
    }

    /// S4-07：空态文案独立且可读（不再与「以下为示例数据」同屏）。
    #[test]
    fn no_drives_tip_is_standalone() {
        assert!(no_drives_tip().contains("未检测到"), "空态要说明原因：{}'", no_drives_tip());
        assert!(
            !no_drives_tip().contains("示例"),
            "空态不得再引出示例数据：{}'", no_drives_tip()
        );
    }
}
