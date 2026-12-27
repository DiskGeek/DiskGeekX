//! 更新检查 / 下载 / 重启的界面状态与对话框。
//!
//! # 线程模型
//! 网络与哈希都在后台线程完成，界面线程只做两件事：
//! 1. 每帧 `poll()` 非阻塞收消息（`try_recv`），更新 [`Phase`]；
//! 2. 画按钮与对话框。
//!
//! 后台线程通过 `crossbeam_channel` 回传，并在每次发送后 `request_repaint()`，
//! 所以空闲时不会为了"等更新"而持续重绘。
//!
//! # 交互约束
//! - 自动检查（启动后 24h 节流）只**提示**，不弹模态框；
//! - 手动检查才打开对话框；
//! - 只有用户点「重启并更新」才真正替换文件——绝不静默安装。

use std::path::PathBuf;

use egui::{Rect, Rounding, Vec2};

use crate::app::{AppState, ToastKind};
use crate::i18n::{t, Key};
use crate::ui::{icons, theme, SpaceLensApp};
use crate::update::{apply, check, Release, UpdateError};

/// 更新流程的界面状态。
#[derive(Debug, Default, Clone)]
pub enum Phase {
    /// 什么都没发生。
    #[default]
    Idle,
    /// 正在请求清单。
    Checking,
    /// 已是最新（手动检查时展示）。
    UpToDate { version: String },
    /// 发现可用版本（自动检查时只亮角标）。
    Available(Release),
    /// 正在下载。
    Downloading {
        version: String,
        done: u64,
        total: u64,
    },
    /// 下载并校验完成，等待重启。
    Ready {
        version: String,
        path: PathBuf,
        sha256: String,
    },
    /// 失败；`manual_url` 有值时提供"手动下载"入口。
    Failed {
        message: String,
        manual_url: Option<String>,
    },
}

/// 后台线程回传的消息。
enum Msg {
    Checked {
        manual: bool,
        result: Result<Option<Release>, UpdateError>,
    },
    Progress {
        version: String,
        done: u64,
        total: u64,
    },
    Downloaded {
        version: String,
        sha256: String,
        result: Result<PathBuf, UpdateError>,
    },
}

/// 挂在 [`crate::ui::UiState`] 上的更新界面状态。
#[derive(Default)]
pub struct UpdateState {
    pub open: bool,
    pub phase: Phase,
    /// 启动自动检查是否已经尝试过（每进程只试一次）。
    pub auto_checked: bool,
    /// 最近一次发现的版本（下载失败时用来给"手动下载"链接）。
    last_release: Option<Release>,
    rx: Option<crossbeam_channel::Receiver<Msg>>,
}

impl UpdateState {
    /// 是否应在命令条上亮"有更新"角标。
    pub fn has_update(&self) -> bool {
        matches!(self.phase, Phase::Available(_) | Phase::Ready { .. })
    }

    /// 是否有后台任务在跑（用于按需重绘）。
    pub fn busy(&self) -> bool {
        matches!(self.phase, Phase::Checking | Phase::Downloading { .. })
    }

