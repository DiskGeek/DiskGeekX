//! 状态栏（28px）：左「就绪/扫描中/完成」+ 圆点，中「N 项已选」，右「耗时/文件数/跳过数」+ 管理员徽标。
//!
//! 布局：`.statusbar`（`.st` / `.dot` / `.st.right`）。

use egui::{Align2, Color32, Rounding};

use crate::app::ViewState;
use crate::export::fmt;
use crate::ui::{theme, SpaceLensApp};

/// 状态栏左右内边距（`.statusbar{padding:0 4px}` + `.st{padding:0 10px}`）。
const PAD: f32 = 4.0;
const ST_PAD: f32 = 10.0;
const DOT_GAP: f32 = 6.0;

/// 绘制状态栏。
pub fn show(app: &mut SpaceLensApp, ui: &mut egui::Ui) {
    let rect = ui.max_rect();
    let painter = ui.painter();
    painter.rect_filled(rect, Rounding::ZERO, theme::chrome());
    theme::hline(
        painter,
        rect.left()..=rect.right(),
        rect.top() + 0.5,
        theme::border(),
    );

    let cy = rect.center().y;
    let small = theme::body(theme::FS_SMALL);
    let semi = theme::semi(theme::FS_SMALL);
    // 三级文字色（随主题变化，原先硬编码为 #767676 / #4A4A4A / #222222）。
    let dim = theme::text_3();
    let normal = theme::text_2();
    let bold = theme::text();

    // ---- 左：圆点 + 状态文本（运行时拼接的字符串在同一次绘制内使用）----
    let mut x = rect.left() + PAD + ST_PAD;
    let dot_color;
    let mut runs: Vec<(String, egui::FontId, Color32)> = Vec::new();
    match app.state.view {
        ViewState::Home if app.state.runtime.error.is_some() => {
            // 用完整可读文案（含细节与「是否回退」）；模块内不会 panic。
            let msg = app
                .state
                .status_error_text()
                .unwrap_or_else(|| crate::i18n::t(crate::i18n::Key::ScanFailed).to_string());
            dot_color = theme::red();
            runs.push((crate::tf!(crate::i18n::Key::ScanFailedDetail, msg = msg), small.clone(), theme::red()));
        }
        ViewState::Home => {
            dot_color = theme::green();
            runs.push((crate::i18n::t(crate::i18n::Key::Ready).to_string(), small.clone(), normal));
        }
        ViewState::Scanning => {
            dot_color = theme::accent();
            runs.push((
                scanning_text(
                    &app.state.root_label,
                    app.ui.progress_shown,
                    app.state.runtime.items_done,
                ),
                small.clone(),
                normal,
            ));
        }
        ViewState::Result => {
            // 口径说明（BUG-002）：
            // - **卷根**扫描：用卷查询到的权威「已用」（`GetDiskFreeSpaceEx`），而不是扫描总量
            //   （目录枚举拿不到分配大小、硬链接会重复计数；实测 C: 差约 2.3 GB）。
            // - **子目录**扫描：扫描大小只是子树的量，绝不能拿它去减卷总容量（否则「剩余」
            //   虚高，实测虚高约 71 GB）。此时左半段改标「本次扫描」，右半段「剩余」一律用
            //   卷的权威剩余（total − 卷已用，二者都来自卷查询）。
            let scan_size = app
                .state
                .tree
                .as_ref()
                .and_then(|t| t.entries.first())
                .map(|e| e.size)
                .unwrap_or(0);

            // 演示模式（`SPACELENS_DEMO`）用 mock 容量 + 扫描大小，保持既有演示口径不变。
            let (volume_used, volume_total) = if let Some(mock_total) = app.ui.drive_total {
                (Some(scan_size), Some(mock_total))
            } else {
                (app.state.drive_used_bytes(), app.state.drive_total_bytes())
            };

            let status = result_status(
                &app.state.root_label,
                app.state.root_is_volume_root(),
                scan_size,
                volume_used,
                volume_total,
                app.ui.unit,
            );

            // 结果态也可能带着错误（扫描失败但保留了部分结果）→ 圆点转红，文案进提示条。
            dot_color = if app.state.runtime.error.is_some() {
                theme::red()
            } else if app.state.runtime.cancelled {
                // 警示前景用 `amber_text`（深色 #FFC14D / 浅色 #8A5A00），
                // 填充用的 `amber` 在浅色 chrome 上只有 2:1，做圆点会看不见。
                theme::amber_text()
            } else {
                theme::green()
            };
            runs.push((status.prefix, small.clone(), normal));
            runs.push((status.used_text, semi.clone(), bold));
            if !status.suffix.is_empty() {
                runs.push((status.suffix, small.clone(), normal));
            }
        }
    }

    // 后台导出优先展示：把左侧状态文案替换为「正在导出 <文件>…」。
    if app.state.export_busy {
        let name = app
            .state
            .export_job
            .as_ref()
            .and_then(|j| j.path.file_name().map(|n| n.to_string_lossy().into_owned()))
            .unwrap_or_default();
        runs.clear();
        runs.push((crate::tf!(crate::i18n::Key::Exporting, name = name), small.clone(), normal));
    }

    if app.state.view == ViewState::Scanning {
        painter.circle_filled(
            egui::pos2(x + 3.0, cy),
            6.0,
            theme::with_alpha(theme::accent(), 0.25),
        );
    }
    painter.circle_filled(egui::pos2(x + 3.0, cy), 3.0, dot_color);
    x += DOT_GAP + 6.0;

    for (text, font, color) in &runs {
        painter.text(
            egui::pos2(x, cy),
            Align2::LEFT_CENTER,
            text,
            font.clone(),
            *color,
        );
        x += theme::measure(painter, text, font);
    }

    // 排除规则计数：只提示，不提供管理入口（管理统一在设置 → 排除管理）。
    let rules = app.state.exclusion_rules();
    if !rules.is_empty() {
        let session = rules.iter().filter(|r| !r.permanent).count();
        let permanent = rules.iter().filter(|r| r.permanent).count();
        let count_text = crate::tf!(crate::i18n::Key::ExcludedCount, n = rules.len());
        let count_x = x + ST_PAD * 2.0;
        let count_w = theme::measure(painter, &count_text, &small);
        painter.text(
            egui::pos2(count_x, cy),
            Align2::LEFT_CENTER,
            &count_text,
            small.clone(),
            normal,
        );
        let hit = egui::Rect::from_min_size(
            egui::pos2(count_x - 4.0, cy - 10.0),
            egui::vec2(count_w + 8.0, 20.0),
        );
        ui.interact(
            hit,
            egui::Id::new("spacelens-excluded-count"),
            egui::Sense::hover(),
        )
        .on_hover_text(crate::tf!(
            crate::i18n::Key::ExcludedCountHover,
            session = session,
            permanent = permanent
        ));
        x = count_x + count_w;
    }

    // ---- 中：「N 项已选」，紧跟左侧状态项之后（`.st{padding:0 10px}`）----
    // 多选：数量与合计在设置选择时已算好，这里不再扫全树（65 万条目时曾每帧 O(n)）。
    // S4-12：只有**结果态**才显示；首页 / 扫描中显示「0 项已选」会误导成已有可操作选择。
    if let Some(selected_text) = selection_text(
        app.state.view,
        app.ui.sel_count,
        app.ui.sel_bytes,
        app.ui.unit,
    ) {
        painter.text(
            egui::pos2(x + ST_PAD * 2.0, cy),
            Align2::LEFT_CENTER,
            &selected_text,
            small.clone(),
            dim,
        );
    }

    // ---- 右：管理员徽标（最右）+ 扫描摘要（`.st.right{margin-left:auto}`）----
    let admin_text = if app.state.is_admin {
        crate::i18n::t(crate::i18n::Key::Administrator)
    } else {
        crate::i18n::t(crate::i18n::Key::StandardUser)
    };
    let admin_w = theme::measure(painter, admin_text, &small);
    painter.text(
        egui::pos2(rect.right() - PAD - ST_PAD, cy),
        Align2::RIGHT_CENTER,
        admin_text,
        small.clone(),
        dim,
    );

    let summary = scan_summary_text(app);
    if !summary.is_empty() {
        // 「已停止（部分结果）…」是警示文字，走专用 `amber_text`；
        // 普通摘要仍是三级灰（`dim`）。
        let summary_color = if app.state.runtime.cancelled {
            theme::amber_text()
        } else {
            dim
        };
        painter.text(
            egui::pos2(
                rect.right() - PAD - ST_PAD - admin_w - ST_PAD - ST_PAD,
                cy,
            ),
            Align2::RIGHT_CENTER,
            &summary,
            small,
            summary_color,
        );
    }
}

