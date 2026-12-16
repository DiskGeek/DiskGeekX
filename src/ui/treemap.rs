//! Treemap：squarify 布局 + 面包屑 + 选中联动。
//!
//! 布局：#chart / #crumb（`squarify()` / `worst()` / `renderChart()` / `renderCrumb()`）。

use egui::{Align2, Id, Rect, Rounding, Sense, Stroke, Vec2};

use crate::export::fmt;
use crate::ui::{theme, SpaceLensApp};
use crate::ui::theme::RADIUS_TILE;

/// 单个方块：`None` 表示聚合出的「其他」块。
struct Tile {
    idx: Option<u32>,
    name: String,
    size: u64,
    is_rest: bool,
    rect: Rect,
}

/// 绘制右侧 Treemap（含 30px 面包屑栏）。
pub fn show(app: &mut SpaceLensApp, ui: &mut egui::Ui) {
    let full = ui.max_rect();
    ui.painter()
        .rect_filled(full, Rounding::ZERO, theme::CHART_BG);
    // 图表是浅色界面里的一块「深色面」，光靠明暗跳变会让边界发虚
    // （评审：浅色主题保留深色图表面，但需要 1px `border_strong` 分隔）。
    // 这里只描边不改圆角：图表面沿用既有的「整块面板」形态，瓦片仍是 `RADIUS_TILE`。
    ui.painter().rect_stroke(
        full.shrink(0.5),
        Rounding::ZERO,
        Stroke::new(1.0_f32, theme::border_strong()),
    );

    let head = Rect::from_min_size(full.min, Vec2::new(full.width(), theme::TABLE_HEAD_H));
    ui.painter()
        .rect_filled(head, Rounding::ZERO, theme::CHART_HEAD_BG);
    theme::hline(
        ui.painter(),
        head.left()..=head.right(),
        head.bottom() - 0.5,
        theme::CHART_HEAD_BORDER,
    );
    breadcrumb(app, ui, head);

    let chart = Rect::from_min_max(
        egui::pos2(full.left(), head.bottom()),
        egui::pos2(full.right(), full.bottom()),
    );
    if chart.width() < 10.0 || chart.height() < 10.0 {
        return;
    }

    let Some(tree) = app.state.tree.as_ref() else {
        empty_tip(ui, chart, crate::i18n::t(crate::i18n::Key::NoSubitems));
        return;
    };
    let root = app.ui.view_root_index(tree);
    let filter = crate::ui::filter::Filter::parse(&app.ui.filter);

    // 方块列表：纯计算（含「独立文件」聚合与「其他」收纳），见 `build_items`。
    let items = build_items(tree, root, &filter);
    if items.is_empty() {
        empty_tip(ui, chart, crate::i18n::t(crate::i18n::Key::NoSubitems));
        return;
    }

    let values: Vec<f64> = items.iter().map(|it| it.2 as f64).collect();
    let mut placed = Vec::new();
    squarify(&values, chart.left(), chart.top(), chart.width(), chart.height(), &mut placed);

    let tiles: Vec<Tile> = placed
        .into_iter()
        .map(|(i, rect)| Tile {
            idx: items[i].0,
            name: items[i].1.clone(),
            size: items[i].2,
            is_rest: items[i].3,
            rect,
        })
        .collect();

    // 每个块都画一次，选中项只是多一层高亮。
    //
    // 旧实现把「选中块」跳过后再单独画一次（原型单选用 `z-index:2`）；多选后
    // 所有块都算选中 → 全部被跳过 → 图表整片空白（2026-11-19 修复）。
    let mut clicked: Option<u64> = None;
    let mut drilled: Option<u32> = None;
    let mut context: Option<(u64, egui::Pos2)> = None;
    // 面积占比的最大值：用于判定「哪一块用强调蓝」。
    //
    // 为什么按排名而不是固定阈值：设计稿里鲜蓝**只给最大那一块**（实测占图 23.9%），
    // 其余三档深色各 16~18%。用固定阈值试过两次都不稳——
    // 阈值 15% 时鲜蓝涨到 40.8%（太大），收紧到 25% 时又因为最大块恰好 24.8% 变成 0%。
    // 按「是不是最大块」判定，无论数据分布如何都稳定符合设计稿。
    let chart_area = (chart.width() * chart.height()).max(1.0) as f64;
    let max_share = tiles
        .iter()
        .filter(|t| !t.is_rest)
        .map(|t| {
            let r = tile_rect(t);
            (r.width() * r.height()) as f64 / chart_area
        })
        .fold(0.0_f64, f64::max);
    for (i, tile) in tiles.iter().enumerate() {
        let selected = tile
            .idx
            .is_some_and(|c| app.ui.is_selected(tree.entries[c as usize].id));
        let r = tile_rect(tile);
        let resp = ui.interact(r, Id::new(("spacelens-tile", tile_key(tile, i))), Sense::click());
        draw_tile(
            ui,
            app,
            tile,
            i,
            chart,
            max_share,
            resp.hovered(),
            selected,
            tile_label_dim(tile, tree),
        );
        // 瓦片标签会被省略成单行前缀（窄块更短），完整名称 + 大小一律放 tooltip，
        // 保证「看到的是省略版、悬停能拿到全量」。
        let tooltip = format!(
            "{} · {}",
            tile.name.replace('\\', ""),
            fmt::format_bytes(tile.size, app.ui.unit)
        );
        let resp = resp.on_hover_text(tooltip);
        collect_tile_interaction(&resp, tile, tree, &mut clicked, &mut drilled, &mut context);
    }

    if let Some(id) = clicked {
        if let Some(tree) = app.state.tree.as_ref() {
            app.ui.select_only(tree, id);
        }
    }
    if let Some(idx) = drilled {
        app.drill_to(idx);
    }
    if let Some((id, pos)) = context {
        // Windows 行为：右键未选中项先单选，已选中项保留多选。
        if !app.ui.is_selected(id) {
            if let Some(tree) = app.state.tree.as_ref() {
                app.ui.select_only(tree, id);
            }
        } else {
            app.ui.selected = Some(id);
        }
        // 与表格右键一致：使用同一个应用内菜单（含删除/原生 Shell 命令入口）。
        app.ui.menu.open_context(pos, Some(id));
    }
}