    /// 触发一次检查。`skipped` 是设置里"跳过此版本"的文本。
    pub fn start_check(&mut self, manual: bool, skipped: Option<String>, ctx: &egui::Context) {
        if self.busy() {
            return;
        }
        self.phase = Phase::Checking;
        self.open |= manual;

        let (tx, rx) = crossbeam_channel::unbounded();
        self.rx = Some(rx);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let current = crate::update::current_version();
            let skipped = skipped.and_then(|s| crate::update::Version::parse(&s));
            let result = check::fetch_release().map(|release| {
                // 只有"比当前新"且"用户没跳过"才返回；其余视作已是最新。
                let newer = release.is_newer_than(current);
                let skipped_this = skipped == Some(release.version);
                (newer && !skipped_this).then_some(release)
            });
            let _ = tx.send(Msg::Checked { manual, result });
            ctx.request_repaint();
        });
    }

    /// 开始下载已发现的版本。
    pub fn start_download(&mut self, release: Release, ctx: &egui::Context) {
        let version = release.version_text.clone();
        let sha256 = release.sha256.clone();
        let total = release.size;
        self.last_release = Some(release.clone());
        self.phase = Phase::Downloading {
            version: version.clone(),
            done: 0,
            total,
        };

        let (tx, rx) = crossbeam_channel::unbounded();
        self.rx = Some(rx);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let result = {
                let mut on_progress = |done: u64| {
                    let _ = tx.send(Msg::Progress {
                        version: version.clone(),
                        done,
                        total,
                    });
                    ctx.request_repaint();
                };
                check::download(&release, &mut on_progress)
            };
            // 下载成功后再确认能否就地替换（Program Files / 只读介质会被拦下）。
            let result = result.and_then(|path| {
                check::can_apply_in_place()?;
                Ok(path)
            });
            let _ = tx.send(Msg::Downloaded {
                version,
                sha256,
                result,
            });
            ctx.request_repaint();
        });
    }

    /// 非阻塞收消息。返回是否需要重绘。
    pub fn poll(&mut self, state: &mut AppState) -> bool {
        let Some(rx) = self.rx.as_ref() else {
            return false;
        };
        let mut dirty = false;
        while let Ok(msg) = rx.try_recv() {
            dirty = true;
            match msg {
                Msg::Checked { manual, result } => match result {
                    Ok(Some(release)) => {
                        state.settings.update.last_check_unix = now_unix();
                        let _ = state.settings.save();
                        let version = release.version_text.clone();
                        self.phase = Phase::Available(release);
                        if manual {
                            self.open = true;
                        } else {
                            // 自动检查只提示，不打断。
                            state.note(
                                ToastKind::Info,
                                crate::tf!(Key::UpdateAvailable, version = version),
                            );
                        }
                    }
                    Ok(None) => {
                        state.settings.update.last_check_unix = now_unix();
                        let _ = state.settings.save();
                        self.phase = Phase::UpToDate {
                            version: crate::update::current_version().to_string(),
                        };
                        if manual {
                            self.open = true;
                        }
                    }
                    Err(e) => {
                        // 自动检查失败保持静默（离线是常态）；手动检查才展示原因。
                        if manual {
                            self.phase = Phase::Failed {
                                message: e.to_string(),
                                manual_url: None,
                            };
                            self.open = true;
                        } else {
                            self.phase = Phase::Idle;
                        }
                    }
                },
                Msg::Progress {
                    version,
                    done,
                    total,
                } => {
                    self.phase = Phase::Downloading {
                        version,
                        done,
                        total,
                    };
                }
                Msg::Downloaded {
                    version,
                    sha256,
                    result,
                } => match result {
                    Ok(path) => {
                        self.phase = Phase::Ready {
                            version,
                            path,
                            sha256,
                        };
                        self.open = true;
                    }
                    Err(e) => {
                        let manual_url = match &e {
                            UpdateError::NoWriteAccess(_) => self
                                .last_release
                                .as_ref()
                                .and_then(|r| r.notes_url.clone().or_else(|| Some(r.url.clone()))),
                            _ => None,
                        };
                        self.phase = Phase::Failed {
                            message: e.to_string(),
                            manual_url,
                        };
                        self.open = true;
                    }
                },
            }
        }
        dirty
    }

    /// 关闭对话框；临时状态回到空闲，但"有更新/已就绪"要保留（角标）。
    pub fn close(&mut self) {
        self.open = false;
        match self.phase {
            Phase::UpToDate { .. } | Phase::Failed { .. } => {
                self.phase = Phase::Idle;
            }
            _ => {}
        }
    }
}

