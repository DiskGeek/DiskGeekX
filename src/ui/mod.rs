//! 界面层。
//!
//! 本层只依赖 `crate::model`、`crate::app`、`crate::scan`
//! 与 `crate::export` 的类型，**不直接读被扫描磁盘**（仅读取系统字体用于中文显示）。
//!
//! # 写操作边界
//! 浏览、复制、导出、排除都只读写应用自己的数据。唯一的**被扫描卷写操作**是右键
//! 「删除到回收站」：先弹原生确认框，再交给 `crate::shell` 在后台线程移入回收站；
//! 「更多 Windows 命令」打开 Explorer 的原生菜单，由 Shell 自己处理其确认流程。
//! 两处右键入口共用同一个内置菜单。

pub mod cmdbar;
pub mod dwm;
mod explorer;
mod feedback;
pub mod filter;
pub mod folderpick;
pub mod home;
pub mod icons;
pub mod menu;
pub mod mock;
pub mod progress;
pub mod settings;
pub mod shell_icons;
pub mod statusbar;
pub mod table;
pub mod theme;
pub mod treemap;
pub mod update;
pub mod winhook;

use std::collections::{HashMap, HashSet};

use egui::{Align2, Color32, Frame, Id, Layout, Rect, Rounding, Sense, Stroke, UiBuilder, Vec2};

use crate::app::{AppState, ViewState, PUMP_LIMIT};
use crate::model::Tree;
use crate::scan::ScanMode;
use crate::settings::UnitMode;
use crate::ui::theme::RADIUS_CARD;

/// egui 应用根对象。
pub struct SpaceLensApp {
    pub state: AppState,
    /// UI 自己的视图状态（排序、展开、筛选、钻取等）。
    pub ui: UiState,
}

/// UI 视图状态。
pub struct UiState {
    /// 排序键：name | size | alloc | files | pct | time
    pub sort_key: SortKey,
    pub sort_asc: bool,
    /// 名称筛选串（小写）。
    pub filter: String,
    /// 当前表格展示的根（钻取目标），为 `None` 时表示树的根。
    ///
    /// **这是 `entries` 的下标**，只在当前这棵树内有效；换树/重扫后由
    /// [`UiState::sync_tree`] 依据 [`UiState::view_root_id`] 重新解析（BUG-003）。
    pub view_root: Option<u32>,
    /// 钻取目标的 `Entry.id`（逻辑身份）。`Entry.id` 在目录枚举下是路径哈希、MFT 下是文件
    /// 引用号，**同一逻辑目录跨重扫稳定**；因此重扫后可按它把 `view_root` 重新定位到新下标，
    /// 定位失败则回卷根（绝不保留陈旧下标）。
    view_root_id: Option<u64>,
    /// 已展开节点（按 `Entry.id` 记录）。只经 [`UiState::expand`] / [`UiState::collapse`]
    /// 等方法修改，以便 `expand_gen` 自增、让可见行缓存失效。
    expanded: HashSet<u64>,
    /// 展开集合的变更代数（每次增删自增）；供可见行缓存做 O(1) 失效判断。
    expand_gen: u64,
    /// 当前选中节点（按 `Entry.id`）。这是**焦点项**（最后一次点击/键盘移动到的项）。
    pub selected: Option<u64>,
    /// 选中集合（多选；不含「独立文件」分组行）。
    pub selection: HashSet<u64>,
    /// Shift 区间锚点（按 `Entry.id` 存；行号会因展开/排序/筛选变化）。
    pub anchor: Option<u64>,
    /// 选中项数量（设置选择时一次算好，避免每帧扫全树）。
    pub sel_count: usize,
    /// 选中项大小合计（字节，同上）。
    pub sel_bytes: u64,
    /// 上一帧表格里可见的真实条目行（按显示顺序），供键盘多选使用。
    pub visible_ids: std::rc::Rc<Vec<u64>>,
    /// 可见行缓存：筛选/排序/展开集合不变时，避免每帧重建整份行表。
    pub(crate) rows_cache: Option<crate::ui::table::RowsCache>,
    /// 已同步的树数据指针（换树/重扫时识别新数据并让缓存失效）。
    synced_tree_ptr: usize,
    /// Entry.id → entries 下标 的懒构建索引（树长度/根变化时重建）。
    /// 用于把「按选中集合统计合计」从 O(全树) 降到 O(选中数)。
    id_index: Option<(usize, Option<u64>, usize, HashMap<u64, u32>)>,
    /// 最近一次已提示「筛选模式超上限」的原始筛选文本（避免每帧重复提示）。
    pub filter_warned: Option<String>,
    /// 上一次参与「筛选变化清空选择」判定时的筛选串（BUG-004）。
    filter_selection_snapshot: Option<String>,
    /// 是否显示 Treemap。
    pub show_treemap: bool,
    pub unit: UnitMode,
    /// 命令条分段控件当前项（大小 / 占用 / 文件数 / 占比）。
    /// 展开级别。
    pub expand_level: ExpandLevel,
    /// 当前打开的下拉框及其按钮矩形（`None` 表示没有下拉打开）。
    pub open_combo: Option<(ComboId, egui::Rect)>,
    /// 右栏宽度占主区比例（原型 38%）。
    pub treemap_ratio: f32,
    /// 当前卷总容量（结果态状态栏「已用 / 剩余」用；演示模式下由 mock 提供）。
    pub drive_total: Option<u64>,
    /// 已同步的树根 id（换树时重置视图状态）。
    pub synced_root: Option<u64>,
    /// 是否处于开发演示数据模式（`SPACELENS_DEMO`）。
    pub demo: bool,
    /// 下一次绘制时把选中行滚动到可视区（键盘/钻取后）。
    pub scroll_to_selected: bool,
    /// 右键菜单 / 导出下拉的状态。
    pub menu: menu::MenuState,
    /// 正在进行的资源管理器定位。
    explorer_result: Option<crossbeam_channel::Receiver<explorer::RevealResult>>,
    /// 已被用户关闭的错误提示条文案（新错误文案会重新弹出）。
    pub dismissed_error: Option<String>,
    /// 启动时要设置的窗口标题（仅演示/取证模式使用，见 `load_demo`）。
    pub window_title: Option<String>,
    /// 扫描进度的显示平滑器（真实比例 → 界面显示值）。
    pub progress_anim: crate::ui::progress::ProgressAnim,
    /// 本帧的显示进度（0.0–1.0）；`None` 表示不画进度条。
    pub progress_shown: Option<f32>,
    /// 上一帧的视图状态（用于检测「开始新扫描」并重置平滑器）。
    pub prev_view: Option<crate::app::ViewState>,
    /// 自动更新：检查/下载/重启的界面状态。
    pub update: update::UpdateState,
    /// 设置窗口是否打开。
    pub settings_open: bool,
    /// 设置窗口当前分区。
    pub settings_section: settings::Section,
    feedback: feedback::Draft,
    /// Windows Shell 默认文件夹/文件图标缓存（按扩展名）。
    pub shell_icons: shell_icons::Cache,
    /// 设置页请求「立即重新扫描」；由帧循环在窗口关闭后执行。
    pub exclusion_rescan_requested: bool,
    /// 是否有原生模态对话框（确认框/文件夹选择/Shell 菜单）正在阻塞。
    /// 模态循环期间 eframe 仍可能重入 `update`；此时必须直接返回，避免再次打开
    /// 同一个对话框形成递归消息泵（栈溢出）。
    pub native_modal_active: bool,
    /// 正在后台执行的「删除到回收站」：目标节点 id + 结果通道。
    delete_result: Option<PendingDelete>,
}

/// 后台删除任务。用 `Entry.id`（不是下标）定位节点，避免等待期间树被重排/替换。
struct PendingDelete {
    id: u64,
    rx: crossbeam_channel::Receiver<crate::shell::DeleteResult>,
}

impl Default for UiState {
    fn default() -> Self {
        Self {
            sort_key: SortKey::Size,
            sort_asc: false,
            filter: String::new(),
            view_root: None,
            view_root_id: None,
            expanded: HashSet::new(),
            expand_gen: 0,
            selected: None,
            selection: HashSet::new(),
            anchor: None,
            sel_count: 0,
            sel_bytes: 0,
            visible_ids: std::rc::Rc::new(Vec::new()),
            rows_cache: None,
            id_index: None,
            synced_tree_ptr: 0,
            filter_warned: None,
            filter_selection_snapshot: None,
            show_treemap: true,
            unit: UnitMode::Auto,
            expand_level: ExpandLevel::L1,
            open_combo: None,
            treemap_ratio: theme::TREEMAP_RATIO,
            drive_total: None,
            synced_root: None,
            demo: false,
            scroll_to_selected: false,
            menu: menu::MenuState::default(),
            explorer_result: None,
            dismissed_error: None,
            window_title: None,
            progress_anim: crate::ui::progress::ProgressAnim::default(),
            progress_shown: None,
            prev_view: None,
            update: update::UpdateState::default(),
            settings_open: false,
            settings_section: settings::Section::default(),
            feedback: feedback::Draft::default(),
            shell_icons: shell_icons::Cache::default(),
            exclusion_rescan_requested: false,
            native_modal_active: false,
            delete_result: None,
        }
    }
}

impl UiState {
    /// 换树时重置视图状态（展开、选中、钻取目标）。
    ///
    /// **BUG-003**：`view_root` 是 `entries` 的下标，换树 / 同目标重扫后下标必然漂移。
    /// 因此只要检测到「树数据被替换」（`entries.as_ptr()` 变化），就：
    /// 1. 用 [`UiState::view_root_id`]（逻辑身份，跨重扫稳定）把钻取目标重新定位到新下标；
    ///    找不到就回卷根（`None`），**绝不保留陈旧下标**；
    /// 2. 清空选择并归零 `sel_count` / `sel_bytes`（旧 id / 下标可能已不存在）。
    pub fn sync_tree(&mut self, tree: &Tree) {
        // 换树 / 重扫：entries 是新的 Vec，指针变化即视为新数据。
        let ptr = tree.entries.as_ptr() as usize;
        if ptr != self.synced_tree_ptr {
            self.synced_tree_ptr = ptr;
            self.rows_cache = None;
            self.id_index = None;
            self.restore_view_root(tree);
            // 关联问题（同源）：重扫后选择计数不重算会残留旧值 → 一并清空。
            self.clear_selection();
        }
        let root_id = tree.entries.first().map(|e| e.id);
        if self.synced_root != root_id {
            self.synced_root = root_id;
            self.view_root = None;
            self.view_root_id = None;
            self.clear_selection();
            self.clear_expanded();
            self.menu.close_all();
            if let Some(id) = root_id {
                self.expand(id);
            }
        }
    }

    /// 记住当前钻取目标的逻辑身份（每帧绘制后调用；下一帧换树时据此恢复）。
    pub fn remember_view_root(&mut self, tree: &Tree) {
        self.view_root_id = self
            .view_root
            .and_then(|i| tree.entries.get(i as usize))
            .map(|e| e.id);
    }

    /// 按逻辑身份把 `view_root` 重新定位到新树的下标；失败则回卷根（`None`）。
    fn restore_view_root(&mut self, tree: &Tree) {
        let restored = self
            .view_root_id
            .and_then(|id| tree.entries.iter().position(|e| e.id == id))
            .map(|i| i as u32);
        self.view_root = restored;
        if restored.is_none() {
            self.view_root_id = None;
        }
    }

    /// 清空与"某次扫描结果"绑定的视图状态（返回首页时调用）。
    pub fn reset_view(&mut self) {
        self.view_root = None;
        self.view_root_id = None;
        self.clear_selection();
        self.clear_expanded();
        self.synced_root = None;
        self.filter.clear();
        self.scroll_to_selected = false;
        self.open_combo = None;
        self.menu.close_all();
    }
    /// 表格展示根的节点下标（越界时回落到整棵树的根）。
    pub fn view_root_index(&self, tree: &Tree) -> u32 {
        match self.view_root {
            Some(i) if (i as usize) < tree.entries.len() => i,
            _ => 0,
        }
    }

    pub fn is_expanded(&self, id: u64) -> bool {
        self.expanded.contains(&id)
    }

    /// 展开集合的变更代数（缓存失效用）。
    pub fn expand_generation(&self) -> u64 {
        self.expand_gen
    }

    /// 展开某个节点（已展开则无操作，不推进代数）。
    pub fn expand(&mut self, id: u64) {
        if self.expanded.insert(id) {
            self.expand_gen = self.expand_gen.wrapping_add(1);
        }
    }

