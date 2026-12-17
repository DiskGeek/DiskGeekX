//! 右键菜单 + 命令条导出下拉。
//!
//! 布局：`#menu` 区块（`.menu` / `.mi` / `.msep` / `.mi.danger` / `.mi.disabled`）。
//!
//! # 动作边界
//! 「在资源管理器中打开」「复制完整路径/名称」是只读操作；
//! 「临时/永久排除」只影响结果视图（永久项写入设置）；
//! 「删除到回收站」和「更多 Windows 命令」会交给 Shell 执行，**必须先经用户确认**
//! （删除有原生确认框；原生菜单由 Explorer 自己处理确认）。

use egui::{Align2, Color32, Id, Pos2, Rect, Rounding, Sense, Stroke, Vec2};

use crate::ui::{icons, theme, SpaceLensApp};

/// 菜单几何（原型 `.menu{min-width:212px;padding:5px;border-radius:6px}`）。
const MENU_MIN_W: f32 = 212.0;
const MENU_PAD: f32 = 5.0;
const ITEM_H: f32 = 28.0;
const SEP_H: f32 = 9.0;
const ITEM_PAD_X: f32 = 9.0;
const ICON_W: f32 = 14.0;
const ICON_GAP: f32 = 9.0;
const SCREEN_MARGIN: f32 = 12.0;

/// 菜单状态（挂在 [`crate::ui::UiState`] 上）。
#[derive(Default)]
pub struct MenuState {
    /// 右键上下文菜单。
    pub context: Option<ContextMenu>,
    /// 上一帧绘制出的菜单矩形（用于「点外部关闭」判定）。
    last_rect: Option<Rect>,
}

/// 右键菜单：位置 + 目标节点（`Entry.id`）。
pub struct ContextMenu {
    pub pos: Pos2,
    pub target_id: Option<u64>,
}

impl MenuState {
    pub fn any_open(&self) -> bool {
        self.context.is_some()
    }

    /// 关闭全部菜单；返回关闭前是否有菜单打开。
    pub fn close_all(&mut self) -> bool {
        let was_open = self.any_open();
        self.context = None;
        was_open
    }

    /// 在屏幕坐标 `pos` 处打开右键菜单。
    pub fn open_context(&mut self, pos: Pos2, target_id: Option<u64>) {
        self.context = Some(ContextMenu { pos, target_id });
    }
}

// ---------- 菜单项模型 ----------

#[derive(Clone, Copy, Debug)]
enum MenuIcon {
    Open,
    Copy,
    Expand,
    Refresh,
    Exclude,
    Trash,
    More,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ItemKind {
    Normal,
    /// `危险` 项（红字红图标）。
    Danger,
    /// 禁用项（灰字灰图标、无悬停高亮）。
    Disabled,
}

#[derive(Clone, Copy, Debug)]
enum Item {
    Row {
        label: &'static str,
        shortcut: Option<&'static str>,
        icon: MenuIcon,
        kind: ItemKind,
    },
    Sep,
}

impl Item {
    fn row(label: &'static str, shortcut: Option<&'static str>, icon: MenuIcon) -> Self {
        Item::Row {
            label,
            shortcut,
            icon,
            kind: ItemKind::Normal,
        }
    }

    fn row_kind(
        label: &'static str,
        shortcut: Option<&'static str>,
        icon: MenuIcon,
        kind: ItemKind,
    ) -> Self {
        Item::Row {
            label,
            shortcut,
            icon,
            kind,
        }
    }

    fn height(&self) -> f32 {
        match self {
            Item::Row { .. } => ITEM_H,
            Item::Sep => SEP_H,
        }
    }

    /// S4-10：该项是否会真正下发动作。`Disabled` 行与分隔行都返回 `false`。
    fn dispatchable(&self) -> bool {
        matches!(self, Item::Row { kind, .. } if *kind != ItemKind::Disabled)
    }

    /// S4-08：右侧快捷键提示（分隔行没有提示）。
    fn shortcut(&self) -> Option<&'static str> {
        match self {
            Item::Row { shortcut, .. } => *shortcut,
            Item::Sep => None,
        }
    }
}

/// 右键菜单的语义动作（顺序与原型一致）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Act {
    Open,
    CopyPath,
    CopyName,
    Expand,
    RefreshBranch,
    ExcludeTemp,
    ExcludePermanent,
    Delete,
    MoreCommands,
}