/// 收集方块上的交互：单击选中、双击钻取、右键菜单（原型 `tile.onclick/ondblclick/oncontextmenu`）。
fn collect_tile_interaction(
    resp: &egui::Response,
    tile: &Tile,
    tree: &crate::model::Tree,
    clicked: &mut Option<u64>,
    drilled: &mut Option<u32>,
    context: &mut Option<(u64, egui::Pos2)>,
) {
    let Some(idx) = tile.idx else {
        return;
    };
    let id = tree.entries[idx as usize].id;
    if resp.clicked() {
        *clicked = Some(id);
    }
    if resp.secondary_clicked() {
        if let Some(pos) = resp.interact_pointer_pos() {
            *context = Some((id, pos));
        }
    }
    // 原型 `drill()` 对文件与空目录直接返回。
    if resp.double_clicked()
        && tree.entries[idx as usize].is_dir()
        && !tree.children[idx as usize].is_empty()
    {
        *drilled = Some(idx);
    }
}

/// 方块命中 id：真实节点用其下标，「其他」块用固定值。
fn tile_key(tile: &Tile, index: usize) -> i64 {
    match tile.idx {
        Some(idx) => idx as i64,
        None => -(index as i64) - 1,
    }
}

/// 方块外框（原型：`width = max(0, w-1)`、`height = max(0, h-1)`，只留右/下 1px 间隙）。
fn tile_rect(tile: &Tile) -> Rect {
    Rect::from_min_size(
        tile.rect.min,
        Vec2::new(
            (tile.rect.width() - 1.0).max(0.0),
            (tile.rect.height() - 1.0).max(0.0),
        ),
    )
}

fn empty_tip(ui: &mut egui::Ui, rect: Rect, text: &str) {
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        text,
        theme::body(12.5),
        theme::CHART_EMPTY_TEXT,
    );
}