fn now_unix() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// 启动时调用：满足 24h 节流且用户允许时，静默检查一次。
pub fn maybe_auto_check(app: &mut SpaceLensApp, ctx: &egui::Context) {
    if app.ui.update.auto_checked {
        return;
    }
    app.ui.update.auto_checked = true;

    let prefs = &app.state.settings.update;
    if !prefs.auto_check {
        return;
    }
    let now = now_unix();
    if now.saturating_sub(prefs.last_check_unix) < crate::update::AUTO_CHECK_INTERVAL_SECS {
        return;
    }
    let skipped = prefs.skipped_version.clone();
    app.ui.update.start_check(false, skipped, ctx);
}

/// 命令条上的更新按钮（32×32）。有更新时右上角亮一个强调色圆点。
pub fn button(app: &mut SpaceLensApp, ui: &mut egui::Ui, rect: Rect) {
    let resp = ui.interact(
        rect,
        egui::Id::new("spacelens-update-btn"),
        egui::Sense::click(),
    );
    if resp.hovered() {
        ui.painter().rect_filled(
            rect,
            Rounding::same(theme::RADIUS_BUTTON),
            theme::overlay_hover(),
        );
    }

    let icon_rect = Rect::from_center_size(rect.center(), Vec2::splat(16.0));
    let color = if app.ui.update.has_update() {
        theme::accent()
    } else if resp.hovered() {
        theme::text()
    } else {
        theme::text_2()
    };
    icons::update(ui.painter(), icon_rect, color);

    if app.ui.update.has_update() {
        ui.painter().circle_filled(
            rect.right_top() + egui::vec2(-8.0, 8.0),
            2.5,
            theme::accent(),
        );
    }

    if resp.clicked() {
        app.ui.update.open = true;
        if matches!(app.ui.update.phase, Phase::Idle) {
            let skipped = app.state.settings.update.skipped_version.clone();
            let ctx = ui.ctx().clone();
            app.ui.update.start_check(true, skipped, &ctx);
        }
    }
    resp.on_hover_text(t(Key::CheckForUpdates));
}

/// 更新对话框。每帧在面板之后调用（浮在最上层）。
pub fn dialog(app: &mut SpaceLensApp, ctx: &egui::Context) {
    if !app.ui.update.open {
        return;
    }

    // 拆借用：`ui.update` 与 `state.settings` 分属不同字段。
    let SpaceLensApp { state, ui } = app;
    let mut open = ui.update.open;
    let mut close_requested = false;
    let phase = ui.update.phase.clone();
    let available = matches!(phase, Phase::Available(_));
    let frame = egui::Frame::window(&ctx.style());
    let margins = frame.total_margin().sum();
    let title = egui::RichText::new(t(Key::UpdateTitle)).size(14.0).strong();
    let title_height = ctx.fonts(|fonts| fonts.row_height(&egui::FontId::proportional(14.0)));
    let chrome = margins + egui::vec2(0.0, title_height + frame.inner_margin.sum().y);
    let max_size = (ctx.screen_rect().size() - chrome - Vec2::splat(16.0)).max(Vec2::splat(1.0));
    let default_size = (egui::vec2(640.0, 310.0) - chrome).min(max_size);
    let initial_outer = egui::vec2(640.0, if available { 310.0 } else { 200.0 });

    egui::Window::new(title)
        .id(egui::Id::new("spacelens-update-dialog"))
        .collapsible(false)
        .resizable([true, available])
        .movable(true)
        // 不要用 anchor 定位：它会把窗口钉死在屏幕中央，标题栏无法拖动。
        .default_pos(crate::ui::centered_window_pos(
            ctx,
            initial_outer.min(max_size + chrome),
        ))
        .default_size(default_size)
        .min_size(
            (egui::vec2(320.0, 220.0) - chrome)
                .max(Vec2::splat(1.0))
                .min(max_size),
        )
        .max_size(max_size)
        .open(&mut open)
        .show(ctx, |panel| {
            let mut auto = state.settings.update.auto_check;
            let action = update_content(panel, &phase, &mut auto);
            if auto != state.settings.update.auto_check {
                state.settings.update.auto_check = auto;
                let _ = state.settings.save();
            }
            match (action, phase) {
                (Some(Key::UpdateLater), _) => close_requested = true,
                (Some(Key::CheckForUpdates), _) => {
                    ui.update
                        .start_check(true, state.settings.update.skipped_version.clone(), ctx);
                }
                (Some(Key::UpdateDownload), Phase::Available(release)) => {
                    ui.update.start_download(release, ctx)
                }
                (Some(Key::UpdateSkipVersion), Phase::Available(release)) => {
                    state.settings.update.skipped_version = Some(release.version_text);
                    let _ = state.settings.save();
                    ui.update.phase = Phase::Idle;
                    close_requested = true;
                }
                (
                    Some(Key::UpdateManualDownload),
                    Phase::Failed {
                        manual_url: Some(url),
                        ..
                    },
                ) => {
                    ctx.open_url(egui::OpenUrl::new_tab(url));
                }
                (Some(Key::UpdateRestart), Phase::Ready { path, sha256, .. }) => {
                    match check::start_apply(&path, &sha256) {
                        Ok(()) => {
                            apply::diag("用户确认重启更新");
                            std::process::exit(0);
                        }
                        Err(e) => {
                            ui.update.phase = Phase::Failed {
                                message: e.to_string(),
                                manual_url: None,
                            }
                        }
                    }
                }
                _ => {}
            }
        });

    if close_requested || !open {
        ui.update.close();
        // 下载仍在进行时保留接收端：丢掉它会让状态永远停在 Downloading。
        if !ui.update.busy() {
            ui.update.rx = None;
        }
    } else {
        ui.update.open = open;
    }
}