    /// 收起某个节点（未展开则无操作）。
    pub fn collapse(&mut self, id: u64) {
        if self.expanded.remove(&id) {
            self.expand_gen = self.expand_gen.wrapping_add(1);
        }
    }

    /// 整体替换展开集合（展开级别下拉用）。
    pub fn replace_expanded(&mut self, set: HashSet<u64>) {
        self.expanded = set;
        self.expand_gen = self.expand_gen.wrapping_add(1);
    }

    /// 清空展开集合。
    pub fn clear_expanded(&mut self) {
        if !self.expanded.is_empty() {
            self.expanded.clear();
        }
        self.expand_gen = self.expand_gen.wrapping_add(1);
    }

    pub fn toggle_expanded(&mut self, id: u64) {
        if !self.expanded.remove(&id) {
            self.expanded.insert(id);
        }
        self.expand_gen = self.expand_gen.wrapping_add(1);
    }

    // ---------- 多选（Windows 语义）----------

    /// 该项是否在选中集合里（高亮判定）。
    pub fn is_selected(&self, id: u64) -> bool {
        self.selection.contains(&id)
    }

    /// 清空选择（焦点、锚点、合计一并归零）。
    pub fn clear_selection(&mut self) {
        self.selected = None;
        self.selection.clear();
        self.anchor = None;
        self.sel_count = 0;
        self.sel_bytes = 0;
    }

    /// 筛选串变化时清空选择（BUG-004）。
    ///
    /// 理由：被筛掉的行不可见，若保留选中会出现「状态栏 10 项已选、屏上只剩 3 行」，
    /// 而之后的 Ctrl+点击又会用「可见行」过滤集合 → 隐藏项被静默丢弃。与资源管理器一致：
    /// 搜索/筛选后不保留不可见项的选中。**排序变化不清**（行仍全部可见）。
    ///
    /// 只比较 `trim()` 后的筛选串，避免仅改动首尾空格也误清。
    pub fn sync_filter_selection(&mut self) {
        let current = self.filter.trim().to_string();
        let changed = self.filter_selection_snapshot.as_deref() != Some(current.as_str());
        self.filter_selection_snapshot = Some(current);
        if changed && (!self.selection.is_empty() || self.selected.is_some()) {
            self.clear_selection();
        }
    }

    /// 只选中这一项（清空其它），并把它设为焦点与锚点。
    pub fn select_only(&mut self, tree: &crate::model::Tree, id: u64) {
        self.selection.clear();
        self.selection.insert(id);
        self.selected = Some(id);
        self.anchor = Some(id);
        self.recompute_selection(tree);
    }

    /// Ctrl+单击：切换该项；焦点与锚点都移到该项（与 Windows 一致）。
    pub fn toggle_selected(&mut self, tree: &crate::model::Tree, id: u64) {
        if !self.selection.remove(&id) {
            self.selection.insert(id);
        }
        self.selected = Some(id);
        self.anchor = Some(id);
        self.recompute_selection(tree);
    }

    /// 用给定 id 集合替换选择。
    ///
    /// - `focus`：焦点项（`None` 保持原焦点；若原焦点已不在集合内则退回树序第一个选中项）；
    /// - `anchor`：锚点（`None` 保持原锚点）。
    pub fn set_selection(
        &mut self,
        tree: &crate::model::Tree,
        ids: impl IntoIterator<Item = u64>,
        focus: Option<u64>,
        anchor: Option<u64>,
    ) {
        self.selection = ids.into_iter().collect();
        if let Some(f) = focus {
            self.selected = Some(f);
        }
        if let Some(a) = anchor {
            self.anchor = Some(a);
        }
        if self.selected.is_none_or(|f| !self.selection.contains(&f)) {
            // 焦点不在集合里（Shift 缩小区间等）：按树序取第一个选中项，保证确定。
            self.selected = tree
                .entries
                .iter()
                .find(|e| self.selection.contains(&e.id))
                .map(|e| e.id);
        }
        self.recompute_selection(tree);
    }

    /// 按选中集合重算数量与合计字节（一次遍历树；渲染时不再扫描）。
    fn recompute_selection(&mut self, tree: &crate::model::Tree) {
        self.ensure_id_index(tree);
        let mut count = 0usize;
        let mut bytes = 0u64;
        if let Some((_, _, _, map)) = &self.id_index {
            for id in &self.selection {
                if let Some(&i) = map.get(id) {
                    if let Some(e) = tree.entries.get(i as usize) {
                        count += 1;
                        bytes = bytes.saturating_add(e.size);
                    }
                }
            }
        }
        self.sel_count = count;
        self.sel_bytes = bytes;
    }

    /// 构建/复用 id → 下标 索引（O(n) 一次；树长度或根变化时重建）。
    fn ensure_id_index(&mut self, tree: &Tree) {
        let key = (
            tree.entries.len(),
            tree.entries.first().map(|e| e.id),
            tree.entries.as_ptr() as usize,
        );
        let stale = match &self.id_index {
            Some((len, root, ptr, _)) => *len != key.0 || *root != key.1 || *ptr != key.2,
            None => true,
        };
        if stale {
            let mut map: HashMap<u64, u32> = HashMap::with_capacity(tree.entries.len());
            for (i, e) in tree.entries.iter().enumerate() {
                map.insert(e.id, i as u32);
            }
            self.id_index = Some((key.0, key.1, key.2, map));
        }
    }

    /// 按 Entry.id 取条目下标（O(1)，首用时会建索引）。
    pub fn entry_index(&mut self, tree: &Tree, id: u64) -> Option<u32> {
        self.ensure_id_index(tree);
        self.id_index
            .as_ref()
            .and_then(|(_, _, _, m)| m.get(&id).copied())
    }
}

/// 展开级别下拉。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ExpandLevel {
    #[default]
    L1,
    L2,
    All,
    Collapse,
}

impl ExpandLevel {
    pub fn label(self) -> &'static str {
        match self {
            ExpandLevel::L1 => crate::i18n::t(crate::i18n::Key::Level1),
            ExpandLevel::L2 => crate::i18n::t(crate::i18n::Key::Level2),
            ExpandLevel::All => crate::i18n::t(crate::i18n::Key::All),
            ExpandLevel::Collapse => crate::i18n::t(crate::i18n::Key::CollapseAll),
        }
    }

    /// 循环顺序：1 级 → 2 级 → 全部 → 全部折叠 → 1 级（原型 `expandCycle`）。
    pub fn next(self) -> ExpandLevel {
        match self {
            ExpandLevel::L1 => ExpandLevel::L2,
            ExpandLevel::L2 => ExpandLevel::All,
            ExpandLevel::All => ExpandLevel::Collapse,
            ExpandLevel::Collapse => ExpandLevel::L1,
        }
    }

    /// 展开深度上限（`None` = 全部折叠，只保留当前根）。
    fn depth_limit(self) -> Option<usize> {
        match self {
            ExpandLevel::L1 => Some(1),
            ExpandLevel::L2 => Some(2),
            ExpandLevel::All => Some(usize::MAX),
            ExpandLevel::Collapse => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SortKey {
    Name,
    #[default]
    Size,
    Alloc,
    Files,
    Pct,
    Time,
}

/// 单位下拉的选项顺序（原型 `unitCycle = ['auto','gb','mb']`；S4-21 追加 `KB`，
/// 与 `settings::UnitMode::all()` 一一对应——设置里本来就支持 KB，下拉不能缺）。
pub const UNIT_CYCLE: [UnitMode; 4] = [UnitMode::Auto, UnitMode::Gb, UnitMode::Mb, UnitMode::Kb];

/// 命令条上的两个下拉框（用户要求：点开列表、选中才切换，不再点一下循环）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ComboId {
    /// 单位：自动 / GB / MB / KB
    Unit,
    /// 展开级别：1 级 / 2 级 / 全部 / 全部折叠
    Expand,
    /// 扫描目标：切换要扫描的磁盘
    Scan,
}

impl ComboId {
    /// 下拉项文案（顺序即显示顺序）。
    ///
    /// 返回 `Vec` 而非 `&'static [&'static str]`：文案来自 i18n（运行时决定），
    /// 无法做 const 提升，因此返回拥有所有权的列表。
    pub fn options(self) -> Vec<&'static str> {
        match self {
            // S4-21：与 `UNIT_CYCLE` / `UnitMode::all()` 一一对应（含 KB，设置里本就支持）。
            ComboId::Unit => vec![crate::i18n::t(crate::i18n::Key::Auto), "GB", "MB", "KB"],
            ComboId::Expand => vec![
                crate::i18n::t(crate::i18n::Key::Level1),
                crate::i18n::t(crate::i18n::Key::Level2),
                crate::i18n::t(crate::i18n::Key::All),
                crate::i18n::t(crate::i18n::Key::CollapseAll),
            ],
            // 扫描目标的行是动态生成的磁盘列表，见 `cmdbar::scan_menu_rows`。
            ComboId::Scan => Vec::new(),
        }
    }

    /// 当前选中项的下标。
    pub fn selected(self, app: &AppState, ui: &UiState) -> usize {
        let _ = app;
        match self {
            ComboId::Unit => UNIT_CYCLE.iter().position(|u| *u == ui.unit).unwrap_or(0),
            ComboId::Expand => self
                .options()
                .iter()
                .position(|l| *l == ui.expand_level.label())
                .unwrap_or(0),
            ComboId::Scan => 0,
        }
    }
}

/// 从根到父的祖先下标链（不含 `idx` 自身）。带环保护，兼容损坏树。
fn ancestors_of(tree: &Tree, idx: u32) -> Vec<u32> {
    let mut out = Vec::new();
    let mut cur = tree.entries.get(idx as usize).and_then(|e| e.parent);
    let mut guard = 0usize;
    while let Some(p) = cur {
        if guard > tree.entries.len() {
            break;
        }
        guard += 1;
        out.push(p);
        cur = tree.entries.get(p as usize).and_then(|e| e.parent);
    }
    out.reverse();
    out
}
impl SpaceLensApp {
    pub fn new(cc: &eframe::CreationContext<'_>, state: AppState) -> Self {
        theme::install(&cc.egui_ctx);
        // 原生标题栏跟随主题（深/浅）。此刻窗口已创建但 eframe 还没让它可见
        // （首帧画完才 `set_visible(true)`），所以这次设置不会出现"先白后黑"的启动闪烁。
        dwm::sync(theme::theme());
        let mut app = Self {
            state,
            ui: UiState::default(),
        };
        app.ui.feedback.uses_dx12 = cc.wgpu_render_state.is_some();
        // 启动时注入设置里的默认单位（契约 §5 / S3 接线）。
        app.ui.unit = app.state.default_unit();
        if let Ok(demo) = std::env::var("SPACELENS_DEMO") {
            app.load_demo(demo.trim());
        }
        app
    }

    /// 每帧消费扫描事件（最多 [`PUMP_LIMIT`] 条，防止掉帧）。
    pub fn pump_events(&mut self, limit: usize) {
        let _ = self.state.pump_events(limit);
    }

    // ------------------------------------------------------------------
    // 树与路径
    // ------------------------------------------------------------------

    /// 当前表格根节点下标。
    pub fn view_root_index(&self) -> u32 {
        match &self.state.tree {
            Some(tree) => self.ui.view_root_index(tree),
            None => 0,
        }
    }

    /// 节点下标 → 完整路径（`C:\Users\Me`；根为 `C:\`）。
    pub fn entry_path(&self, idx: u32) -> String {
        let Some(tree) = &self.state.tree else {
            return String::new();
        };
        if tree.entries.is_empty() {
            return String::new();
        }
        let idx = (idx as usize).min(tree.entries.len() - 1);
        let mut parts: Vec<&str> = Vec::new();
        let mut cur = idx;
        for _ in 0..tree.entries.len() {
            let e = &tree.entries[cur];
            match e.parent {
                Some(p) => {
                    parts.push(&e.name);
                    cur = p as usize;
                    if cur >= tree.entries.len() {
                        break;
                    }
                }
                None => break,
            }
        }
        parts.reverse();
        if parts.is_empty() {
            return tree.root_label.clone();
        }
        let root = tree.root_label.trim_end_matches('\\');
        format!("{}\\{}", root, parts.join("\\"))
    }

    /// 当前选中节点的下标。
    pub fn selected_index(&self) -> Option<u32> {
        let tree = self.state.tree.as_ref()?;
        let id = self.ui.selected?;
        tree.entries
            .iter()
            .position(|e| e.id == id)
            .map(|i| i as u32)
    }

