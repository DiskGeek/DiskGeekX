//! 设置窗口（命令条齿轮入口）。
//!
//! 列表顺序：语言 → 主题 → 排除管理 → 用户反馈 → 检查更新 → 关于。
//! 语言与主题切换立即生效并写回 `settings.json`；检查更新复用现有更新对话框；
//! 关于页展示产品名、版本、版权与联系邮箱。

use egui::{Align, Align2, Layout, Rect, RichText, Rounding, Sense, Vec2};

use crate::app::{AppState, ToastKind};
use crate::i18n::{self, Key};
use crate::settings::{LanguagePref, ThemePref};
use crate::ui::{centered_window_pos, icons, theme, update::Phase, SpaceLensApp, UiState};

/// 设置窗口左侧列表的分区。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Section {
    #[default]
    Language,
    Theme,
    Exclusions,
    Feedback,
    Update,
    About,
}

impl Section {
    /// 列表顺序（固定）。
    pub const ALL: [Section; 6] = [
        Section::Language,
        Section::Theme,
        Section::Exclusions,
        Section::Feedback,
        Section::Update,
        Section::About,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Section::Language => i18n::t(Key::Language),
            Section::Theme => i18n::t(Key::Theme),
            Section::Exclusions => i18n::t(Key::Exclusions),
            Section::Feedback => i18n::t(Key::Feedback),
            Section::Update => i18n::t(Key::CheckForUpdates),
            Section::About => i18n::t(Key::About),
        }
    }
}

/// 命令条上的齿轮按钮（32×32）。有可用更新时右上角亮强调色圆点。
pub fn button(app: &mut SpaceLensApp, ui: &mut egui::Ui, rect: Rect) {
    let resp = ui.interact(
        rect,
        egui::Id::new("spacelens-settings-btn"),
        Sense::click(),
    );
    if resp.hovered() {
        ui.painter().rect_filled(
            rect,
            Rounding::same(theme::RADIUS_BUTTON),
            theme::overlay_hover(),
        );
    }

    let icon_rect = Rect::from_center_size(rect.center(), Vec2::splat(17.0));
    let color = if app.ui.settings_open {
        theme::accent()
    } else if resp.hovered() {
        theme::text()
    } else {
        theme::text_2()
    };
    icons::gear(ui.painter(), icon_rect, color);

    if app.ui.update.has_update() {
        ui.painter().circle_filled(
            rect.right_top() + egui::vec2(-8.0, 8.0),
            2.5,
            theme::accent(),
        );
    }

    if resp.clicked() {
        app.ui.settings_open = !app.ui.settings_open;
    }
    resp.on_hover_text(i18n::t(Key::Settings));
}

/// 设置窗口。每帧在面板之后、更新对话框之前调用。
pub fn dialog(app: &mut SpaceLensApp, ctx: &egui::Context) {
    if !app.ui.settings_open {
        return;
    }

    // 拆借用：`state` 与界面状态分属不同字段。
    let SpaceLensApp { state, ui } = app;
    let mut open = true;
    let mut section = ui.settings_section;
    let mut close_after = false;

    egui::Window::new(i18n::t(Key::Settings))
        .id(egui::Id::new("spacelens-settings-dialog"))
        .collapsible(false)
        .resizable(false)
        .movable(true)
        // 不要用 anchor 定位：它会把窗口钉死在屏幕中央，标题栏无法拖动。
        .default_pos(centered_window_pos(ctx, egui::vec2(700.0, 500.0)))
        .fixed_size(egui::vec2(700.0, 470.0))
        .open(&mut open)
        .show(ctx, |ui_egui| {
            // `Window` 在不可缩放时会按内容自动收窄；用 min_* 把两栏撑到设计宽度。
            ui_egui.set_min_width(680.0);
            ui_egui.set_min_height(420.0);
            ui_egui.horizontal_top(|ui_egui| {
                // 左侧列表：固定 150px。
                ui_egui.allocate_ui_with_layout(
                    Vec2::new(160.0, 420.0),
                    Layout::top_down(Align::LEFT),
                    |ui_nav| {
                        ui_nav.set_min_width(160.0);
                        ui_nav.set_min_height(420.0);
                        ui_nav.spacing_mut().item_spacing.y = 2.0;
                        for s in Section::ALL {
                            if nav_row(ui_nav, s.label(), s == section).clicked() {
                                section = s;
                            }
                        }
                    },
                );

                ui_egui.separator();

                // 右侧内容：固定宽度，避免切换分区时窗口跳动。
                ui_egui.allocate_ui_with_layout(
                    Vec2::new(500.0, 420.0),
                    Layout::top_down(Align::LEFT),
                    |ui_body| {
                        ui_body.set_min_width(490.0);
                        ui_body.set_min_height(420.0);
                        ui_body.add_space(4.0);
                        ui_body.heading(section.label());
                        ui_body.add_space(10.0);
                        match section {
                            Section::Language => language_page(ui_body, state),
                            Section::Theme => theme_page(ui_body, state),
                            Section::Exclusions => exclusions_page(
                                ui_body,
                                state,
                                ui,
                                &mut close_after,
                            ),
                            Section::Feedback => {
                                ui.feedback.show(ui_body, state, &mut ui.native_modal_active)
                            }
                            Section::Update => {
                                update_page(ui_body, state, ui, ctx, &mut close_after)
                            }
                            Section::About => about_page(ui_body),
                        }
                    },
                );
            });
        });

    ui.settings_section = section;
    // 窗口右上角 X（open=false）与「检查更新」主动关闭（close_after）都要生效。
    ui.settings_open = open && !close_after;
}

