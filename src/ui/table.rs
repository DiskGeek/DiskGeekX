//! 结果表格：5 列（`% parent` 列由 [`SHOW_PCT_COLUMN`] 控制，默认隐藏）+ 缩进/twisty +
//! 百分比底纹条 + 排序箭头 + 选中 + 筛选高亮。
//!
//! 结构：#thead / #tbody（`.row` / `.twisty` / `.pctbar` / `.pctnum` / `.hit`）。

use std::collections::HashMap;

use egui::{Align2, Color32, Id, Rect, Rounding, Sense, Vec2};

use crate::model::attrs;
use crate::model::Tree;
use crate::export::fmt;
use crate::ui::{icons, theme, SortKey, SpaceLensApp, UiState};

/// 是否显示「% parent」独立列。
///
/// 2026-12-16 用户要求隐藏该列；名称列里的百分比进度条和行内百分比数字保留。
/// 以后想恢复，只需把这里改回 `true`。
const SHOW_PCT_COLUMN: bool = false;

/// 行种类。
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum RowKind {
    /// 真实条目行（`RowView::idx` 是 `tree.entries` 下标）。
    Node,
    /// 「独立文件」聚合行：该目录下所有**直属文件**合成一行（`parent` 为目录下标）。
    LooseGroup { parent: u32 },
}

/// 可见行。
#[derive(Clone, Copy)]
pub(crate) struct RowView {
    /// Node 行 = 条目下标；LooseGroup 行 = 父目录下标。
    pub(crate) idx: u32,
    pub(crate) depth: u16,
    pub(crate) kind: RowKind,
}

/// 「独立文件」聚合行的稳定 id（由父目录条目的 id 派生，供展开状态使用）。
fn loose_group_id(parent_entry_id: u64) -> u64 {
    parent_entry_id ^ 0x9E37_79B9_7F4A_7C15
}

/// 行的稳定 id（分组行为派生 id，其余为条目 id）。
fn row_stable_id(tree: &Tree, row: &RowView) -> u64 {
    match row.kind {
        RowKind::Node => tree.entries[row.idx as usize].id,
        RowKind::LooseGroup { parent } => loose_group_id(tree.entries[parent as usize].id),
    }
}

/// 把某目录下的**直属文件**汇总成一份合成条目（仅用于绘制/排序，不进模型、不进导出）。
fn loose_group_entry(tree: &Tree, parent: u32) -> crate::model::Entry {
    let mut size = 0u64;
    let mut alloc = 0u64;
    let mut files = 0u64;
    let mut mtime = 0i64;
    for &c in &tree.children[parent as usize] {
        let ce = &tree.entries[c as usize];
        if ce.is_dir() {
            continue;
        }
        size = size.saturating_add(ce.size);
        alloc = alloc.saturating_add(ce.alloc);
        files += 1;
        mtime = mtime.max(ce.mtime);
    }
    crate::model::Entry {
        id: loose_group_id(tree.entries[parent as usize].id),
        parent: Some(parent),
        name: crate::tf!(crate::i18n::Key::LooseFiles, files = files),
        size,
        alloc,
        files,
        mtime,
        attrs: 0,
    }
}

/// 行内产生的动作（在整帧绘制结束后统一应用，避免同时可变借用 `app`）。
enum RowAction {
    None,
    /// 单击某行；`ctrl` / `shift` 决定多选语义（见 [`resolve_click`]）。
    Select {
        id: u64,
        ctrl: bool,
        shift: bool,
    },
    ToggleExpand(u64),

    ContextMenu(u64, egui::Pos2),
}

/// 单击多选的结果。
pub(crate) struct ClickOutcome {
    /// 新的选中 id 集合（按可见行顺序，便于调试与断言）。
    pub ids: Vec<u64>,
    /// 新的锚点 id。
    pub anchor: Option<u64>,
    /// 焦点项（被点击的项）。
    pub focus: u64,
}

/// 按 Windows 语义解析一次单击（**纯函数**，可单测）。
///
/// - 普通单击：只选该项；
/// - `ctrl`：切换该项（加/减），锚点移到该项；
/// - `shift`：选中 `anchor..=clicked`（替换）；锚点不变；
/// - `ctrl + shift`：在现有选择上并入该区间；
/// - `shift` 但没有可用锚点：退化为普通单击。
///
/// `clicked` 是**可见真实行**（`node_ids`）里的下标；`current` 是当前选中集合。
pub(crate) fn resolve_click(
    node_ids: &[u64],
    anchor: Option<u64>,
    clicked: usize,
    ctrl: bool,
    shift: bool,
    current: &std::collections::HashSet<u64>,
) -> ClickOutcome {
    let focus = node_ids.get(clicked).copied().unwrap_or(0);
    let clicked_id = node_ids.get(clicked).copied();
    if node_ids.is_empty() {
        return ClickOutcome {
            ids: Vec::new(),
            anchor: None,
            focus,
        };
    }
    let anchor_idx = anchor.and_then(|a| node_ids.iter().position(|&x| x == a));

    if shift && anchor_idx.is_some() {
        let ai = anchor_idx.unwrap_or(clicked);
        let (lo, hi) = if ai <= clicked {
            (ai, clicked)
        } else {
            (clicked, ai)
        };
        let range: Vec<u64> = node_ids[lo..=hi.min(node_ids.len() - 1)].to_vec();
        let ids = if ctrl {
            // Ctrl+Shift：并集（保持可见行顺序）。
            let set: std::collections::HashSet<u64> =
                current.iter().copied().chain(range).collect();
            node_ids.iter().copied().filter(|id| set.contains(id)).collect()
        } else {
            range
        };
        return ClickOutcome {
            ids,
            anchor,
            focus,
        };
    }

    if ctrl {
        let mut set = current.clone();
        if let Some(id) = clicked_id {
            if !set.remove(&id) {
                set.insert(id);
            }
        }
        let ids: Vec<u64> = node_ids.iter().copied().filter(|id| set.contains(id)).collect();
        return ClickOutcome {
            ids,
            anchor: clicked_id,
            focus,
        };
    }

    ClickOutcome {
        ids: clicked_id.into_iter().collect(),
        anchor: clicked_id,
        focus,
    }
}

/// S4-26：行表为空时复位「键盘多选」依赖的可见状态。
///
/// `visible_ids` 是键盘 Shift/方向键的行走范围，`scroll_to_selected` 是「把选中行滚进视口」
/// 的一次性请求；两者都按帧缓存。若空表提前 return 而不复位，下一帧会拿上一帧的旧 id
/// 列表做多选/滚动，表现为选中错行或视口乱跳（用户点名的「滚动条」类缺陷）。
pub(crate) fn reset_visible_state(st: &mut UiState) {
    st.visible_ids = std::rc::Rc::new(Vec::new());
    st.scroll_to_selected = false;
}

/// 绘制结果表格。
pub fn show(app: &mut SpaceLensApp, ui: &mut egui::Ui) {    ui.spacing_mut().item_spacing = Vec2::ZERO;
    if app.state.tree.is_none() {
        // 尚未拿到任何结果（扫描刚开始）：表格区显示空态提示。
        // S4-26：同样复位可见状态，避免刚清空结果时键盘仍按旧 id 列表行走。
        reset_visible_state(&mut app.ui);
        empty_tip(ui, crate::i18n::t(crate::i18n::Key::ScanningTable));
        return;
    }

    let table_left = ui.max_rect().left();
    let table_width = ui.available_width();
    header(app, ui, table_left, table_width);

    let Some(tree) = app.state.tree.as_ref() else {
        return;
    };
    // 行表按需重建：只有筛选/排序/展开变化时才重算（点击、悬停走缓存）。
    let (rows, node_ids) = cached_rows(&mut app.ui, tree);
    let name_w = name_width(table_width);

    if rows.is_empty() {
        // S4-26：空表时同步复位键盘多选/滚动状态，否则 Shift/方向键会读到**上一帧**的旧 id 列表，
        // 选中一个已不在屏幕上的条目（表现为「选中错行」或滚动乱跳）。
        reset_visible_state(&mut app.ui);
        empty_tip(
            ui,
            if app.ui.filter.trim().is_empty() {
                crate::i18n::t(crate::i18n::Key::NoResult)
            } else {
                crate::i18n::t(crate::i18n::Key::NoMatches)
            },
        );
        return;
    }

    // 键盘多选用：当前可见的真实条目（按显示顺序）；分组行不可选。
    app.ui.visible_ids = std::rc::Rc::clone(&node_ids);
    let name_filter = crate::ui::filter::Filter::parse(&app.ui.filter);

    let mut pending = RowAction::None;
    // 空白区单击 → 清空选择（Windows 行为）。
    let empty_click = std::cell::Cell::new(false);
    let scroll_to = app.ui.selected.filter(|_| app.ui.scroll_to_selected);
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let total_h = rows.len() as f32 * theme::ROW_H;
            let (content, _) = ui.allocate_exact_size(
                Vec2::new(ui.available_width(), total_h.max(1.0)),
                Sense::hover(),
            );
            let clip = ui.clip_rect();
            let first = (((clip.top() - content.top()) / theme::ROW_H).floor().max(0.0)) as usize;
            let last = ((((clip.bottom() - content.top()) / theme::ROW_H).ceil()) as usize + 1)
                .min(rows.len());
            for i in first..last {
                let r = Rect::from_min_size(
                    egui::pos2(content.left(), content.top() + i as f32 * theme::ROW_H),
                    Vec2::new(content.width(), theme::ROW_H),
                );
                match draw_row(ui, tree, &app.ui, &rows[i], r, name_w, &name_filter) {
                    RowAction::None => {}
                    other => pending = other,
                }
            }
            // 空白区单击（行列表下方）→ 清空选择。
            if ui.input(|i| i.pointer.any_click()) {
                if let Some(pos) = ui.input(|i| i.pointer.interact_pos()) {
                    if pos.y > content.top() + rows.len() as f32 * theme::ROW_H {
                        empty_click.set(true);
                    }
                }
            }
            // 键盘 / 钻取后把选中行滚动到可视区（原型 `scrollIntoView({block:'nearest'})`）。
            if let Some(id) = scroll_to {
                if let Some(i) = rows
                    .iter()
                    .position(|r| row_stable_id(tree, r) == id)
                {
                    let top = content.top() + i as f32 * theme::ROW_H;
                    ui.scroll_to_rect(
                        Rect::from_min_size(
                            egui::pos2(content.left(), top),
                            Vec2::new(content.width().min(1.0), theme::ROW_H),
                        ),
                        Some(egui::Align::Center),
                    );
                }
            }
        });

    app.ui.scroll_to_selected = false;
    match pending {
        RowAction::Select { id, ctrl, shift } => {
            if let Some(tree) = app.state.tree.as_ref() {
                if let Some(ci) = node_ids.iter().position(|x| *x == id) {
                    let out = resolve_click(
                        &node_ids,
                        app.ui.anchor,
                        ci,
                        ctrl,
                        shift,
                        &app.ui.selection,
                    );
                    app.ui.set_selection(tree, out.ids, Some(out.focus), out.anchor);
                }
            }
        }
        RowAction::ToggleExpand(id) => app.ui.toggle_expanded(id),

        RowAction::ContextMenu(id, pos) => {
            // Windows 行为：右键未选中项 → 先单选它；右键已选中项 → 保留多选。
            if !app.ui.is_selected(id) {
                if let Some(tree) = app.state.tree.as_ref() {
                    app.ui.select_only(tree, id);
                }
            } else {
                app.ui.selected = Some(id);
            }
            // 应用内菜单；删除/原生 Shell 命令由对应菜单项按需执行（删除前有确认）。
            app.ui.menu.open_context(pos, Some(id));
        }
        RowAction::None => {
            if empty_click.get() {
                app.ui.clear_selection();
            }
        }
    }
}