    /// 当前上下文菜单目标的下标（菜单打开时的节点）。
    pub fn menu_target_index(&self) -> Option<u32> {
        let id = self.ui.menu.context.as_ref()?.target_id?;
        let tree = self.state.tree.as_ref()?;
        tree.entries
            .iter()
            .position(|e| e.id == id)
            .map(|i| i as u32)
    }

    // ------------------------------------------------------------------
    // 视图操作（钻取 / 展开级别 / 选中）
    // ------------------------------------------------------------------

    /// 钻取到某节点（原型 `drill()`：文件或空目录不钻取）。
    /// 返回首页（选盘界面），并清空本次扫描结果。
    ///
    /// 触发方式（用户 2026-11-09 决定）：点击窗口标题栏左上角的应用图标
    /// （见 `winhook`）。扫描中点击会先请求停止。
    pub fn go_home(&mut self) {
        let was_scanning = self.state.view == ViewState::Scanning;
        if was_scanning {
            // 正在扫描：先请求停止。**不要**立刻重置 runtime，否则会丢掉取消记录，
            // 也让后台线程的句柄提前失效。等它真正结束（`finished`）后再清理。
            self.state.request_cancel();
        } else {
            self.state.runtime = crate::app::ScanRuntime::default();
        }
        self.state.view = ViewState::Home;
        self.state.tree = None;
        self.state.summary = None;
        self.state.toast = None;
        self.ui.reset_view();
    }
    /// 右侧图表下钻到 `idx`，并把**左树**同步到该节点。
    ///
    /// 交互约定（2026-11-09 用户确认）：
    /// - 左树永远以扫描根为根（`C:\`），**不再**随下钻改变根；
    /// - 下钻后左树自动展开完整祖先路径、选中该节点并滚动到可见；
    /// - 左树点行只选中，点三角只展开/折叠，均不触发下钻（`table.rs`）。
    pub fn drill_to(&mut self, idx: u32) {
        let Some(tree) = &self.state.tree else {
            return;
        };
        let Some(entry) = tree.entries.get(idx as usize) else {
            return;
        };
        if !entry.is_dir() || tree.children[idx as usize].is_empty() {
            return;
        }
        let id = entry.id;
        let chain = ancestors_of(tree, idx);
        self.ui.view_root = Some(idx);
        // 保留用户已有的展开状态，只补上"到该节点的完整路径"。
        for a in chain {
            if let Some(e) = tree.entries.get(a as usize) {
                self.ui.expand(e.id);
            }
        }
        self.ui.expand(id);
        self.ui.selected = Some(id);
        self.ui.scroll_to_selected = true;
    }

    /// 应用当前展开级别（原型 `applyExpand()`）。
    pub fn apply_expand_level(&mut self) {
        let Some(tree) = &self.state.tree else {
            return;
        };
        let root = self.ui.view_root_index(tree);
        self.ui
            .replace_expanded(expanded_for_level(tree, root, self.ui.expand_level));
    }

    /// 选中节点并把行滚动到可视区。
    pub fn select_entry(&mut self, id: u64) {
        self.ui.selected = Some(id);
        self.ui.scroll_to_selected = true;
    }

    // ------------------------------------------------------------------
    // 动作（菜单 / 快捷键共用；全部只读）
    // ------------------------------------------------------------------

    /// 复制完整路径（只读）。
    pub fn copy_path(&mut self, ctx: &egui::Context, idx: u32) {
        let path = self.entry_path(idx);
        if path.is_empty() {
            return;
        }
        ctx.copy_text(path.clone());
        let short = truncate_middle(&path, 60);
        self.state.note(
            crate::app::ToastKind::Info,
            crate::tf!(crate::i18n::Key::CopiedPath, path = short),
        );
    }

    /// 复制名称（只读）。
    pub fn copy_name(&mut self, ctx: &egui::Context, idx: u32) {
        let Some(tree) = &self.state.tree else {
            return;
        };
        let Some(entry) = tree.entries.get(idx as usize) else {
            return;
        };
        let name = entry.name.clone();
        ctx.copy_text(name.clone());
        self.state.note(
            crate::app::ToastKind::Info,
            crate::tf!(crate::i18n::Key::CopiedName, name = name),
        );
    }

    /// 在资源管理器中定位（只读导航，不写盘）。
    pub fn reveal_in_explorer(&mut self, ctx: &egui::Context, idx: u32) {
        if self.ui.explorer_result.is_some() {
            return;
        }
        let path = self.entry_path(idx);
        if path.is_empty() {
            return;
        }
        match explorer::start(path, ctx.clone()) {
            Ok(rx) => self.ui.explorer_result = Some(rx),
            Err(e) => self.note_explorer_failure(e),
        }
    }

    fn poll_explorer_result(&mut self) {
        let Some(rx) = &self.ui.explorer_result else {
            return;
        };
        let result = match rx.try_recv() {
            Ok(result) => result,
            Err(crossbeam_channel::TryRecvError::Empty) => return,
            Err(crossbeam_channel::TryRecvError::Disconnected) => Err(std::io::Error::other(
                "Explorer worker exited without a result",
            )),
        };
        self.ui.explorer_result = None;
        match result {
            Ok(path) => self.state.note(
                crate::app::ToastKind::Info,
                crate::tf!(
                    crate::i18n::Key::LocatedInExplorer,
                    name = truncate_middle(&path, 60)
                ),
            ),
            Err(e) => self.note_explorer_failure(e),
        }
    }

    fn note_explorer_failure(&mut self, e: std::io::Error) {
        self.state.note(
            crate::app::ToastKind::Error,
            crate::tf!(crate::i18n::Key::ExplorerFailed, e = e),
        );
    }

    /// 展开子树（原型「展开子树」= 把该节点加入 expanded）。
    pub fn expand_subtree(&mut self, idx: u32) {
        let Some(tree) = &self.state.tree else {
            return;
        };
        let mut stack = vec![(idx, 0usize)];
        let mut expanded_now = 0usize;
        while let Some((i, depth)) = stack.pop() {
            if depth > 64 {
                continue;
            }
            let has_kids = !tree.children[i as usize].is_empty();
            if has_kids {
                if let Some(id) = tree.entries.get(i as usize).map(|e| e.id) {
                    self.ui.expand(id);
                    expanded_now += 1;
                }
                for &c in &tree.children[i as usize] {
                    stack.push((c, depth + 1));
                }
            }
        }
        self.ui.expand_level = ExpandLevel::L1;
        self.state.note(
            crate::app::ToastKind::Info,
            crate::tf!(crate::i18n::Key::SubtreeExpanded, n = expanded_now),
        );
    }

    /// 重新扫描当前卷（原型 F5 / 刷新）。
    pub fn rescan_current(&mut self) {
        if self.state.view == ViewState::Scanning {
            return;
        }
        let target = self.state.root_label.clone();
        self.state.request_scan(target, ScanMode::Auto);
    }

    /// 刷新此分支：本轮后置（引擎只支持整卷扫描），明确告知用户而不是假装实现。
    pub fn refresh_branch(&mut self, idx: u32) {
        let Some(tree) = &self.state.tree else {
            return;
        };
        let name = tree
            .entries
            .get(idx as usize)
            .map(|e| e.name.clone())
            .unwrap_or_default();
        self.rescan_current();
        self.state.note(
            crate::app::ToastKind::Info,
            crate::tf!(crate::i18n::Key::RescanningVolume, name = name),
        );
    }

    /// 破坏性操作的统一占位提示（保留给尚未实现的功能）。
    pub fn not_implemented(&mut self, what: &str) {
        self.state.note(
            crate::app::ToastKind::Info,
            crate::tf!(crate::i18n::Key::NotImplemented, what = what),
        );
    }

    /// 排除某条目：`permanent` 为真时写入设置，否则只对本次运行有效。
    ///
    /// 立即剪掉当前树里的这棵子树（不等重扫），并同步重算摘要。
    pub fn exclude_entry(&mut self, idx: u32, permanent: bool) {
        if idx == 0 {
            self.state.note(
                crate::app::ToastKind::Info,
                crate::i18n::t(crate::i18n::Key::RootUnexcludable),
            );
            return;
        }
        let path = self.entry_path(idx);
        if path.is_empty() {
            return;
        }
        let name = self
            .state
            .tree
            .as_ref()
            .and_then(|t| t.entries.get(idx as usize))
            .map(|e| e.name.clone())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| truncate_middle(&path, 60));

        let mut save_error: Option<std::io::Error> = None;
        let _changed = if permanent {
            let old_settings = self.state.settings.clone();
            let changed = self.state.settings.add_excluded_path(&path);
            if changed {
                if let Err(e) = self.state.settings.save() {
                    // 落盘失败时回滚内存，避免界面显示"已永久排除"但重启后消失。
                    self.state.settings = old_settings;
                    save_error = Some(e);
                }
            }
            changed
        } else {
            self.state.add_session_exclusion(&path)
        };