/// 左侧列表行：选中用选区底色 + 强调色文字，悬停用叠加色。
fn nav_row(ui: &mut egui::Ui, label: &str, selected: bool) -> egui::Response {
    let width = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 32.0), Sense::click());
    let rounding = Rounding::same(6.0);
    if selected {
        ui.painter().rect_filled(rect, rounding, theme::sel());
    } else if resp.hovered() {
        ui.painter().rect_filled(rect, rounding, theme::overlay_hover());
    }
    // 列表宽度固定；德语/希腊语等长标签逐档缩小，避免压到右侧内容。
    let avail = (width - 20.0).max(0.0);
    let mut size = theme::FS_BODY;
    let mut font = theme::body(size);
    while theme::measure(ui.painter(), label, &font) > avail && size > 10.0 {
        size -= 0.5;
        font = theme::body(size);
    }
    ui.painter().text(
        egui::pos2(rect.left() + 10.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        font,
        if selected {
            theme::accent()
        } else {
            theme::text()
        },
    );
    resp
}

/// 语言：跟随系统 + 当前支持的 15 种语言，选中后立即生效并持久化。
fn language_page(ui: &mut egui::Ui, state: &mut crate::app::AppState) {
    let mut pref = state.settings.language;

    egui::ComboBox::from_id_salt("spacelens-settings-language")
        .selected_text(pref.label())
        .width(280.0)
        .show_ui(ui, |ui| {
            for option in LanguagePref::all_for_ui() {
                if ui.selectable_label(pref == option, option.label()).clicked() {
                    pref = option;
                }
            }
        });

    if pref != state.settings.language {
        state.settings.language = pref;
        match pref.lang() {
            Some(lang) => i18n::set_lang(lang),
            // 跟随系统：重新走「环境变量 → 系统语言 → 英文」。
            None => {
                i18n::init_pref(None);
            }
        }
        let _ = state.settings.save();
    }

    ui.add_space(10.0);
    ui.label(
        RichText::new(i18n::lang().native_name())
            .color(theme::text_2())
            .size(theme::FS_SMALL),
    );
}

/// 主题：用户要求顺序为「跟随系统 → 深色 → 浅色」。
fn theme_page(ui: &mut egui::Ui, state: &mut crate::app::AppState) {
    let mut pref = state.settings.theme;
    for option in ThemePref::display_order() {
        ui.radio_value(&mut pref, option, option.label());
    }

    if pref != state.settings.theme {
        state.settings.theme = pref;
        theme::set_theme(pref.resolve());
        let _ = state.settings.save();
    }
}