/// 绘制右键菜单。由 `SpaceLensApp::update` 每帧调用。
pub fn show(app: &mut SpaceLensApp, ctx: &egui::Context) {
    if !app.ui.menu.any_open() {
        app.ui.menu.last_rect = None;
        return;
    }
    let pointer_click = ctx.input(|i| i.pointer.any_click());
    let pointer_pos = ctx.input(|i| i.pointer.interact_pos());

    // 右键上下文菜单
    let context_open = app.ui.menu.context.as_ref().map(|c| (c.pos, c.target_id));
    if let Some((pos, target_id)) = context_open {
        let idx = match (&app.state.tree, target_id) {
            (Some(tree), Some(id)) => tree
                .entries
                .iter()
                .position(|e| e.id == id)
                .map(|i| i as u32),
            _ => None,
        };
        let has_children = match (&app.state.tree, idx) {
            (Some(tree), Some(i)) => !tree.children[i as usize].is_empty(),
            _ => false,
        };

        let items = context_items(has_children);
        let (rect, clicked) = draw_menu(ctx, pos, &items);
        app.ui.menu.last_rect = Some(rect);

        if let Some(i) = clicked {
            app.ui.menu.close_all();
            // S4-10：禁用项在分发处直接「不动作」——不弹提示、不改状态。
            if !context_item_disabled(i) {
                if let Some(act) = context_act(i) {
                    run_context_act(app, ctx, idx, act);
                }
            }
            return;
        }
        if pointer_click && pointer_pos.is_some_and(|p| !rect.contains(p)) {
            app.ui.menu.close_all();
        }
        return;
    }
}

/// 原型 `openMenu()` 的项顺序；破坏性项（删除）用危险色，执行前弹原生确认。
fn context_items(has_children: bool) -> Vec<Item> {
    let mut items = vec![
        Item::row(
            crate::i18n::t(crate::i18n::Key::OpenInExplorer),
            None,
            MenuIcon::Open,
        ),
        Item::Sep,
        Item::row(
            crate::i18n::t(crate::i18n::Key::CopyFullPath),
            Some("Ctrl+C"),
            MenuIcon::Copy,
        ),
        Item::row(
            crate::i18n::t(crate::i18n::Key::CopyName),
            None,
            MenuIcon::Copy,
        ),
        Item::Sep,
    ];
    // 「展开子树」「重新扫描」对文件/空目录禁用（原型 `isFileGroup ? 'disabled' : ''`）。
    let leaf_kind = if has_children {
        ItemKind::Normal
    } else {
        ItemKind::Disabled
    };
    items.push(Item::row_kind(
        crate::i18n::t(crate::i18n::Key::ExpandSubtree),
        None,
        MenuIcon::Expand,
        leaf_kind,
    ));
    items.push(Item::row_kind(
        // S4-09：本项实际行为是「按当前目标重新扫描整卷」，不叫「刷新此分支」以免误导。
        // 快捷键仍是 Shift+F5，与 `handle_shortcuts` 保持一致。
        crate::i18n::t(crate::i18n::Key::Rescan),
        Some("Shift+F5"),
        MenuIcon::Refresh,
        leaf_kind,
    ));
    items.push(Item::Sep);
    items.push(Item::row_kind(
        crate::i18n::t(crate::i18n::Key::ExcludeTemp),
        None,
        MenuIcon::Exclude,
        ItemKind::Normal,
    ));
    items.push(Item::row_kind(
        crate::i18n::t(crate::i18n::Key::ExcludePermanent),
        None,
        MenuIcon::Exclude,
        ItemKind::Normal,
    ));
    items.push(Item::Sep);
    // 删除是不可逆感最强的操作：用危险色，且动作前弹原生确认框。
    items.push(Item::row_kind(
        crate::i18n::t(crate::i18n::Key::DeleteToRecycleBin),
        None,
        MenuIcon::Trash,
        ItemKind::Danger,
    ));
    items.push(Item::Sep);
    // 原生 Shell 菜单包含重命名、移动、属性等命令；点击时按光标位置弹出。
    items.push(Item::row_kind(
        crate::i18n::t(crate::i18n::Key::MoreCommands),
        None,
        MenuIcon::More,
        ItemKind::Normal,
    ));
    items
}