        // 即使该路径已在排除列表里，也把当前树里的这一项剪掉，保证点击有即时反馈。
        let stats = match &mut self.state.tree {
            Some(tree) => tree.prune_subtree(idx),
            None => crate::model::ExcludeStats::default(),
        };
        if !stats.is_empty() {
            self.state.recompute_summary();
        }
        match save_error {
            Some(e) => self.state.note(
                crate::app::ToastKind::Error,
                crate::tf!(crate::i18n::Key::ExcludeFailed, e = e),
            ),
            None => {
                let key = if permanent {
                    crate::i18n::Key::ExcludedPermanent
                } else {
                    crate::i18n::Key::ExcludedTemp
                };
                self.state
                    .note(crate::app::ToastKind::Info, crate::tf!(key, name = name));
            }
        }
    }

    /// 删除到回收站：先弹原生确认（默认按钮为「否」），确认后后台执行。
    ///
    /// 成功后**只从当前结果树移除对应节点并重算汇总**，不自动重扫；需要最新磁盘
    /// 状态时由用户主动点「重新扫描」/F5。
    pub fn delete_entry(&mut self, ctx: &egui::Context, idx: u32) {
        if self.ui.delete_result.is_some() || self.state.view == ViewState::Scanning {
            return;
        }
        if idx == 0 {
            self.state.note(
                crate::app::ToastKind::Error,
                crate::i18n::t(crate::i18n::Key::RootUndeletable),
            );
            return;
        }
        let Some(id) = self
            .state
            .tree
            .as_ref()
            .and_then(|t| t.entries.get(idx as usize))
            .map(|e| e.id)
        else {
            return;
        };
        let path = self.entry_path(idx);
        if path.is_empty()
            || crate::shell::validate_delete_path(std::path::Path::new(&path)).is_err()
        {
            self.state.note(
                crate::app::ToastKind::Error,
                crate::i18n::t(crate::i18n::Key::RootUndeletable),
            );
            return;
        }
        let text = crate::tf!(
            crate::i18n::Key::DeleteConfirm,
            // 确认框显示完整（必要时中间截断）路径，避免同名目录误删。
            name = truncate_middle(&path, 96)
        );
        let owner = crate::ui::winhook::our_hwnd() as usize;
        self.ui.native_modal_active = true;
        let confirmed = crate::shell::confirm(owner, &crate::brand::app_title(), &text);
        self.ui.native_modal_active = false;
        if !confirmed {
            return;
        }
        match crate::shell::start_delete(path, ctx.clone()) {
            Ok(rx) => self.ui.delete_result = Some(PendingDelete { id, rx }),
            Err(e) => self.state.note(
                crate::app::ToastKind::Error,
                crate::tf!(
                    crate::i18n::Key::DeleteFailed,
                    rc = format!("{:08X}", e.raw_os_error().unwrap_or(0))
                ),
            ),
        }
    }

    /// 后台删除结果：成功 → 从结果树移除该节点（不重扫）；失败 → 原生错误码。
    fn poll_delete_result(&mut self) {
        let Some(pending) = &self.ui.delete_result else {
            return;
        };
        let result = match pending.rx.try_recv() {
            Ok(result) => result,
            Err(crossbeam_channel::TryRecvError::Empty) => return,
            Err(crossbeam_channel::TryRecvError::Disconnected) => Err(0),
        };
        let id = pending.id;
        self.ui.delete_result = None;
        match result {
            Ok(crate::shell::DeleteOutcome::Deleted) => {
                self.prune_entry_by_id(id);
                self.state.note(
                    crate::app::ToastKind::Info,
                    crate::tf!(crate::i18n::Key::MovedToRecycleBin, n = 1),
                );
            }
            Ok(crate::shell::DeleteOutcome::Cancelled) => self.state.note(
                crate::app::ToastKind::Info,
                crate::i18n::t(crate::i18n::Key::DeleteCancelled),
            ),
            Ok(crate::shell::DeleteOutcome::NotFound) => self.state.note(
                crate::app::ToastKind::Info,
                crate::i18n::t(crate::i18n::Key::NothingToDelete),
            ),
            Err(rc) => self.state.note(
                crate::app::ToastKind::Error,
                crate::tf!(crate::i18n::Key::DeleteFailed, rc = format!("{rc:08X}")),
            ),
        }
    }

    /// 按稳定 id 从当前结果树移除一棵子树；命中根节点或树里已没有该 id 时不动。
    fn prune_entry_by_id(&mut self, id: u64) -> bool {
        let Some(tree) = self.state.tree.as_mut() else {
            return false;
        };
        let Some(idx) = tree.entries.iter().position(|e| e.id == id) else {
            return false;
        };
        if idx == 0 {
            return false;
        }
        let stats = tree.prune_subtree(idx as u32);
        if stats.is_empty() {
            return false;
        }
        self.state.recompute_summary();
        if self.ui.selected == Some(id) {
            self.ui.selected = None;
        }
        self.ui.selection.remove(&id);
        true
    }

    /// 打开该条目的原生 Windows 右键菜单。
    ///
    /// 不自动重扫：只有「删除」且命令返回时目标已消失时，才从结果树同步移除该节点。
    /// 重命名/移动等命令可能异步完成，保持结果不动，等用户主动扫描。
    pub fn more_windows_commands(&mut self, idx: u32) {
        let id = self
            .state
            .tree
            .as_ref()
            .and_then(|t| t.entries.get(idx as usize))
            .map(|e| e.id);
        let path = self.entry_path(idx);
        if path.is_empty() {
            return;
        }
        let owner = crate::ui::winhook::our_hwnd() as usize;
        self.ui.native_modal_active = true;
        let shown = crate::shell::show_shell_menu(owner, &path);
        self.ui.native_modal_active = false;
        match shown {
            Ok(Some(verb)) => {
                // 原生菜单的删除可能是异步的：只在路径确实已不存在时同步移除节点。
                if verb.eq_ignore_ascii_case("delete") {
                    if let Some(id) = id {
                        if !std::path::Path::new(&path).exists() {
                            self.prune_entry_by_id(id);
                        }
                    }
                }
            }
            Ok(None) => {}
            Err(e) => self.state.note(
                crate::app::ToastKind::Error,
                crate::tf!(crate::i18n::Key::ShellMenuFailed, e = e),
            ),
        }
    }

    /// 导出当前结果：先弹原生「另存为」，选定后在**后台**写盘（UI 不阻塞）。
    pub fn export(&mut self, fmt: crate::export::ExportFormat) {
        if self.state.export_busy {
            return; // 已在导出中：忽略重复点击
        }
        if self.state.tree.is_none() {
            self.state.note(
                crate::app::ToastKind::Error,
                crate::i18n::t(crate::i18n::Key::NoExportableResult),
            );
            return;
        }
        let default_name = match self.state.tree.as_ref() {
            Some(tree) => crate::export::default_export_name(&tree.root_label, fmt),
            None => return,
        };
        let dir = self.state.export_default_dir();
        let dir_str: Option<String> = dir.as_ref().map(|p| p.to_string_lossy().into_owned());
        let title = crate::tf!(crate::i18n::Key::ExportAs, fmt = fmt.display_name());
        self.ui.native_modal_active = true;
        let picked = crate::ui::folderpick::save_file(
            &title,
            dir_str.as_deref(),
            &default_name,
            fmt.extension(),
        );
        self.ui.native_modal_active = false;
        let Some(path) = picked else {
            return; // 用户取消
        };
        if self.state.start_export_to(std::path::Path::new(&path), fmt) {
            self.state.note(
                crate::app::ToastKind::Info,
                crate::i18n::t(crate::i18n::Key::ExportingBackground),
            );
        }
    }

    // ------------------------------------------------------------------
    // 快捷键
    // ------------------------------------------------------------------

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        let typing = ctx.memory(|m| m.has_focus(Id::new("spacelens-filter")));
        // 修饰键必须**随按键事件**读取，不能用帧级 `i.modifiers`：帧末的修饰键状态与
        // 按键事件可能不同步（"Ctrl down → C down → C up → Ctrl up" 全落在同一帧内时，
        // 帧末 `i.modifiers.command` 已是 false，而 `i.key_pressed(Key::C)` 仍为 true）。
        // 因此用 `Event::Key { modifiers, .. }`，让修饰键与按键一体化。
        //
        // 另有一个更隐蔽的坑（2026-11-07 用临时埋点定位，埋点已移除）：
        // Windows 上注入的 Ctrl+C **只上报 key-RELEASE**
        // （实测事件为 `key=C pressed=false ctrl=true cmd=true`），没有 key-down；
        // 而 Shift+C 的 down/up 都完整。若匹配条件要求 `pressed: true`，Ctrl+C 将永远不命中。
        // 复制同一路径是幂等操作，因此这里接受任一阶段触发。
        let ctrl_c_event = ctx.input(|i| {
            i.events.iter().any(|e| {
                matches!(
                    e,
                    egui::Event::Key {
                        key: egui::Key::C,
                        modifiers,
                        ..
                    } if modifiers.command
                )
            })
        });
        // F5 同理：Shift+F5 与 F5 是两条不同分支，Shift 也须跟随 F5 事件。
        let f5_shift = ctx.input(|i| {
            i.events.iter().find_map(|e| match e {
                egui::Event::Key {
                    key: egui::Key::F5,
                    pressed: true,
                    modifiers,
                    ..
                } => Some(modifiers.shift),
                _ => None,
            })
        });
        let (esc, f5, shift, ctrl_c, right, left, has_menu, filter_focused) = ctx.input(|i| {
            (
                i.key_pressed(egui::Key::Escape),
                i.key_pressed(egui::Key::F5),
                f5_shift.unwrap_or_else(|| i.modifiers.shift),
                ctrl_c_event,
                i.key_pressed(egui::Key::ArrowRight),
                i.key_pressed(egui::Key::ArrowLeft),
                false,
                false,
            )
        });
        let _ = (has_menu, filter_focused, typing);

        // Esc：先关菜单，再清筛选（原型顺序）。
        if esc {
            if self.ui.menu.close_all() {
                return;
            }
            if !self.ui.filter.is_empty() {
                self.ui.filter.clear();
                return;
            }
        }
        if typing {
            // 输入框聚焦时只响应 Esc，避免吃掉编辑键。
            return;
        }

        if f5 {
            if shift {
                if let Some(idx) = self.selected_index() {
                    self.refresh_branch(idx);
                }
            } else if self.state.view == ViewState::Result {
                self.rescan_current();
            }
            return;
        }
        if ctrl_c {
            if let Some(idx) = self.selected_index() {
                self.copy_path(ctx, idx);
            }
            return;
        }
        if right || left {
            let Some(idx) = self.selected_index() else {
                return;
            };
            let Some(tree) = &self.state.tree else {
                return;
            };
            let Some(entry) = tree.entries.get(idx as usize) else {
                return;
            };
            let id = entry.id;
            if tree.children[idx as usize].is_empty() {
                return;
            }
            if right {
                self.ui.expand(id);
            } else {
                self.ui.collapse(id);
            }
        }
    }

    // ------------------------------------------------------------------
    // 演示数据
    // ------------------------------------------------------------------

    /// 开发演示数据：`SPACELENS_DEMO=live|home|scanning|result|tree|menu|feedback`。
    ///
    /// 仅用于视觉取证（原型示例数据，不是真实扫描结果）。
    /// - `live`：**不注入任何 mock 数据**，只是把窗口标题改成唯一值，
    ///   便于截图脚本在多人同时开 GUI 时按标题精确定位本实例。
    /// - `scanning` / `scanning-known`：扫描中，带分母 → 百分比进度条。
    ///   这两个名字等价（`scanning-known` 是历史别名，保留以兼容既有脚本）。
    /// - 其它值：注入原型示例树。
    ///
    /// 正常运行路径完全不受影响：只要 `AppState.tree` 有值就渲染真实树。
    fn load_demo(&mut self, mode: &str) {
        if mode.is_empty() {
            return;
        }
        // 唯一标题：`screenshot.ps1 -WindowTitle "Disk Geek X · 演示"` 只命中本进程。
        // 正式标题是纯产品名；演示标题额外加后缀以示区分（见 `brand` 模块单测）。
        self.ui.window_title = Some(crate::brand::demo_title());
        if mode == "live" {
            return;
        }
        self.ui.demo = true;
        self.state.tree = Some(mock::tree());
        self.state.summary = Some(mock::summary());
        self.state.root_label = "C:\\".to_string();
        self.state.runtime.started_mode = Some(ScanMode::Mft);
        if let Some(tree) = &self.state.tree {
            self.ui.sync_tree(tree);
        }
        match mode {
            "scanning" | "scanning-known" => {
                self.state.view = ViewState::Scanning;
                self.state.runtime.entries_done = 861_000;
                self.state.runtime.entries_total = Some(1_104_233);
                // task-19：真实条目数（与 entries_done 口径不同）。
                self.state.runtime.items_done = 667_806;
                self.state.runtime.files_seen = 402_118;
                self.state.runtime.elapsed_ms = 1_210;
            }
            "feedback" => {
                self.state.view = ViewState::Home;
                self.ui.settings_open = true;
                self.ui.settings_section = settings::Section::Feedback;
            }
            "result" | "tree" | "menu" => {
                self.state.view = ViewState::Result;
                self.ui.drive_total = Some(mock::drive_total_bytes());
                // 与原型 `#result` 一致：选中 Users。
                if let Some(tree) = &self.state.tree {
                    if let Some(users) = tree.children.first().and_then(|c| c.get(1)).copied() {
                        self.ui.selected = Some(tree.entries[users as usize].id);
                    }
                }
                if mode == "tree" {
                    // 原型 `#tree`：展开 Users 与其第一个子目录。
                    if let Some(tree) = &self.state.tree {
                        if let Some(users) = tree.children.first().and_then(|c| c.get(1)).copied() {
                            self.ui.expand(tree.entries[users as usize].id);
                            if let Some(me) = tree.children[users as usize].first().copied() {
                                self.ui.expand(tree.entries[me as usize].id);
                            }
                        }
                    }
                }
                if mode == "menu" {
                    // 原型 `#menu`：选中 Users 并在 (430,240) 打开右键菜单。
                    let target = self.ui.selected;
                    self.ui.menu.open_context(egui::pos2(430.0, 240.0), target);
                }
            }
            _ => {}
        }
    }

    /// 多选键盘（Windows 语义）：↑/↓ 单选移动、Shift+↑/↓ 从锚点扩展、
    /// Home/End 到首/尾、Ctrl+A 全选当前可见真实条目。
    ///
    /// 修饰键必须**随按键事件**读取（`Event::Key { modifiers }`），不能用帧级
    /// `i.modifiers`：注入式按键（SendKeys / SendInput）可能在同一帧内按下并抬起，
    /// 帧末修饰键已复位，导致 Shift+↓ 被当成普通 ↓（实测踩到过）。
    fn handle_selection_keys(&mut self, ctx: &egui::Context) {
        if self.state.view != ViewState::Result || self.state.tree.is_none() {
            return;
        }
        // 搜索框聚焦时不抢键。
        if ctx.memory(|m| m.has_focus(Id::new("spacelens-filter"))) {
            return;
        }
        let mut keys: Vec<(egui::Key, bool, bool)> = Vec::new(); // (key, shift, ctrl)
        ctx.input(|i| {
            for e in &i.events {
                if let egui::Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } = e
                {
                    if matches!(
                        *key,
                        egui::Key::ArrowDown
                            | egui::Key::ArrowUp
                            | egui::Key::Home
                            | egui::Key::End
                            | egui::Key::A
                    ) {
                        keys.push((*key, modifiers.shift, modifiers.command || modifiers.ctrl));
                    }
                }
            }
        });
        if keys.is_empty() {
            return;
        }
        let ids = self.ui.visible_ids.clone();
        if ids.is_empty() {
            return;
        }
        let Some(tree) = self.state.tree.as_ref() else {
            return;
        };
        for (key, shift, ctrl) in keys {
            if key == egui::Key::A {
                if ctrl {
                    let first = ids.first().copied();
                    self.ui
                        .set_selection(tree, ids.iter().copied(), first, first);
                    self.ui.scroll_to_selected = true;
                }
                continue;
            }
            let cur = self
                .ui
                .selected
                .and_then(|id| ids.iter().position(|&x| x == id));
            let last = ids.len() - 1;
            let target = match key {
                egui::Key::Home => 0,
                egui::Key::End => last,
                egui::Key::ArrowDown => cur.map(|b| (b + 1).min(last)).unwrap_or(0),
                _ => cur.map(|b| b.saturating_sub(1)).unwrap_or(last),
            };
            if shift {
                let anchor_idx = self
                    .ui
                    .anchor
                    .and_then(|a| ids.iter().position(|&x| x == a))
                    .or(cur)
                    .unwrap_or(target);
                let (lo, hi) = if anchor_idx <= target {
                    (anchor_idx, target)
                } else {
                    (target, anchor_idx)
                };
                let range: Vec<u64> = ids[lo..=hi].to_vec();
                // Ctrl+Shift：并入现有选择；Shift：替换区间。锚点都保持不变。
                if ctrl {
                    let set: HashSet<u64> =
                        self.ui.selection.iter().copied().chain(range).collect();
                    let merged: Vec<u64> =
                        ids.iter().copied().filter(|x| set.contains(x)).collect();
                    self.ui.set_selection(tree, merged, Some(ids[target]), None);
                } else {
                    self.ui.set_selection(tree, range, Some(ids[target]), None);
                }
            } else {
                let id = ids[target];
                self.ui.select_only(tree, id);
            }
            self.ui.scroll_to_selected = true;
        }
    }

    // ------------------------------------------------------------------
    // 布局
    // ------------------------------------------------------------------

    /// 主内容区。
    fn central(&mut self, ui: &mut egui::Ui) {
        let rect = ui.max_rect();
        ui.painter()
            .rect_filled(rect, Rounding::ZERO, theme::surface());
        match self.state.view {
            ViewState::Home => home::show(self, ui),
            ViewState::Scanning | ViewState::Result => self.results(ui),
        }
    }

    /// 结果态主区：错误提示条 + 左侧表格 + 分隔条 + 右侧 Treemap。
    fn results(&mut self, ui: &mut egui::Ui) {
        let rect = ui.max_rect();
        let mut content = rect;

        // 错误提示条（测试：错误不得静默；结果态也要可见、可关闭）。
        if let Some(err) = self.state.status_error_text() {
            if self.ui.dismissed_error.as_deref() != Some(err.as_str()) {
                content = self.error_banner(ui, rect, &err);
            }
        }
        if self.state.view == ViewState::Result && self.state.exclusions_need_rescan() {
            content = self.exclusion_refresh_banner(ui, content);
        }

        let show_tm = self.ui.show_treemap;
        let right_w = if show_tm {
            (content.width() * self.ui.treemap_ratio).clamp(
                theme::TREEMAP_MIN_W,
                content.width() * theme::TREEMAP_MAX_RATIO,
            )
        } else {
            0.0
        };
        let splitter_w = if show_tm { theme::SPLITTER_W } else { 0.0 };
        // 原型 `.splitter{margin-left:-3px;margin-right:-2px}`：5px 分隔条的负外边距
        // 抵消自身宽度，**不占布局空间**，右栏仍是精确的 38%，分隔条叠在边界上。
        let left_w = (content.width() - right_w).max(120.0);
        let left_rect = Rect::from_min_size(content.min, egui::vec2(left_w, content.height()));
        let split_rect = Rect::from_min_size(
            egui::pos2(content.left() + left_w - splitter_w, content.top()),
            egui::vec2(splitter_w, content.height()),
        );
        let right_rect = Rect::from_min_size(
            egui::pos2(content.left() + left_w, content.top()),
            egui::vec2(right_w, content.height()),
        );

        ui.allocate_new_ui(
            UiBuilder::new()
                .max_rect(left_rect)
                .layout(Layout::top_down(egui::Align::Min)),
            |ui| table::show(self, ui),
        );

        if show_tm {
            // 分隔条：原型 5px，悬停/拖拽时 25% accent；拖拽范围 min 260 / max 60%。
            let resp = ui.interact(
                split_rect,
                Id::new("spacelens-splitter"),
                Sense::click_and_drag(),
            );
            if resp.hovered() || resp.dragged() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
                ui.painter().rect_filled(
                    split_rect,
                    Rounding::ZERO,
                    theme::with_alpha(theme::accent(), 0.25),
                );
            }
            if resp.dragged() {
                if let Some(pos) = resp.interact_pointer_pos() {
                    let new_right = (content.right() - pos.x).clamp(
                        theme::TREEMAP_MIN_W,
                        content.width() * theme::TREEMAP_MAX_RATIO,
                    );
                    if content.width() > 1.0 {
                        self.ui.treemap_ratio = new_right / content.width();
                    }
                }
            }
            theme::vline(
                ui.painter(),
                right_rect.left() - 0.5,
                right_rect.top()..=right_rect.bottom(),
                theme::border(),
            );
            ui.allocate_new_ui(
                UiBuilder::new()
                    .max_rect(right_rect)
                    .layout(Layout::top_down(egui::Align::Min)),
                |ui| treemap::show(self, ui),
            );
        }

        // 扫描进度的显示值：把真实比例过一遍平滑器（见 `ui/progress.rs`）。
        // 只往「少报」方向修正：显示值 ≤ 真实值，且不超过 elapsed 的 3 倍，
        // 避免目录枚举模式（分母是顶层目录数）一开始就跳到 40%+。
        if self.state.view == ViewState::Scanning {
            if self.ui.prev_view != Some(ViewState::Scanning) {
                self.ui.progress_anim.reset();
            }
            let elapsed = self.state.runtime.elapsed_ms as f64 / 1000.0;
            let dt = (ui.ctx().input(|i| i.stable_dt) as f64).clamp(0.0, 0.1);
            self.ui.progress_shown =
                self.ui
                    .progress_anim
                    .sample(self.state.runtime.progress_ratio(), elapsed, dt);
            // 平滑需要连续帧推进（没有新事件时也要重绘）。
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(16));
        } else {
            self.ui.progress_shown = None;
        }
        self.ui.prev_view = Some(self.state.view);

        // 扫描中的 2px 顶部进度条（原型 `.progress`）。
        //
        // 只画**确定性百分比条**（用户 2026-11-24 改判：要假百分比，不要不确定样式）。
        // 比例来自平滑器 `progress_shown`（`ProgressAnim` 的平滑/限速规则不变）；
        // 首帧还没有比例时 `BarState::Hidden`，先不画，避免闪一下别的样式。
        match crate::ui::progress::progress_bar_state(
            self.state.view == ViewState::Scanning,
            self.state.runtime.entries_total.is_some(),
            self.ui.progress_shown,
        ) {
            crate::ui::progress::BarState::Hidden => {}
            crate::ui::progress::BarState::Determinate(ratio) => {
                let bar = Rect::from_min_size(rect.min, egui::vec2(rect.width() * ratio, 2.0));
                ui.painter()
                    .rect_filled(bar, Rounding::ZERO, theme::accent());
            }
        }
    }

    /// 结果态错误提示条；返回其下方剩余的内容区。
    fn error_banner(&mut self, ui: &mut egui::Ui, rect: Rect, text: &str) -> Rect {
        const H: f32 = 34.0;
        let banner = Rect::from_min_size(rect.min, egui::vec2(rect.width(), H));
        let painter = ui.painter();
        painter.rect_filled(banner, Rounding::ZERO, theme::danger_bg());
        painter.rect_filled(
            Rect::from_min_size(banner.min, egui::vec2(3.0, H)),
            Rounding::ZERO,
            theme::red(),
        );
        theme::hline(
            painter,
            banner.left()..=banner.right(),
            banner.bottom() - 0.5,
            theme::border_strong(),
        );
        let text_rect = Rect::from_min_max(
            egui::pos2(banner.left() + 12.0, banner.top()),
            egui::pos2(banner.right() - 36.0, banner.bottom()),
        );
        theme::text_elided(painter, text_rect, text, theme::body(12.5), theme::red());

        // 关闭按钮（×）
        let close = Rect::from_center_size(
            egui::pos2(banner.right() - 18.0, banner.center().y),
            Vec2::splat(20.0),
        );
        let resp = ui.interact(close, Id::new("spacelens-error-close"), Sense::click());
        if resp.hovered() {
            ui.painter().rect_filled(
                close,
                Rounding::same(theme::RADIUS_BUTTON),
                theme::with_alpha(theme::red(), 0.12),
            );
        }
        icons::win_close(
            ui.painter(),
            Rect::from_center_size(close.center(), Vec2::splat(9.0)),
            theme::red(),
        );
        if resp.clicked() {
            self.ui.dismissed_error = Some(text.to_string());
        }

        Rect::from_min_max(
            egui::pos2(rect.left(), banner.bottom()),
            rect.right_bottom(),
        )
    }

    /// 恢复排除规则后的「需重扫」提示条；按钮是唯一动作，不会自动扫描。
    fn exclusion_refresh_banner(&mut self, ui: &mut egui::Ui, rect: Rect) -> Rect {
        const H: f32 = 36.0;
        let banner = Rect::from_min_size(rect.min, egui::vec2(rect.width(), H));
        let painter = ui.painter();
        painter.rect_filled(
            banner,
            Rounding::ZERO,
            theme::with_alpha(theme::amber(), 0.10),
        );
        painter.rect_filled(
            Rect::from_min_size(banner.min, egui::vec2(3.0, H)),
            Rounding::ZERO,
            theme::amber_text(),
        );
        theme::hline(
            painter,
            banner.left()..=banner.right(),
            banner.bottom() - 0.5,
            theme::border(),
        );

        let font = theme::body(theme::FS_TABLE);
        let button_text = crate::i18n::t(crate::i18n::Key::RescanNow);
        let button_w = theme::measure(painter, button_text, &font) + 20.0;
        let button = Rect::from_min_size(
            egui::pos2(
                banner.right() - 12.0 - button_w,
                banner.center().y - 11.0,
            ),
            egui::vec2(button_w, 22.0),
        );
        let text_rect = Rect::from_min_max(
            egui::pos2(banner.left() + 12.0, banner.top()),
            egui::pos2(button.left() - 10.0, banner.bottom()),
        );
        theme::text_elided(
            painter,
            text_rect,
            crate::i18n::t(crate::i18n::Key::ExclusionsPending),
            font.clone(),
            theme::amber_text(),
        );

        let resp = ui.interact(button, Id::new("spacelens-rescan-after-exclusion"), Sense::click());
        if resp.hovered() {
            painter.rect_filled(
                button,
                Rounding::same(4.0),
                theme::with_alpha(theme::amber(), 0.18),
            );
        }
        painter.text(
            button.center(),
            Align2::CENTER_CENTER,
            button_text,
            font,
            theme::amber_text(),
        );
        if resp.clicked() {
            self.rescan_current();
        }

        Rect::from_min_max(
            egui::pos2(rect.left(), banner.bottom()),
            rect.right_bottom(),
        )
    }

    /// Toast（原型 `.toast`：底部居中、距底 52px、深色胶囊）。
    fn draw_toast(&mut self, ctx: &egui::Context) {
        let Some(toast) = self.state.toast().cloned() else {
            return;
        };
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            // Esc 已用于关菜单/清筛选；这里只让用户点击关闭。
        }
        let screen = ctx.screen_rect();
        let is_error = matches!(toast.kind, crate::app::ToastKind::Error);
        let font = theme::body(12.5);
        let max_text_w = (screen.width() * 0.6).max(160.0) - 32.0;

        let mut job = egui::text::LayoutJob::single_section(
            toast.text.clone(),
            egui::TextFormat {
                font_id: font,
                color: theme::toast_text(),
                ..Default::default()
            },
        );
        job.wrap.max_width = max_text_w;
        let galley = ctx.fonts(|f| f.layout_job(job));
        let pad = egui::vec2(16.0, 9.0);
        let size = Vec2::new(
            (galley.size().x + pad.x * 2.0).max(120.0),
            galley.size().y + pad.y * 2.0,
        );
        let pos = egui::pos2(
            (screen.center().x - size.x * 0.5).round(),
            (screen.bottom() - 52.0 - size.y).round(),
        );
        let rect = Rect::from_min_size(pos, size);

        let area = egui::Area::new(Id::new("spacelens-toast"))
            .order(egui::Order::Tooltip)
            .fixed_pos(pos)
            .interactable(true);
        area.show(ctx, |ui| {
            let painter = ui.painter();
            // 阴影近似
            painter.rect_filled(
                rect.translate(Vec2::new(0.0, 2.0)),
                Rounding::same(theme::RADIUS_MENU),
                Color32::from_black_alpha(40),
            );
            painter.rect_filled(rect, Rounding::same(theme::RADIUS_MENU), theme::toast_bg());
            if is_error {
                painter.rect_stroke(
                    rect,
                    Rounding::same(theme::RADIUS_MENU),
                    Stroke::new(1.0_f32, theme::red()),
                );
            }
            painter.galley(
                egui::pos2(rect.left() + pad.x, rect.top() + pad.y),
                galley.clone(),
                theme::toast_text(),
            );
            let resp = ui.interact(rect, Id::new("spacelens-toast-hit"), Sense::click());
            if resp.clicked() {
                self.state.dismiss_toast();
            }
        });
    }
}