/// 面包屑（`.crumb`：11.5px，项 padding 1 5，分隔符 `›` #B5B5B5，当前项 #222 加粗），
/// 右侧固定提示「双击方块钻取」（#9A9A9A）。点击祖先项可回退钻取层级。
fn breadcrumb(app: &mut SpaceLensApp, ui: &mut egui::Ui, head: Rect) {
    let Some(tree) = app.state.tree.as_ref() else {
        return;
    };
    let painter = ui.painter();
    let cy = head.center().y;

    painter.text(
        egui::pos2(head.right() - 10.0, cy),
        Align2::RIGHT_CENTER,
        crate::i18n::t(crate::i18n::Key::DrillHint),
        theme::body(theme::FS_SMALL),
        theme::CHART_EMPTY_TEXT,
    );

    // 从根到当前钻取目标的链。
    let root = app.ui.view_root_index(tree);
    let mut chain = vec![root];
    let mut cur = root;
    while let Some(p) = tree.entries[cur as usize].parent {
        chain.push(p);
        cur = p;
    }
    chain.reverse();

    let mut x = head.left() + 10.0;
    let mut crumb_clicked: Option<u32> = None;
    for (i, &idx) in chain.iter().enumerate() {
        let last = i + 1 == chain.len();
        let label = tree.entries[idx as usize].name.replace('\\', "");
        let font = if last {
            theme::semi(theme::FS_SMALL)
        } else {
            theme::body(theme::FS_SMALL)
        };
        let color = if last {
            theme::CHART_TEXT
        } else {
            theme::CHART_TEXT_2
        };
        let text_w = theme::measure(painter, &label, &font);
        let item = Rect::from_min_size(
            egui::pos2(x, head.top() + 4.0),
            Vec2::new(text_w + 10.0, head.height() - 8.0),
        );
        // 当前项不可点（原型 `cur` 无 data-key 之外的跳转语义，但点击自身是空操作）。
        let resp = if last {
            None
        } else {
            Some(ui.interact(item, Id::new(("spacelens-crumb", idx)), Sense::click()))
        };
        if resp.as_ref().is_some_and(|r| r.hovered()) {
            ui.painter().rect_filled(
                item,
                Rounding::same(3.0),
                theme::chart_overlay(),
            );
        }
        if resp.as_ref().is_some_and(|r| r.clicked()) {
            crumb_clicked = Some(idx);
        }
        painter.text(
            egui::pos2(item.left() + 5.0, cy),
            Align2::LEFT_CENTER,
            &label,
            font,
            color,
        );
        x = item.right() + 3.0;
        if !last {
            painter.text(
                egui::pos2(x, cy),
                Align2::LEFT_CENTER,
                "›",
                theme::body(theme::FS_SMALL),
                theme::CHART_SEP,
            );
            x += theme::measure(painter, "›", &theme::body(theme::FS_SMALL)) + 3.0;
        }
        if x > head.right() - 120.0 {
            break;
        }
    }
    if let Some(idx) = crumb_clicked {
        // 面包屑回退同样走 drill_to：右图换根 + 左树展开完整路径并选中。
        app.drill_to(idx);
    }
}

/// A15：方块的**标签**是否淡化。
///
/// 只看标签对应的节点自身是否隐藏（与表格行同一口径 [`crate::ui::table::is_dimmed`]）；
/// 「其他」聚合块 `idx=None` 不是真实条目，永不淡化。
fn tile_label_dim(tile: &Tile, tree: &crate::model::Tree) -> bool {
    tile.idx
        .and_then(|c| tree.entries.get(c as usize))
        .is_some_and(crate::ui::table::is_dimmed)
}

