//! SpaceLens 数据模型。
//!
//! 接口契约见仓库根的 `AGENTS.md` 与 `docs/ARCHITECTURE.md`。

/// 节点属性位（用 u16 常量表达，避免额外依赖）。
pub mod attrs {
    pub const DIR: u16 = 1;
    pub const REPARSE: u16 = 2;
    pub const COMPRESSED: u16 = 4;
    pub const SPARSE: u16 = 8;
    pub const HIDDEN: u16 = 16;
    pub const SYSTEM: u16 = 32;
}

/// 单条目录/文件节点。
///
/// `parent` 是 [`Tree::entries`] 中的下标，**不是** NTFS 文件引用号；
/// NTFS 文件引用号保存在 `id` 中，仅用于建树阶段校验与关联。
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct Entry {
    /// 文件引用号（NTFS FileReferenceNumber）；回退扫描时为路径哈希代理值。
    pub id: u64,
    /// 父节点下标；根为 `None`。
    pub parent: Option<u32>,
    /// 显示名（不含路径）。
    pub name: String,
    /// 逻辑大小（$DATA 逻辑长度之和），字节。
    pub size: u64,
    /// 分配大小（簇对齐后），字节。
    pub alloc: u64,
    /// 递归文件数（不含目录自身），`Tree::finalize` 后为已汇总值。
    pub files: u64,
    /// 修改时间（Unix 秒）；0 表示未知。
    pub mtime: i64,
    /// 属性位，见 [`attrs`]。
    pub attrs: u16,
}

impl Entry {
    pub fn is_dir(&self) -> bool {
        self.attrs & attrs::DIR != 0
    }
}

/// 被剪掉的 NTFS 元文件统计。
///
/// 元文件（`$MFT`、`$Bitmap`、`$Extend` 等）不是用户数据，默认从结果树中剔除。
/// 这里记录剔除了多少，供 CLI JSON 对账使用（不参与 UI 展示与导出）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PruneStats {
    /// 被剔除的条目数（含子树的目录节点）。
    pub nodes: u64,
    /// 被剔除的逻辑字节数。
    pub bytes: u64,
    /// 被剔除的分配字节数。
    pub alloc: u64,
}

/// 从结果树中剔除的子树统计（排除路径用）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ExcludeStats {
    /// 被剔除的条目数（含子树中的目录节点）。
    pub nodes: u64,
    /// 被剔除的逻辑字节数。
    pub bytes: u64,
    /// 被剔除的分配字节数。
    pub alloc: u64,
}

impl ExcludeStats {
    pub fn is_empty(&self) -> bool {
        self.nodes == 0
    }
}

/// 判断 `path` 是否等于 `prefix` 或位于其下（大小写不敏感，容忍尾部分隔符）。
///
/// 按路径分隔符判定边界，因此 `C:\\Windows\\Temp2` **不会**被 `C:\\Windows\\Temp` 误命中。
pub fn path_is_under(path: &str, prefix: &str) -> bool {
    let p = prefix.trim().trim_end_matches(['\\', '/']);
    if p.is_empty() {
        return false;
    }
    let t = path.trim().trim_end_matches(['\\', '/']);
    if t.len() < p.len() {
        return false;
    }
    // 前缀可能在多字节字符中间被截断；`get` 同时挡掉非法边界。
    let Some(head) = t.get(..p.len()) else {
        return false;
    };
    if !head.eq_ignore_ascii_case(p) {
        return false;
    }
    if t.len() == p.len() {
        return true;
    }
    matches!(t.as_bytes()[p.len()], b'\\' | b'/')
}

/// 整棵扫描结果。
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct Tree {
    /// index 0 必须是根节点。
    pub entries: Vec<Entry>,
    /// 与 `entries` 等长；`children[i]` 为 `entries[i]` 的子节点下标。
    pub children: Vec<Vec<u32>>,
    /// 根显示标签，如 `C:\`。
    pub root_label: String,
    pub summary: crate::scan::ScanSummary,
    /// 被剔除的元文件统计（派生数据，不参与序列化）。
    #[serde(default, skip)]
    pub pruned: PruneStats,
}

impl Tree {
    /// 构建 `children` 索引（在 `entries` 定稿后调用一次）。
    pub fn build_children(&mut self) {
        self.children = vec![Vec::new(); self.entries.len()];
        for i in 0..self.entries.len() {
            if let Some(p) = self.entries[i].parent {
                let p = p as usize;
                if p < self.children.len() && p != i {
                    self.children[p].push(i as u32);
                }
            }
        }
    }