/// 扫描耗时：`2.4 s`（原型 `((now-start)/1000).toFixed(1)`）。
fn elapsed_text(elapsed_ms: u64) -> String {
    format!("{:.1} s", elapsed_ms as f64 / 1000.0)
}

/// 扫描中段的左半文本（纯函数，便于单测）。
///
/// 「已处理 N 项」的 N 必须取 [`crate::app::ScanRuntime::items_done`]（**真实条目数**，
/// 文件 + 目录，不含根），**不能**取 `entries_done`——后者只服务进度条比例，目录枚举首次
/// 扫描时它是「已完成顶层目录数」（`C:` 只有 15 个），用户看到的是「已处理 11 项」这种
/// 明显偏小的数字（task-19）。
///
/// 无分母阶段只写「已处理 N 项」，**不**出现「/ 总数」：分母未知时任何 Y 都是猜的。
pub(crate) fn scanning_text(root_label: &str, shown_ratio: Option<f32>, items_done: u64) -> String {
    let mut text = crate::tf!(crate::i18n::Key::ScanningNamed, name = root_label.trim_end_matches('\\'));
    // 百分比用**屏幕显示值**（与顶部进度条一致，见 `ui/progress.rs` 的平滑规则）。
    if let Some(ratio) = shown_ratio {
        text.push_str(&format!(" · {:.0}%", ratio * 100.0));
    }
    if items_done > 0 {
        text.push_str(&crate::tf!(crate::i18n::Key::ProcessedSuffix, n = fmt::format_count(items_done)));
    }
    text
}