fn actions(phase: &Phase) -> &'static [Key] {
    use Key::*;
    match phase {
        Phase::Available(_) => &[UpdateSkipVersion, UpdateLater, UpdateDownload],
        Phase::Checking | Phase::Downloading { .. } => &[UpdateLater],
        Phase::Ready { .. } => &[UpdateLater, UpdateRestart],
        Phase::Failed {
            manual_url: Some(_),
            ..
        } => &[UpdateLater, CheckForUpdates, UpdateManualDownload],
        _ => &[UpdateLater, CheckForUpdates],
    }
}

// 从右往左排，主操作固定在最后一行。按实际字宽决定是否给复选框单独留一行。
fn footer(ui: &mut egui::Ui, rect: Rect, phase: &Phase, auto: &mut bool) -> (f32, Option<Key>) {
    let mut right = rect.right();
    let mut bottom = rect.bottom();
    let mut row_top = bottom;
    let mut clicked = None;
    let mut buttons = Vec::new();
    for &key in actions(phase).iter().rev() {
        let text = egui::WidgetText::from(t(key)).into_galley(
            ui,
            Some(egui::TextWrapMode::Wrap),
            rect.width() - 22.0,
            egui::TextStyle::Button,
        );
        let size = (text.size() + egui::vec2(22.0, 10.0)).max(egui::vec2(0.0, 32.0));
        if right - size.x < rect.left() && !buttons.is_empty() {
            bottom = row_top - 8.0;
            right = rect.right();
        }
        let area = Rect::from_min_size(egui::pos2(right - size.x, bottom - size.y), size);
        right = area.left() - 8.0;
        row_top = row_top.min(area.top());
        buttons.push((key, area));
    }
    let label = egui::RichText::new(t(Key::UpdateAutoCheck))
        .size(12.0)
        .color(theme::text_2());
    let icon = ui.spacing().icon_width + ui.spacing().icon_spacing;
    let galley = egui::WidgetText::from(label.clone()).into_galley(
        ui,
        Some(egui::TextWrapMode::Wrap),
        rect.width() - icon,
        egui::TextStyle::Button,
    );
    let check_size = (galley.size() + egui::vec2(icon, 0.0)).max(egui::vec2(32.0, 32.0));
    if rect.width() < 410.0 || right < rect.left() + check_size.x + 4.0 || bottom < rect.bottom() {
        bottom = row_top - 6.0;
    }
    let check = Rect::from_min_size(egui::pos2(rect.left(), bottom - check_size.y), check_size);
    let top = check.top().min(row_top) - 12.0;
    theme::hline(
        ui.painter(),
        rect.left()..=rect.right(),
        top,
        theme::border(),
    );
    ui.put(check, egui::Checkbox::new(auto, label));
    for (key, area) in buttons.into_iter().rev() {
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(area));
        let widgets = &mut child.visuals_mut().widgets;
        let mut label = egui::RichText::new(t(key));
        if key == Key::UpdateSkipVersion {
            widgets.inactive.weak_bg_fill = egui::Color32::TRANSPARENT;
            widgets.inactive.bg_stroke = egui::Stroke::NONE;
        } else if key != Key::UpdateLater && Some(&key) == actions(phase).last() {
            label = label.color(theme::accent_fg()).strong();
            for (visual, fill) in [
                (&mut widgets.inactive, theme::accent()),
                (&mut widgets.hovered, theme::accent_hover()),
                (&mut widgets.active, theme::accent_press()),
            ] {
                visual.weak_bg_fill = fill;
                visual.bg_stroke = egui::Stroke::NONE;
            }
        }
        if child
            .add_sized(area.size(), egui::Button::new(label).rounding(5.0).wrap())
            .clicked()
        {
            clicked = Some(key);
        }
    }
    (top, clicked)
}