    /// NTFS 元文件名（卷根下的系统文件，不属于用户数据）。
    ///
    /// 用固定白名单而不是 `$*` 通配，避免误删用户自己的 `$` 开头文件。
    pub const NTFS_METAFILES: [&'static str; 11] = [
        "$MFT", "$MFTMirr", "$LogFile", "$Volume", "$AttrDef", "$Bitmap", "$Boot", "$BadClus",
        "$Secure", "$UpCase", "$Extend",
    ];

    /// 剔除 NTFS 元文件及其子树，并重建索引；返回被剔除的统计。
    ///
    /// 必须在 [`Tree::build_children`] 之后、定稿汇总之前调用：先剪枝再定稿，
    /// 目录汇总才不会把被剔除的部分算进去。
    ///
    /// 用「命中即不深入」的方式整棵子树剔除——`$Extend` 下的 `$ObjId`/`$UsnJrnl` 等
    /// 会随之一起消失，不会留下空名占位行。
    pub fn prune_metafiles(&mut self) -> PruneStats {
        let mut stats = PruneStats::default();
        if self.entries.is_empty() {
            return stats;
        }
        let n_old = self.entries.len();
        let mut map: Vec<Option<u32>> = vec![None; n_old];
        // 记录「属于被剪元文件子树」的旧下标，避免第 2 步把它们当成孤儿又救回来。
        let mut in_pruned: Vec<bool> = vec![false; n_old];
        let mut new_entries: Vec<Entry> = Vec::with_capacity(n_old);
        let mut old_of_new: Vec<u32> = Vec::with_capacity(n_old);

        // ---- 1. 从根 DFS，命中元文件即整棵子树剪掉 ----
        let mut stack: Vec<(u32, Option<u32>)> = vec![(0, None)];
        while let Some((old, new_parent)) = stack.pop() {
            let e = &self.entries[old as usize];
            if old != 0
                && Self::NTFS_METAFILES
                    .iter()
                    .any(|n| e.name.eq_ignore_ascii_case(n))
            {
                // 标记并统计整棵子树。
                let mut sub = vec![old];
                while let Some(i) = sub.pop() {
                    in_pruned[i as usize] = true;
                    let ent = &self.entries[i as usize];
                    stats.nodes += 1;
                    stats.bytes = stats.bytes.saturating_add(ent.size);
                    stats.alloc = stats.alloc.saturating_add(ent.alloc);
                    for &k in &self.children[i as usize] {
                        sub.push(k);
                    }
                }
                continue; // 不深入
            }
            let new_idx = new_entries.len() as u32;
            let mut cloned = e.clone();
            cloned.parent = new_parent;
            new_entries.push(cloned);
            old_of_new.push(old);
            map[old as usize] = Some(new_idx);
            for &kid in self.children[old as usize].iter().rev() {
                stack.push((kid, Some(new_idx)));
            }
        }

        // ---- 2. 保留「不可达的孤儿记录」（父引用缺失/为 0）----
        //
        // 这些记录在剪枝前就在 `entries` 里（真实占用，计入汇总），只是不在 `children` 中、
        // 界面也不显示。剪枝不能顺手把它们丢掉——否则总量会凭空变少 0.89 GiB（实测
        // C: 有 27,997 条这样的孤儿记录）。这里原样保留，父节点指向映射后的新下标（若父已不在则置 None）。
        for old in 0..n_old {
            if map[old].is_some() || in_pruned[old] {
                continue;
            }
            let new_idx = new_entries.len() as u32;
            let mut cloned = self.entries[old].clone();
            cloned.parent = None; // 第 3 步再按映射修正
            new_entries.push(cloned);
            old_of_new.push(old as u32);
            map[old] = Some(new_idx);
        }

        // ---- 3. 重建 parent 与 children ----
        for (new_idx, &old) in old_of_new.iter().enumerate() {
            let new_parent = self.entries[old as usize]
                .parent
                .and_then(|p| map.get(p as usize).copied().flatten());
            new_entries[new_idx].parent = new_parent;
        }
        let mut new_children: Vec<Vec<u32>> = vec![Vec::new(); new_entries.len()];
        for (i, e) in new_entries.iter().enumerate() {
            if let Some(p) = e.parent {
                if (p as usize) < new_children.len() {
                    new_children[p as usize].push(i as u32);
                }
            }
        }
        self.entries = new_entries;
        self.children = new_children;
        self.pruned = stats;
        stats
    }