/// 状态栏中段的「N 项已选」文本（S4-12）。
///
/// - **非结果态**（首页 / 扫描中）返回 `None`：此时没有任何可选行，显示「0 项已选」会
///   让用户以为存在一份可操作的选择；
/// - **结果态**返回 `Some`：空选择显示「0 项已选」（提示这里可以多选），有选择时附带合计容量。
pub(crate) fn selection_text(
    view: ViewState,
    sel_count: usize,
    sel_bytes: u64,
    unit: crate::settings::UnitMode,
) -> Option<String> {
    if view != ViewState::Result {
        return None;
    }
    Some(if sel_count > 0 {
        crate::tf!(
            crate::i18n::Key::SelectedWith,
            n = sel_count,
            detail = fmt::format_bytes(sel_bytes, unit)
        )
    } else {
        crate::i18n::t(crate::i18n::Key::ZeroSelected).to_string()
    })
}

/// 右侧摘要：`扫描 2.4 s · 684,231 文件 · 跳过 18 项`。
fn scan_summary_text(app: &SpaceLensApp) -> String {
    // 结果态仍保留部分结果时，错误走顶部提示条（不在这里重复长文案）；
    // 其余状态直接把可读错误放右侧，避免「静默失败」（错误可见）。
    if app.state.runtime.error.is_some() && app.state.view != ViewState::Result {
        if let Some(text) = app.state.status_error_text() {
            return text;
        }
    }
    match app.state.view {
        ViewState::Home => String::new(),
        ViewState::Scanning => crate::tf!(
            crate::i18n::Key::ScanningElapsed,
            elapsed = elapsed_text(app.state.runtime.elapsed_ms)
        ),
        ViewState::Result => {
            let (elapsed_ms, files, skipped) = match &app.state.summary {
                Some(s) => (Some(s.elapsed_ms), s.files, s.skipped),
                None => (None, 0, 0),
            };
            result_summary_text(
                app.state.runtime.cancelled,
                elapsed_ms,
                files,
                skipped,
                app.state.runtime.started_reason.as_deref(),
            )
        }
    }
}