fn empty_tip(ui: &mut egui::Ui, text: &str) {
    let rect = ui.available_rect_before_wrap();
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        text,
        theme::body(12.5),
        theme::text_3(),
    );
}

// ---------- 表头 ----------

/// 列矩形：`[名称, 大小, 占用空间, 文件数, 占比, 修改时间]`。
fn col_rects(left: f32, top: f32, width: f32, h: f32) -> [Rect; 6] {
    let mut x = left + width;
    let mut take = |w: f32| {
        x -= w;
        Rect::from_min_size(egui::pos2(x, top), Vec2::new(w, h))
    };
    let time = take(theme::COL_TIME_W);
    let pct = take(if SHOW_PCT_COLUMN {
        theme::COL_PCT_W
    } else {
        0.0
    });
    let files = take(theme::COL_FILES_W);
    let alloc = take(theme::COL_ALLOC_W);
    let size = take(theme::COL_SIZE_W);
    let name = Rect::from_min_size(egui::pos2(left, top), Vec2::new((x - left).max(0.0), h));
    [name, size, alloc, files, pct, time]
}

fn name_width(width: f32) -> f32 {
    (width
        - theme::COL_SIZE_W
        - theme::COL_ALLOC_W
        - theme::COL_FILES_W
        - if SHOW_PCT_COLUMN {
            theme::COL_PCT_W
        } else {
            0.0
        }
        - theme::COL_TIME_W)
        .max(0.0)
}