    /// 剔除一组绝对路径命中的子树（`prefix` 等于该路径或为其上级）。
    ///
    /// 用于「永久排除 / 临时排除」：命中项连同整棵子树一起移除，然后重新汇总，
    /// 因此父目录的大小/文件数不会继续包含被排除的部分。返回被剔除的统计。
    ///
    /// 与 [`Tree::prune_metafiles`] 一致：只从根可达的节点开始匹配，**保留**不可达的
    /// 孤儿记录（它们真实占用磁盘，不能因为排除操作凭空消失）。
    pub fn prune_paths(&mut self, prefixes: &[String]) -> ExcludeStats {
        let root = self.root_label.trim_end_matches(['\\', '/']).to_string();
        if root.is_empty() || self.entries.is_empty() {
            return ExcludeStats::default();
        }
        // 排除根本身等价于「不要结果」，按根不可排除处理（`C:` 会命中其下所有路径）。
        let prefixes: Vec<&str> = prefixes
            .iter()
            .map(|p| p.trim().trim_end_matches(['\\', '/']))
            .filter(|p| !p.is_empty() && !p.eq_ignore_ascii_case(&root))
            .collect();
        if prefixes.is_empty() {
            return ExcludeStats::default();
        }

        let n = self.entries.len();
        let mut removed = vec![false; n];
        let mut visited = vec![false; n];
        let mut stats = ExcludeStats::default();
        let mut path = String::new();
        // 显式栈：Enter 带「进入前的路径长度」，Leave 负责还原路径。
        enum Step {
            Enter(u32, usize),
            Leave(usize),
        }
        let mut stack = vec![Step::Enter(0, 0)];
        while let Some(step) = stack.pop() {
            match step {
                Step::Leave(restore) => path.truncate(restore),
                Step::Enter(node, restore) => {
                    path.truncate(restore);
                    let idx = node as usize;
                    if idx >= n || visited[idx] {
                        continue;
                    }
                    visited[idx] = true;
                    if node == 0 {
                        path.push_str(&root);
                    } else if !self.entries[idx].name.is_empty() {
                        if !path.is_empty() {
                            path.push('\\');
                        }
                        path.push_str(&self.entries[idx].name);
                    }
                    // 根自身永远保留：排除列表里出现 `C:\` 不应把整棵树清空。
                    let matched = node != 0 && prefixes.iter().any(|p| path_is_under(&path, p));
                    stack.push(Step::Leave(restore));
                    if matched {
                        let mut sub = vec![node];
                        while let Some(i) = sub.pop() {
                            if removed[i as usize] {
                                continue;
                            }
                            removed[i as usize] = true;
                            stats.nodes += 1;
                            for &k in &self.children[i as usize] {
                                sub.push(k);
                            }
                        }
                        stats.bytes = stats.bytes.saturating_add(self.entries[idx].size);
                        stats.alloc = stats.alloc.saturating_add(self.entries[idx].alloc);
                        continue;
                    }
                    for &kid in self.children[idx].iter().rev() {
                        stack.push(Step::Enter(kid, path.len()));
                    }
                }
            }
        }

        if stats.is_empty() {
            return stats;
        }
        self.rebuild_without(&removed);
        stats
    }

    /// 剔除 `idx` 这一棵子树（右键「临时/永久排除」的即时生效路径）。
    ///
    /// 根节点（下标 0）不可排除，返回空统计且不修改树。
    pub fn prune_subtree(&mut self, idx: u32) -> ExcludeStats {
        let n = self.entries.len();
        if idx == 0 || idx as usize >= n {
            return ExcludeStats::default();
        }
        let mut removed = vec![false; n];
        let mut stats = ExcludeStats::default();
        let mut stack = vec![idx];
        while let Some(i) = stack.pop() {
            if removed[i as usize] {
                continue;
            }
            removed[i as usize] = true;
            stats.nodes += 1;
            for &k in &self.children[i as usize] {
                stack.push(k);
            }
        }
        stats.bytes = self.entries[idx as usize].size;
        stats.alloc = self.entries[idx as usize].alloc;
        self.rebuild_without(&removed);
        stats
    }