/// 第 `index` 个菜单项对应的动作（`Sep` 返回 `None`）。
fn context_act(index: usize) -> Option<Act> {
    const ORDER: [Option<Act>; 14] = [
        Some(Act::Open),
        None,
        Some(Act::CopyPath),
        Some(Act::CopyName),
        None,
        Some(Act::Expand),
        Some(Act::RefreshBranch),
        None,
        Some(Act::ExcludeTemp),
        Some(Act::ExcludePermanent),
        None,
        Some(Act::Delete),
        None,
        Some(Act::MoreCommands),
    ];
    ORDER.get(index).copied().flatten()
}

/// S4-10：第 `index` 个菜单项是否为**禁用项**（单击、双击、回车都不产生动作，也不弹提示）。
///
/// 直接查 [`context_items`] 的真实列表，不另维护「禁用表」，避免与文案表顺序漂移。
fn context_item_disabled(index: usize) -> bool {
    context_items(true)
        .iter()
        .nth(index)
        .is_some_and(|item| !item.dispatchable())
}

fn run_context_act(app: &mut SpaceLensApp, ctx: &egui::Context, idx: Option<u32>, act: Act) {
    match act {
        Act::Open => {
            if let Some(i) = idx {
                app.reveal_in_explorer(ctx, i);
            }
        }
        Act::CopyPath => {
            if let Some(i) = idx {
                app.copy_path(ctx, i);
            }
        }
        Act::CopyName => {
            if let Some(i) = idx {
                app.copy_name(ctx, i);
            }
        }
        Act::Expand => {
            if let Some(i) = idx {
                app.expand_subtree(i);
            }
        }
        // S4-09：菜单文案已改为「重新扫描」；实现仍是**整目标重扫**（引擎只支持整卷扫描，
        // 分支级增量刷新未实现，见 `SpaceLensApp::refresh_branch` 的说明）。
        Act::RefreshBranch => {
            if let Some(i) = idx {
                app.refresh_branch(i);
            }
        }
        Act::ExcludeTemp => {
            if let Some(i) = idx {
                app.exclude_entry(i, false);
            }
        }
        Act::ExcludePermanent => {
            if let Some(i) = idx {
                app.exclude_entry(i, true);
            }
        }
        Act::Delete => {
            if let Some(i) = idx {
                app.delete_entry(ctx, i);
            }
        }
        Act::MoreCommands => {
            if let Some(i) = idx {
                app.more_windows_commands(i);
            }
        }
    }
}

// ---------- 绘制 ----------