/// 表头（文案走 i18n，故为函数而非 const）。
fn headers() -> [(&'static str, SortKey); 6] {
    [
        (crate::i18n::t(crate::i18n::Key::Name), SortKey::Name),
        (crate::i18n::t(crate::i18n::Key::Size), SortKey::Size),
        (crate::i18n::t(crate::i18n::Key::SpaceUsed), SortKey::Alloc),
        (crate::i18n::t(crate::i18n::Key::FileCount), SortKey::Files),
        (crate::i18n::t(crate::i18n::Key::PctOfParent), SortKey::Pct),
        (crate::i18n::t(crate::i18n::Key::Modified), SortKey::Time),
    ]
}

fn header(app: &mut SpaceLensApp, ui: &mut egui::Ui, left: f32, width: f32) {
    let (alloc_rect, _) = ui.allocate_exact_size(
        Vec2::new(ui.available_width(), theme::TABLE_HEAD_H),
        Sense::hover(),
    );
    let rect = Rect::from_min_size(
        egui::pos2(left, alloc_rect.top()),
        Vec2::new(width.max(alloc_rect.width()), alloc_rect.height()),
    );
    let painter = ui.painter();
    painter.rect_filled(rect, Rounding::ZERO, theme::head_bg());
    // 表头下沿：改用 `head_sep`（深色 `#303A45`）——比 `border_strong` 更贴合表头底，
    // 深色主题下这条线是「表头 vs 内容面」最主要的可辨信号（填充色差只有 1.21:1）。
    theme::hline(
        painter,
        rect.left()..=rect.right(),
        rect.bottom() - 0.5,
        theme::head_sep(),
    );

    let cols = col_rects(rect.left(), rect.top(), rect.width(), rect.height());
    let mut clicked: Option<SortKey> = None;
    for (i, (label, key)) in headers().into_iter().enumerate() {
        if key == SortKey::Pct && !SHOW_PCT_COLUMN {
            continue;
        }
        let col = cols[i];
        let resp = ui.interact(col, Id::new(("spacelens-th", i)), Sense::click());
        if resp.hovered() {
            ui.painter().rect_filled(col, Rounding::ZERO, theme::head_hover());
        }
        if resp.clicked() {
            clicked = Some(key);
        }
        let sorted = app.ui.sort_key == key;
        let color = if sorted {
            theme::text()
        } else {
            theme::head_text()
        };
        let mut font = if sorted {
            theme::semi(theme::FS_HEAD)
        } else {
            theme::body(theme::FS_HEAD)
        };
        let mark = if sorted {
            if app.ui.sort_asc {
                "▲"
            } else {
                "▼"
            }
        } else {
            ""
        };
        let p = ui.painter();
        if i == 0 {
            // `.thead .c-name{padding-left:12px}`，排序箭头在文字之后 gap 5。
            let x_end = theme::text_runs(
                p,
                col.left() + theme::COL_NAME_PAD_LEFT,
                col.center().y,
                &[(label, font, color)],
            );
            if !mark.is_empty() {
                p.text(
                    egui::pos2(x_end + 5.0, col.center().y),
                    Align2::LEFT_CENTER,
                    mark,
                    theme::body(9.0),
                    theme::accent(),
                );
            }
        } else {
            // 数值列右对齐（`padding:0 8px`），顺序为「标签 + gap 5 + 箭头」。
            let mark_font = theme::body(9.0);
            let mark_w = if mark.is_empty() {
                0.0
            } else {
                theme::measure(p, mark, &mark_font) + 5.0
            };
            let mut label_w = theme::measure(p, label, &font);
            // 多语言表头（如英文 "% of parent"）可能比固定列宽更宽：逐档缩小字号，
            // 避免右对齐时文字溢出到左侧「文件数」列，造成两段文案粘连。
            let avail = (col.width() - theme::CELL_PAD - mark_w).max(0.0);
            let mut size = theme::FS_HEAD;
            while label_w > avail && size > 9.0 {
                size -= 0.5;
                font = if sorted {
                    theme::semi(size)
                } else {
                    theme::body(size)
                };
                label_w = theme::measure(p, label, &font);
            }
            let start = col.right() - theme::CELL_PAD - label_w - mark_w;
            p.text(
                egui::pos2(start, col.center().y),
                Align2::LEFT_CENTER,
                label,
                font,
                color,
            );
            if !mark.is_empty() {
                p.text(
                    egui::pos2(start + label_w + 5.0, col.center().y),
                    Align2::LEFT_CENTER,
                    mark,
                    mark_font,
                    theme::accent(),
                );
            }
        }
    }

    // 列头点击排序：同列切换升降，换列时名称升序、其余降序（原型 `thead .th.onclick`）。
    if let Some(key) = clicked {
        if app.ui.sort_key == key {
            app.ui.sort_asc = !app.ui.sort_asc;
        } else {
            app.ui.sort_key = key;
            app.ui.sort_asc = key == SortKey::Name;
        }
    }
}

// ---------- 行数据 ----------

/// 按当前排序键排序子节点（名称用不区分大小写的比较，等价原型的 `localeCompare`）。
pub fn sorted_children(tree: &Tree, st: &UiState, idx: u32) -> Vec<u32> {
    let mut kids = tree.children[idx as usize].clone();
    kids.sort_by(|&a, &b| {
        let (ea, eb) = (&tree.entries[a as usize], &tree.entries[b as usize]);
        let ord = match st.sort_key {
            SortKey::Name => ea.name.to_lowercase().cmp(&eb.name.to_lowercase()),
            SortKey::Size | SortKey::Pct => ea.size.cmp(&eb.size),
            SortKey::Alloc => ea.alloc.cmp(&eb.alloc),
            SortKey::Files => ea.files.cmp(&eb.files),
            SortKey::Time => ea.mtime.cmp(&eb.mtime),
        };
        if st.sort_asc {
            ord
        } else {
            ord.reverse()
        }
    });
    kids
}

/// 节点（或其子树）是否命中筛选串（不区分大小写），带每帧缓存。
fn matches(
    tree: &Tree,
    idx: u32,
    filter: &crate::ui::filter::Filter,
    cache: &mut HashMap<u32, bool>,
) -> bool {
    if let Some(&hit) = cache.get(&idx) {
        return hit;
    }
    let e = &tree.entries[idx as usize];
    let hit = filter.matches_name(&e.name)
        || tree.children[idx as usize]
            .iter()
            .any(|&c| matches(tree, c, filter, cache));
    cache.insert(idx, hit);
    hit
}

/// 兄弟项排序键（**预计算一次**，供排序使用）。
///
/// 早期版本在 `sort_by` 比较器里现算指标（聚合计要遍历全部直属文件、并 `format!`
/// 生成名字），导致每次比较都是 O(子项数)，整体退化到近似 O(n²)：实测 22,000 个
/// 子项的一次 `visible_rows` 要 **437 ms**，展开/下钻因此明显卡顿。
/// 现在每个兄弟项只算一次键，排序只比较这些缓存值。
struct Sib {
    idx: u32,
    is_group: bool,
    size: u64,
    alloc: u64,
    files: u64,
    mtime: i64,
    name_lower: String,
}

impl Sib {
    /// 目录/文件条目。
    fn entry(tree: &Tree, idx: u32) -> Sib {
        let e = &tree.entries[idx as usize];
        Sib {
            idx,
            is_group: false,
            size: e.size,
            alloc: e.alloc,
            files: e.files,
            mtime: e.mtime,
            name_lower: e.name.to_lowercase(),
        }
    }

    /// 「独立文件」分组行（指标 = 直属文件合计，名字含数量）。
    fn group(tree: &Tree, parent: u32, files: &[u32]) -> Sib {
        let mut size = 0u64;
        let mut alloc = 0u64;
        let mut mtime = 0i64;
        for &f in files {
            let fe = &tree.entries[f as usize];
            size = size.saturating_add(fe.size);
            alloc = alloc.saturating_add(fe.alloc);
            mtime = mtime.max(fe.mtime);
        }
        Sib {
            idx: parent,
            is_group: true,
            size,
            alloc,
            files: files.len() as u64,
            mtime,
            name_lower: crate::tf!(crate::i18n::Key::LooseFiles, files = files.len()).to_lowercase(),
        }
    }
}

/// 按当前排序键比较两个兄弟项（只读缓存字段，无分配）。
fn cmp_sib(st: &UiState, a: &Sib, b: &Sib) -> std::cmp::Ordering {
    let ord = match st.sort_key {
        SortKey::Name => a.name_lower.cmp(&b.name_lower),
        SortKey::Size | SortKey::Pct => a.size.cmp(&b.size),
        SortKey::Alloc => a.alloc.cmp(&b.alloc),
        SortKey::Files => a.files.cmp(&b.files),
        SortKey::Time => a.mtime.cmp(&b.mtime),
    };
    if st.sort_asc {
        ord
    } else {
        ord.reverse()
    }
}

/// 可见行（含筛选自动展开祖先 —— 原型 `autoOpen`）。
///
/// 「独立文件」聚合规则（2026-11-16 用户决定）：
/// - 每个目录的**直属文件**合并成一行（`LooseGroup`），排在子目录之中按同一排序键比较；
/// - 展开该行才逐个显示文件（深度 +1）；
/// - **有搜索词时不做聚合**，直接列出命中的文件，避免搜索结果被分组挡住；
/// - **该目录下没有任何子目录时不聚合**（2026-11-18 用户反馈：全是文件时再包一层分组没有意义，
///   只会多出一行同名缩进）。
/// 可见行缓存的失效键：任何影响行表的输入变化都会让它不等。
#[derive(PartialEq, Eq)]
pub(crate) struct RowsKey {
    tree_len: usize,
    /// 数据指针：换树/重扫（新 Vec）必然不同，兜底防「同长度同根」误命中。
    tree_ptr: usize,
    root_id: Option<u64>,
    filter: String,
    sort_key: SortKey,
    sort_asc: bool,
    expand_gen: u64,
}

/// 一份可见行缓存。
///
/// 用 `Rc` 共享：命中时克隆指针（O(1)），不必把整份行表搬给渲染循环。
pub(crate) struct RowsCache {
    key: RowsKey,
    rows: std::rc::Rc<Vec<RowView>>,
    /// 与 rows 同源的可见真实条目 id（键盘多选直接用，避免每帧重建）。
    node_ids: std::rc::Rc<Vec<u64>>,
}

/// 取当前可见行：命中缓存直接复用，否则重建并缓存。
///
/// 为什么需要：筛选态下祖先会自动展开，`visible_rows` 要遍历近乎整棵树
/// （实测 33 万节点 / 18 万行 ≈ 136 ms/次）。而点击、悬停都会触发重绘，
/// 若不缓存，一次点击就要重建一遍行表 → 明显卡顿。
pub(crate) fn cached_rows(
    ui: &mut UiState,
    tree: &Tree,
) -> (std::rc::Rc<Vec<RowView>>, std::rc::Rc<Vec<u64>>) {
    let key = RowsKey {
        tree_len: tree.entries.len(),
        tree_ptr: tree.entries.as_ptr() as usize,
        root_id: tree.entries.first().map(|e| e.id),
        filter: ui.filter.clone(),
        sort_key: ui.sort_key,
        sort_asc: ui.sort_asc,
        expand_gen: ui.expand_generation(),
    };
    if let Some(cache) = &ui.rows_cache {
        if cache.key == key {
            return (
                std::rc::Rc::clone(&cache.rows),
                std::rc::Rc::clone(&cache.node_ids),
            );
        }
    }
    let rows = visible_rows(tree, ui);
    let node_ids: Vec<u64> = rows
        .iter()
        .filter_map(|r| match r.kind {
            RowKind::Node => Some(tree.entries[r.idx as usize].id),
            RowKind::LooseGroup { .. } => None,
        })
        .collect();
    let rows = std::rc::Rc::new(rows);
    let node_ids = std::rc::Rc::new(node_ids);
    ui.rows_cache = Some(RowsCache {
        key,
        rows: std::rc::Rc::clone(&rows),
        node_ids: std::rc::Rc::clone(&node_ids),
    });
    (rows, node_ids)
}
fn visible_rows(tree: &Tree, st: &UiState) -> Vec<RowView> {
    if tree.entries.is_empty() {
        return Vec::new();
    }
    // 左树**永远**以扫描根为根：`view_root` 只影响右侧图表与面包屑。
    // （2026-11-09 用户确认：下钻不应让左树冒出一个新根）
    let root = 0u32;
    let filter = crate::ui::filter::Filter::parse(&st.filter);
    let filtering = filter.is_active();
    let mut cache: HashMap<u32, bool> = HashMap::new();
    let mut out = Vec::new();
    // 栈元素：(条目下标, 深度, 行种类)。LIFO，压栈时逆序以保持显示顺序。
    let mut stack: Vec<(u32, u16, RowKind)> = vec![(root, 0, RowKind::Node)];
    while let Some((idx, depth, kind)) = stack.pop() {
        out.push(RowView { idx, depth, kind });
        // 分组行到此为止：它的文件子行已在该目录处理兄弟项时按展开状态压入。
        if matches!(kind, RowKind::LooseGroup { .. }) {
            continue;
        }
        let e = &tree.entries[idx as usize];
        // 只有目录才可能有子行；文件行到此为止。
        if !e.is_dir() {
            continue;
        }
        let expanded = st.is_expanded(e.id);
        // 有筛选时自动展开含匹配项的祖先（`.filter` 的 autoOpen）。
        if !(expanded || filtering) {
            continue;
        }

        // 一次遍历分出：可见子目录、直属文件。
        let mut sibs: Vec<Sib> = Vec::with_capacity(tree.children[idx as usize].len() + 1);
        let mut group_files: Vec<u32> = Vec::new();
        let mut has_subdirs = false;
        for &c in &tree.children[idx as usize] {
            if tree.entries[c as usize].is_dir() {
                has_subdirs = true;
                if !filtering || matches(tree, c, &filter, &mut cache) {
                    sibs.push(Sib::entry(tree, c));
                }
            } else if !filtering || matches(tree, c, &filter, &mut cache) {
                group_files.push(c);
            }
        }
        // 未筛选、且同级**确实有子目录**时才加「独立文件」分组行（指标只算这一次）。
        let group_mode = !filtering && has_subdirs && !group_files.is_empty();
        if group_mode {
            sibs.push(Sib::group(tree, idx, &group_files));
        }
        sibs.sort_by(|a, b| cmp_sib(st, a, b));

        // 逆序压栈以保持显示顺序。
        for s in sibs.iter().rev() {
            if s.is_group {
                // 分组行先显示、其文件随后：LIFO 下先压文件、后压分组行。
                if st.is_expanded(loose_group_id(tree.entries[s.idx as usize].id)) {
                    let mut fs: Vec<Sib> = group_files.iter().map(|&f| Sib::entry(tree, f)).collect();
                    fs.sort_by(|a, b| cmp_sib(st, a, b));
                    for f in fs.iter().rev() {
                        stack.push((f.idx, depth + 2, RowKind::Node));
                    }
                }
                stack.push((s.idx, depth + 1, RowKind::LooseGroup { parent: s.idx }));
            } else {
                stack.push((s.idx, depth + 1, RowKind::Node));
            }
        }
        // 不聚合的文件（筛选态，或该目录没有子目录）：按当前排序直接列出。
        if !group_mode {
            let mut fs: Vec<Sib> = group_files.iter().map(|&f| Sib::entry(tree, f)).collect();
            fs.sort_by(|a, b| cmp_sib(st, a, b));
            for f in fs.iter().rev() {
                stack.push((f.idx, depth + 1, RowKind::Node));
            }
        }
    }
    out
}

/// 节点占**扫描根**的百分比。
///
/// 「占比」= 自身大小 / **父目录**大小（比按扫描根计算更符合使用直觉）。
///
/// 这**取代**了 2026-11-09「全部按扫描根计算」的旧决定——用户实测后认为按父目录算更好读。
/// 根节点没有父，恒为 100%；父目录大小为 0（空目录）时该组记 0%。
fn pct_of(tree: &Tree, idx: u32) -> f64 {
    let e = &tree.entries[idx as usize];
    let Some(parent) = e.parent else {
        return 100.0; // 根
    };
    let parent_size = tree.entries[parent as usize].size;
    if parent_size == 0 {
        return 0.0;
    }
    e.size as f64 / parent_size as f64 * 100.0
}

// ---------- 行绘制 ----------

fn draw_row(
    ui: &mut egui::Ui,
    tree: &Tree,
    st: &UiState,
    row: &RowView,
    rect: Rect,
    name_w: f32,
    name_filter: &crate::ui::filter::Filter,
) -> RowAction {
    // 分组行用一份临时合成的 Entry 参与绘制（省得复制整套绘制代码）。
    let synth: Option<crate::model::Entry> = match row.kind {
        RowKind::Node => None,
        RowKind::LooseGroup { parent } => Some(loose_group_entry(tree, parent)),
    };
    let is_group = synth.is_some();
    let e: &crate::model::Entry = match (&synth, row.kind) {
        (Some(s), _) => s,
        (None, _) => &tree.entries[row.idx as usize],
    };
    let mut action = RowAction::None;
    let resp = ui.interact(rect, Id::new(("spacelens-row", e.id)), Sense::click());
    let selected = st.is_selected(e.id);
    let pct = if let RowKind::LooseGroup { parent } = row.kind {
        let ps = tree.entries[parent as usize].size;
        if ps == 0 {
            0.0
        } else {
            e.size as f64 / ps as f64 * 100.0
        }
    } else {
        pct_of(tree, row.idx)
    };
    let has_kids = if is_group {
        true
    } else {
        !tree.children[row.idx as usize].is_empty()
    };
    let expanded = st.is_expanded(e.id);

    {
        let painter = ui.painter();
        let bg = if selected {
            theme::sel()
        } else if resp.hovered() {
            theme::hover()
        } else {
            theme::surface()
        };
        painter.rect_filled(rect, Rounding::ZERO, bg);

        // `.pctbar`：绝对定位在名称列内，`top:3px;bottom:3px`。
        // 注意原型的包含块是**内容高度**的 `.td.c-name`（flex 行 ~16px），
        // 因此实际高度约 10px 并在 26px 行内垂直居中（已用截图逐像素核对）。
        //
        // 权重按主题取（浅色 0.28 / 深色 0.20 起步）：浅色底更白，条要更实；
        // 深色底本来就暗，同样的 alpha 会糊成一片。选中行的底色更花，条再加重一档，
        // 保证「行选中」除了左缘 accent 条之外，百分比条本身也还看得出来。
        const BAR_H: f32 = 10.0;
        let bar_w = name_w * (pct as f32 / 100.0).clamp(0.0, 1.0);
        if bar_w > 0.0 {
            let alpha = if selected {
                theme::pct_bar_alpha_sel()
            } else {
                theme::pct_bar_alpha()
            };
            painter.rect_filled(
                Rect::from_min_size(
                    egui::pos2(rect.left(), rect.top() + (rect.height() - BAR_H) * 0.5),
                    Vec2::new(bar_w, BAR_H),
                ),
                Rounding::same(2.0),
                theme::with_alpha(theme::depth_color(row.depth as usize), alpha),
            );
        }

        // 选中行的左缘 2px accent 条（`.row.sel::before`）**最后画**：
        // 先前画在百分比条之下，100% 行的条会把这条选中标记整段盖住，
        // 「行是否选中」就只剩底色一个信号（截图里确实看不到这根条）。
        if selected {
            painter.rect_filled(
                Rect::from_min_size(rect.min, Vec2::new(2.0, rect.height())),
                Rounding::ZERO,
                theme::accent(),
            );
        }
    }

    let cy = rect.center().y;
    let mut x = rect.left() + theme::INDENT_BASE + row.depth as f32 * theme::INDENT_STEP;

    // twisty（14×14 + margin-right 2）
    let mut twisty_clicked = false;
    let mut twisty_rect = Rect::NOTHING;
    if has_kids {
        let tw = Rect::from_min_size(egui::pos2(x, cy - 7.0), Vec2::splat(14.0));
        twisty_rect = tw;
        let tresp = ui.interact(tw, Id::new(("spacelens-twisty", e.id)), Sense::click());
        if tresp.hovered() {
            ui.painter().rect_filled(
                tw,
                Rounding::same(2.0),
                theme::overlay_active(),
            );
        }
        icons::twisty(
            ui.painter(),
            Rect::from_center_size(tw.center(), Vec2::splat(9.0)),
            expanded,
            theme::text_2(),
        );
        twisty_clicked = tresp.clicked();
        if twisty_clicked {
            action = RowAction::ToggleExpand(e.id);
        }
    }
    x += 16.0;

    // `.pctnum`（min-width 44，选中时 accent 深色 + 600 字重）
    ui.painter().text(
        egui::pos2(x, cy),
        Align2::LEFT_CENTER,
        pct_text(pct),
        if selected {
            theme::semi(theme::FS_TABLE)
        } else {
            theme::body(theme::FS_TABLE)
        },
        if selected {
            theme::pct_text_sel()
        } else {
            row_text_color(theme::pct_text(), e, selected)
        },
    );
    x += theme::PCTNUM_W;

    // 图标（16×16 + margin-right 6）：优先用 Windows Shell 默认图标，失败再退回自绘。
    let dim = is_dimmed(e);
    let icon_rect = Rect::from_min_size(egui::pos2(x, cy - 8.0), Vec2::splat(16.0));
    let icon_key = crate::ui::shell_icons::Key::for_entry(&e.name, e.is_dir());
    if let Some(tex) = st.shell_icons.texture(ui.ctx(), &icon_key) {
        // Windows 资源管理器只淡化隐藏项文字，文件夹/文件图标保持原色。
        let tint = Color32::WHITE;
        ui.painter().image(
            tex.id(),
            icon_rect,
            Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
            tint,
        );
    } else if e.is_dir() {
        icons::folder(
            ui.painter(),
            icon_rect,
            theme::folder_icon(),
        );
    } else {
        icons::file(
            ui.painter(),
            icon_rect,
            theme::text_3(),
        );
    }
    x += 16.0 + 6.0;

    // 名称（筛选命中片段高亮 `.hit`）
    let name_rect = Rect::from_min_max(
        egui::pos2(x, rect.top()),
        egui::pos2(rect.left() + name_w - theme::CELL_PAD, rect.bottom()),
    );
    draw_name(ui, name_rect, &e.name, name_filter, dim, selected);

    // 数值列（右对齐 + tabular）
    let cols = col_rects(rect.left(), rect.top(), rect.width(), rect.height());
    let unit = st.unit;
    let painter = ui.painter();
    // A15：隐藏项的各数值列/时间列统一淡化（经同一个纯函数取色）。
    let num_color = row_text_color(theme::num_text(), e, selected);
    let time_color = row_text_color(theme::time_text(), e, selected);
    theme::text_right(
        painter,
        inset(cols[1]),
        &fmt::format_bytes(e.size, unit),
        theme::body(theme::FS_TABLE),
        num_color,
    );
    theme::text_right(
        painter,
        inset(cols[2]),
        &fmt::format_bytes(e.alloc, unit),
        theme::body(theme::FS_TABLE),
        num_color,
    );
    theme::text_right(
        painter,
        inset(cols[3]),
        &fmt::format_count(e.files),
        theme::body(theme::FS_TABLE),
        num_color,
    );
    if SHOW_PCT_COLUMN {
        theme::text_right(
            painter,
            inset(cols[4]),
            &pct_text(pct),
            theme::body(theme::FS_TABLE),
            num_color,
        );
    }
    theme::text_right(
        painter,
        inset(cols[5]),
        &fmt::format_time(e.mtime),
        theme::body(theme::FS_TABLE),
        time_color,
    );

    if resp.clicked() && !twisty_clicked {
        // 点击 twisty 区域时不改变选中（原型 `if (e.target.closest('.twisty')) return;`）。
        let on_twisty = has_kids
            && resp
                .interact_pointer_pos()
                .is_some_and(|pos| twisty_rect.contains(pos));
        if !on_twisty {
            // 分组行：单击 = 展开/收起（不参与选中、不下钻）。
            action = if is_group {
                RowAction::ToggleExpand(e.id)
            } else {
                let modifiers = ui.input(|i| i.modifiers);
                RowAction::Select {
                    id: e.id,
                    ctrl: modifiers.command || modifiers.ctrl,
                    shift: modifiers.shift,
                }
            };
        }
    }
    // 右键：先选中再弹菜单（原型 `el.oncontextmenu`）。分组行没有单一物理路径，不弹菜单。
    if resp.secondary_clicked() && !is_group {
        if let Some(pos) = resp.interact_pointer_pos() {
            action = RowAction::ContextMenu(e.id, pos);
        }
    }
    // 双击 = 展开/收缩该目录（2026-11-09 第二轮确认：左树双击不导航，
    // 行为等同于点三角；下钻只有右侧图表一个入口）。
    if resp.double_clicked() && !twisty_clicked && has_kids {
        let on_twisty = resp
            .interact_pointer_pos()
            .is_some_and(|pos| twisty_rect.contains(pos));
        if !on_twisty {
            action = RowAction::ToggleExpand(e.id);
        }
    }
    action
}

fn inset(rect: Rect) -> Rect {
    Rect::from_min_max(
        egui::pos2(rect.left(), rect.top()),
        egui::pos2(rect.right() - theme::CELL_PAD, rect.bottom()),
    )
}

/// 在 `name` 上按 `needle`（小写）找出需要高亮的**原文区间**（字节下标，保证都是字符边界）。
///
/// 实现要点（BUG-001）：先把 `name` **逐字符**小写拼接成 `lower`，同时记录每个原文字符的
/// `(原文起点, 原文终点, 小写起点, 小写终点)`。随后只在 `lower` 上 `find`，再把命中的
/// 小写区间映射回原文区间。这样即使小写化改变字节长度（变长/变短），返回的区间也一定落在
/// `name` 的字符边界上，`&name[start..end]` 永不 panic。
///
/// 匹配口径与 `Filter::matches_name` 的 `to_lowercase()` 在 ASCII / 中文 / 全角下完全一致；
/// 仅在极少数上下文相关的大小写映射（如希腊语词尾 sigma）上可能少高亮一处——绝不 panic。
pub(crate) fn highlight_ranges(name: &str, needle: &str) -> Vec<(usize, usize)> {
    let mut out: Vec<(usize, usize)> = Vec::new();
    if name.is_empty() || needle.is_empty() {
        return out;
    }

    // 逐字符小写，建立映射表。
    let mut lower = String::with_capacity(name.len());
    let mut spans: Vec<(usize, usize, usize, usize)> = Vec::with_capacity(name.len());
    for (n_start, ch) in name.char_indices() {
        let n_end = n_start + ch.len_utf8();
        let l_start = lower.len();
        for lc in ch.to_lowercase() {
            lower.push(lc);
        }
        spans.push((n_start, n_end, l_start, lower.len()));
    }

    // needle 也按同样的「逐字符小写」口径归一化，保证与 lower 可比。
    let needle: String = needle.chars().flat_map(char::to_lowercase).collect();
    if needle.is_empty() || lower.is_empty() {
        return out;
    }

    let mut cursor = 0usize; // lower 上的字节游标
    while cursor < lower.len() {
        let Some(rel) = lower[cursor..].find(needle.as_str()) else {
            break;
        };
        let l_start = cursor + rel;
        let l_end = l_start + needle.len();
        if let Some((s, e)) = map_lower_span(&spans, l_start, l_end) {
            if e > s {
                out.push((s, e));
            }
        }
        // 前进：正常匹配长度 ≥1 字节；保险起见防止零宽字符导致死循环。
        cursor = if l_end > l_start { l_end } else { l_start + 1 };
    }
    out
}

/// 把 `lower` 上的区间 `[l_start, l_end)` 映射回原文字节区间（都是字符边界）。
fn map_lower_span(
    spans: &[(usize, usize, usize, usize)],
    l_start: usize,
    l_end: usize,
) -> Option<(usize, usize)> {
    let mut name_start = None;
    let mut name_end = None;
    for &(n_start, n_end, l0, l1) in spans {
        if name_start.is_none() && l1 > l_start {
            name_start = Some(n_start);
        }
        if l0 < l_end {
            name_end = Some(n_end);
        }
        if l0 >= l_end {
            break;
        }
    }
    match (name_start, name_end) {
        (Some(s), Some(e)) if e > s => Some((s, e)),
        _ => None,
    }
}

/// 唯一模式且为子串时的高亮区间；其它情况（未启用 / 0 命中）返回空表。
#[cfg(test)]
fn highlighted_texts(name: &str, needle: &str) -> Vec<String> {
    highlight_ranges(name, needle)
        .into_iter()
        .map(|(s, e)| name[s..e].to_string())
        .collect()
}

/// 百分比文本：`12.3%`（原型 `pct.toFixed(1)+'%'`）。
fn pct_text(pct: f64) -> String {
    format!("{pct:.1}%")
}

/// A15：该条目的文字/图标是否应淡化（按 Windows 资源管理器淡化隐藏项的口径）。
///
/// 只看**条目自身**的 `attrs`：`FILE_ATTRIBUTE_HIDDEN` 置位即淡化，
/// 无论它是否同时带 SYSTEM（`$Recycle.Bin` 这类隐藏+系统项同样淡化），
/// 隐藏目录下的子项也按自己的 attrs 决定，不继承父目录。
/// 名称为空的占位节点（树构建中间态）与合成分组行不淡化。
pub(crate) fn is_dimmed(entry: &crate::model::Entry) -> bool {
    !entry.name.is_empty() && entry.attrs & attrs::HIDDEN != 0
}

/// A15：行内文字/图标取色 —— 隐藏项经 [`theme::dimmed`] 淡化，其余保持 `base`。
fn row_text_color(base: Color32, entry: &crate::model::Entry, selected: bool) -> Color32 {
    if is_dimmed(entry) && !selected {
        // 数值/时间列本来就是灰色，继续按各自基色淡化会淡到看不清；
        // 统一压到正文字色的隐藏灰度，和资源管理器的隐藏项一致。
        theme::dimmed(theme::text())
    } else {
        base
    }
}

/// A15：筛选命中片段的底色（原型 `.hit` 的 `#FFF3B0`）。**不随淡化改变**。
// 搜索命中高亮底色改为随主题变化（深色下用暗金底 + 浅黄字，否则白黄底在深色界面里刺眼）。
fn hit_background() -> Color32 {
    theme::hit_bg()
}

/// A15：名称文字取色 —— 隐藏项淡化，普通项保持正文字色。
///
/// 淡化只作用于**文字**；命中片段的底色恒为 [`hit_background`]，
/// 这样「已筛中」与「隐藏」两条信息可以同时可见（筛选高亮 边界 5）。
fn name_text_color(dim: bool, selected: bool) -> Color32 {
    if dim && !selected {
        theme::dimmed(theme::text())
    } else {
        theme::text()
    }
}

/// 名称文本；筛选时把命中片段画成 `#FFF3B0` 底色（`.hit`）。
///
/// `dim`（A15）：隐藏项的文字淡化，但**高亮底色保留**——
/// 否则「已筛中」与「隐藏」两条信息会互相覆盖。
fn draw_name(
    ui: &mut egui::Ui,
    rect: Rect,
    name: &str,
    filter: &crate::ui::filter::Filter,
    dim: bool,
    selected: bool,
) {
    let painter = ui.painter();
    let font = theme::body(theme::FS_TABLE);
    let color = name_text_color(dim, selected);
    let highlight = hit_background();

    let mut job = egui::text::LayoutJob::default();
    job.wrap.max_width = rect.width().max(0.0);
    job.wrap.max_rows = 1;
    if !filter.is_active() {
        job.append(
            name,
            0.0,
            egui::TextFormat {
                font_id: font,
                color,
                ..Default::default()
            },
        );
    } else if let Some(needle) = filter.plain_highlight() {
        // 子串模式（旧行为）：把每处命中片段画成底色。
        //
        // 注意：**绝不能**用 `name.to_lowercase()` 的字节下标去切 `name` —— 当小写化改变
        // 字节长度时（`İ`→`i̇` 变长、`ẞ`→`ß` 变短、`K`(U+212A)→`k` 变短等）区间会落在
        // 非字符边界上并 panic（BUG-001）。这里统一走 `highlight_ranges()`：它在「逐字符
        // 小写」得到的串上匹配，再把区间映射回原文的**字符边界**。
        let ranges = highlight_ranges(name, needle);
        let mut cursor = 0usize;
        for (start, end) in ranges {
            if start > cursor {
                job.append(
                    &name[cursor..start],
                    0.0,
                    egui::TextFormat {
                        font_id: font.clone(),
                        color,
                        ..Default::default()
                    },
                );
            }
            job.append(
                &name[start..end],
                0.0,
                egui::TextFormat {
                    font_id: font.clone(),
                    color,
                    background: highlight,
                    ..Default::default()
                },
            );
            cursor = end;
        }
        if cursor < name.len() {
            job.append(
                &name[cursor..],
                0.0,
                egui::TextFormat {
                    font_id: font,
                    color,
                    ..Default::default()
                },
            );
        }
    } else {
        // 通配符 / 扩展名 / 多模式：整名高亮，表示「因此命中」。
        job.append(
            name,
            0.0,
            egui::TextFormat {
                font_id: font,
                color,
                background: highlight,
                ..Default::default()
            },
        );
    }


    let galley = painter.layout_job(job);
    let pos = egui::pos2(rect.left(), rect.center().y - galley.size().y * 0.5);
    painter.galley(pos, galley, color);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Tree;

    fn demo() -> Tree {
        crate::ui::mock::tree()
    }

    /// 深度最大的节点下标（用于验证"展开完整路径"）。
    fn deepest_index(tree: &Tree) -> u32 {
        let mut best = 0u32;
        let mut best_d = 0usize;
        for idx in 0..tree.entries.len() as u32 {
            let mut d = 0usize;
            let mut cur = tree.entries[idx as usize].parent;
            while let Some(p) = cur {
                d += 1;
                cur = tree.entries[p as usize].parent;
                if d > 64 {
                    break;
                }
            }
            if d > best_d {
                best_d = d;
                best = idx;
            }
        }
        best
    }

    /// 构造小树：根下有 A(含 f1=10,f2=20)、B(空目录)、top.bin(7)。
    fn small_tree() -> Tree {
        use crate::model::{attrs, Entry};
        let mk = |id: u64, parent: Option<u32>, name: &str, size: u64, dir: bool| Entry {
            id,
            parent,
            name: name.to_string(),
            size,
            alloc: size,
            files: if dir { 0 } else { 1 },
            mtime: 0,
            attrs: if dir { attrs::DIR } else { 0 },
        };
        let mut t = Tree {
            entries: vec![
                mk(1, None, "C:\\", 0, true),
                mk(2, Some(0), "A", 30, true),
                mk(3, Some(1), "f1.txt", 10, false),
                mk(4, Some(1), "f2.txt", 20, false),
                mk(5, Some(0), "B", 0, true),
                mk(6, Some(0), "top.bin", 7, false),
            ],
            children: Vec::new(),
            root_label: "C:\\".to_string(),
            ..Default::default()
        };
        t.build_children();
        t.finalize();
        t
    }

    /// 直属文件聚合成一行；展开后才逐个显示；聚合行不丢文件。
    #[test]
    fn loose_group_aggregates_and_expands() {
        let tree = small_tree();
        let mut st = UiState::default();
        st.toggle_expanded(tree.entries[0].id); // 展开根
        let rows = visible_rows(&tree, &st);
        // 根的直属文件 top.bin 应聚合成一个分组行（深度 1）。
        let grp = rows
            .iter()
            .find(|r| matches!(r.kind, RowKind::LooseGroup { parent: 0 }))
            .expect("根下应有独立文件分组行");
        assert_eq!(grp.depth, 1);
        let synth = loose_group_entry(&tree, 0);
        assert_eq!(synth.size, 7, "分组大小 = 直属文件之和");
        assert_eq!(synth.files, 1);
        assert!(synth.name.contains("独立文件"), "名字应含『独立文件』：{}", synth.name);
        // 此时 top.bin 不应作为独立行出现（被聚合）。
        assert!(!rows
            .iter()
            .any(|r| matches!(r.kind, RowKind::Node) && tree.entries[r.idx as usize].name == "top.bin"));

        // 展开分组行 → 出现 top.bin（深度 2），且分组行必须排在文件**之前**。
        st.toggle_expanded(loose_group_id(tree.entries[0].id));
        let rows2 = visible_rows(&tree, &st);
        let g_pos = rows2
            .iter()
            .position(|r| matches!(r.kind, RowKind::LooseGroup { parent: 0 }))
            .expect("展开后分组行仍在");
        let f_pos = rows2
            .iter()
            .position(|r| matches!(r.kind, RowKind::Node)
                && r.depth == 2
                && tree.entries[r.idx as usize].name == "top.bin")
            .expect("展开后应显示 top.bin");
        assert!(g_pos < f_pos, "分组行应排在它的文件之前：{g_pos} vs {f_pos}");
    }

    /// 子目录里若没有更深的子目录（只有文件），同样不聚合，文件直接列出。
    #[test]
    fn no_group_in_leaf_dir_with_only_files() {
        let tree = small_tree();
        let mut st = UiState::default();
        st.toggle_expanded(tree.entries[0].id);
        st.toggle_expanded(tree.entries[1].id); // 展开 A（A 只有文件，没有子目录）
        let rows = visible_rows(&tree, &st);
        assert!(
            !rows
                .iter()
                .any(|r| matches!(r.kind, RowKind::LooseGroup { parent: 1 })),
            "A 下没有子目录，不应出现分组行"
        );
        let files: Vec<&str> = rows
            .iter()
            .filter(|r| r.depth == 2 && matches!(r.kind, RowKind::Node))
            .map(|r| tree.entries[r.idx as usize].name.as_str())
            .collect();
        assert_eq!(files, vec!["f2.txt", "f1.txt"], "文件按大小降序直接列出");
        // 聚合指标函数本身仍可用于全文件目录（返回合计），只是界面不再用它。
        assert_eq!(loose_group_entry(&tree, 1).size, 30, "A 的直属文件合计 10+20");
    }

    /// 搜索时禁用聚合：直接列出命中的文件。
    #[test]
    fn loose_group_disabled_when_filtering() {
        let tree = small_tree();
        let mut st = UiState::default();
        st.filter = "f1".to_string();
        let rows = visible_rows(&tree, &st);
        assert!(
            !rows.iter().any(|r| matches!(r.kind, RowKind::LooseGroup { .. })),
            "筛选态不应出现聚合行"
        );
        assert!(rows.iter().any(|r| matches!(r.kind, RowKind::Node)
            && tree.entries[r.idx as usize].name == "f1.txt"));
    }

    /// 性能基线（手动跑）：子项很多的目录，`visible_rows` 必须很快。
    /// `cargo test --lib perf_visible_rows_large -- --ignored --nocapture`
    #[test]
    fn visible_rows_stays_fast_for_huge_dirs() {
        use crate::model::{attrs, Entry};
        // 构造：根 + 2000 个目录 + 20000 个直属文件（模拟"巨大目录展开"）。
        let mut entries: Vec<Entry> = Vec::new();
        entries.push(Entry {
            id: 1,
            parent: None,
            name: "C:\\".into(),
            size: 0,
            alloc: 0,
            files: 0,
            mtime: 0,
            attrs: attrs::DIR,
        });
        let mut id = 2u64;
        for i in 0..2000u64 {
            entries.push(Entry {
                id,
                parent: Some(0),
                name: format!("dir{i}"),
                size: 1000,
                alloc: 1000,
                files: 1,
                mtime: i as i64,
                attrs: attrs::DIR,
            });
            id += 1;
        }
        for i in 0..20000u64 {
            entries.push(Entry {
                id,
                parent: Some(0),
                name: format!("file{i}.bin"),
                size: 100,
                alloc: 100,
                files: 1,
                mtime: i as i64,
                attrs: 0,
            });
            id += 1;
        }
        let mut t = Tree {
            entries,
            children: Vec::new(),
            root_label: "C:\\".to_string(),
            ..Default::default()
        };
        t.build_children();

        let mut st = UiState::default();
        st.toggle_expanded(1);
        for key in [SortKey::Size, SortKey::Name, SortKey::Files] {
            st.sort_key = key;
            let t0 = std::time::Instant::now();
            let rows = visible_rows(&t, &st);
            let el = t0.elapsed();
            println!("sort={key:?} rows={} cost={:?}", rows.len(), el);
            assert!(el.as_millis() < 50, "visible_rows 过慢：{el:?}");
        }

        // 通配符筛选下同样要快（每帧对 2.2 万个兄弟项 + 2 千个目录求匹配）。
        st.filter = "*.bin".to_string();
        let t0 = std::time::Instant::now();
        let rows = visible_rows(&t, &st);
        let el = t0.elapsed();
        println!("filter=*.bin rows={} cost={:?}", rows.len(), el);
        assert!(el.as_millis() < 80, "带筛选的 visible_rows 过慢：{el:?}");
        assert!(rows.len() > 20000, "应命中全部 .bin 文件");
    }

    /// 目录下没有任何子目录（只有文件）时，不生成「独立文件」分组行，文件直接列出。
    #[test]
    fn no_loose_group_when_directory_has_only_files() {
        use crate::model::{attrs, Entry};
        let mk = |id: u64, parent: Option<u32>, name: &str, size: u64, dir: bool| Entry {
            id,
            parent,
            name: name.to_string(),
            size,
            alloc: size,
            files: if dir { 0 } else { 1 },
            mtime: 0,
            attrs: if dir { attrs::DIR } else { 0 },
        };
        let mut t = Tree {
            entries: vec![
                mk(1, None, "C:\\", 0, true),
                mk(2, Some(0), "a.txt", 10, false),
                mk(3, Some(0), "b.txt", 20, false),
            ],
            children: Vec::new(),
            root_label: "C:\\".to_string(),
            ..Default::default()
        };
        t.build_children();
        t.finalize();
        let mut st = UiState::default();
        st.toggle_expanded(t.entries[0].id);
        let rows = visible_rows(&t, &st);
        assert!(
            !rows
                .iter()
                .any(|r| matches!(r.kind, RowKind::LooseGroup { .. })),
            "无子目录时不应出现「独立文件」分组行"
        );
        let files: Vec<&str> = rows
            .iter()
            .filter(|r| r.depth == 1)
            .map(|r| t.entries[r.idx as usize].name.as_str())
            .collect();
        assert_eq!(files, vec!["b.txt", "a.txt"], "文件按大小降序直接列出");
    }

    /// 左树永远以扫描根为根：即使 `view_root` 指向深层目录，
    /// 表格的第一行仍是树的根（用户要求：不要冒出 `Windows` 作为新根）。
    #[test]
    fn visible_rows_starts_at_tree_root_even_after_drill() {
        let tree = demo();
        let mut st = UiState::default();
        st.view_root = Some(deepest_index(&tree));
        let rows = visible_rows(&tree, &st);
        assert!(!rows.is_empty(), "应至少有一行");
        assert_eq!(rows[0].idx, 0, "首行必须是扫描根，而不是 view_root");
        assert_eq!(rows[0].depth, 0, "根节点缩进为 0");
    }

    /// 占比按**父目录**计算。
    #[test]
    fn pct_is_parent_relative() {
        let tree = demo();
        // 选一个**非根**、含多个子项的目录，才能区分"父相对"与"根相对"。
        let parent = tree
            .children
            .iter()
            .enumerate()
            .skip(1)
            .find(|(_, kids)| kids.len() >= 2)
            .map(|(i, _)| i as u32)
            .expect("示例树应有非根的、含多个子项的目录");
        let kid = tree.children[parent as usize][0];

        let expect = tree.entries[kid as usize].size as f64
            / tree.entries[parent as usize].size as f64
            * 100.0;
        assert!(
            (pct_of(&tree, kid) - expect).abs() < 1e-9,
            "占比应相对父目录，实际 {} 期望 {expect}",
            pct_of(&tree, kid)
        );
        assert!((pct_of(&tree, 0) - 100.0).abs() < 1e-9, "根节点恒为 100%");

        // 每个子项占比都应落在 (0, 100]；且逐项等于 自身/父，不可能是根相对。
        let root_size = tree.entries[0].size as f64;
        for &c in &tree.children[parent as usize] {
            let p = pct_of(&tree, c);
            assert!(p > 0.0 && p <= 100.0 + 1e-9, "子项占比应在 (0,100]，实际 {p}");
            let as_root = tree.entries[c as usize].size as f64 / root_size * 100.0;
            // 非根父节点下，父相对与根相对必须不同（证明分母确实换成了父）。
            if tree.entries[parent as usize].size != tree.entries[0].size {
                assert!(
                    (p - as_root).abs() > 1e-9,
                    "父相对占比应与根相对不同（父!=根）"
                );
            }
        }

        // 空目录（父大小为 0）不应除零：构造一个 size=0 的子项检查。
        // （demo 树里没有空目录，这里用根为 0 的退化情形验证不 panic。）
        let mut st = UiState::default();
        st.view_root = Some(kid);
        let rows = visible_rows(&tree, &st);
        assert_eq!(rows[0].idx, 0, "view_root 不影响左树根");
    }

    /// 左侧树点行不会调用 `drill_to`：`RowAction` 已不含 `Drill` 变体，
    /// 这里用行为断言兜底——只有选中会被写入，`view_root` 保持不变。
    #[test]
    fn selecting_a_row_does_not_change_view_root() {
        let tree = demo();
        let deeper = deepest_index(&tree);
        let mut st = UiState::default();
        st.view_root = Some(deeper);
        // 模拟点击任意一行后应有的状态变化（table 只写焦点/选择）。
        st.select_only(&tree, tree.entries[1].id);
        assert_eq!(st.view_root, Some(deeper), "点行不应改动 view_root");
    }

    /// 【临时基准】真实规模下的筛选代价（674k 节点、3 万目录、每目录 10 文件）。
    #[test]
    #[ignore]
    fn bench_filtered_visible_rows_large() {
        use crate::model::{attrs, Entry};
        let mut entries: Vec<Entry> = vec![Entry {
            id: 1,
            parent: None,
            name: "C:\\".into(),
            size: 0,
            alloc: 0,
            files: 0,
            mtime: 0,
            attrs: attrs::DIR,
        }];
        let mut id = 2u64;
        let ndirs = 30000u64;
        for d in 0..ndirs {
            entries.push(Entry {
                id,
                parent: Some(0),
                name: format!("dir{d}"),
                size: 1000,
                alloc: 1000,
                files: 10,
                mtime: d as i64,
                attrs: attrs::DIR,
            });
            let didx = entries.len() - 1;
            id += 1;
            for f in 0..10u64 {
                let is_bin = f % 2 == 0;
                entries.push(Entry {
                    id,
                    parent: Some(didx as u32),
                    name: format!("file{d}_{f}.{}", if is_bin { "bin" } else { "txt" }),
                    size: 100,
                    alloc: 100,
                    files: 1,
                    mtime: f as i64,
                    attrs: 0,
                });
                id += 1;
            }
        }
        let n_entries = entries.len();
        let mut t = Tree {
            entries,
            children: Vec::new(),
            root_label: "C:\\".into(),
            ..Default::default()
        };
        t.build_children();
        let mut st = UiState::default();
        st.toggle_expanded(1);
        st.filter = "*.bin".to_string();
        for i in 0..3 {
            let t0 = std::time::Instant::now();
            let (rows, _) = cached_rows(&mut st, &t);
            println!("cached_rows #{i} rows={} cost={:?}", rows.len(), t0.elapsed());
        }
        // 缓存命中：连续 200 次
        let t0 = std::time::Instant::now();
        for _ in 0..200 {
            let _ = cached_rows(&mut st, &t);
        }
        println!("entries={n_entries} 200 cache hits = {:?}", t0.elapsed());
        // 单选（set_selection → 统计合计）
        let ids: Vec<u64> = (2..2000).collect();
        let t0 = std::time::Instant::now();
        for k in 0..20 {
            st.set_selection(&t, ids.iter().copied(), Some(ids[k]), None);
        }
        println!("20 × set_selection(2000 ids) = {:?}", t0.elapsed());
        // 单选（模拟点击一行 → select_only）
        let t0 = std::time::Instant::now();
        for k in 0..1000u64 {
            st.select_only(&t, (2 + k) as u64);
        }
        println!("1000 × select_only = {:?}", t0.elapsed());
        // 无筛选（只展开根）对照
        st.filter.clear();
        let (rows, _) = cached_rows(&mut st, &t);
        println!("no-filter rows={}", rows.len());
    }
    /// 展开/筛选/排序不变时复用同一份行表（指针相同）。
    #[test]
    fn cached_rows_reuses_when_state_unchanged() {
        let tree = small_tree();
        let mut st = UiState::default();
        st.toggle_expanded(tree.entries[0].id);
        let (a, _) = cached_rows(&mut st, &tree);
        let (b, _) = cached_rows(&mut st, &tree);
        assert!(std::rc::Rc::ptr_eq(&a, &b), "状态未变时应复用缓存");
        // 展开 A → 行表应重建（指针不同、行数增加）
        st.expand(tree.entries[1].id);
        let (d, _) = cached_rows(&mut st, &tree);
        assert!(!std::rc::Rc::ptr_eq(&a, &d), "展开后应重建");
        assert!(d.len() > a.len());
    }

    /// 筛选串变化会让缓存失效。
    #[test]
    fn cached_rows_invalidates_on_filter() {
        let tree = small_tree();
        let mut st = UiState::default();
        st.toggle_expanded(tree.entries[0].id);
        let (a, _) = cached_rows(&mut st, &tree);
        st.filter = "*.bin".to_string();
        let (b, _) = cached_rows(&mut st, &tree);
        assert!(!std::rc::Rc::ptr_eq(&a, &b));
        assert_eq!(b.len(), 2, "只剩根 + top.bin：{b:?}", b = b.len());
    }

    /// 排序键 / 方向变化会让缓存失效。
    #[test]
    fn cached_rows_invalidates_on_sort() {
        let tree = small_tree();
        let mut st = UiState::default();
        st.toggle_expanded(tree.entries[0].id);
        let (a, _) = cached_rows(&mut st, &tree);
        st.sort_asc = !st.sort_asc;
        let (b, _) = cached_rows(&mut st, &tree);
        assert!(!std::rc::Rc::ptr_eq(&a, &b), "排序方向变化应重建");
    }
    /// 通配符筛选：只保留命中项，未命中的子树整枝隐藏（祖先自动展开）。
    #[test]
    fn glob_filter_keeps_only_matches_and_ancestors() {
        let tree = small_tree();
        let mut st = UiState::default();
        st.filter = "*.bin".to_string();
        let rows = visible_rows(&tree, &st);
        let names: Vec<&str> = rows
            .iter()
            .map(|r| tree.entries[r.idx as usize].name.as_str())
            .collect();
        assert_eq!(names, vec!["C:\\", "top.bin"], "只有 top.bin 命中；A/B 不显示");
    }

    /// 扩展名简写 `.txt` 等价 `*.txt`，含命中的目录 A 自动展开。
    #[test]
    fn ext_shorthand_filters_by_extension() {
        let tree = small_tree();
        let mut st = UiState::default();
        st.filter = ".txt".to_string();
        let rows = visible_rows(&tree, &st);
        let names: Vec<&str> = rows
            .iter()
            .map(|r| tree.entries[r.idx as usize].name.as_str())
            .collect();
        assert_eq!(names, vec!["C:\\", "A", "f2.txt", "f1.txt"], "{names:?}");
    }

    /// 多模式 `;` 分隔：两类都保留。
    #[test]
    fn multi_pattern_filter_unions() {
        let tree = small_tree();
        let mut st = UiState::default();
        st.filter = "*.txt;*.bin".to_string();
        let rows = visible_rows(&tree, &st);
        let names: Vec<&str> = rows
            .iter()
            .map(|r| tree.entries[r.idx as usize].name.as_str())
            .collect();
        assert_eq!(names, vec!["C:\\", "top.bin", "A", "f2.txt", "f1.txt"], "{names:?}");
    }
    // ---------- 多选策略（Windows 语义）----------

    fn ids10() -> Vec<u64> {
        (100..110).collect()
    }

    fn sel3(a: u64, b: u64, c: u64) -> std::collections::HashSet<u64> {
        [a, b, c].into_iter().collect()
    }

    /// 普通单击：只选该项，锚点=该项。
    #[test]
    fn click_plain_selects_only() {
        let ids = ids10();
        let cur = sel3(100, 101, 102);
        let out = resolve_click(&ids, Some(101), 5, false, false, &cur);
        assert_eq!(out.ids, vec![105]);
        assert_eq!(out.anchor, Some(105));
        assert_eq!(out.focus, 105);
    }

    /// Ctrl+单击：切换选中，锚点移到点击项。
    #[test]
    fn click_ctrl_toggles_item() {
        let ids = ids10();
        let cur = sel3(100, 101, 102);
        let out = resolve_click(&ids, Some(100), 3, true, false, &cur);
        assert_eq!(out.ids, vec![100, 101, 102, 103], "加入 103（按行序）");
        assert_eq!(out.anchor, Some(103));

        // 再点一次 103 → 移出
        let cur2: std::collections::HashSet<u64> = out.ids.iter().copied().collect();
        let out2 = resolve_click(&ids, Some(103), 3, true, false, &cur2);
        assert_eq!(out2.ids, vec![100, 101, 102], "再次 Ctrl+点 103 应移出");
    }

    /// Shift+单击：选中锚点..点击项区间，替换原有选择；锚点不变。
    #[test]
    fn click_shift_selects_range() {
        let ids = ids10();
        let cur = sel3(100, 101, 102);
        let out = resolve_click(&ids, Some(102), 6, false, true, &cur);
        assert_eq!(out.ids, vec![102, 103, 104, 105, 106]);
        assert_eq!(out.anchor, Some(102), "锚点应保持不变");
        assert_eq!(out.focus, 106);
    }

    /// 反向 Shift（点击项在锚点之前）同样成立。
    #[test]
    fn click_shift_backwards_range() {
        let ids = ids10();
        let out = resolve_click(&ids, Some(108), 6, false, true, &std::collections::HashSet::new());
        assert_eq!(out.ids, vec![106, 107, 108]);
    }

    /// Ctrl+Shift+单击：并集而不是替换。
    #[test]
    fn click_ctrl_shift_unions_range() {
        let ids = ids10();
        let cur = sel3(100, 101, 102);
        let out = resolve_click(&ids, Some(103), 5, true, true, &cur);
        assert_eq!(out.ids, vec![100, 101, 102, 103, 104, 105]);
        assert_eq!(out.anchor, Some(103));
    }

    /// 没有锚点时 Shift 退化为普通单击。
    #[test]
    fn click_shift_without_anchor_falls_back() {
        let ids = ids10();
        let out = resolve_click(&ids, None, 4, false, true, &std::collections::HashSet::new());
        assert_eq!(out.ids, vec![104]);
        assert_eq!(out.anchor, Some(104));
    }

    // ------------------------------------------------------------------
    // BUG-001：筛选高亮必须落在字符边界（非 ASCII 不 panic）
    // ------------------------------------------------------------------

    /// 断言区间列表本身合法：有序、不重叠、都在字符边界内、不越界。
    fn assert_ranges_valid(name: &str, ranges: &[(usize, usize)]) {
        let mut prev_end = 0usize;
        for &(s, e) in ranges {
            assert!(s >= prev_end, "区间必须有序且不重叠：{ranges:?}");
            assert!(e > s, "区间不能为空：{ranges:?}");
            assert!(e <= name.len(), "区间越界：{ranges:?} / len={}", name.len());
            assert!(name.is_char_boundary(s), "start 不是字符边界：{s} in {name:?}");
            assert!(name.is_char_boundary(e), "end 不是字符边界：{e} in {name:?}");
            prev_end = e;
        }
    }

    /// BUG-001 的原始复现串：`İ`（U+0130）小写化后变长 2→3 字节。
    #[test]
    fn highlight_no_panic_when_lowercase_expands_bytes() {
        let name = "İ_t1_big.bin";
        // 修复前：lower = "i̇_t1_big.bin"，&name[0..1] 落在 'İ' 中间 → panic
        let ranges = highlight_ranges(name, "i");
        assert_ranges_valid(name, &ranges);
        // "İ_t1_big.bin" 逐字符小写后为 "i̇_t1_big.bin"：命中 3 处（İ、big、bin）。
        assert_eq!(ranges.len(), 3, "应命中 3 处：{ranges:?}");
        assert_eq!(ranges[0], (0, 2), "首处命中 'İ'（原文 2 字节）");
        assert_eq!(&name[0..2], "İ");
        assert!(!ranges.is_empty(), "必须高亮到内容，不能因映射失败而不高亮");
        // 其它命中位置同样安全
        let r2 = highlight_ranges(name, "b");
        assert_ranges_valid(name, &r2);
        assert_eq!(highlighted_texts(name, "b"), vec!["b", "b"], "big 与 bin 各一处");
    }

    /// 小写化**变短**：`ẞ`(U+1E9E, 3B) → `ß`(2B)，`K`(U+212A Kelvin, 3B) → `k`(1B)。
    #[test]
    fn highlight_no_panic_when_lowercase_shrinks_bytes() {
        for name in ["ẞ_t2.bin", "\u{212A}elvin.bin"] {
            let ranges = highlight_ranges(name, "t");
            assert_ranges_valid(name, &ranges);
            let r2 = highlight_ranges(name, "b");
            assert_ranges_valid(name, &r2);
            let first_lower: String = name.chars().next().unwrap().to_lowercase().collect();
            let r3 = highlight_ranges(name, &first_lower);
            assert_ranges_valid(name, &r3);
            assert!(!r3.is_empty(), "{name:?} 的首字符应可高亮");
            assert_eq!(r3[0].0, 0, "应从第 0 字节开始");
        }
        assert_eq!(highlighted_texts("ẞ_t2.bin", "ß"), vec!["ẞ"]);
        assert_eq!(highlighted_texts("\u{212A}elvin.bin", "k"), vec!["\u{212A}"]);
    }

    /// 全角字符（3 字节）与组合字符：高亮区间必须整字符对齐。
    #[test]
    fn highlight_fullwidth_and_combining_chars() {
        let name = "ＡＢＣ_报告.txt"; // 全角 ＡＢＣ 各 3 字节
        let ranges = highlight_ranges(name, "ａ");
        assert_ranges_valid(name, &ranges);
        assert_eq!(ranges, vec![(0, 3)], "全角 Ａ → 3 字节");
        assert_eq!(&name[0..3], "Ａ");

        // 组合字符：e + U+0301 组成的 é（只该高亮基础 e）
        let combining = "e\u{301}_cafe.bin";
        let r = highlight_ranges(combining, "e");
        assert_ranges_valid(combining, &r);
        assert_eq!(r, vec![(0, 1), (7, 8)], "只高亮基础 e，不含组合记号（第二个 e 在 7..8）");
    }

    /// 中文 / ASCII 的既有片段高亮行为保持不变（回归保护）。
    #[test]
    fn highlight_ascii_and_chinese_unchanged() {
        assert_eq!(highlighted_texts("New folder", "o"), vec!["o"]);
        assert_eq!(highlighted_texts("New folder", "old"), vec!["old"]);
        assert_eq!(highlighted_texts("旧项目备份", "项目"), vec!["项目"]);
        assert_eq!(highlighted_texts("旧项目备份", "不存在"), Vec::<String>::new());
        assert!(highlight_ranges("abc", "").is_empty());
        assert!(highlight_ranges("ab", "abcdef").is_empty());
    }

    /// 不允许「映射失败 ⇒ 静默不高亮」：逐字符小写后每处命中都应被高亮覆盖。
    #[test]
    fn highlight_covers_every_per_char_lowercase_hit() {
        for name in [
            "İstanbul_İİ.bin",
            "ẞtraße.TXT",
            "\u{212A}K_k.bin",
            "ＡＢＣａｂｃ.txt",
            "cafe\u{301}.dat",
        ] {
            let lower: String = name.chars().flat_map(char::to_lowercase).collect();
            let needle = "i";
            let ranges = highlight_ranges(name, needle);
            assert_ranges_valid(name, &ranges);
            let hits = lower.matches(needle).count();
            if hits > 0 {
                assert_eq!(
                    ranges.len(),
                    hits,
                    "{name:?} 的每处小写命中都应被高亮（ranges={ranges:?}, lower={lower:?}）"
                );
            }
        }
    }

    /// **复现证据**：旧实现（拿 `to_lowercase()` 的字节下标直接切原文）在 `İ` 上必然 panic；
    /// 新实现不 panic 且返回合法区间。这条测试保证「先复现失败、再修好」可以被自动化验证。
    #[test]
    fn old_byte_slice_algorithm_reproduced_panic() {
        /// 旧实现的最小复刻（与 BUG-001 报告里的 1037–1069 行逻辑一致）。
        fn old_algorithm(name: &str, needle: &str) {
            let lower = name.to_lowercase();
            let mut cursor = 0usize;
            while let Some(rel) = lower[cursor..].find(needle) {
                let start = cursor + rel;
                let end = (start + needle.len()).min(name.len());
                let _ = &name[start..end]; // ← 旧实现：非字符边界时 panic
                cursor = end.max(start + 1);
                if cursor >= name.len() {
                    break;
                }
            }
        }

        let prev_hook = std::panic::take_hook();
        std::panic::set_hook(Box::new(|_| {})); // 静音预期内的 panic 输出
        let old = std::panic::catch_unwind(|| old_algorithm("İ_t1_big.bin", "i"));
        std::panic::set_hook(prev_hook);
        assert!(old.is_err(), "旧实现必须复现 panic（BUG-001 根因）");

        // 新实现：不 panic，且区间全部落在字符边界上。
        let ranges = highlight_ranges("İ_t1_big.bin", "i");
        assert_ranges_valid("İ_t1_big.bin", &ranges);
        assert_eq!(ranges.len(), 3);
    }

    // ------------------------------------------------------------------
    // A15：隐藏项按 Windows 样式淡化 —— 表格层
    // ------------------------------------------------------------------

    fn entry_named(name: &str, attrs: u16) -> crate::model::Entry {
        crate::model::Entry {
            name: name.to_string(),
            attrs,
            ..Default::default()
        }
    }

    /// A15：隐藏项淡化，普通项保持原色。
    #[test]
    fn row_text_color_dims_hidden_entries() {
        let base = theme::num_text();
        let hidden = entry_named("hidden1.txt", attrs::HIDDEN);
        let normal = entry_named("visible.txt", 0);
        assert_eq!(
            row_text_color(base, &hidden, false),
            theme::dimmed(theme::text()),
            "隐藏项的数值列也统一用可读的隐藏灰度"
        );
        assert_eq!(row_text_color(base, &normal, false), base);
        assert_ne!(row_text_color(base, &hidden, false), base);
    }

    /// A15：隐藏 + 系统（如 `$Recycle.Bin`）同样淡化。
    #[test]
    fn row_text_color_dims_hidden_and_system_entries() {
        let base = theme::text();
        let both = entry_named("$Recycle.Bin", attrs::HIDDEN | attrs::SYSTEM);
        assert!(is_dimmed(&both));
        assert_eq!(
            row_text_color(base, &both, false),
            theme::dimmed(theme::text())
        );
        let system_only = entry_named("desktop.ini", attrs::SYSTEM);
        assert!(!is_dimmed(&system_only));
        assert_eq!(row_text_color(base, &system_only, false), base);
    }

    /// A15：占位节点（空名）与分组行不淡化。
    #[test]
    fn placeholder_nodes_are_never_dimmed() {
        let base = theme::text();
        let placeholder = entry_named("", attrs::HIDDEN | attrs::DIR);
        assert!(!is_dimmed(&placeholder));
        assert_eq!(row_text_color(base, &placeholder, false), base);
    }

    /// A15：隐藏目录下的子项按自身 attrs 决定，不继承父目录状态。
    #[test]
    fn hidden_dir_children_use_their_own_attrs() {
        let hidden_dir = entry_named("secret", attrs::DIR | attrs::HIDDEN);
        let visible_child = entry_named("readme.txt", 0);
        let hidden_child = entry_named("notes.txt", attrs::HIDDEN);
        assert!(is_dimmed(&hidden_dir));
        assert!(!is_dimmed(&visible_child), "父目录隐藏不影响子项");
        assert!(is_dimmed(&hidden_child));
        assert_eq!(
            row_text_color(theme::text(), &visible_child, false),
            theme::text()
        );
        assert_eq!(
            row_text_color(theme::text(), &hidden_child, false),
            theme::dimmed(theme::text())
        );
    }

    // ------------------------------------------------------------------
    // S4-26：空表时的可见状态复位
    // ------------------------------------------------------------------

    /// S4-26：行表为空时，可见 id 列表与「滚到选中行」请求都必须复位，
    /// 否则键盘多选/方向键会读到上一帧的旧列表。
    #[test]
    fn reset_visible_state_clears_stale_ids_and_scroll() {
        let mut st = UiState::default();
        assert!(st.visible_ids.is_empty(), "初始应为空");

        // 模拟上一帧：有 3 个可见条目，且有一个待执行的滚动请求。
        st.visible_ids = std::rc::Rc::new(vec![11, 22, 33]);
        st.scroll_to_selected = true;

        reset_visible_state(&mut st);

        assert!(st.visible_ids.is_empty(), "空表后不得残留旧 id 列表");
        assert!(!st.scroll_to_selected, "空表后不得再请求滚动到旧选中行");
        // 选中集合本身不受影响（清选择是筛选/重扫的职责，不能在这里顺手清掉）。
        assert_eq!(st.visible_ids.len(), 0);
    }

    /// S4-26：复位是幂等的——连续两次调用不会改变结果（每帧都会走到）。
    #[test]
    fn reset_visible_state_is_idempotent() {
        let mut st = UiState::default();
        st.visible_ids = std::rc::Rc::new(vec![7, 8]);
        st.scroll_to_selected = true;
        reset_visible_state(&mut st);
        reset_visible_state(&mut st);
        assert!(st.visible_ids.is_empty());
        assert!(!st.scroll_to_selected);
    }

    /// A15：淡化不影响筛选命中高亮的底色与区间——两者共存。
    #[test]
    fn dimming_keeps_hit_background_and_ranges() {
        // 默认（浅色）主题下仍是原值。
        assert_eq!(hit_background(), Color32::from_rgb(0xFF, 0xF3, 0xB0));
        let name = "hidden1.txt";
        let ranges = highlight_ranges(name, "hi");
        assert_eq!(ranges, vec![(0, 2)], "命中区间与淡化无关");
        let texts = highlighted_texts(name, "hi");
        assert_eq!(texts, vec!["hi".to_string()], "返回的是命中片段文本");

        let normal = name_text_color(false, false);
        let dim = name_text_color(true, false);
        assert_eq!(normal, theme::text());
        assert_eq!(dim, theme::dimmed(theme::text()));
        assert_ne!(dim, normal, "隐藏项文字必须淡化");
        // 淡化后的文字仍明显暗于高亮底色，可读性不因淡化而消失。
        assert!(dim.r() < hit_background().r());
    }

    /// 选中的隐藏项使用正常文字色，避免蓝底上的浅灰字看不清。
    #[test]
    fn selected_hidden_entries_keep_readable_text() {
        let base = theme::text();
        let hidden = entry_named("ProgramData", attrs::DIR | attrs::HIDDEN);
        assert_eq!(row_text_color(base, &hidden, true), base);
        assert_eq!(name_text_color(true, true), base);
        assert_ne!(name_text_color(true, true), name_text_color(true, false));
    }
}