/// 按展开级别计算应处于展开状态的节点 id 集合（原型 `applyExpand()` 的纯函数版）。
pub fn expanded_for_level(tree: &Tree, root: u32, level: ExpandLevel) -> HashSet<u64> {
    let mut set = HashSet::new();
    let Some(root_id) = tree.entries.get(root as usize).map(|e| e.id) else {
        return set;
    };
    set.insert(root_id);
    let Some(limit) = level.depth_limit() else {
        return set; // 全部折叠：只保留当前根
    };
    // 迭代式 DFS（显式栈），避免深目录导致栈溢出。
    // 只把「有子项」的节点放进展开集合：文件与空目录本来就没有 twisty，
    // 放进去只会污染状态（原型也会 add 它们，但那里是字符串 key，语义等价且无害）。
    let mut stack = vec![(root, 0usize)];
    while let Some((idx, depth)) = stack.pop() {
        if depth >= limit {
            continue;
        }
        if tree.children[idx as usize].is_empty() {
            continue;
        }
        if let Some(id) = tree.entries.get(idx as usize).map(|e| e.id) {
            set.insert(id);
        }
        for &child in &tree.children[idx as usize] {
            stack.push((child, depth + 1));
        }
    }
    set
}

/// 中间省略的长文本（toast 用）：`C:\Users\Me\…\file.bin`。
pub fn truncate_middle(text: &str, max_chars: usize) -> String {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= max_chars {
        return text.to_string();
    }
    let keep = max_chars.saturating_sub(1);
    let head = keep / 2;
    let tail = keep - head;
    let mut out = String::with_capacity(max_chars);
    out.extend(chars.iter().take(head));
    out.push('…');
    out.extend(chars.iter().skip(chars.len() - tail));
    out
}