/// 画一个方块（原型 `renderChart()` 的着色与标签规则）。
///
/// `max_share`：本次绘制里**最大非聚合块**的面积占比，用来判定强调色归属。
#[allow(clippy::too_many_arguments)]
fn draw_tile(
    ui: &mut egui::Ui,
    app: &SpaceLensApp,
    tile: &Tile,
    index: usize,
    chart: Rect,
    max_share: f64,
    hovered: bool,
    selected: bool,
    dim: bool,
) {
    let r = tile_rect(tile);
    if r.width() <= 0.0 {
        return;
    }
    let area = (r.width() * r.height()) as f64;
    let full = (chart.width() * chart.height()).max(1.0) as f64;
    // 块的**面积占比**（0..1）。注意不是边长占比：
    // 用 sqrt 会压缩动态范围（面积 25% → 边长 0.5），几乎没块能跨过阈值。
    let area_share = (area / full).clamp(0.0, 1.0);
    // 设计稿色板：**最大块用鲜亮靛蓝，其余按占比走深色阶梯**。
    //
    // 为什么按排名而不按固定阈值（两次实测都失败）：
    //   - 阈值 15% → 鲜蓝覆盖 40.8%，比设计稿（23.9%）明显更亮、更花；
    //   - 阈值 25% → 最大块恰好 24.8%，鲜蓝变成 0%。
    // 按「是否等于本图最大占比」判定，与数据分布无关，稳定复现设计稿观感。
    let is_top = !tile.is_rest && (area_share - max_share).abs() < 1e-9;
    let mut color = if tile.is_rest {
        // 「独立文件」聚合块用中性灰，避免和真实分类块混淆。
        theme::TILE_REST
    } else if is_top {
        theme::TILE_ACCENT
    } else if area_share >= 0.10 {
        theme::TILE_MID
    } else if area_share >= 0.03 {
        theme::TILE_SMALL
    } else {
        theme::TILE_DIM
    };
    // 同一档内的相邻块做极轻的明暗抖动，避免大色块完全平（设计稿里每一块仍有细微差异）。
    if !tile.is_rest && !is_top && index % 2 == 1 {
        color = theme::lighten(color, 0.06);
    }
    // `.tile:hover{filter:brightness(1.1)}`
    if hovered {
        color = theme::lighten(color, 0.1);
    }
    let painter = ui.painter();
    painter.rect_filled(r, Rounding::same(RADIUS_TILE), color);

    if selected {
        // `.tile.sel{outline:2px solid #fff;box-shadow:0 0 0 2px accent}`
        painter.rect_stroke(
            r.expand(2.0),
            Rounding::same(RADIUS_TILE + 2.0),
            Stroke::new(2.0_f32, theme::accent()),
        );
        painter.rect_stroke(
            r,
            Rounding::same(RADIUS_TILE),
            Stroke::new(2.0_f32, theme::chart_sel_ring()),
        );
    }

    // 标签：`w>62 && h>26` 才画，11px 白字 + 1px 深色投影。
    if r.width() > 62.0 && r.height() > 26.0 {
        let full_label = format!(
            "{} · {}",
            tile.name.replace('\\', ""),
            fmt::format_bytes(tile.size, app.ui.unit)
        );
        // 原型 `.tl{padding:4px 5px;line-height:1.25}`：可用宽度 =
        // 标签宽 - outline 2px - padding 10px，因此 egui 的字号按 11 / 12.5 取。
        let font = theme::body(11.0);
        // 窄瓦片：**按测量省略**成单行 + `…`，不再多行折叠。
        //
        // 多行折叠（原来 `max_rows = 3`）在窄块里会把名字拆成两三个字符一行，
        // 出现「无省略号的词中断行」，比截断更难读。完整名称与大小走 tooltip
        // （`show()` 里 `on_hover_text`），所以这里只负责「能读到一个前缀」。
        let avail = (r.width() - 12.0).max(0.0);
        let label = elide_to_width_with(&full_label, avail, |s| theme::measure(painter, s, &font));
        // A15：隐藏项的标签文字淡化；「其他」聚合块（idx=None）不淡化。
        //
        // 关键（task-14 修复）：标签是**白字画在深色方块上**，必须相对**方块自身底色**淡化。
        // 若用 `theme::dimmed(WHITE)`（向白底 SURFACE 混合），白色不变 → 淡化是 no-op
        // （真机取色：普通块 255 vs 隐藏块 254，差 1，视觉无差别）。
        // `color` 已含 hover 提亮，直接用它与标签色混合，隐藏块标签最亮值会降到 ~180。
        let label_color = if dim {
            theme::dimmed_over(theme::TILE_LABEL, color)
        } else {
            theme::TILE_LABEL
        };
        let mut job = egui::text::LayoutJob::single_section(
            label.clone(),
            egui::TextFormat {
                font_id: font.clone(),
                color: label_color,
                ..Default::default()
            },
        );
        job.wrap.max_width = avail;
        job.wrap.max_rows = 1;
        let galley = painter.layout_job(job);

        let mut shadow_job = egui::text::LayoutJob::single_section(
            label,
            egui::TextFormat {
                font_id: font,
                color: label_color,
                ..Default::default()
            },
        );
        shadow_job.wrap.max_width = avail;
        shadow_job.wrap.max_rows = 1;
        let shadow_galley = painter.layout_job(shadow_job);

        let pos = egui::pos2(r.left() + 7.0, r.top() + 4.0);
        painter.galley(
            pos + Vec2::new(1.0, 1.0),
            shadow_galley,
            theme::tile_label_shadow(),
        );
        painter.galley(pos, galley, label_color);
    }
}