/// 结果态右侧摘要（纯函数，S4-31）。
///
/// **取消扫描时「已停止」必须独立显示**：不再把「回退到目录枚举」这类启动原因接在后面，
/// 否则用户看到的是「原因」，状态词被挤到最前面却读不出来。
/// 正常完成时保持原样（`扫描 2.4 s · N 文件 · 跳过 K 项 · <原因>`）。
pub(crate) fn result_summary_text(
    cancelled: bool,
    elapsed_ms: Option<u64>,
    files: u64,
    skipped: u64,
    started_reason: Option<&str>,
) -> String {
    if cancelled {
        // 独立「已停止」：有部分结果时带上耗时与已统计文件数；没有则只显示状态。
        return match elapsed_ms {
            Some(ms) => crate::tf!(
                crate::i18n::Key::StoppedPartialDetail,
                elapsed = elapsed_text(ms),
                files = fmt::format_count(files)
            ),
            None => crate::i18n::t(crate::i18n::Key::StoppedPartial).to_string(),
        };
    }
    let Some(ms) = elapsed_ms else {
        return String::new();
    };
    let mut text = crate::tf!(
        crate::i18n::Key::ScanFilesSkipped,
        elapsed = elapsed_text(ms),
        files = fmt::format_count(files),
        skipped = fmt::format_count(skipped)
    );
    if let Some(reason) = started_reason {
        if !reason.is_empty() {
            text.push_str(&format!(" · {reason}"));
        }
    }
    text
}

/// 结果态左半段的三段式文本（纯函数，便于单测；BUG-002 的判定口径都集中在这里）。
pub(crate) struct ResultStatus {
    /// 例如 `C: 已用 ` 或 `C:\Users\me\AppData\Local\Temp 本次扫描 `。
    pub prefix: String,
    /// 数值文本，例如 `71.6 GB` / `566 MB`。
    pub used_text: String,
    /// 例如 ` / 剩余 78.4 GB`；卷容量未知时为空串。
    pub suffix: String,
}