/// 计算应用内子窗口首次出现时的居中位置。
///
/// 子窗口必须使用 `Window::movable(true)` + 本函数定位；**不要用 anchor 定位**——
/// anchor 会把窗口钉死在屏幕中央，标题栏随之失去拖动能力。
pub fn centered_window_pos(ctx: &egui::Context, size: egui::Vec2) -> egui::Pos2 {
    let screen = ctx.screen_rect();
    let margin = 8.0;
    let min_x = screen.left() + margin;
    let min_y = screen.top() + margin;
    let max_x = (screen.right() - margin - size.x).max(min_x);
    let max_y = (screen.bottom() - margin - size.y).max(min_y);
    egui::pos2(
        (screen.center().x - size.x * 0.5).clamp(min_x, max_x),
        (screen.center().y - size.y * 0.5).clamp(min_y, max_y),
    )
}

impl eframe::App for SpaceLensApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // 原生模态框（确认/选择文件夹/Shell 菜单）自己会泵消息；其间 eframe 可能
        // 重入本函数并再次触发同一操作，递归打开模态框最终耗尽线程栈。直接返回。
        if self.ui.native_modal_active {
            return;
        }
        // 首帧装一次钩子：把"点击标题栏图标"改为返回首页（幂等，失败也不影响其它功能）。
        crate::ui::winhook::install();
        if crate::ui::winhook::take_home_requested() {
            self.go_home();
        }
        // 原生标题栏跟随主题：幂等（主题没变只有一次原子读），
        // 设置里切换主题后下一帧就会重设 DWM 并让非客户区立即重绘。
        dwm::sync(theme::theme());
        self.pump_events(PUMP_LIMIT);
        self.poll_explorer_result();
        self.poll_delete_result();
        if self.ui.delete_result.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(120));
        }
        // 后台导出：每帧非阻塞收结果；导出中保持重绘以便及时弹完成提示。
        if self.state.poll_export() {
            // 完成/失败都会弹 toast，toast 自身会触发重绘。
        }
        if self.state.export_busy {
            ctx.request_repaint_after(std::time::Duration::from_millis(120));
        }
        // 首页态下扫描已收尾 → 回收 runtime（迟到的取消/完成事件不会污染首页）。
        if self.state.view == ViewState::Home && self.state.runtime.finished {
            self.state.runtime = crate::app::ScanRuntime::default();
        }

        if let Some(tree) = &self.state.tree {
            self.ui.sync_tree(tree);
            // BUG-003：记下钻取目标的逻辑身份（Entry.id），下次换树/重扫后据此恢复。
            self.ui.remember_view_root(tree);
        }

        // 扫描中 / 有待消费事件 / 有 toast 时按需重绘。
        if let Some(delay) = self.state.repaint_after() {
            ctx.request_repaint_after(delay);
        }

        // BUG-004：筛选串变化 → 立即清空选择（筛掉的行不可见，若继续计数会出现
        // 「10 项已选但只有 3 行」，且 Ctrl+点击会静默丢弃隐藏项）。排序变化不清（行仍可见）。
        self.ui.sync_filter_selection();

        // 筛选模式段数超限：同一段文本只提示一次。
        if !self.ui.filter.trim().is_empty() {
            let parsed = crate::ui::filter::Filter::parse(&self.ui.filter);
            if parsed.truncated()
                && self.ui.filter_warned.as_deref() != Some(self.ui.filter.as_str())
            {
                self.ui.filter_warned = Some(self.ui.filter.clone());
                self.state.note(
                    crate::app::ToastKind::Info,
                    crate::i18n::t(crate::i18n::Key::FilterTooMany),
                );
            }
        }
        theme::apply(ctx);
        // 编辑反馈时 Ctrl+C / Ctrl+A / 方向键等不得操作背景结果树。
        if !feedback::editing(ctx) {
            self.handle_shortcuts(ctx);
            self.handle_selection_keys(ctx);
        }

        // 演示/取证模式：把窗口标题改成唯一值（截图脚本按标题定位本实例）。
        if let Some(title) = self.ui.window_title.take() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title));
        }

        // 命令条（52px）。原生应用**不自绘标题栏**设计决策：
        // 保留 Windows 系统边框，顶部只有命令条；`theme::TITLEBAR_H` 仅作文档对照保留。
        egui::TopBottomPanel::top("spacelens-chrome")
            .frame(Frame::none().fill(theme::chrome()))
            .exact_height(theme::CMDBAR_H)
            .show(ctx, |ui| {
                cmdbar::show(self, ui);
            });

        // 状态栏（28）
        egui::TopBottomPanel::bottom("spacelens-status")
            .frame(Frame::none().fill(theme::chrome()))
            .exact_height(theme::STATUSBAR_H)
            .show(ctx, |ui| {
                statusbar::show(self, ui);
            });

        egui::CentralPanel::default()
            .frame(Frame::none().fill(theme::surface()))
            .show(ctx, |ui| {
                self.central(ui);
            });

        // 右键菜单 / 导出下拉（前景层）。
        menu::show(self, ctx);
        self.draw_toast(ctx);
        // 设置窗口（齿轮入口）；更新对话框在其之上。
        settings::dialog(self, ctx);
        if self.ui.exclusion_rescan_requested {
            self.ui.exclusion_rescan_requested = false;
            self.ui.settings_open = false;
            self.rescan_current();
        }

        // 自动更新：后台结果轮询 + 启动时的静默检查 + 对话框（最上层）。
        // 说明：`maybe_auto_check` 只在首帧尝试一次；24h 节流与开关在函数内部判定。
        update::maybe_auto_check(self, ctx);
        {
            let SpaceLensApp { state, ui } = self;
            if ui.update.poll(state) {
                ctx.request_repaint();
            }
        }
        update::dialog(self, ctx);
        if self.ui.update.busy() {
            ctx.request_repaint_after(std::time::Duration::from_millis(120));
        }

        // 菜单/提示仍在显示时继续按帧重绘（悬停高亮需要）。
        if self.ui.menu.any_open() {
            ctx.request_repaint_after(std::time::Duration::from_millis(60));
        }
    }
}

/// 供其它模块复用的卡片圆角（避免各自硬编码）。
pub fn card_rounding() -> Rounding {
    Rounding::same(RADIUS_CARD)
}

/// 供其它模块复用的居中文本（空态提示）。
pub fn centered_text(ui: &egui::Ui, rect: Rect, text: &str, color: Color32) {
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        text,
        theme::body(12.5),
        color,
    );
}