/// 单行省略：把 `text` 截到 `max_w` 内，超出部分用 `…` 收尾。
///
/// 传 `measure` 而不是 `Painter`，是为了能用一个「等宽假字体」在单测里验证边界
/// （真字体度量需要完整 egui 上下文，测试里没法稳定复现）。
///
/// 与 `LayoutJob::wrap.max_rows` 的区别：这里**先按测量截断**再排版，
/// 保证输出一定是「单行 + 省略号」，不会出现中途断词的多行。
fn elide_to_width_with(text: &str, max_w: f32, measure: impl Fn(&str) -> f32) -> String {
    const ELLIPSIS: &str = "…";
    if max_w <= 0.0 {
        return String::new();
    }
    if measure(text) <= max_w {
        return text.to_owned();
    }
    if measure(ELLIPSIS) > max_w {
        return String::new();
    }
    let chars: Vec<char> = text.chars().collect();
    let (mut lo, mut hi) = (0usize, chars.len());
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        let mut cand: String = chars[..mid].iter().collect();
        cand.push_str(ELLIPSIS);
        if measure(&cand) <= max_w {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    let mut out: String = chars[..lo].iter().collect();
    out.push_str(ELLIPSIS);
    out
}

// ---------- squarify（原型 765–815 行移植） ----------

fn squarify(
    items: &[f64],
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    out: &mut Vec<(usize, Rect)>,
) {
    let total: f64 = items.iter().sum();
    if total <= 0.0 || w <= 0.0 || h <= 0.0 {
        return;
    }
    let scale = (w as f64 * h as f64) / total;
    let areas: Vec<f64> = items.iter().map(|v| v * scale).collect();
    let (mut x, mut y, mut w, mut h) = (x, y, w, h);
    let mut idx = 0usize;
    while idx < areas.len() {
        let wide = w >= h;
        let side = if wide { h } else { w } as f64;
        if side <= 0.5 {
            break;
        }
        let mut row: Vec<usize> = Vec::new();
        let mut sum = 0.0f64;
        let mut best = f64::INFINITY;
        let mut j = idx;
        while j < areas.len() {
            row.push(j);
            let cand: Vec<f64> = row.iter().map(|&k| areas[k]).collect();
            let wst = worst(&cand, side);
            if wst <= best {
                best = wst;
                sum += areas[j];
                j += 1;
            } else {
                row.pop();
                break;
            }
        }
        if row.is_empty() {
            break;
        }
        if wide {
            let rw = ((sum / h as f64).min(w as f64)) as f32;
            let mut yy = y;
            for &k in &row {
                let ih = if rw > 0.0 {
                    (areas[k] / rw as f64) as f32
                } else {
                    0.0
                };
                out.push((k, Rect::from_min_size(egui::pos2(x, yy), Vec2::new(rw, ih))));
                yy += ih;
            }
            x += rw;
            w -= rw;
        } else {
            let rh = ((sum / w as f64).min(h as f64)) as f32;
            let mut xx = x;
            for &k in &row {
                let iw = if rh > 0.0 {
                    (areas[k] / rh as f64) as f32
                } else {
                    0.0
                };
                out.push((k, Rect::from_min_size(egui::pos2(xx, y), Vec2::new(iw, rh))));
                xx += iw;
            }
            y += rh;
            h -= rh;
        }
        idx = j;
    }
}

fn worst(areas: &[f64], side: f64) -> f64 {
    let sum: f64 = areas.iter().sum();
    let t = sum / side;
    let mut w = 0.0f64;
    for &a in areas {
        let len = a / t;
        if len <= 0.0 {
            continue;
        }
        w = w.max((t / len).max(len / t));
    }
    w
}

#[cfg(test)]
mod build_items_tests {
    use super::*;

    #[test]
    fn squarify_covers_the_rect() {
        let items = vec![40.0, 30.0, 20.0, 10.0];
        let mut out = Vec::new();
        squarify(&items, 0.0, 0.0, 400.0, 200.0, &mut out);
        assert_eq!(out.len(), 4);
        for (_, r) in &out {
            assert!(r.width() > 0.0 && r.height() > 0.0);
            assert!(r.left() >= -0.01 && r.top() >= -0.01);
            assert!(r.right() <= 400.01 && r.bottom() <= 200.01);
        }
    }

    #[test]
    fn worst_is_one_for_perfect_squares() {
        // 一个面积为 side² 的方块，长宽比应为 1。
        assert!((worst(&[100.0], 10.0) - 1.0).abs() < 1e-9);
    }
}

/// treemap 方块上限（超出部分归入「其他」块）。
const LIMIT: usize = 60;

/// 计算当前视图的方块列表：`(条目下标, 名字, 大小, 是否「其他」)`。
///
/// - 下标为 `None` 表示聚合块：未筛选时是「独立文件（N 个）」，或末尾的「其他」。
/// - 性能：**一次遍历 + 只选前 60 大**（`select_nth_unstable_by`，O(n)），
///   避免对十几万个子项反复全排序；名字只为最终前 60 项构造。
///   早期实现每帧对全部子项做两遍全排序并克隆全部名字，下钻大目录时会卡。
pub(crate) fn build_items(
    tree: &crate::model::Tree,
    root: u32,
    filter: &crate::ui::filter::Filter,
) -> Vec<(Option<u32>, String, u64, bool)> {
    let filtering = filter.is_active();
    let mut cands: Vec<(Option<u32>, u64)> = Vec::new();
    let mut total: u64 = 0;
    let mut files_n: usize = 0;
    let mut files_sum: u64 = 0;
    let mut has_dirs = false;
    for &c in &tree.children[root as usize] {
        let e = &tree.entries[c as usize];
        if filtering && !filter.matches_name(&e.name) {
            continue;
        }
        if e.is_dir() {
            has_dirs = true;
            cands.push((Some(c), e.size));
            total = total.saturating_add(e.size);
        } else if filtering {
            cands.push((Some(c), e.size));
            total = total.saturating_add(e.size);
        } else {
            files_n += 1;
            files_sum = files_sum.saturating_add(e.size);
        }
    }
    // 聚合成「独立文件」块：同一规则——只有同级**确实有子目录**时才聚合；
    // 全是文件时直接逐个显示（2026-11-18 用户反馈）。
    if !filtering && has_dirs && files_n > 0 {
        cands.push((None, files_sum));
        total = total.saturating_add(files_sum);
    } else if files_n > 0 {
        for &c in &tree.children[root as usize] {
            let e = &tree.entries[c as usize];
            if !e.is_dir() {
                cands.push((Some(c), e.size));
                total = total.saturating_add(e.size);
            }
        }
    }
    if cands.is_empty() {
        return Vec::new();
    }
    let limit = LIMIT.min(cands.len());
    if cands.len() > limit {
        cands.select_nth_unstable_by(limit - 1, |a, b| b.1.cmp(&a.1));
        cands.truncate(limit);
    }
    cands.sort_by(|a, b| b.1.cmp(&a.1));
    let shown: u64 = cands.iter().map(|c| c.1).sum();
    let mut items: Vec<(Option<u32>, String, u64, bool)> = cands
        .into_iter()
        .map(|(idx, size)| match idx {
            Some(c) => (Some(c), tree.entries[c as usize].name.clone(), size, false),
            None => (None, crate::tf!(crate::i18n::Key::LooseFiles, files = files_n), size, false),
        })
        .collect();
    let rest = total.saturating_sub(shown);
    if rest > 0 {
        items.push((None, "其他".to_string(), rest, true));
    }
    items
}

#[cfg(test)]
mod tests {
    use super::build_items;
    use super::elide_to_width_with;
    use super::tile_label_dim;
    use super::Tile;
    use crate::model::{attrs, Entry, Tree};
    use egui::{Rect, Vec2};

    fn node(id: u64, parent: Option<u32>, name: &str, size: u64, dir: bool) -> Entry {
        Entry {
            id,
            parent,
            name: name.to_string(),
            size,
            alloc: size,
            files: if dir { 0 } else { 1 },
            mtime: 0,
            attrs: if dir { attrs::DIR } else { 0 },
        }
    }

    fn small() -> Tree {
        let mut t = Tree {
            entries: vec![
                node(1, None, "C:\\", 0, true),
                node(2, Some(0), "A", 30, true),
                node(3, Some(0), "B", 10, true),
                node(4, Some(0), "f1.bin", 5, false),
                node(5, Some(0), "f2.bin", 7, false),
            ],
            children: Vec::new(),
            root_label: "C:\\".into(),
            ..Default::default()
        };
        t.build_children();
        t
    }

    /// 未筛选：目录 + 一个「独立文件」聚合块（大小 = 5+7）。
    #[test]
    fn aggregates_loose_files() {
        let t = small();
        let items = build_items(&t, 0, &crate::ui::filter::Filter::parse(""));
        assert_eq!(items.len(), 3, "两个目录 + 独立文件块");
        let loose = items
            .iter()
            .find(|it| it.0.is_none())
            .expect("应有独立文件块");
        assert_eq!(loose.2, 12);
        assert!(loose.1.contains("独立文件"), "名字：{}", loose.1);
        // 按大小降序：A(30)、B(10)、独立文件(12) → 实际 A, 独立文件, B
        assert_eq!(items[0].2, 30);
        assert_eq!(items[1].2, 12);
        assert_eq!(items[2].2, 10);
    }

    /// 筛选态：不聚合，文件单独出现。
    #[test]
    fn filtering_disables_aggregation() {
        let t = small();
        let items = build_items(&t, 0, &crate::ui::filter::Filter::parse("f1"));
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].0, Some(3));
    }

    /// 通配符筛选：只给出命中的文件块（不聚合）。
    #[test]
    fn glob_filter_only_matching_items() {
        let t = small();
        let items = build_items(&t, 0, &crate::ui::filter::Filter::parse("*.bin"));
        assert_eq!(items.len(), 2, "{items:?}");
        assert!(items.iter().all(|it| it.0.is_some()));
    }

    /// 扩展名简写与通配符等价。
    #[test]
    fn ext_shorthand_matches_glob() {
        let t = small();
        let a = build_items(&t, 0, &crate::ui::filter::Filter::parse(".bin"));
        let b = build_items(&t, 0, &crate::ui::filter::Filter::parse("*.bin"));
        assert_eq!(a.len(), b.len());
        assert_eq!(a.len(), 2);
    }
    /// 只有文件、没有子目录时：不聚合，文件各自成块。
    #[test]
    fn no_loose_block_when_only_files() {
        let mut t = Tree {
            entries: vec![
                node(1, None, "C:\\", 0, true),
                node(2, Some(0), "a.bin", 5, false),
                node(3, Some(0), "b.bin", 7, false),
            ],
            children: Vec::new(),
            root_label: "C:\\".into(),
            ..Default::default()
        };
        t.build_children();
        let items = build_items(&t, 0, &crate::ui::filter::Filter::parse(""));
        assert_eq!(items.len(), 2, "两个文件应各自成块");
        assert!(
            items.iter().all(|it| it.0.is_some()),
            "全是文件时不应出现聚合块：{items:?}"
        );
    }

    /// 超过上限时产生「其他」块，且总量守恒。
    #[test]
    fn rest_block_conserves_total() {
        let mut entries = vec![node(1, None, "C:\\", 0, true)];
        for i in 0..100u64 {
            entries.push(node(10 + i, Some(0), &format!("d{i}"), 1000 - i, true));
        }
        let mut t = Tree {
            entries,
            children: Vec::new(),
            root_label: "C:\\".into(),
            ..Default::default()
        };
        t.build_children();
        let items = build_items(&t, 0, &crate::ui::filter::Filter::parse(""));
        assert!(items.len() <= 61, "最多 60 项 + 其他");
        let rest: u64 = items.iter().filter(|it| it.3).map(|it| it.2).sum();
        let shown: u64 = items.iter().filter(|it| !it.3).map(|it| it.2).sum();
        let total: u64 = (0..100u64).map(|i| 1000 - i).sum();
        assert_eq!(shown + rest, total, "「其他」必须补齐总量");
    }

    /// A15：聚合块（`idx=None`，「其他」/「N 个独立文件」）的标签**永不淡化**——
    /// 它不是某个真实条目，没有可继承的隐藏属性。
    #[test]
    fn aggregate_tiles_are_never_dimmed() {
        let tree = small();
        let items = build_items(&tree, 0, &crate::ui::filter::Filter::parse(""));
        let rest = items
            .iter()
            .find(|it| it.0.is_none())
            .expect("应有聚合块");
        let tile = Tile {
            idx: rest.0,
            name: rest.1.clone(),
            size: rest.2,
            is_rest: rest.3,
            rect: Rect::from_min_size(egui::pos2(0.0, 0.0), Vec2::new(200.0, 80.0)),
        };
        assert!(!tile_label_dim(&tile, &tree), "聚合块标签不应淡化");

        // 对照：隐藏的真实条目块会淡化。
        let mut hidden_tree = tree;
        hidden_tree.entries[0].attrs |= attrs::HIDDEN;
        let hidden_tile = Tile {
            idx: Some(0),
            name: "C:\\".into(),
            size: 0,
            is_rest: false,
            rect: tile.rect,
        };
        assert!(
            tile_label_dim(&hidden_tile, &hidden_tree),
            "隐藏条目的标签应淡化"
        );
    }

    /// 窄瓦片标签：按测量截断 + `…`，单行，绝不中途断词。
    ///
    /// 用「每字符 10px」的假度量，避免测试依赖真实字体（真字体度量需要完整 egui 上下文）。
    #[test]
    fn elide_cuts_at_measured_width_with_ellipsis() {
        let measure = |s: &str| s.chars().count() as f32 * 10.0;
        // 装得下 → 原样返回，不加省略号。
        assert_eq!(elide_to_width_with("abc", 30.0, measure), "abc");
        assert_eq!(elide_to_width_with("abc", 99.0, measure), "abc");
        // 装不下 → 单行 + 省略号，且总宽不超过可用宽度。
        let out = elide_to_width_with("abcdefgh", 45.0, measure);
        assert_eq!(out, "abc…", "实得 {out}");
        assert!(measure(&out) <= 45.0, "不得超过可用宽度：{out}");
        // 连省略号都放不下 → 空串（宁可什么都不画，也不画半个字）。
        assert_eq!(elide_to_width_with("abc", 5.0, measure), "");
        assert_eq!(elide_to_width_with("abc", 0.0, measure), "");
        // 中文按字符截断，不会拆出半个字符。
        assert_eq!(elide_to_width_with("扫描结果表格", 35.0, measure), "扫描…");
    }

    /// 性能基线：10 万个子项，构建方块列表必须很快（手动跑）。
    /// `cargo test --lib perf_build_items_100k -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn perf_build_items_100k() {
        let mut entries = vec![node(1, None, "C:\\", 0, true)];
        let mut id = 2u64;
        for i in 0..50_000u64 {
            entries.push(node(id, Some(0), &format!("d{i}"), i + 1, true));
            id += 1;
        }
        for i in 0..50_000u64 {
            entries.push(node(id, Some(0), &format!("f{i}.bin"), i + 1, false));
            id += 1;
        }
        let mut t = Tree {
            entries,
            children: Vec::new(),
            root_label: "C:\\".into(),
            ..Default::default()
        };
        t.build_children();
        let t0 = std::time::Instant::now();
        let items = build_items(&t, 0, &crate::ui::filter::Filter::parse(""));
        let el = t0.elapsed();
        println!("items={} cost={:?}", items.len(), el);
        assert!(el.as_millis() < 20, "build_items 过慢：{el:?}");
    }
}