    /// 按 `removed` 掩码重建 `entries` / `children`，并重新汇总。
    fn rebuild_without(&mut self, removed: &[bool]) {
        let n_old = self.entries.len();
        let mut map: Vec<Option<u32>> = vec![None; n_old];
        let mut old_of_new: Vec<u32> = Vec::with_capacity(n_old);
        let mut new_entries: Vec<Entry> = Vec::with_capacity(n_old);

        for old in 0..n_old {
            if removed.get(old).copied().unwrap_or(false) {
                continue;
            }
            let mut cloned = self.entries[old].clone();
            cloned.parent = None; // 第 2 步按映射修正
            map[old] = Some(new_entries.len() as u32);
            old_of_new.push(old as u32);
            new_entries.push(cloned);
        }

        for (new_idx, &old) in old_of_new.iter().enumerate() {
            new_entries[new_idx].parent = self.entries[old as usize]
                .parent
                .and_then(|p| map.get(p as usize).copied().flatten());
        }

        let mut new_children: Vec<Vec<u32>> = vec![Vec::new(); new_entries.len()];
        for (i, e) in new_entries.iter().enumerate() {
            if let Some(p) = e.parent {
                if (p as usize) < new_children.len() && p as usize != i {
                    new_children[p as usize].push(i as u32);
                }
            }
        }

        self.entries = new_entries;
        self.children = new_children;
        self.finalize_totals();
    }

    /// 定稿：构建索引 + 后序汇总（契约 §1 中提到的 `Tree::finalize`）。
    pub fn finalize(&mut self) {
        self.build_children();
        self.finalize_totals();
    }