fn update_content(ui: &mut egui::Ui, phase: &Phase, auto: &mut bool) -> Option<Key> {
    let mut size = ui.available_size();
    if !matches!(phase, Phase::Available(_)) {
        size.y = size.y.min(if size.x < 480.0 { 218.0 } else { 156.0 });
    }
    let (outer, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    let rect = outer.shrink2(egui::vec2(if size.x < 430.0 { 8.0 } else { 14.0 }, 6.0));
    let (top, clicked) = footer(ui, rect, phase, auto);
    let mut body = rect;
    body.max.y = (top - 10.0).max(body.min.y);
    let ui = &mut ui.new_child(egui::UiBuilder::new().max_rect(body));
    ui.set_clip_rect(ui.clip_rect().intersect(body));
    match phase {
        Phase::Available(release) => {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 9.0;
                ui.colored_label(
                    theme::text_2(),
                    crate::update::current_version().to_string(),
                );
                ui.colored_label(theme::text_2(), "→");
                ui.heading(&release.version_text);
            });
            ui.add_space(6.0);
            if let Some(notes) = release.notes_for(crate::i18n::lang().tag()) {
                ui.spacing_mut().scroll.bar_width = 7.0;
                egui::ScrollArea::vertical()
                    .id_salt((&release.version_text, crate::i18n::lang().tag()))
                    .min_scrolled_height(0.0)
                    .auto_shrink([false, false])
                    .show(ui, |ui| release_notes(ui, notes));
            } else if let Some(url) = &release.notes_url {
                ui.hyperlink_to(t(Key::UpdateNotes), url);
            }
        }
        Phase::Checking => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(t(Key::UpdateChecking));
            });
        }
        Phase::Downloading {
            version,
            done,
            total,
        } => {
            ui.heading(format!("{} · {}", t(Key::UpdateDownloading), version));
            ui.add_space(8.0);
            let ratio = (*done as f32 / (*total).max(1) as f32).min(1.0);
            ui.add(
                egui::ProgressBar::new(ratio)
                    .text(format!(
                        "{} / {}",
                        format_bytes(*done),
                        format_bytes(*total)
                    ))
                    .desired_width(ui.available_width()),
            );
        }
        Phase::Ready { version, .. } => {
            ui.heading(crate::tf!(Key::UpdateReady, version = version));
        }
        Phase::UpToDate { version } => {
            ui.label(crate::tf!(Key::UpdateUpToDate, version = version));
        }
        Phase::Idle => {
            ui.label(crate::tf!(
                Key::UpdateCurrent,
                version = crate::update::current_version()
            ));
        }
        Phase::Failed { message, .. } => {
            egui::ScrollArea::vertical()
                .min_scrolled_height(0.0)
                .show(ui, |ui| {
                    ui.colored_label(theme::red(), message);
                });
        }
    }
    clicked
}