/// 计算结果态状态栏的「已用/本次扫描 / 剩余」文本。
///
/// - `is_volume_root`：本次扫描目标是否就是卷根（`C:\`）。
/// - `volume_used` / `volume_total`：**均来自卷查询**（`GetDiskFreeSpaceEx`），缺失时为 `None`。
///
/// 关键规则（BUG-002）：`剩余` 一律 = `volume_total − volume_used`（都来自卷查询）；
/// **任何时候都不允许**用「卷总容量 − 本次扫描大小」当作剩余。子目录场景下 `本次扫描大小`
/// 只用于左半段数值，且标签改为「本次扫描」，避免被误读成整卷已用。
pub(crate) fn result_status(
    root_label: &str,
    is_volume_root: bool,
    scan_size: u64,
    volume_used: Option<u64>,
    volume_total: Option<u64>,
    unit: crate::settings::UnitMode,
) -> ResultStatus {
    let root = root_label.trim_end_matches('\\');

    // 左半段：卷根用「已用」（数值取卷权威值），子目录用「本次扫描」（数值取子树大小）。
    let (prefix, used) = if is_volume_root {
        (
            crate::tf!(crate::i18n::Key::RootUsed, root = root),
            volume_used.unwrap_or(scan_size),
        )
    } else {
        (crate::tf!(crate::i18n::Key::RootScan, root = root), scan_size)
    };

    // 右半段：剩余只能用「卷总 − 卷已用」。拿不到卷已用时不显示剩余（宁可少显示，
    // 也不显示一个由子树大小推出来的假数字）。
    let suffix = match (volume_total, volume_used) {
        (Some(total), Some(used)) => crate::tf!(
            crate::i18n::Key::FreeSuffix,
            free = fmt::format_bytes(total.saturating_sub(used), unit)
        ),
        // 兼容旧行为：只有卷根且拿不到卷已用时，按「总 − 本次扫描」估算（卷根时二者等价）。
        (Some(total), None) if is_volume_root => crate::tf!(
            crate::i18n::Key::FreeSuffix,
            free = fmt::format_bytes(total.saturating_sub(scan_size), unit)
        ),
        _ => String::new(),
    };

    ResultStatus {
        prefix,
        used_text: fmt::format_bytes(used, unit),
        suffix,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::UnitMode;

    const GIB: u64 = 1024 * 1024 * 1024;

    /// BUG-002 核心：子目录扫描时「剩余」必须 = 卷剩余，**不是** total − 本次扫描大小。
    #[test]
    fn subdir_scan_free_uses_volume_free_not_scan_size() {
        let total = 150 * GIB;
        let volume_used = 71 * GIB + 600 * 1024 * 1024; // ≈71.6 GB
        let scan_size = 566 * 1024 * 1024; // 566 MB（%TEMP% 子树）

        let st = result_status(
            "C:\\Users\\user\\AppData\\Local\\Temp",
            false,
            scan_size,
            Some(volume_used),
            Some(total),
            UnitMode::Auto,
        );

        let expected_free = fmt::format_bytes(total - volume_used, UnitMode::Auto);
        let wrong_free = fmt::format_bytes(total - scan_size, UnitMode::Auto);

        assert_eq!(st.suffix, format!(" / 剩余 {expected_free}"));
        assert_ne!(st.suffix, format!(" / 剩余 {wrong_free}"), "不得用 total − scan_size");
        // 左半段标明是「本次扫描」，数值是子树大小，不会误导成整卷已用。
        assert!(st.prefix.contains("本次扫描"), "prefix={}", st.prefix);
        assert!(!st.prefix.contains("已用"), "子目录不应写「已用」：{}", st.prefix);
        assert_eq!(st.used_text, fmt::format_bytes(scan_size, UnitMode::Auto));
        // 复盘 BUG 报告的对比：虚高 ≈71 GB → 两者明显不同
        assert_ne!(expected_free, wrong_free);
    }

    /// 卷根扫描：用卷权威已用值，剩余 = 卷剩余（口径与子目录一致）。
    #[test]
    fn volume_root_scan_uses_authoritative_used() {
        let total = 150 * GIB;
        let volume_used = 71 * GIB + 600 * 1024 * 1024;
        let scan_size = 80 * GIB; // 扫描口径与卷口径不同（目录枚举偏大）

        let st = result_status("C:\\", true, scan_size, Some(volume_used), Some(total), UnitMode::Gb);

        assert!(st.prefix.ends_with("已用 "), "prefix={}", st.prefix);
        assert!(!st.prefix.contains("本次扫描"));
        assert_eq!(st.used_text, fmt::format_bytes(volume_used, UnitMode::Gb));
        assert_eq!(
            st.suffix,
            format!(" / 剩余 {}", fmt::format_bytes(total - volume_used, UnitMode::Gb))
        );
    }

    /// 卷信息缺失时：子目录不显示「剩余」（不编造），卷根退回「总 − 扫描大小」的旧口径。
    #[test]
    fn missing_volume_info_never_fabricates_free_space() {
        let subdir = result_status("C:\\Temp", false, 566 * 1024 * 1024, None, None, UnitMode::Auto);
        assert_eq!(subdir.suffix, "", "拿不到卷信息时子目录不得显示剩余");
        assert!(subdir.prefix.contains("本次扫描"));

        let root = result_status("C:\\", true, 80 * GIB, None, Some(150 * GIB), UnitMode::Auto);
        assert_eq!(
            root.suffix,
            format!(" / 剩余 {}", fmt::format_bytes(70 * GIB, UnitMode::Auto)),
            "卷根且缺卷已用时按旧口径估算"
        );

        // 有总量但没有卷已用、且是子目录 → 仍不显示（不能用子树大小推）
        let subdir2 = result_status("C:\\Temp", false, 566 * 1024 * 1024, None, Some(150 * GIB), UnitMode::Auto);
        assert_eq!(subdir2.suffix, "");
    }

    /// 尾反斜杠与盘符大小写不影响文案。
    #[test]
    fn label_trimming_and_case() {
        let st = result_status("d:\\Work\\", true, 1, Some(2), Some(10), UnitMode::Auto);
        assert_eq!(st.prefix, "d:\\Work 已用 ");
        let st2 = result_status("C:\\", true, 1, Some(2), Some(10), UnitMode::Auto);
        assert_eq!(st2.prefix, "C: 已用 ");
    }

    /// task-19：「已处理 N 项」必须取 `items_done`（真实条目数），不能取 `entries_done`。
    ///
    /// 回归背景：首扫 `C:` 时 `entries_done` 是「已完成顶层目录数」（只有 15 个），
    /// 用户看到「已处理 11 项」，而真实条目数已是二十三万级。
    #[test]
    fn processed_count_reads_items_done() {
        let rt = crate::app::ScanRuntime {
            entries_done: 15,
            entries_total: None,
            items_done: 237_073,
            ..Default::default()
        };
        let text = scanning_text("C:\\", None, rt.items_done);
        assert!(text.contains("扫描中"), "应含扫描中：{text}");
        assert!(
            text.contains(&fmt::format_count(237_073)),
            "已处理数量必须是 items_done（237,073），实际：{text}"
        );
        assert!(
            !text.contains("已处理 15 项"),
            "不得再用 entries_done（顶层目录数 15）：{text}"
        );
        // 无分母阶段不能出现「/ 总数」这种假分母。
        assert!(!text.contains('/'), "无分母时不得出现「/ Y」：{text}");
        // 无比例：不出现百分比符号（用户要的是「有比例就画假百分比」，无比例则只报数量）。
        assert!(!text.contains('%'), "无比例时不应出现百分比：{text}");
        // 有分母时保留百分比（屏幕显示值），文案仍以 items_done 计数。
        let with_pct = scanning_text("C:\\Windows", Some(0.42), 237_073);
        assert!(with_pct.contains("42%"), "有分母时保留百分比：{with_pct}");
        assert!(with_pct.contains("237,073"), "计数口径不变：{with_pct}");
        // 用户要求的形态：「C: 扫描中 · 73% · 已处理 512,576 项」。
        assert_eq!(
            scanning_text("C:\\", Some(0.73), 512_576),
            "C: 扫描中 · 73% · 已处理 512,576 项",
            "状态栏文案形态必须与用户要求一致"
        );
        // 尚未处理任何条目时不显示「已处理 0 项」（避免一上来就是个 0）。
        assert!(!scanning_text("C:\\", None, 0).contains("已处理"));
    }

    /// S4-12：首页 / 扫描中不得出现「0 项已选」——那里根本没有可选行。
    #[test]
    fn non_result_states_hide_selection_count() {
        assert_eq!(
            selection_text(ViewState::Home, 0, 0, UnitMode::Auto),
            None,
            "首页不应显示选择计数"
        );
        assert_eq!(
            selection_text(ViewState::Scanning, 3, 4096, UnitMode::Auto),
            None,
            "扫描中不应显示选择计数"
        );
    }

    /// S4-12：结果态空选择显示「0 项已选」，有选择时附带合计容量。
    #[test]
    fn result_state_shows_selection_count() {
        assert_eq!(
            selection_text(ViewState::Result, 0, 0, UnitMode::Auto).as_deref(),
            Some("0 项已选")
        );
        let text = selection_text(ViewState::Result, 3, 3 * 1024 * 1024, UnitMode::Mb)
            .expect("结果态必须有文本");
        assert!(text.starts_with("3 项已选 · "), "实际：{text}");
        assert!(
            text.ends_with(&fmt::format_bytes(3 * 1024 * 1024, UnitMode::Mb)),
            "应附带合计容量：{text}"
        );
    }

    /// S4-31：取消扫描后必须显示独立「已停止」，不被回退原因覆盖。
    #[test]
    fn cancelled_summary_shows_stopped_without_reason() {
        let text = result_summary_text(
            true,
            Some(2400),
            684_231,
            18,
            Some("非 NTFS，回退到目录枚举"),
        );
        assert!(text.starts_with("已停止"), "取消文案必须以「已停止」开头：{text}");
        assert!(
            !text.contains("回退到目录枚举"),
            "取消时不得被回退原因覆盖：{text}"
        );
        assert!(text.contains("部分结果"), "仍要说明保留了部分结果：{text}");
        assert!(text.contains("684,231 文件"), "应带上已统计文件数：{text}");
        assert!(text.contains("2.4 s"), "应带上耗时：{text}");
    }

    /// S4-31：连部分结果都没有时，仍然要有独立的「已停止」。
    #[test]
    fn cancelled_summary_without_partial_result_still_says_stopped() {
        let text = result_summary_text(true, None, 0, 0, Some("回退到目录枚举"));
        assert_eq!(text, "已停止（部分结果）", "实际：{text}");
    }

    /// S4-31 回归：正常完成时摘要格式不变（含跳过数与启动原因）。
    #[test]
    fn completed_summary_keeps_skipped_and_reason() {
        let text = result_summary_text(false, Some(2400), 1000, 18, Some("MFT 快扫"));
        assert!(text.starts_with("扫描 2.4 s"), "实际：{text}");
        assert!(text.contains("1,000 文件"), "实际：{text}");
        assert!(text.contains("跳过 18 项"), "实际：{text}");
        assert!(text.ends_with(" · MFT 快扫"), "正常完成仍保留原因：{text}");
        assert_eq!(result_summary_text(false, None, 0, 0, None), "");
    }
}