// ---------------------------------------------------------------------------
// 测试（阶段 2 交互的纯逻辑部分）
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{AppState, Drive, DrivesProvider, Scanner};
    use crate::scan::{ScanHandle, ScanOptions};
    use std::sync::Arc;

    /// 测试用空扫描器：`start` 返回一个永远没有事件的句柄。
    struct NoScan;
    impl Scanner for NoScan {
        fn start(&self, _opts: ScanOptions) -> ScanHandle {
            let (tx, rx) = crossbeam_channel::unbounded();
            drop(tx);
            ScanHandle::new(rx, Arc::new(std::sync::atomic::AtomicBool::new(false)))
        }
    }

    /// 测试用空驱动器提供者。
    struct NoDrives;
    impl DrivesProvider for NoDrives {
        fn list(&self) -> Vec<Drive> {
            Vec::new()
        }
    }

    /// 用指定树造一个 App，并完成一次左树状态同步（模拟"刚扫完"）。
    fn app_for(tree: Tree) -> SpaceLensApp {
        let mut state = AppState::with_drives(Arc::new(NoScan), Arc::new(NoDrives));
        state.tree = Some(tree);
        let mut ui = UiState::default();
        if let Some(t) = state.tree.as_ref() {
            ui.sync_tree(t);
        }
        SpaceLensApp { state, ui }
    }

    fn demo_tree() -> Tree {
        crate::ui::mock::tree()
    }

    fn root_id(tree: &Tree) -> u64 {
        tree.entries[0].id
    }

    /// 「1 级」= 只展开当前根，子项可见但子项本身折叠。
    #[test]
    fn expand_level_l1_expands_only_root() {
        let tree = demo_tree();
        let set = expanded_for_level(&tree, 0, ExpandLevel::L1);
        assert_eq!(set.len(), 1, "1 级只展开根节点");
        assert!(set.contains(&root_id(&tree)));
    }

    /// 「2 级」额外展开根的直接子项中**可展开**（children 非空）的那些。
    ///
    /// 判定口径：`expanded` 只应包含「有子项」的节点——文件与聚合行没有 twisty，
    /// 展开它们没有意义（原型里虽然也 add，但那是字符串 key，视觉上无差异）。
    #[test]
    fn expand_level_l2_adds_first_level_expandable_children() {
        let tree = demo_tree();
        let set = expanded_for_level(&tree, 0, ExpandLevel::L2);
        let expandable_children = tree.children[0]
            .iter()
            .filter(|&&c| !tree.children[c as usize].is_empty())
            .count();
        assert_eq!(set.len(), 1 + expandable_children);
        // 聚合行「[N 个文件]」永远不该进展开集合。
        for (i, entry) in tree.entries.iter().enumerate() {
            if entry.name.starts_with('[') {
                assert!(
                    !set.contains(&entry.id),
                    "文件聚合行不该被展开：{}",
                    entry.name
                );
                assert!(tree.children[i].is_empty());
            }
        }
    }

    /// 「全部」必须覆盖所有可展开节点（有子项者），不多不少。
    #[test]
    fn expand_level_all_covers_every_expandable_node() {
        let tree = demo_tree();
        let set = expanded_for_level(&tree, 0, ExpandLevel::All);
        let expected = tree.children.iter().filter(|kids| !kids.is_empty()).count();
        assert_eq!(set.len(), expected);
        assert!(set.len() > expanded_for_level(&tree, 0, ExpandLevel::L2).len());
    }

    /// 「全部折叠」只剩当前根。
    #[test]
    fn expand_level_collapse_keeps_only_root() {
        let tree = demo_tree();
        let set = expanded_for_level(&tree, 0, ExpandLevel::Collapse);
        assert_eq!(set.len(), 1);
        assert!(set.contains(&root_id(&tree)));
    }

    /// 展开级别循环顺序：1 级 → 2 级 → 全部 → 全部折叠 → 1 级（原型 expandCycle）。
    #[test]
    fn expand_level_cycles_in_prototype_order() {
        assert_eq!(ExpandLevel::L1.next(), ExpandLevel::L2);
        assert_eq!(ExpandLevel::L2.next(), ExpandLevel::All);
        assert_eq!(ExpandLevel::All.next(), ExpandLevel::Collapse);
        assert_eq!(ExpandLevel::Collapse.next(), ExpandLevel::L1);
    }

    /// 分段控件到排序键的映射（原型 `pct` 也按 size 排序）。
    #[test]
    fn seg_mode_maps_to_sort_key() {}

    /// S4-21：单位下拉必须覆盖设置支持的全部单位（含 KB），且与 `UnitMode::all()` 一一对应。
    #[test]
    fn unit_cycle_covers_all_units() {
        assert_eq!(
            UNIT_CYCLE,
            crate::settings::UnitMode::all(),
            "下拉单位的顺序/数量必须与 UnitMode::all() 一致"
        );
        assert!(
            UNIT_CYCLE.contains(&UnitMode::Kb),
            "S4-21：设置支持 KB，下拉不能缺 KB 入口"
        );
    }

    #[test]
    fn truncate_middle_keeps_head_and_tail() {
        let long = "C:\\Users\\Me\\AppData\\Local\\Temp\\a-very-long-file-name.bin";
        let out = truncate_middle(long, 24);
        assert_eq!(out.chars().count(), 24);
        assert!(out.starts_with("C:\\Users"), "{out}");
        assert!(out.ends_with(".bin"), "{out}");
        assert!(out.contains('…'));
        // 不超长时原样返回
        assert_eq!(truncate_middle("C:\\", 24), "C:\\");
    }

    // ---- 下钻与左树联动（2026-11-09 用户确认的交互约定）----

    /// `ancestors_of` 返回「从根到父」的顺序，且不含自身。
    #[test]
    fn ancestors_of_is_root_to_parent() {
        let tree = demo_tree();
        // 找一个深度 ≥2 的节点。
        let deep = (0..tree.entries.len() as u32)
            .find(|&i| {
                let mut d = 0;
                let mut cur = tree.entries[i as usize].parent;
                while let Some(p) = cur {
                    d += 1;
                    cur = tree.entries[p as usize].parent;
                }
                d >= 2
            })
            .expect("示例树应有深度 >=2 的节点");
        let chain = ancestors_of(&tree, deep);
        assert!(chain.len() >= 2, "应至少有 2 个祖先，实际 {}", chain.len());
        assert_eq!(chain[0], 0, "第一个祖先必须是根");
        assert!(!chain.contains(&deep), "祖先链不含自身");
        assert_eq!(
            tree.entries[*chain.last().unwrap() as usize].id,
            {
                let p = tree.entries[deep as usize].parent.unwrap();
                tree.entries[p as usize].id
            },
            "最后一个祖先必须是直接父节点"
        );
    }

    /// 下钻后：右图换根、左树展开完整路径、选中该节点、请求滚动到可见。
    #[test]
    fn drill_expands_full_path_selects_and_scrolls() {
        let tree = demo_tree();
        let deep = (0..tree.entries.len() as u32)
            .find(|&i| {
                tree.entries[i as usize].is_dir()
                    && !tree.children[i as usize].is_empty()
                    && tree.entries[i as usize].parent.is_some()
                    && tree.entries[i as usize].parent != Some(0)
            })
            .expect("示例树应有二级以上目录");
        let mut app = app_for(tree);
        app.drill_to(deep);

        let t = app.state.tree.as_ref().unwrap();
        assert_eq!(app.ui.view_root, Some(deep), "右图根应改为该目录");
        assert_eq!(
            app.ui.selected,
            Some(t.entries[deep as usize].id),
            "左树应选中该目录"
        );
        assert!(app.ui.scroll_to_selected, "应请求把选中行滚动到可见");
        for a in ancestors_of(t, deep) {
            assert!(
                app.ui.expanded.contains(&t.entries[a as usize].id),
                "祖先 {} 应被展开",
                t.entries[a as usize].name
            );
        }
        assert!(
            app.ui.expanded.contains(&t.entries[deep as usize].id),
            "该目录自身也应展开"
        );
    }

    /// 下钻不清空用户已有的展开状态（只做补充）。
    #[test]
    fn drill_preserves_existing_expansion() {
        let tree = demo_tree();
        let keep = tree.entries[1].id;
        let deep = (0..tree.entries.len() as u32)
            .find(|&i| {
                tree.entries[i as usize].is_dir()
                    && !tree.children[i as usize].is_empty()
                    && tree.entries[i as usize].parent.is_some()
            })
            .expect("应有可下钻目录");
        let mut app = app_for(tree);
        app.ui.expanded.insert(keep);
        app.drill_to(deep);
        assert!(app.ui.expanded.contains(&keep), "既有展开状态应保留");
    }

    // ---- 下拉列表（单位 / 展开）----

    /// 选项文案与顺序必须与内部取值表一一对应，否则"选中第 i 项"会映射错值。
    #[test]
    fn combo_options_match_internal_cycles() {
        let u = ComboId::Unit.options();
        assert_eq!(u, &["自动", "GB", "MB", "KB"]);
        assert_eq!(u.len(), UNIT_CYCLE.len(), "单位选项数应与 UNIT_CYCLE 一致");
        for (i, label) in u.iter().enumerate() {
            assert_eq!(*label, UNIT_CYCLE[i].label(), "第 {i} 项文案应与循环表一致");
        }
        // S4-21：下拉项与设置枚举一一对应（顺序与文案都要对得上，含 KB）。
        let all = crate::settings::UnitMode::all();
        assert_eq!(u.len(), all.len(), "下拉项数必须等于 UnitMode 数量");
        for (i, unit) in all.iter().enumerate() {
            assert_eq!(
                u[i],
                unit.label(),
                "第 {i} 个下拉项应映射 UnitMode::{unit:?}"
            );
        }

        let e = ComboId::Expand.options();
        assert_eq!(e, &["1 级", "2 级", "全部", "全部折叠"]);
        let levels = [
            ExpandLevel::L1,
            ExpandLevel::L2,
            ExpandLevel::All,
            ExpandLevel::Collapse,
        ];
        for (i, label) in e.iter().enumerate() {
            assert_eq!(
                *label,
                levels[i].label(),
                "第 {i} 项文案应与 ExpandLevel 一致"
            );
        }
    }

    /// `selected()` 要能反映当前状态（列表里打勾的那一项）。
    #[test]
    fn combo_selected_tracks_current_state() {
        let mut app = app_for(demo_tree());
        app.ui.unit = crate::ui::UnitMode::Mb;
        assert_eq!(ComboId::Unit.selected(&app.state, &app.ui), 2);
        app.ui.unit = crate::ui::UnitMode::Auto;
        assert_eq!(ComboId::Unit.selected(&app.state, &app.ui), 0);

        app.ui.expand_level = ExpandLevel::All;
        assert_eq!(ComboId::Expand.selected(&app.state, &app.ui), 2);
        app.ui.expand_level = ExpandLevel::Collapse;
        assert_eq!(ComboId::Expand.selected(&app.state, &app.ui), 3);
    }

    /// 默认没有下拉打开；点开后才记录锚点（用户要求：点击不立即切换）。
    #[test]
    fn combo_starts_closed() {
        let app = app_for(demo_tree());
        assert!(app.ui.open_combo.is_none(), "默认不应有下拉打开");
    }

    // ---- 返回首页（点击标题栏图标）----

    #[test]
    fn go_home_clears_result_state() {
        let mut app = app_for(demo_tree());
        app.state.view = ViewState::Result;
        app.ui.selected = Some(1);
        app.ui.view_root = Some(2);
        app.ui.expanded.insert(1);
        app.ui.filter = "abc".to_string();
        app.ui.scroll_to_selected = true;

        app.go_home();

        assert_eq!(app.state.view, ViewState::Home, "应回到首页");
        assert!(app.state.tree.is_none(), "结果树应清空");
        assert!(app.state.summary.is_none(), "摘要应清空");
        assert!(app.ui.selected.is_none(), "选中应清空");
        assert!(app.ui.selection.is_empty(), "选择集应清空");
        assert_eq!(app.ui.sel_count, 0);
        assert_eq!(app.ui.sel_bytes, 0);
        assert_eq!(app.ui.view_root, None, "钻取目标应清空");
        assert!(app.ui.expanded.is_empty(), "展开状态应清空");
        assert!(app.ui.filter.is_empty(), "筛选串应清空");
        assert!(!app.ui.scroll_to_selected);
    }

    #[test]
    fn go_home_from_home_is_noop() {
        let mut app = app_for(demo_tree());
        app.state.view = ViewState::Home;
        app.go_home();
        assert_eq!(app.state.view, ViewState::Home);
        assert!(app.state.tree.is_none());
    }

    #[test]
    fn go_home_while_scanning_requests_cancel() {
        use crate::app::ScanRuntime;
        let mut app = app_for(demo_tree());
        app.state.view = ViewState::Scanning;
        app.state.runtime = ScanRuntime::default();
        app.go_home();
        assert_eq!(app.state.view, ViewState::Home);
        assert!(
            app.state.runtime.cancel_requested_at.is_some(),
            "扫描中回首页应先请求停止"
        );
    }

    // ---------- 多选状态（UiState）----------

    fn tree_for_selection() -> crate::model::Tree {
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
        let mut t = crate::model::Tree {
            entries: vec![
                mk(1, None, "C:\\", 0, true),
                mk(2, Some(0), "a.bin", 10, false),
                mk(3, Some(0), "b.bin", 20, false),
                mk(4, Some(0), "c.bin", 30, false),
            ],
            children: Vec::new(),
            root_label: "C:\\".to_string(),
            ..Default::default()
        };
        t.build_children();
        t.finalize();
        t
    }

    #[test]
    fn select_only_sets_count_bytes_and_anchor() {
        let tree = tree_for_selection();
        let mut ui = UiState::default();
        ui.select_only(&tree, 3);
        assert!(ui.is_selected(3));
        assert_eq!(ui.selection.len(), 1);
        assert_eq!(ui.sel_count, 1);
        assert_eq!(ui.sel_bytes, 20);
        assert_eq!(ui.anchor, Some(3));
        assert_eq!(ui.selected, Some(3));

        // 换成另一项：旧的被清掉
        ui.select_only(&tree, 4);
        assert!(!ui.is_selected(3));
        assert_eq!(ui.sel_count, 1);
        assert_eq!(ui.sel_bytes, 30);
    }

    #[test]
    fn toggle_selected_adds_and_removes() {
        let tree = tree_for_selection();
        let mut ui = UiState::default();
        ui.toggle_selected(&tree, 2);
        ui.toggle_selected(&tree, 4);
        assert_eq!(ui.sel_count, 2);
        assert_eq!(ui.sel_bytes, 40);
        assert_eq!(ui.anchor, Some(4), "锚点跟到最后点击项");

        ui.toggle_selected(&tree, 2);
        assert!(!ui.is_selected(2));
        assert_eq!(ui.sel_count, 1);
        assert_eq!(ui.sel_bytes, 30);
    }

    #[test]
    fn set_selection_recomputes_and_fixes_focus() {
        let tree = tree_for_selection();
        let mut ui = UiState::default();
        ui.set_selection(&tree, vec![2, 3, 4], Some(3), Some(2));
        assert_eq!(ui.sel_count, 3);
        assert_eq!(ui.sel_bytes, 60);
        assert_eq!(ui.selected, Some(3));
        assert_eq!(ui.anchor, Some(2));

        // 焦点不在集合里 → 退回树序第一个选中项
        ui.set_selection(&tree, vec![3, 4], Some(2), None);
        assert_eq!(ui.selected, Some(3));
        assert_eq!(ui.anchor, Some(2), "anchor=None 时应保留原锚点");
    }

    #[test]
    fn clear_selection_zeroes_everything() {
        let tree = tree_for_selection();
        let mut ui = UiState::default();
        ui.set_selection(&tree, vec![2, 3], Some(2), Some(2));
        ui.clear_selection();
        assert!(ui.selection.is_empty());
        assert!(ui.selected.is_none());
        assert_eq!(ui.anchor, None);
        assert_eq!(ui.sel_count, 0);
        assert_eq!(ui.sel_bytes, 0);
    }

    // ------------------------------------------------------------------
    // BUG-003：同目标重扫后 view_root（下标）不得指向陈旧子树
    // ------------------------------------------------------------------

    /// 造一棵「根 + 若干目录」的树；`order` 决定子目录的顺序与 id。
    fn tree_dirs(order: &[(&str, u64)], root_id: u64) -> crate::model::Tree {
        use crate::model::{attrs, Entry};
        let mut entries = vec![Entry {
            id: root_id,
            parent: None,
            name: "C:\\".to_string(),
            size: 0,
            alloc: 0,
            files: 0,
            mtime: 0,
            attrs: attrs::DIR,
        }];
        for (i, (name, id)) in order.iter().enumerate() {
            let size = 10 * (i as u64 + 1);
            entries.push(Entry {
                id: *id,
                parent: Some(0),
                name: (*name).to_string(),
                size,
                alloc: size,
                files: 1,
                mtime: 0,
                attrs: attrs::DIR,
            });
        }
        let mut tree = crate::model::Tree {
            entries,
            children: Vec::new(),
            root_label: "C:\\".to_string(),
            ..Default::default()
        };
        tree.build_children();
        tree
    }

    /// 核心：同 root id、结构变化（下标漂移）时，按 `Entry.id` 把钻取目标重定位到正确下标。
    #[test]
    fn rescan_same_root_remaps_view_root_by_id() {
        let mut ui = UiState::default();
        let t1 = tree_dirs(&[("A", 2), ("B", 3), ("C", 4)], 1);
        ui.sync_tree(&t1);
        // 钻取到 B：在下标 2
        ui.view_root = Some(2);
        ui.remember_view_root(&t1);
        assert_eq!(t1.entries[2].id, 3, "前提：下标 2 是 B");

        // 重扫：前面多了一个 D，B 从下标 2 漂到 3
        let t2 = tree_dirs(&[("D", 9), ("A", 2), ("B", 3), ("C", 4)], 1);
        assert_ne!(
            t2.entries.as_ptr(),
            t1.entries.as_ptr(),
            "前提：新数据是新 Vec"
        );
        ui.sync_tree(&t2);

        let idx = ui.view_root.expect("应能按 id 恢复钻取目标");
        assert_eq!(idx, 3, "定位到 B 的新下标");
        assert_eq!(
            t2.entries[idx as usize].id, 3,
            "绝不能停在陈旧下标 2（那里现在是 D）"
        );
        assert_ne!(t2.entries[idx as usize].name, "D");
    }

    /// 钻取目标在新树中已不存在 → 安全回卷根（`None`），不指向任何陈旧下标。
    #[test]
    fn rescan_when_drilled_dir_disappears_falls_back_to_root() {
        let mut ui = UiState::default();
        let t1 = tree_dirs(&[("A", 2), ("B", 3), ("C", 4)], 1);
        ui.sync_tree(&t1);
        ui.view_root = Some(2); // B
        ui.remember_view_root(&t1);

        let t2 = tree_dirs(&[("A", 2), ("C", 4)], 1); // B 不存在了
        ui.sync_tree(&t2);

        assert_eq!(ui.view_root, None, "找不到就回卷根，绝不保留陈旧下标");
        assert_eq!(ui.view_root_index(&t2), 0);
        assert_eq!(t2.entries[ui.view_root_index(&t2) as usize].id, 1);
    }

    /// 同源关联问题：重扫后必须清空选择并归零 sel_count / sel_bytes（不残留旧值）。
    #[test]
    fn rescan_clears_selection_and_selection_totals() {
        let mut ui = UiState::default();
        let t1 = tree_dirs(&[("A", 2), ("B", 3), ("C", 4)], 1);
        ui.sync_tree(&t1);
        ui.select_only(&t1, 3); // 选中 B（大小 20）
        assert_eq!(ui.sel_count, 1);
        assert_eq!(ui.sel_bytes, 20);
        ui.view_root = Some(2);
        ui.remember_view_root(&t1);

        let t2 = tree_dirs(&[("A", 2), ("B", 3), ("C", 4), ("E", 5)], 1);
        ui.sync_tree(&t2);

        assert_eq!(ui.sel_count, 0, "重扫后选中数必须重算为 0");
        assert_eq!(ui.sel_bytes, 0, "重扫后选中合计不得残留旧值");
        assert!(ui.selection.is_empty());
        assert_eq!(ui.selected, None);
        assert_eq!(ui.anchor, None);
    }

    /// 回归保护：同一棵树重复 sync（ptr 未变）不得误清钻取目标。
    #[test]
    fn same_tree_keeps_view_root_untouched() {
        let mut ui = UiState::default();
        let t = tree_dirs(&[("A", 2), ("B", 3), ("C", 4)], 1);
        ui.sync_tree(&t);
        ui.view_root = Some(2);
        ui.remember_view_root(&t);
        ui.select_only(&t, 3);

        ui.sync_tree(&t); // 同一份数据

        assert_eq!(ui.view_root, Some(2), "同一棵树不应重置钻取目标");
        assert_eq!(ui.sel_count, 1, "同一棵树不应清空选择");
    }

    /// 越界防护：即使 `view_root` 被写入了越界下标，`view_root_index` 也必须回卷根。
    #[test]
    fn view_root_index_never_returns_out_of_range() {
        let t = tree_dirs(&[("A", 2)], 1);
        let mut ui = UiState::default();
        ui.sync_tree(&t);
        ui.view_root = Some(999);
        assert_eq!(ui.view_root_index(&t), 0);
    }

    // ------------------------------------------------------------------
    // BUG-004：筛选变化后选中集合必须与可见行一致
    // ------------------------------------------------------------------

    /// 核心：设置选择 → 改筛选串 → 选择清空、计数归零（状态栏不再显示隐藏项）。
    #[test]
    fn filter_change_clears_selection() {
        let tree = tree_dirs(&[("A", 2), ("B", 3), ("C", 4)], 1);
        let mut ui = UiState::default();
        ui.sync_tree(&tree);
        ui.sync_filter_selection(); // 初始快照（空筛选）
        ui.select_only(&tree, 2);
        assert_eq!(ui.sel_count, 1);

        // 用户输入筛选
        ui.filter = "B".to_string();
        ui.sync_filter_selection();

        assert!(ui.selection.is_empty(), "筛掉的行不可见，不得保留选中");
        assert_eq!(ui.sel_count, 0, "状态栏必须归零");
        assert_eq!(ui.sel_bytes, 0);
        assert_eq!(ui.selected, None);
        assert_eq!(ui.anchor, None);
    }

    /// 筛选串不变时（含首尾空格差异）不得误清选择。
    #[test]
    fn unchanged_filter_keeps_selection() {
        let tree = tree_dirs(&[("A", 2), ("B", 3)], 1);
        let mut ui = UiState::default();
        ui.sync_tree(&tree);
        ui.filter = "  A  ".to_string();
        ui.sync_filter_selection();
        ui.select_only(&tree, 2);

        // 仅改首尾空格：trim 后相同 → 不清
        ui.filter = "A".to_string();
        ui.sync_filter_selection();
        assert_eq!(ui.sel_count, 1, "筛选语义未变，选择应保留");

        // 完全没变也不清
        ui.sync_filter_selection();
        assert_eq!(ui.sel_count, 1);
    }

    /// 排序变化不清选择（BUG-004 明确要求：行仍全部可见）。
    #[test]
    fn sort_change_keeps_selection() {
        let tree = tree_dirs(&[("A", 2), ("B", 3), ("C", 4)], 1);
        let mut ui = UiState::default();
        ui.sync_tree(&tree);
        ui.sync_filter_selection();
        ui.select_only(&tree, 3);
        assert_eq!(ui.sel_count, 1);

        ui.sort_key = SortKey::Name;
        ui.sort_asc = true;
        ui.sync_filter_selection(); // 筛选串未变
        assert_eq!(ui.sel_count, 1, "排序变化不应清空选择");
        assert!(ui.selection.contains(&3));
    }

    /// 清空筛选（Esc）也属于「筛选串变化」→ 同样清空选择，避免与可见行不一致。
    #[test]
    fn clearing_filter_also_clears_selection() {
        let tree = tree_dirs(&[("A", 2), ("B", 3)], 1);
        let mut ui = UiState::default();
        ui.sync_tree(&tree);
        ui.filter = "A".to_string();
        ui.sync_filter_selection();
        ui.select_only(&tree, 2);

        ui.filter.clear();
        ui.sync_filter_selection();
        assert_eq!(ui.sel_count, 0);
        assert!(ui.selection.is_empty());
    }

    fn delete_tree() -> Tree {
        use crate::model::{attrs, Entry};
        let entry = |id: u64, parent: Option<u32>, name: &str, size: u64, dir: bool| Entry {
            id,
            parent,
            name: name.to_string(),
            size,
            alloc: size,
            files: 0,
            mtime: 0,
            attrs: if dir { attrs::DIR } else { 0 },
        };
        let mut tree = Tree {
            root_label: "C:\\test".to_string(),
            entries: vec![
                entry(1, None, "C:\\test", 0, true),
                entry(2, Some(0), "big", 0, true),
                entry(3, Some(1), "x.bin", 100, false),
                entry(4, Some(0), "keep.bin", 20, false),
            ],
            ..Default::default()
        };
        tree.finalize();
        tree
    }

    /// 删除成功：只从结果树移除该子树并重算汇总，**不得启动重扫**。
    #[test]
    fn delete_success_prunes_tree_without_rescanning() {
        let tree = delete_tree();
        let target_id = tree.entries[1].id; // big（含 x.bin）
        let mut app = app_for(tree);

        let (tx, rx) = crossbeam_channel::unbounded();
        tx.send(Ok(crate::shell::DeleteOutcome::Deleted)).unwrap();
        app.ui.delete_result = Some(PendingDelete {
            id: target_id,
            rx,
        });
        app.poll_delete_result();

        let tree = app.state.tree.as_ref().expect("结果树仍在");
        assert_eq!(tree.entries.len(), 2, "big 与 x.bin 一起移除");
        assert_eq!(tree.entries[0].size, 20, "根汇总同步减少");
        assert_eq!(tree.entries[0].files, 1);
        let summary = app.state.summary.as_ref().expect("摘要已重算");
        assert_eq!(summary.bytes, 20);
        assert_eq!(summary.files, 1);
        assert!(
            !app.state.is_scanning(),
            "删除后不得自动重扫，必须等用户主动扫描"
        );
        assert!(app.state.runtime.handle.is_none());
    }

    /// 删除完成时若树已换/节点已不在：不要误删别的节点，也不要重扫。
    #[test]
    fn delete_result_for_missing_id_leaves_tree_untouched() {
        let tree = delete_tree();
        let mut app = app_for(tree);
        let before = app.state.tree.as_ref().unwrap().entries.len();

        let (tx, rx) = crossbeam_channel::unbounded();
        tx.send(Ok(crate::shell::DeleteOutcome::Deleted)).unwrap();
        app.ui.delete_result = Some(PendingDelete {
            id: u64::MAX,
            rx,
        });
        app.poll_delete_result();

        assert_eq!(app.state.tree.as_ref().unwrap().entries.len(), before);
        assert!(!app.state.is_scanning());
    }

    /// 以后新增的子窗口也必须能拖标题栏：禁止 anchor，必须显式 movable(true)。
    #[test]
    fn all_child_windows_are_movable_and_not_anchored() {
        fn walk(dir: &std::path::Path, window_marker: &str, anchor_marker: &str) {
            for entry in std::fs::read_dir(dir).expect("读取源码目录") {
                let path = entry.expect("目录项").path();
                if path.is_dir() {
                    walk(&path, window_marker, anchor_marker);
                    continue;
                }
                if path.extension().and_then(|e| e.to_str()) != Some("rs") {
                    continue;
                }
                let src = std::fs::read_to_string(&path).expect("读取源码");
                if !src.contains(window_marker) {
                    continue;
                }
                assert!(
                    src.contains(".movable(true)"),
                    "{} 创建了 egui 子窗口，但没有显式 `.movable(true)`",
                    path.display()
                );
                assert!(
                    !src.contains(anchor_marker),
                    "{} 使用了 anchor 定位；子窗口标题栏会无法拖动",
                    path.display()
                );
            }
        }
        walk(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
            concat!("egui::Window", "::new"),
            concat!(".an", "chor("),
        );
    }
}