/// 字节数 → `1.2 MB`（对话框里的下载进度用，避免依赖 UnitMode）。
fn format_bytes(bytes: u64) -> String {
    const MB: f64 = 1024.0 * 1024.0;
    const KB: f64 = 1024.0;
    let b = bytes as f64;
    if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.0} KB", b / KB)
    } else {
        format!("{} B", bytes)
    }
}

/// 清单已按语言拆分，正文直接显示条目，省略 Markdown 分组标题。
fn release_notes(ui: &mut egui::Ui, text: &str) {
    ui.spacing_mut().item_spacing.y = 8.0;
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line == "---" || line.trim_start_matches('#').starts_with(' ') {
            continue;
        }
        let line = line.replace("**", "");
        let item = line.strip_prefix("- ").or_else(|| line.strip_prefix("* "));
        let label = egui::RichText::new(item.unwrap_or(&line))
            .size(14.0)
            .color(theme::text());
        if item.is_some() {
            ui.horizontal_top(|ui| {
                ui.label("•");
                ui.add(egui::Label::new(label).wrap());
            });
        } else {
            ui.add(egui::Label::new(label).wrap());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn update_notes_scroll_without_moving_actions() {
        use egui::{Event, PointerButton, Pos2};
        let phase = Phase::Available(Release {
            version: crate::update::Version::parse("2.0.0").unwrap(),
            version_text: "2.0.0".into(),
            url: String::new(),
            size: 100,
            sha256: String::new(),
            notes_url: None,
            published_at: None,
            mandatory: false,
            notes: [(
                "en".into(),
                format!(
                    "### Group\n{}",
                    (0..60)
                        .map(|i| format!(
                            "- Item {i} 更新窗口支持缩放。 Resize the update window.\n"
                        ))
                        .collect::<String>()
                ),
            )]
            .into(),
        });
        for width in [350.0, 640.0] {
            let ctx = egui::Context::default();
            theme::install(&ctx);
            theme::apply(&ctx);
            let screen = Rect::from_min_size(Pos2::ZERO, egui::vec2(width, 270.0));
            let mut auto = true;
            let mut render = |events| {
                let mut action = None;
                let out = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(screen),
                        events,
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default()
                            .show(ctx, |ui| action = update_content(ui, &phase, &mut auto));
                    },
                );
                let labels = out
                    .shapes
                    .into_iter()
                    .filter_map(|s| match s.shape {
                        egui::Shape::Text(txt) => Some((
                            txt.galley.text().to_owned(),
                            txt.pos + txt.galley.size() * 0.5,
                        )),
                        _ => None,
                    })
                    .collect::<Vec<_>>();
                (labels, action)
            };
            let pos = egui::pos2(100.0, 85.0);
            let (before, _) = render(vec![Event::PointerMoved(pos)]);
            assert!(!before
                .iter()
                .any(|(s, _)| s == "Group" || s == t(Key::UpdateNotes)));
            render(vec![Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(0.0, -75.0),
                modifiers: Default::default(),
            }]);
            let (after, _) = render(vec![]);
            let first = before
                .iter()
                .find(|(s, _)| s.starts_with("Item 0 "))
                .unwrap();
            assert!(after.iter().any(|(s, _)| s.starts_with("Item ")));
            assert!(!after.contains(first), "notes did not scroll");
            for &key in actions(&phase) {
                let pos = before.iter().find(|(s, _)| s == t(key)).unwrap().1;
                assert!(screen.contains(pos) && after.contains(&(t(key).to_owned(), pos)));
                let click = |pressed| Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Default::default(),
                };
                render(vec![Event::PointerMoved(pos), click(true)]);
                assert_eq!(render(vec![click(false)]).1, Some(key));
            }
        }
    }

    #[test]
    #[ignore = "changes process-wide theme and language; run separately"]
    fn update_theme_matrix() {
        use crate::i18n::{self, Lang};
        let saved = (theme::theme(), i18n::lang());
        for mode in [theme::Theme::Light, theme::Theme::Dark] {
            theme::set_theme(mode);
            for lang in [Lang::En, Lang::ZhCn] {
                i18n::set_lang(lang);
                update_notes_scroll_without_moving_actions();
                let ctx = egui::Context::default();
                theme::install(&ctx);
                theme::apply(&ctx);
                for phase in [
                    Phase::Checking,
                    Phase::Downloading {
                        version: "2.0.0".into(),
                        done: 50,
                        total: 100,
                    },
                    Phase::Ready {
                        version: "2.0.0".into(),
                        path: PathBuf::new(),
                        sha256: String::new(),
                    },
                    Phase::UpToDate {
                        version: "1.1.1".into(),
                    },
                    Phase::Failed {
                        message: "Network error ".repeat(50),
                        manual_url: Some(String::new()),
                    },
                ] {
                    for width in [350.0, 640.0] {
                        let screen =
                            Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, 250.0));
                        let out = ctx.run(
                            egui::RawInput {
                                screen_rect: Some(screen),
                                ..Default::default()
                            },
                            |ctx| {
                                egui::CentralPanel::default().show(ctx, |ui| {
                                    update_content(ui, &phase, &mut true);
                                });
                            },
                        );
                        for &key in actions(&phase).iter().chain([Key::UpdateAutoCheck].iter()) {
                            assert!(out.shapes.iter().any(|s|matches!(&s.shape,egui::Shape::Text(txt) if txt.galley.text()==t(key) && screen.contains_rect(Rect::from_min_size(txt.pos,txt.galley.size())))),"{mode:?} {lang:?} {width} {key:?}");
                        }
                    }
                }
            }
        }
        theme::set_theme(saved.0);
        i18n::set_lang(saved.1);
    }

    #[test]
    fn format_bytes_has_units() {
        assert_eq!(format_bytes(0), "0 B");
        assert_eq!(format_bytes(1536), "2 KB");
        assert!(format_bytes(5 * 1024 * 1024).ends_with("MB"));
    }

    #[test]
    fn default_state_is_idle_and_not_open() {
        let s = UpdateState::default();
        assert!(matches!(s.phase, Phase::Idle));
        assert!(!s.open);
        assert!(!s.has_update());
        assert!(!s.busy());
    }

    #[test]
    fn has_update_covers_available_and_ready() {
        let mut s = UpdateState::default();
        s.phase = Phase::UpToDate {
            version: "1.0.0".into(),
        };
        assert!(!s.has_update());
        s.phase = Phase::Ready {
            version: "0.6.0".into(),
            path: PathBuf::from("x"),
            sha256: "00".into(),
        };
        assert!(s.has_update());
    }

    #[test]
    fn close_clears_transient_states_but_keeps_ready() {
        let mut s = UpdateState::default();
        s.phase = Phase::Failed {
            message: "x".into(),
            manual_url: None,
        };
        s.open = true;
        s.close();
        assert!(matches!(s.phase, Phase::Idle));

        s.phase = Phase::Ready {
            version: "0.6.0".into(),
            path: PathBuf::from("x"),
            sha256: "00".into(),
        };
        s.open = true;
        s.close();
        assert!(
            matches!(s.phase, Phase::Ready { .. }),
            "就绪状态关闭后仍要保留"
        );
    }
}