/// 检查更新：展示当前状态，按钮复用现有更新对话框完成检查/下载/重启。
fn update_page(
    ui: &mut egui::Ui,
    state: &mut crate::app::AppState,
    ui_state: &mut crate::ui::UiState,
    ctx: &egui::Context,
    close_after: &mut bool,
) {
    ui.label(
        RichText::new(crate::tf!(
            Key::UpdateCurrent,
            version = crate::update::current_version()
        ))
        .color(theme::text_2())
        .size(theme::FS_SMALL),
    );
    ui.add_space(10.0);

    match &ui_state.update.phase {
        Phase::Idle => {}
        Phase::Checking => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(i18n::t(Key::UpdateChecking));
            });
        }
        Phase::UpToDate { version } => {
            ui.label(crate::tf!(Key::UpdateUpToDate, version = version));
        }
        Phase::Available(release) => {
            ui.label(
                RichText::new(crate::tf!(
                    Key::UpdateAvailable,
                    version = release.version_text.clone()
                ))
                .color(theme::accent())
                .strong(),
            );
        }
        Phase::Downloading { version, .. } => {
            ui.label(format!("{} · {}", version, i18n::t(Key::UpdateDownloading)));
        }
        Phase::Ready { version, .. } => {
            ui.label(crate::tf!(Key::UpdateReady, version = version));
        }
        Phase::Failed { message, .. } => {
            ui.colored_label(theme::red(), message);
        }
    }

    ui.add_space(14.0);
    if ui.button(i18n::t(Key::CheckForUpdates)).clicked() {
        // 关闭设置，打开现有更新对话框；只有空闲/已是最新/失败时才重新检查。
        let skipped = state.settings.update.skipped_version.clone();
        let should_check = matches!(
            ui_state.update.phase,
            Phase::Idle | Phase::UpToDate { .. } | Phase::Failed { .. }
        );
        *close_after = true;
        ui_state.update.open = true;
        if should_check {
            ui_state.update.start_check(true, skipped, ctx);
        }
    }
}

/// 关于：产品信息、版本号、版权与联系邮箱。
fn about_page(ui: &mut egui::Ui) {
    ui.label(
        RichText::new(crate::brand::PRODUCT_NAME)
            .size(20.0)
            .strong()
            .color(theme::text()),
    );
    ui.add_space(4.0);
    ui.label(
        RichText::new(crate::tf!(
            Key::UpdateCurrent,
            version = crate::update::current_version()
        ))
        .color(theme::text_2()),
    );
    ui.add_space(14.0);

    ui.label(format!(
        "{} © {} {}",
        i18n::t(Key::Copyright),
        crate::brand::COPYRIGHT_YEAR,
        crate::brand::COPYRIGHT_HOLDER
    ));
    ui.label(
        RichText::new(crate::brand::LICENSE_NAME)
            .color(theme::text_2())
            .size(theme::FS_SMALL),
    );
    ui.add_space(14.0);

    ui.horizontal_wrapped(|ui| {
        ui.label(format!("{}:", i18n::t(Key::Contact)));
        ui.hyperlink_to(
            crate::brand::CONTACT_EMAIL,
            format!("mailto:{}", crate::brand::CONTACT_EMAIL),
        );
    });
}