/// 绘制一个菜单；返回（菜单矩形，被点击的项下标）。
fn draw_menu(ctx: &egui::Context, pos: Pos2, items: &[Item]) -> (Rect, Option<usize>) {
    let font = theme::body(12.5);
    let small = theme::body(11.0);

    // 宽度：max(212, 最大标签宽 + 图标 + 快捷键 + 内边距)。
    let mut max_label = 0.0f32;
    let mut max_short = 0.0f32;
    for item in items {
        if let Item::Row {
            label, shortcut, ..
        } = item
        {
            max_label = max_label.max(measure(ctx, label, &font));
            if let Some(s) = shortcut {
                max_short = max_short.max(measure(ctx, s, &small));
            }
        }
    }
    let width =
        (ITEM_PAD_X * 2.0 + ICON_W + ICON_GAP + max_label + 18.0 + max_short + 8.0).max(MENU_MIN_W);
    let height: f32 = items.iter().map(Item::height).sum::<f32>() + MENU_PAD * 2.0;

    let screen = ctx.screen_rect();
    let x = pos
        .x
        .min(screen.right() - width - SCREEN_MARGIN)
        .max(screen.left() + SCREEN_MARGIN);
    let y = pos
        .y
        .min(screen.bottom() - height - SCREEN_MARGIN)
        .max(screen.top() + SCREEN_MARGIN);
    let rect = Rect::from_min_size(egui::pos2(x, y), Vec2::new(width, height));

    let mut clicked = None;
    egui::Area::new(Id::new("spacelens-menu-layer"))
        .order(egui::Order::Foreground)
        .fixed_pos(rect.min)
        .interactable(true)
        .show(ctx, |ui| {
            let painter = ui.painter();
            // 阴影（`.menu{box-shadow:0 8px 28px rgba(0,0,0,.18)}` 的近似）
            painter.rect_filled(
                rect.translate(Vec2::new(0.0, 3.0)),
                Rounding::same(theme::RADIUS_MENU),
                Color32::from_black_alpha(28),
            );
            painter.rect_filled(rect, Rounding::same(theme::RADIUS_MENU), theme::surface());
            painter.rect_stroke(
                rect,
                Rounding::same(theme::RADIUS_MENU),
                Stroke::new(1.0_f32, theme::border_strong()),
            );

            let mut y = rect.top() + MENU_PAD;
            for (i, item) in items.iter().enumerate() {
                match item {
                    Item::Sep => {
                        // 原型 `.msep{height:1px;background:#EFEFEF;margin:4px 6px}`。
                        // 把线对齐到整数像素中心的半像素处（y+0.5）以获得实心 1px，
                        // 否则小数坐标会被抗锯齿摊成两行半透明灰线，看起来像「只有间距没有线」。
                        let sep_y = (y + SEP_H * 0.5).floor() + 0.5;
                        theme::hline(
                            ui.painter(),
                            (rect.left() + 6.0)..=(rect.right() - 6.0),
                            sep_y,
                            theme::menu_sep(),
                        );
                        y += SEP_H;
                    }
                    item @ Item::Row {
                        label, icon, kind, ..
                    } => {
                        let row = Rect::from_min_size(
                            egui::pos2(rect.left() + MENU_PAD, y),
                            Vec2::new(rect.width() - MENU_PAD * 2.0, ITEM_H),
                        );
                        let resp =
                            ui.interact(row, Id::new(("spacelens-menu-item", i)), Sense::click());
                        let disabled = *kind == ItemKind::Disabled;
                        if resp.hovered() && !disabled {
                            let bg = if *kind == ItemKind::Danger {
                                theme::danger_bg()
                            } else {
                                theme::sel()
                            };
                            ui.painter().rect_filled(row, Rounding::same(4.0), bg);
                        }
                        let (fg, icon_color) = match kind {
                            ItemKind::Normal => (theme::text(), theme::text_2()),
                            ItemKind::Danger => (theme::red(), theme::red()),
                            ItemKind::Disabled => (theme::text_disabled(), theme::text_disabled()),
                        };
                        let icon_rect = Rect::from_center_size(
                            egui::pos2(row.left() + ITEM_PAD_X + ICON_W * 0.5, row.center().y),
                            Vec2::splat(ICON_W),
                        );
                        draw_icon(ui.painter(), icon_rect, *icon, icon_color);
                        ui.painter().text(
                            egui::pos2(icon_rect.right() + ICON_GAP, row.center().y),
                            Align2::LEFT_CENTER,
                            *label,
                            font.clone(),
                            fg,
                        );
                        if let Some(short) = item.shortcut() {
                            ui.painter().text(
                                egui::pos2(row.right() - ITEM_PAD_X, row.center().y),
                                Align2::RIGHT_CENTER,
                                short,
                                small.clone(),
                                if disabled {
                                    theme::text_disabled()
                                } else {
                                    theme::text_3()
                                },
                            );
                        }
                        if resp.clicked() && !disabled {
                            clicked = Some(i);
                        }
                        y += ITEM_H;
                    }
                }
            }
        });

    (rect, clicked)
}

fn draw_icon(painter: &egui::Painter, rect: Rect, icon: MenuIcon, color: Color32) {
    match icon {
        MenuIcon::Open => icons::menu_open(painter, rect, color),
        MenuIcon::Copy => icons::menu_copy(painter, rect, color),
        MenuIcon::Expand => icons::menu_expand(painter, rect, color),
        MenuIcon::Refresh => icons::refresh(painter, rect, color),
        MenuIcon::Exclude => icons::menu_exclude(painter, rect, color),
        MenuIcon::Trash => icons::menu_trash(painter, rect, color),
        MenuIcon::More => icons::menu_more(painter, rect, color),
    }
}