    /// 后序汇总 `size` / `alloc` / `files`（自底向上）。
    ///
    /// 前置条件：`children` 已构建，且 `entries[i]` 的 `size` / `alloc` 是**自身**
    /// 的增量值（目录自身为 0），`files` 尚未累加。
    ///
    /// 实现要点：
    /// - 迭代式（显式栈）后序，避免深目录树递归导致栈溢出；
    /// - 遍历**全部**节点（不只从根可达的部分），这样 MFT 路径中父记录缺失形成的
    ///   孤儿节点也各自得到正确的子树汇总；
    /// - 父下标非法、自引用、以及损坏数据形成的环都不会导致无限循环。
    pub fn finalize_totals(&mut self) {
        const UNSEEN: u8 = 0;
        const OPEN: u8 = 1;
        const DONE: u8 = 2;

        let n = self.entries.len();
        if n == 0 {
            return;
        }

        // 1) 每个节点自身的贡献：目录不计自身大小；文件计 1 个文件 + 自身大小。
        let mut sum_size = vec![0u64; n];
        let mut sum_alloc = vec![0u64; n];
        let mut sum_files = vec![0u64; n];
        for i in 0..n {
            if !self.entries[i].is_dir() {
                sum_size[i] = self.entries[i].size;
                sum_alloc[i] = self.entries[i].alloc;
                sum_files[i] = 1;
            }
        }

        // 2) 后序：子节点完成时把汇总值加到父节点的累加器上。
        let mut state = vec![UNSEEN; n];
        let mut stack: Vec<(usize, usize)> = Vec::new();
        for start in 0..n {
            if state[start] != UNSEEN {
                continue;
            }
            state[start] = OPEN;
            stack.push((start, 0));
            while let Some((i, child_pos)) = stack.pop() {
                if child_pos < self.children[i].len() {
                    let c = self.children[i][child_pos] as usize;
                    stack.push((i, child_pos + 1));
                    if c < n && state[c] == UNSEEN {
                        state[c] = OPEN;
                        stack.push((c, 0));
                    }
                    continue;
                }
                // i 的所有子节点都已汇总完毕。
                state[i] = DONE;
                if let Some(p) = self.entries[i].parent {
                    let p = p as usize;
                    // 父节点已定稿（只可能由损坏数据成环导致）时不再回填，避免重复计数。
                    if p < n && p != i && state[p] != DONE {
                        // 用饱和加法而非 `+`：`size`/`alloc`/`files` 会从**不可信的 MFT 记录**
                        // 直接读入（损坏卷可能报 u64::MAX 级的值）。普通 `+` 在 debug 构建会
                        // panic、在 release 构建会**静默回绕**——后者会让父目录显示得比子目录还小，
                        // 而且两种构建行为不一致。饱和到 u64::MAX 至少保持"父 ≥ 子"的单调性。
                        sum_size[p] = sum_size[p].saturating_add(sum_size[i]);
                        sum_alloc[p] = sum_alloc[p].saturating_add(sum_alloc[i]);
                        sum_files[p] = sum_files[p].saturating_add(sum_files[i]);
                    }
                }
            }
        }

        // 3) 把「连不到根」的子树并入根汇总。
        //
        // MFT 路径中父记录缺失（父记录不在用、解析失败、序列号不符）时会为父引用
        // 建一个**占位目录**（`name` 为空、`parent: None`），其子树因此连不到根。
        // 这些文件是**真实存在于磁盘上的**：若不计入根汇总，整卷大小与文件数就会少算。
        //
        // 实测（C: 管理员 MFT 扫描，2,438,656 条记录）：有 6,156 个非目录节点落在
        // 这种孤立子树里，导致报告的 files 比目录枚举少 1.27%；把这 6,156 计入后
        // 两者只差 0.075%。所以这里必须并入。
        //
        // 只并入**各连通分量的根**（`parent` 为 None 且不是节点 0），避免重复计数：
        // 分量内部已由步骤 2 汇总完毕。
        for i in 1..n {
            if self.entries[i].parent.is_none() {
                sum_size[0] = sum_size[0].saturating_add(sum_size[i]);
                sum_alloc[0] = sum_alloc[0].saturating_add(sum_alloc[i]);
                sum_files[0] = sum_files[0].saturating_add(sum_files[i]);
            }
        }

        // 4) 写回。
        for i in 0..n {
            self.entries[i].size = sum_size[i];
            self.entries[i].alloc = sum_alloc[i];
            self.entries[i].files = sum_files[i];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(id: u64, parent: Option<u32>, name: &str, size: u64, dir: bool) -> Entry {
        Entry {
            id,
            parent,
            name: name.to_string(),
            size,
            alloc: size,
            files: 0,
            mtime: 0,
            attrs: if dir { attrs::DIR } else { 0 },
        }
    }

    /// 后序汇总：目录的 size/alloc/files 等于子树累加，文件自身计 1。
    #[test]
    fn finalize_totals_post_order() {
        // 0 root/ ── 1 a/ ── 2 x.bin(10)
        //         │        └─ 3 b/ ── 4 y.bin(20)
        //         └─ 5 z.bin(5)
        let mut tree = Tree {
            entries: vec![
                node(5, None, "root", 0, true),
                node(10, Some(0), "a", 0, true),
                node(11, Some(1), "x.bin", 10, false),
                node(12, Some(1), "b", 0, true),
                node(13, Some(3), "y.bin", 20, false),
                node(14, Some(0), "z.bin", 5, false),
            ],
            ..Default::default()
        };
        tree.finalize();

        assert_eq!(tree.entries[2].files, 1);
        assert_eq!(tree.entries[3].files, 1, "b 目录递归文件数 = 1");
        assert_eq!(tree.entries[3].size, 20);
        assert_eq!(tree.entries[1].files, 2, "a 目录递归文件数 = 2");
        assert_eq!(tree.entries[1].size, 30);
        assert_eq!(tree.entries[0].files, 3);
        assert_eq!(tree.entries[0].size, 35);
        assert_eq!(tree.entries[0].alloc, 35);
        assert_eq!(tree.children[0], vec![1, 5]);
        assert_eq!(tree.children[1], vec![2, 3]);
    }

    /// 重复调用不应重复累加（幂等性保护由 build_children + 自身贡献重建保证）。
    #[test]
    fn finalize_totals_is_idempotent() {
        let mut tree = Tree {
            entries: vec![
                node(5, None, "root", 0, true),
                node(10, Some(0), "f", 7, false),
            ],
            ..Default::default()
        };
        tree.finalize();
        let once = tree.entries[0].size;
        // 再次汇总前必须先把文件自身大小恢复（真实流程只在定稿时调用一次）；
        // 这里只验证 build_children + finalize_totals 不会因 children 重建而出错。
        tree.entries[1].size = 7;
        tree.finalize();
        assert_eq!(tree.entries[0].size, once);
        assert_eq!(tree.entries[0].files, 1);
    }

    /// 孤儿节点（父下标缺失）不应被丢弃，其子树仍要正确汇总。
    #[test]
    fn finalize_totals_handles_orphans() {
        let mut tree = Tree {
            entries: vec![
                node(5, None, "root", 0, true),
                node(10, Some(0), "f", 3, false),
                // 父下标越界 → build_children 忽略，finalize 仍应给自身正确值
                node(11, Some(99), "lost.bin", 4, false),
            ],
            ..Default::default()
        };
        tree.finalize();
        assert_eq!(tree.entries[2].files, 1);
        assert_eq!(tree.entries[2].size, 4);
        assert_eq!(tree.entries[0].files, 1);
    }

    /// 损坏数据形成的父子环不得导致死循环。
    #[test]
    fn finalize_totals_survives_cycle() {
        let mut tree = Tree {
            entries: vec![
                node(5, None, "root", 0, true),
                node(6, Some(2), "a", 0, true),
                node(7, Some(1), "b", 2, false),
            ],
            ..Default::default()
        };
        tree.finalize();
        assert_eq!(tree.entries[0].files, 0, "环上的节点与根不连通");
        assert!(tree.entries[1].files <= 1);
    }

    /// 损坏记录可能报出 u64::MAX 级的尺寸：汇总必须**饱和**而不是回绕。
    ///
    /// 这是 release 专属风险的回归测试：release 关了整数溢出检查，`+` 会静默回绕，
    /// 表现为父目录尺寸比子目录还小（数据自相矛盾）；debug 下则会 panic。
    /// 用 `saturating_add` 后两种构建行为一致，且保持「父 ≥ 子」的单调性。
    #[test]
    fn finalize_saturates_instead_of_wrapping_on_huge_sizes() {
        let mut tree = Tree {
            root_label: "C:\\".into(),
            entries: vec![
                node(1, None, "C:\\", 0, true),
                node(2, Some(0), "p", 0, true),
                node(3, Some(1), "a.bin", u64::MAX, false),
                node(4, Some(1), "b.bin", u64::MAX, false),
            ],
            ..Default::default()
        };
        tree.finalize();

        // 3 + 4 两个 u64::MAX 子项之和必须饱和到 u64::MAX，而不是回绕成 u64::MAX-1 之类的值。
        assert_eq!(tree.entries[1].size, u64::MAX, "父目录必须饱和到 u64::MAX");
        assert_eq!(tree.entries[0].size, u64::MAX, "根也必须饱和");
        // 单调性：父 ≥ 任一子。回绕时这里会失败。
        assert!(
            tree.entries[1].size >= tree.entries[2].size,
            "父目录尺寸不得小于子目录（回绕会破坏该性质）"
        );
        assert!(
            tree.entries[1].files >= tree.entries[2].files,
            "父目录文件数不得小于子目录"
        );
    }
    /// 连不到根的子树（父记录缺失 → 占位目录）也必须计入根汇总。
    ///
    /// 回归背景：实测 C: 的管理员 MFT 扫描有 6,156 个非目录节点落在这种孤立子树里，
    /// 未计入时报告的 files 比目录枚举少 1.27%；计入后两者只差 0.075%。
    #[test]
    fn orphan_subtree_counts_toward_root_totals() {
        let mut tree = Tree {
            root_label: "C:\\".into(),
            entries: vec![
                node(1, None, "C:\\", 0, true),
                node(2, Some(0), "ok.bin", 100, false),
                // 占位目录：父记录缺失，name 为空、parent 为 None（与 TreeBuilder 一致）
                node(3, None, "", 0, true),
                node(4, Some(2), "lost.bin", 250, false),
            ],
            ..Default::default()
        };
        tree.finalize();

        assert_eq!(tree.entries[0].files, 2, "孤立子树里的文件也要计入根");
        assert_eq!(tree.entries[0].size, 350, "孤立子树的大小也要计入根");
        // 孤立子树自身仍保留正确的子树汇总（未被破坏）
        assert_eq!(tree.entries[2].files, 1);
        assert_eq!(tree.entries[2].size, 250);
    }

    /// `path_is_under` 必须按分隔符判定边界，不能把同前缀的兄弟目录算进来。
    #[test]
    fn path_is_under_respects_separator_boundary() {
        assert!(path_is_under(r"C:\Windows\Temp", r"C:\Windows\Temp"));
        assert!(path_is_under(r"c:\windows\temp\a.tmp", r"C:\Windows\Temp\"));
        assert!(path_is_under(
            r"C:\Windows\Temp\sub\a.tmp",
            r"C:\Windows\Temp/"
        ));
        assert!(!path_is_under(
            r"C:\Windows\Temp2\a.tmp",
            r"C:\Windows\Temp"
        ));
        assert!(!path_is_under(r"C:\Windows", r"C:\Windows\Temp"));
        assert!(!path_is_under(r"C:\Windows\Temp", ""));
        // 多字节字符边界：不能因为字节截断而 panic 或误判。
        assert!(!path_is_under(r"C:\缓存", r"C:\缓"));
    }

    /// 排除路径：整棵子树移除，父目录汇总同步变小。
    #[test]
    fn prune_paths_removes_subtree_and_recomputes_totals() {
        let mut tree = Tree {
            root_label: r"C:\".into(),
            entries: vec![
                node(1, None, r"C:\", 0, true),
                node(2, Some(0), "Users", 0, true),
                node(3, Some(1), "me", 0, true),
                node(4, Some(2), "a.bin", 100, false),
                node(5, Some(1), "Temp", 0, true),
                node(6, Some(4), "big.tmp", 500, false),
                node(7, Some(4), "cache", 0, true),
                node(8, Some(6), "c.bin", 50, false),
                node(9, Some(0), "keep.bin", 7, false),
            ],
            ..Default::default()
        };
        tree.finalize();
        assert_eq!(tree.entries[0].size, 657);

        let stats = tree.prune_paths(&[r"C:\Users\Temp".to_string()]);
        assert_eq!(stats.nodes, 4, "Temp 及其整棵子树");
        assert_eq!(stats.bytes, 550);
        assert_eq!(tree.entries.len(), 5);
        // 移除后：Users(100) + keep.bin(7)
        assert_eq!(tree.entries[0].size, 107);
        assert_eq!(tree.entries[0].files, 2);
        assert!(tree.entries.iter().all(|e| e.name != "Temp"));
    }

    /// 根目录永远不可排除；空列表 / 无命中都不改变树。
    #[test]
    fn prune_paths_keeps_root_and_is_noop_without_match() {
        let mut tree = Tree {
            root_label: r"C:\".into(),
            entries: vec![
                node(1, None, r"C:\", 0, true),
                node(2, Some(0), "a.bin", 3, false),
            ],
            ..Default::default()
        };
        tree.finalize();
        let before = tree.entries.len();
        assert!(tree.prune_paths(&[]).is_empty());
        assert!(tree.prune_paths(&[r"C:\".to_string()]).is_empty());
        assert!(tree.prune_paths(&[r"D:\nope".to_string()]).is_empty());
        assert_eq!(tree.entries.len(), before);
        assert_eq!(tree.entries[0].size, 3);
    }

    /// 右键即时排除：按下标剪枝，根下标被拒绝。
    #[test]
    fn prune_subtree_by_index_and_rejects_root() {
        let mut tree = Tree {
            root_label: r"C:\".into(),
            entries: vec![
                node(1, None, r"C:\", 0, true),
                node(2, Some(0), "a", 0, true),
                node(3, Some(1), "x.bin", 10, false),
                node(4, Some(0), "b.bin", 5, false),
            ],
            ..Default::default()
        };
        tree.finalize();
        assert!(tree.prune_subtree(0).is_empty(), "根不可排除");
        let stats = tree.prune_subtree(1);
        assert_eq!(stats.nodes, 2);
        assert_eq!(stats.bytes, 10);
        assert_eq!(tree.entries.len(), 2);
        assert_eq!(tree.entries[0].size, 5);
    }

    /// 合成占位节点（name 为空）不应计入目录数。
    #[test]
    fn summary_dirs_excludes_synthetic_placeholders() {
        use crate::scan::{ctx, ScanMode};
        let mut tree = Tree {
            root_label: "C:\\".into(),
            entries: vec![
                node(1, None, "C:\\", 0, true),
                node(2, Some(0), "real", 0, true),
                node(3, None, "", 0, true), // 占位
            ],
            ..Default::default()
        };
        tree.finalize();
        let s = ctx::summarize(ScanMode::Mft, 1, &tree, 0);
        assert_eq!(s.dirs, 1, "只有 1 个真实目录；根与占位都不计入");
    }
}