/// 排除管理：规则列表、范围切换、单项/批量恢复。
///
/// 恢复只移除规则，不删除磁盘文件；范围切换只改变规则保留多久，不影响当前结果。
fn exclusions_page(
    ui: &mut egui::Ui,
    state: &mut AppState,
    ui_state: &mut UiState,
    close_after: &mut bool,
) {
    ui.label(
        RichText::new(i18n::t(Key::ExclusionsHelp))
            .size(theme::FS_SMALL)
            .color(theme::text_2()),
    );
    ui.add_space(8.0);

    // 用户 2026-12-17：管理页只管理永久排除；临时排除到期自动清除。
    let rules: Vec<_> = state
        .exclusion_rules()
        .into_iter()
        .filter(|r| r.permanent)
        .collect();

    if state.exclusions_need_rescan() {
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new(i18n::t(Key::ExclusionsPending))
                    .size(theme::FS_TABLE)
                    .color(theme::amber_text()),
            );
            if ui.button(i18n::t(Key::RescanNow)).clicked() {
                ui_state.exclusion_rescan_requested = true;
                *close_after = true;
            }
        });
        ui.add_space(6.0);
    }

    ui.horizontal_wrapped(|ui| {
        let all_label = i18n::t(Key::RestoreAll);
        if ui
            .add_enabled(!rules.is_empty(), egui::Button::new(all_label))
            .clicked()
        {
            if let Err(e) = state.restore_all_permanent_exclusions() {
                state.note(
                    ToastKind::Error,
                    crate::tf!(Key::ExclusionUpdateFailed, e = e),
                );
            }
        }
    });
    ui.add_space(6.0);
    ui.separator();

    if rules.is_empty() {
        ui.add_space(30.0);
        ui.vertical_centered(|ui| {
            ui.label(
                RichText::new(i18n::t(Key::ExclusionsEmpty))
                    .size(theme::FS_BODY)
                    .color(theme::text_3()),
            );
        });
        return;
    }

    egui::ScrollArea::vertical()
        .max_height(235.0)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            for rule in &rules {
                ui.add_space(2.0);
                // 按换行后的路径高度分配整行，末列与路径共用垂直中线。
                let width = ui.available_width();
                let button_size = egui::vec2(28.0, 28.0);
                let path = ui.painter().layout(
                    rule.path.clone(),
                    egui::FontId::proportional(theme::FS_TABLE),
                    theme::text(),
                    (width - button_size.x - ui.spacing().item_spacing.x).max(1.0),
                );
                let (row, _) = ui.allocate_exact_size(
                    egui::vec2(width, path.size().y.max(button_size.y)),
                    egui::Sense::hover(),
                );
                let label = egui::Align2::LEFT_CENTER.anchor_size(row.left_center(), path.size());
                ui.put(label, egui::Label::new(path));
                let button = egui::Align2::RIGHT_CENTER.anchor_size(row.right_center(), button_size);
                let resp = ui.put(
                    button,
                    egui::Button::new(RichText::new("−").size(16.0).color(theme::text_2()))
                        .min_size(button_size)
                        .frame(false),
                );
                if resp.clicked() {
                    match state.restore_exclusion(&rule.path) {
                        Ok(Some(parent)) => state.note(
                            ToastKind::Info,
                            crate::tf!(Key::ExclusionCoveredBy, path = parent),
                        ),
                        Ok(None) => {}
                        Err(e) => state.note(
                            ToastKind::Error,
                            crate::tf!(Key::ExclusionUpdateFailed, e = e),
                        ),
                    }
                }
                resp.on_hover_text(i18n::t(Key::Restore));
                ui.separator();
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exclusion_reset_labels_and_minus_alignment() {
        use i18n::{t_in, Lang};
        assert_eq!(t_in(Lang::ZhCn, Key::RestoreAll), "全部重置");
        assert_eq!(t_in(Lang::En, Key::RestoreAll), "Reset all");

        let mut state = AppState::new(std::sync::Arc::new(crate::app::RealScanner));
        state.settings.excluded_paths =
            vec![r"C:\A".into(), format!("C:\\{}", "long-path\\".repeat(16))];
        state.add_session_exclusion(r"C:\Session");
        for (width, scale) in [(480.0, 1.0), (330.0, 1.5)] {
            let ctx = egui::Context::default();
            let mut input = egui::RawInput::default();
            input
                .viewports
                .get_mut(&egui::ViewportId::ROOT)
                .unwrap()
                .native_pixels_per_point = Some(scale);
            input.screen_rect = Some(Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(width, 500.0),
            ));
            let mut right = 0.0;
            let output = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    right = ui.max_rect().right();
                    exclusions_page(ui, &mut state, &mut UiState::default(), &mut false);
                });
            });
            // 检查实际绘制的文字，而不是重复实现布局算法。
            let mut paths = Vec::new();
            let mut minus = Vec::new();
            for shape in output.shapes {
                if let egui::Shape::Text(text) = shape.shape {
                    let rect = Rect::from_min_size(text.pos, text.galley.size());
                    match text.galley.text() {
                        "−" => minus.push(rect),
                        s if s.starts_with("C:\\") => paths.push(rect),
                        _ => {}
                    }
                }
            }
            assert_eq!((paths.len(), minus.len()), (2, 2));
            assert!(paths[1].height() > paths[0].height());
            for (path, button) in paths.iter().zip(minus) {
                assert!(path.right() < button.left());
                assert!((button.center().x - (right - 14.0)).abs() <= 1.0);
                assert!((button.center().y - path.center().y).abs() <= 1.0);
            }
        }
    }

    #[test]
    fn section_order_matches_user_request() {
        assert_eq!(
            Section::ALL,
            [
                Section::Language,
                Section::Theme,
                Section::Exclusions,
                Section::Feedback,
                Section::Update,
                Section::About
            ]
        );
    }

    #[test]
    fn section_labels_are_non_empty() {
        for section in Section::ALL {
            assert!(!section.label().is_empty(), "{section:?} 缺文案");
        }
    }

    #[test]
    fn theme_page_order_is_auto_dark_light() {
        assert_eq!(
            ThemePref::display_order(),
            [ThemePref::Auto, ThemePref::Dark, ThemePref::Light]
        );
    }
}