fn measure(ctx: &egui::Context, text: &str, font: &egui::FontId) -> f32 {
    ctx.fonts(|f| {
        f.layout_no_wrap(text.to_owned(), font.clone(), Color32::PLACEHOLDER)
            .size()
            .x
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn context_menu_matches_prototype_order() {
        let items = context_items(true);
        // 14 项（含 5 条分隔线）：顺序严格照原型 `openMenu()`。
        assert_eq!(items.len(), 14);
        let labels: Vec<&str> = items
            .iter()
            .filter_map(|i| match i {
                Item::Row { label, .. } => Some(*label),
                _ => None,
            })
            .collect();
        assert_eq!(
            labels,
            vec![
                "在资源管理器中打开",
                "复制完整路径",
                "复制名称",
                "展开子树",
                "重新扫描",
                "本次运行排除",
                "始终排除",
                "删除到回收站",
                "更多 Windows 命令",
            ]
        );
        assert_eq!(context_act(0), Some(Act::Open));
        assert_eq!(context_act(11), Some(Act::Delete));
    }

    #[test]
    fn destructive_items_are_enabled_and_dispatched() {
        let items = context_items(true);
        for (idx, label, want) in [
            (8, "本次运行排除", ItemKind::Normal),
            (9, "始终排除", ItemKind::Normal),
            (11, "删除到回收站", ItemKind::Danger),
            (13, "更多 Windows 命令", ItemKind::Normal),
        ] {
            match &items[idx] {
                Item::Row { label: l, kind, .. } => {
                    assert_eq!(*l, label);
                    assert_eq!(*kind, want);
                }
                Item::Sep => panic!("{label} 必须是菜单行"),
            }
            assert!(items[idx].dispatchable(), "{label} 必须可点击");
            assert!(!context_item_disabled(idx), "{label} 不应再置灰");
            assert!(context_act(idx).is_some(), "{label} 必须绑定动作");
        }
        // 删除用危险色（红字），其余是普通项。
        assert!(matches!(
            items[11],
            Item::Row {
                kind: ItemKind::Danger,
                ..
            }
        ));
    }

    #[test]
    fn leaf_target_disables_subtree_actions() {
        let items = context_items(false);
        let mut disabled = Vec::new();
        for item in &items {
            if let Item::Row { label, kind, .. } = item {
                if *kind == ItemKind::Disabled {
                    disabled.push(*label);
                }
            }
        }
        assert!(disabled.contains(&"展开子树"));
        assert!(disabled.contains(&"重新扫描"));
    }

    /// A15 / S4-08：「在资源管理器中打开」不再显示 `Enter` 提示。
    ///
    /// Enter 键从未实现，该项的真实行为是资源管理器 `/select`（只读定位）；
    /// 只去掉提示，不改文案、不改行为。
    #[test]
    fn open_in_explorer_has_no_enter_hint() {
        let items = context_items(true);
        let open = items.first().expect("菜单至少有一项");
        assert_eq!(
            open.shortcut(),
            None,
            "「在资源管理器中打开」不应再显示快捷键"
        );
        assert_ne!(open.shortcut(), Some("Enter"), "S4-08：Enter 提示必须移除");
        match open {
            Item::Row { label: l, kind, .. } => {
                assert_eq!(*l, "在资源管理器中打开");
                assert_eq!(*kind, ItemKind::Normal);
            }
            Item::Sep => panic!("第一项必须是菜单行"),
        }
        // 其它快捷键提示不受影响。
        let ctrl_c = items
            .iter()
            .find(|i| matches!(i, Item::Row { label, .. } if *label == "复制完整路径"))
            .and_then(Item::shortcut);
        assert_eq!(ctrl_c, Some("Ctrl+C"));
    }

    /// A15 / S4-10：禁用项不产生动作（空目录的展开/重扫仍禁用）。
    #[test]
    fn disabled_menu_items_do_not_dispatch() {
        let items = context_items(true);
        // 有子项的目录：全部动作可用（破坏性项现在已启用）。
        for idx in [8, 9, 11, 13] {
            assert!(items[idx].dispatchable());
            assert!(!context_item_disabled(idx));
            assert!(context_act(idx).is_some());
        }
        assert_eq!(items[11].shortcut(), None, "不再提供删除快捷键");
        assert_eq!(context_act(2), Some(Act::CopyPath));
        assert!(!context_item_disabled(2));
    }

    /// S4-09：`刷新此分支` → `重新扫描`（实现仍是整目标重扫）；Shift+F5 提示保留。
    #[test]
    fn refresh_item_renamed_to_rescan() {
        let items = context_items(true);
        let row = &items[6];
        match row {
            Item::Row {
                label, shortcut, ..
            } => {
                assert_eq!(*label, "重新扫描", "S4-09 文案应为「重新扫描」");
                assert_eq!(*shortcut, Some("Shift+F5"), "Shift+F5 提示必须保留");
            }
            Item::Sep => panic!("下标 6 应为菜单行"),
        }
        assert_eq!(context_act(6), Some(Act::RefreshBranch));
        // 旧的误导性文案不应再出现。
        assert!(
            !items.iter().any(|i| matches!(
                i,
                Item::Row { label, .. } if label.contains("刷新此分支")
            )),
            "不应再出现「刷新此分支」"
        );
    }
}
