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
    Downloading { version: String, done: u64, total: u64 },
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

    egui::Window::new(t(Key::UpdateTitle))
        .id(egui::Id::new("spacelens-update-dialog"))
        .collapsible(false)
        .resizable(false)
        .movable(true)
        // 不要用 anchor 定位：它会把窗口钉死在屏幕中央，标题栏无法拖动。
        .default_pos(crate::ui::centered_window_pos(ctx, egui::vec2(450.0, 270.0)))
        .default_width(430.0)
        .open(&mut open)
        .show(ctx, |ui_egui| {
            let current = crate::update::current_version();
            ui_egui.label(
                egui::RichText::new(crate::tf!(Key::UpdateCurrent, version = current))
                    .color(theme::text_2())
                    .size(theme::FS_SMALL),
            );
            ui_egui.add_space(6.0);

            match phase {
                Phase::Idle => {
                    ui_egui.label(t(Key::CheckForUpdates));
                    ui_egui.add_space(8.0);
                    if ui_egui.button(t(Key::CheckForUpdates)).clicked() {
                        let skipped = state.settings.update.skipped_version.clone();
                        ui.update.start_check(true, skipped, ctx);
                    }
                }
                Phase::Checking => {
                    ui_egui.horizontal(|ui_egui| {
                        ui_egui.spinner();
                        ui_egui.label(t(Key::UpdateChecking));
                    });
                }
                Phase::UpToDate { version } => {
                    ui_egui.label(crate::tf!(Key::UpdateUpToDate, version = version));
                    ui_egui.add_space(8.0);
                    ui_egui.horizontal(|ui_egui| {
                        if ui_egui.button(t(Key::CheckForUpdates)).clicked() {
                            let skipped = state.settings.update.skipped_version.clone();
                            ui.update.start_check(true, skipped, ctx);
                        }
                        if ui_egui.button(t(Key::UpdateLater)).clicked() {
                            close_requested = true;
                        }
                    });
                }
                Phase::Available(release) => {
                    ui_egui.label(
                        egui::RichText::new(crate::tf!(
                            Key::UpdateAvailable,
                            version = release.version_text.clone()
                        ))
                        .size(theme::FS_BODY)
                        .strong(),
                    );
                    if let Some(notes) = release.notes_for(crate::i18n::lang().tag()) {
                        ui_egui.add_space(6.0);
                        ui_egui.label(
                            egui::RichText::new(t(Key::UpdateNotes))
                                .strong()
                                .size(theme::FS_TABLE)
                                .color(theme::text_2()),
                        );
                        egui::ScrollArea::vertical()
                            .max_height(180.0)
                            .auto_shrink([false, true])
                            .show(ui_egui, |ui_notes| {
                                ui_notes.set_width(ui_notes.available_width());
                                release_notes(ui_notes, notes);
                            });
                    } else if let Some(notes) = &release.notes_url {
                        ui_egui.hyperlink_to(t(Key::UpdateNotes), notes);
                    }
                    ui_egui.add_space(10.0);
                    ui_egui.horizontal(|ui_egui| {
                        if ui_egui.button(t(Key::UpdateDownload)).clicked() {
                            ui.update.start_download(release.clone(), ctx);
                        }
                        if ui_egui.button(t(Key::UpdateLater)).clicked() {
                            close_requested = true;
                        }
                        if ui_egui.button(t(Key::UpdateSkipVersion)).clicked() {
                            state.settings.update.skipped_version =
                                Some(release.version_text.clone());
                            let _ = state.settings.save();
                            // 跳过之后不应再亮"有更新"角标。
                            ui.update.phase = Phase::Idle;
                            close_requested = true;
                        }
                    });
                }
                Phase::Downloading {
                    version,
                    done,
                    total,
                } => {
                    ui_egui.label(format!("{} · {}", version, t(Key::UpdateDownloading)));
                    let ratio = if total == 0 {
                        0.0
                    } else {
                        (done as f32 / total as f32).clamp(0.0, 1.0)
                    };
                    ui_egui.add(
                        egui::ProgressBar::new(ratio)
                            .text(format!(
                                "{} / {}",
                                format_bytes(done),
                                format_bytes(total)
                            ))
                            .desired_width(400.0),
                    );
                }
                Phase::Ready {
                    version,
                    path,
                    sha256,
                } => {
                    ui_egui.label(crate::tf!(Key::UpdateReady, version = version));
                    ui_egui.add_space(10.0);
                    ui_egui.horizontal(|ui_egui| {
                        if ui_egui.button(t(Key::UpdateRestart)).clicked() {
                            match check::start_apply(&path, &sha256) {
                                Ok(()) => {
                                    apply::diag("用户确认重启更新");
                                    // 更新器已在等待本进程退出。
                                    std::process::exit(0);
                                }
                                Err(e) => {
                                    ui.update.phase = Phase::Failed {
                                        message: e.to_string(),
                                        manual_url: None,
                                    };
                                }
                            }
                        }
                        if ui_egui.button(t(Key::UpdateLater)).clicked() {
                            close_requested = true;
                        }
                    });
                }
                Phase::Failed {
                    message,
                    manual_url,
                } => {
                    ui_egui.colored_label(theme::red(), message);
                    ui_egui.add_space(8.0);
                    ui_egui.horizontal(|ui_egui| {
                        if let Some(url) = manual_url {
                            if ui_egui.button(t(Key::UpdateManualDownload)).clicked() {
                                ctx.open_url(egui::OpenUrl::new_tab(url.clone()));
                            }
                        }
                        if ui_egui.button(t(Key::CheckForUpdates)).clicked() {
                            let skipped = state.settings.update.skipped_version.clone();
                            ui.update.start_check(true, skipped, ctx);
                        }
                        if ui_egui.button(t(Key::UpdateLater)).clicked() {
                            close_requested = true;
                        }
                    });
                }
            }

            // 自动检查开关：任何状态都可切换，立即持久化。
            ui_egui.add_space(12.0);
            ui_egui.separator();
            let mut auto = state.settings.update.auto_check;
            if ui_egui
                .checkbox(&mut auto, t(Key::UpdateAutoCheck))
                .changed()
            {
                state.settings.update.auto_check = auto;
                let _ = state.settings.save();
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

/// 展示清单里的轻量 Markdown 发布说明：标题加粗、`- ` 转项目符号，其余按正文换行。
fn release_notes(ui: &mut egui::Ui, text: &str) {
    for raw in text.lines() {
        let line = raw.trim_end();
        if line.is_empty() || line == "---" {
            ui.add_space(3.0);
            continue;
        }
        let line = line.replace("**", "");
        if let Some(heading) = line
            .strip_prefix("### ")
            .or_else(|| line.strip_prefix("## "))
            .or_else(|| line.strip_prefix("# "))
        {
            ui.add(
                egui::Label::new(
                    egui::RichText::new(heading)
                        .strong()
                        .size(theme::FS_TABLE),
                )
                .wrap(),
            );
        } else if let Some(item) = line.strip_prefix("- ") {
            ui.add(
                egui::Label::new(
                    egui::RichText::new(format!("• {item}"))
                        .size(theme::FS_TABLE)
                        .color(theme::text_2()),
                )
                .wrap(),
            );
        } else {
            ui.add(
                egui::Label::new(
                    egui::RichText::new(line)
                        .size(theme::FS_TABLE)
                        .color(theme::text_2()),
                )
                .wrap(),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
