//! 由解析出的记录构建内存目录树并做后序汇总。
//!
//! 建树流程：按记录标识查询/插入字典，按父记录引用查找目录；父节点未出现时创建占位对象。
//!
//! 实现选择：
//! - 用 `HashMap<记录号, 下标>` + `Vec<Entry>` 表达关系，不复制指针字段布局；
//! - 文件引用号的高 16 位是序列号，用于识别"记录号被复用"，避免把新记录挂到旧父节点；
//! - 扩展记录（`base_ref != 0`）直接归并到基础记录，不建条目、不重复计数。

use std::collections::HashMap;

use crate::model::{attrs, Entry, Tree};

use super::mft::{ParsedRecord, REF_MASK};

/// NTFS 根目录固定记录号。
pub const ROOT_RECORD_NO: u64 = 5;

/// 增量建树器：边扫描边插入，最后 `finish()` 得到完整 [`Tree`]。
pub struct TreeBuilder {
    entries: Vec<Entry>,
    root_label: String,
    /// 记录号（低 48 位）→ `entries` 下标。
    by_record: HashMap<u64, u32>,
    /// 解析失败/不可用记录数。
    skipped: u64,
    /// 归并掉的扩展记录数（不重复计数）。
    merged_extensions: u64,
    /// 基础记录尚未出现时，先累计扩展记录带来的 (size, alloc)。
    /// 键为基础记录号（低 48 位）。
    pending_ext: HashMap<u64, (u64, u64)>,
    /// 是否保留 NTFS 元文件（默认 false：剔除）。仅对照核验时置 true。
    pub keep_metafiles: bool,
}

impl TreeBuilder {
    pub fn new(root_label: impl Into<String>) -> Self {
        let mut b = Self {
            entries: Vec::with_capacity(1024),
            root_label: root_label.into(),
            by_record: HashMap::new(),
            skipped: 0,
            merged_extensions: 0,
            pending_ext: HashMap::new(),
            keep_metafiles: false,
        };
        b.entries.push(Entry {
            id: ROOT_RECORD_NO, // NTFS 根目录固定记录号为 5
            parent: None,
            name: b.root_label.clone(),
            attrs: attrs::DIR,
            ..Default::default()
        });
        b.by_record.insert(ROOT_RECORD_NO, 0);
        b
    }

    /// 插入一批记录。
    pub fn push_batch(&mut self, records: &[ParsedRecord]) {
        for r in records {
            self.push_record(r);
        }
    }

    /// 插入单条记录。
    pub fn push_record(&mut self, r: &ParsedRecord) {
        if !r.valid {
            self.skipped += 1;
            return;
        }
        // 扩展记录：不建条目，但**必须把它的 $DATA 尺寸并入基础记录**。
        //
        // 背景：NTFS 在基础记录 1024 字节放不下全部属性时（典型是高度碎片化的大文件，
        // 或带 `$ATTRIBUTE_LIST` 的文件），会把 `$DATA` 等属性拆到扩展记录里。
        // 早期实现这里直接 `return`，注释写"已归并"但实际**什么都没并入**——于是这些
        // 文件的尺寸被整个丢掉。实测：2,438,656 条记录中有 **54,413 条扩展记录**被丢弃，
        // MFT 汇总 56.99 GiB 而系统报告已用 77.75 GiB，**少算 26.7%**。
        //
        // # 为什么是 max 而不是相加（一次真实的过冲与回修）
        //
        // 第一版修复用 `saturating_add` 累加，结果**从少算变成多算**：实测 `alloc`
        // 90.15 GiB / 系统已用 76.98 GiB = **1.171 倍**，且 `bytes` 85.66 GiB 反超
        // 目录枚举 78.44 GiB（硬链接只会让目录枚举偏大，方向不可能反过来）。
        //
        // 原因是 NTFS 的语义：同一个文件的 `$DATA` 被拆分到多个记录时，**每个部分的
        // 属性头都重复携带该文件的 AllocatedSize / DataSize**（它们是同一个逻辑属性的
        // 物理分片，不是多份数据）。相加等于把同一文件的大小计 2 次或多次。
        // 因此这里取 max：既能让"只有扩展记录带尺寸"的文件正确拿到值，
        // 又不会把重复的同一份尺寸累加两次。
        if r.is_extension {
            self.merged_extensions += 1;
            let base_no = r.base_ref & REF_MASK;
            if base_no == 0 {
                return;
            }
            match self.by_record.get(&base_no).copied() {
                Some(i) => {
                    let e = &mut self.entries[i as usize];
                    e.size = e.size.max(r.size);
                    e.alloc = e.alloc.max(r.alloc);
                }
                None => {
                    // 基础记录还没出现：先记录最大值，等它插入时再合并。
                    let slot = self.pending_ext.entry(base_no).or_insert((0, 0));
                    slot.0 = slot.0.max(r.size);
                    slot.1 = slot.1.max(r.alloc);
                }
            }
            return;
        }

        let record_no = r.record_no & REF_MASK;
        if record_no == ROOT_RECORD_NO {
            // 根记录：名称用 root_label，只补时间/属性/引用号。
            let root = &mut self.entries[0];
            root.id = r.file_ref;
            if r.mtime != 0 {
                root.mtime = r.mtime;
            }
            root.attrs |= r.attrs | attrs::DIR;
            return;
        }

        if r.name.is_empty() {
            // 没有文件名的记录（如部分元数据文件）无法展示，计入 skipped。
            self.skipped += 1;
            return;
        }

        let idx = match self.by_record.get(&record_no).copied() {
            Some(i) => {
                let existing = &mut self.entries[i as usize];
                let same_seq = (existing.id >> 48) == (r.file_ref >> 48);
                if !same_seq && !existing.name.is_empty() {
                    // 记录号被复用：旧条目保留，新记录丢弃，避免错误关联。
                    self.skipped += 1;
                    return;
                }
                // 占位条目（父引用先到）在此补全。
                existing.id = r.file_ref;
                if existing.name.is_empty() {
                    existing.name = r.name.clone();
                }
                if r.mtime != 0 {
                    existing.mtime = r.mtime;
                }
                existing.attrs |= r.attrs;
                if r.is_dir {
                    existing.attrs |= attrs::DIR;
                }
                // 取 max 而不是覆盖：占位条目可能已经收到过该文件的扩展记录尺寸
                // （基础记录晚于扩展记录到达），直接覆盖会把那份尺寸丢掉。
                existing.size = existing.size.max(r.size);
                existing.alloc = existing.alloc.max(r.alloc);
                i
            }
            None => {
                let mut a = r.attrs;
                if r.is_dir {
                    a |= attrs::DIR;
                }
                self.entries.push(Entry {
                    id: r.file_ref,
                    parent: None,
                    name: r.name.clone(),
                    size: r.size,
                    alloc: r.alloc,
                    files: 0,
                    mtime: r.mtime,
                    attrs: a,
                });
                let i = (self.entries.len() - 1) as u32;
                self.by_record.insert(record_no, i);
                i
            }
        };

        // 若该记录号的扩展记录先到，把它们的尺寸补上。
        self.apply_pending_ext(record_no, idx);
        self.attach_parent(idx, r.parent_ref);
    }

    /// 把「基础记录尚未出现时」暂存的扩展记录尺寸合并到已建条目上。
    ///
    /// 用 `max`：同一文件的 `$DATA` 分片会重复携带相同尺寸，取最大值才不会重复计数。
    fn apply_pending_ext(&mut self, record_no: u64, idx: u32) {
        if let Some((s, a)) = self.pending_ext.remove(&record_no) {
            let e = &mut self.entries[idx as usize];
            e.size = e.size.max(s);
            e.alloc = e.alloc.max(a);
        }
    }

    /// 把 `idx` 挂到父引用 `parent_ref` 指向的节点；父节点未出现时建占位。
    fn attach_parent(&mut self, idx: u32, parent_ref: u64) {
        let prec = parent_ref & REF_MASK;
        if prec == 0 {
            return;
        }
        if prec == ROOT_RECORD_NO {
            if idx != 0 {
                self.entries[idx as usize].parent = Some(0);
            }
            return;
        }
        let self_rec = self.entries[idx as usize].id & REF_MASK;
        if prec == self_rec {
            return; // 自引用（损坏数据）
        }

        let want_seq = parent_ref >> 48;
        let parent_idx = match self.by_record.get(&prec).copied() {
            Some(pi) => {
                let have_seq = self.entries[pi as usize].id >> 48;
                let is_placeholder = self.entries[pi as usize].name.is_empty();
                if have_seq == want_seq || is_placeholder {
                    if is_placeholder {
                        // 占位条目用父引用补全引用号（含序列号）。
                        self.entries[pi as usize].id = parent_ref;
                    }
                    pi
                } else {
                    // 序列号不符 → 记录号复用，另建占位，避免挂错父节点。
                    self.make_placeholder(parent_ref)
                }
            }
            None => self.make_placeholder(parent_ref),
        };

        if parent_idx != idx {
            self.entries[idx as usize].parent = Some(parent_idx);
        }
    }

    fn make_placeholder(&mut self, file_ref: u64) -> u32 {
        let record_no = file_ref & REF_MASK;
        if let Some(&i) = self.by_record.get(&record_no) {
            return i;
        }
        self.entries.push(Entry {
            id: file_ref,
            parent: None,
            name: String::new(),
            attrs: attrs::DIR, // 父节点按目录处理（占位）
            ..Default::default()
        });
        let i = (self.entries.len() - 1) as u32;
        self.by_record.insert(record_no, i);
        i
    }

    /// 解析失败/不可用记录数。
    pub fn skipped(&self) -> u64 {
        self.skipped
    }

    /// 归并掉的扩展记录数。
    pub fn merged_extensions(&self) -> u64 {
        self.merged_extensions
    }

    /// 当前已建条目数（含根与占位）。
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// 定稿：构建 children 索引并做后序汇总。
    ///
    /// 是否剔除 NTFS 元文件由 [`TreeBuilder::keep_metafiles`] 决定（默认剔除）。
    pub fn finish(mut self) -> Tree {
        let mut tree = Tree {
            entries: std::mem::take(&mut self.entries),
            children: Vec::new(),
            root_label: std::mem::take(&mut self.root_label),
            summary: Default::default(),
            pruned: Default::default(),
        };
        tree.build_children();
        // 剔除 NTFS 元文件（`$MFT` 等）后再定稿，避免汇总把它们算进去。
        if !self.keep_metafiles {
            tree.prune_metafiles();
        }
        tree.finalize_totals();
        tree
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(record_no: u64, seq: u16, parent: u64, name: &str, size: u64, dir: bool) -> ParsedRecord {
        ParsedRecord {
            record_no,
            file_ref: (record_no & REF_MASK) | ((seq as u64) << 48),
            parent_ref: parent,
            name: name.to_string(),
            size,
            alloc: size,
            mtime: 0,
            attrs: if dir { attrs::DIR } else { 0 },
            reparse_tag: None,
            has_reparse_point: false,
            is_dir: dir,
            is_extension: false,
            has_attribute_list: false,
            base_ref: 0,
            valid: true,
        }
    }

    /// NTFS 元文件（含 `$Extend` 子树）必须整棵剔除，并且索引/汇总自洽。
    #[test]
    fn prunes_metafiles_and_their_subtree() {
        let mut b = TreeBuilder::new("C:\\");
        b.push_batch(&[
            rec(0, 1, 5, "$MFT", 2000, false),
            rec(11, 1, 5, "$Extend", 0, true),
            rec(24, 1, 11, "$ObjId", 100, false),
            rec(25, 1, 11, "$Quota", 50, false),
            rec(10, 1, 5, "$UpCase", 128, false),
            rec(100, 1, 5, "Users", 0, true),
            rec(101, 1, 100, "a.txt", 1000, false),
            // 孤儿记录（父引用为 0）：剪枝必须**保留**它（剪枝前它就在 entries 里、计入汇总）。
            rec(300, 1, 0, "lost.dat", 500, false),
        ]);
        let tree = b.finish();

        let names: Vec<String> = tree.entries.iter().map(|e| e.name.clone()).collect();
        assert_eq!(
            names,
            vec![
                "C:\\".to_string(),
                "Users".to_string(),
                "a.txt".to_string(),
                "lost.dat".to_string()
            ],
            "元文件被剔除，孤儿记录被保留；实际 {names:?}"
        );
        // 孤儿记录保留但不在 children 里（父为 None），也不计入根大小。
        let orphan = tree.entries.iter().position(|e| e.name == "lost.dat").unwrap();
        assert_eq!(tree.entries[orphan].parent, None, "孤儿记录父应为 None");
        assert!(!tree.children[0].contains(&(orphan as u32)), "孤儿不应挂到根");
        // 汇总不含元文件；但孤儿记录（父缺失）按既有规则**并入根**（finalize_totals 第 3 步），
        // 所以根 size = a.txt 1000 + lost.dat 500 = 1500。
        assert_eq!(tree.entries[0].size, 1500);
        assert_eq!(tree.entries[0].files, 2);
        // 剔除统计：$MFT/$Extend/$ObjId/$Quota/$UpCase 共 5 个节点。
        assert_eq!(tree.pruned.nodes, 5);
        assert_eq!(tree.pruned.bytes, 2000 + 0 + 100 + 50 + 128);

        // 索引自洽：除孤儿（parent 为 None，独立连通分量）外，每个节点的 parent 链可达根；
        // children 与 parent 互相印证。
        for i in 1..tree.entries.len() {
            if tree.entries[i].parent.is_none() {
                continue; // 孤儿分量，不挂根
            }
            let mut cur = i as u32;
            let mut hops = 0;
            while let Some(p) = tree.entries[cur as usize].parent {
                cur = p;
                hops += 1;
                assert!(hops < 32, "parent 链异常");
            }
            assert_eq!(cur, 0, "必须能回到根");
        }
        for (i, kids) in tree.children.iter().enumerate() {
            for &k in kids {
                assert_eq!(
                    tree.entries[k as usize].parent,
                    Some(i as u32),
                    "children 与 parent 不一致"
                );
            }
        }
    }

    #[test]
    fn builds_hierarchy_and_totals() {
        let mut b = TreeBuilder::new("C:\\");
        b.push_batch(&[
            rec(5, 1, 5, ".", 0, true),
            rec(10, 1, 5, "Windows", 0, true),
            rec(11, 1, 10, "notepad.exe", 100, false),
            rec(12, 1, 5, "pagefile.sys", 50, false),
        ]);
        let tree = b.finish();

        assert_eq!(tree.root_label, "C:\\");
        assert_eq!(tree.entries[0].name, "C:\\");
        assert_eq!(tree.entries[0].files, 2);
        assert_eq!(tree.entries[0].size, 150);
        assert_eq!(tree.entries[0].alloc, 150);
        // 根的直接子节点：Windows 与 pagefile.sys
        assert_eq!(tree.children[0].len(), 2);
        let win = tree
            .entries
            .iter()
            .position(|e| e.name == "Windows")
            .unwrap();
        assert_eq!(tree.entries[win].files, 1);
        assert_eq!(tree.entries[win].size, 100);
    }

    #[test]
    fn placeholder_parent_is_filled_later() {
        let mut b = TreeBuilder::new("C:\\");
        // 子记录先到，父记录（20）尚未出现
        b.push_record(&rec(21, 1, 20, "child.txt", 7, false));
        assert_eq!(b.len(), 3, "根 + 占位父 + 子");
        // 父记录随后到达
        b.push_record(&rec(20, 1, 5, "parent", 0, true));
        let tree = b.finish();

        let parent = tree.entries.iter().position(|e| e.name == "parent").unwrap();
        let child = tree.entries.iter().position(|e| e.name == "child.txt").unwrap();
        assert_eq!(tree.entries[child].parent, Some(parent as u32));
        assert_eq!(tree.entries[parent].parent, Some(0));
        assert_eq!(tree.entries[0].files, 1);
        assert_eq!(tree.entries[0].size, 7);
        assert_eq!(tree.entries.len(), 3, "占位被复用，不产生重复条目");
    }

    #[test]
    fn extension_records_are_merged_not_counted() {
        let mut b = TreeBuilder::new("C:\\");
        let mut ext = rec(31, 1, 0, "frag.bin", 0, false);
        ext.is_extension = true;
        ext.base_ref = 30;
        b.push_batch(&[rec(30, 1, 5, "frag.bin", 4096, false), ext]);
        let merged = b.merged_extensions();
        let tree = b.finish();

        assert_eq!(merged, 1);
        assert_eq!(tree.entries.len(), 2, "根 + 基础记录");
        assert_eq!(tree.entries[0].files, 1);
        assert_eq!(tree.entries[0].size, 4096);
    }


    #[test]
    fn record_number_reuse_is_rejected() {
        let mut b = TreeBuilder::new("C:\\");
        b.push_record(&rec(40, 1, 5, "old.txt", 10, false));
        // 同一记录号、不同序列号 → 视为复用，丢弃新记录
        b.push_record(&rec(40, 2, 5, "new.txt", 20, false));
        let skipped = b.skipped();
        let tree = b.finish();
        assert_eq!(tree.entries.len(), 2);
        assert_eq!(tree.entries[0].files, 1);
        assert_eq!(tree.entries[0].size, 10);
        assert_eq!(skipped, 1);
    }

    #[test]
    fn invalid_records_are_skipped() {
        let mut b = TreeBuilder::new("C:\\");
        let mut bad = rec(50, 1, 5, "bad", 1, false);
        bad.valid = false;
        b.push_record(&bad);
        b.push_record(&rec(51, 1, 5, "", 1, false)); // 无名称
        let skipped = b.skipped();
        let tree = b.finish();
        assert_eq!(tree.entries.len(), 1);
        assert_eq!(skipped, 2);
    }

    #[test]
    fn root_record_does_not_duplicate() {
        let mut b = TreeBuilder::new("D:\\");
        b.push_record(&rec(5, 9, 5, ".", 0, true));
        b.push_record(&rec(6, 1, 5, "a.txt", 3, false));
        let tree = b.finish();
        assert_eq!(tree.entries.len(), 2);
        assert_eq!(tree.entries[0].name, "D:\\");
        assert_eq!(tree.entries[0].id, 5 | (9u64 << 48));
        assert_eq!(tree.entries[1].parent, Some(0));
    }
    // ---------- 扩展记录（$ATTRIBUTE_LIST）的 $DATA 必须并入基础记录 ----------
    //
    // 回归背景：早期实现对扩展记录直接 `return`，注释写"已归并"但实际什么都没并入，
    // 导致 `$DATA` 落在扩展记录里的文件尺寸被整个丢掉。实测 C: 有 54,413 条扩展记录
    // 被丢弃，MFT 汇总比系统报告的已用空间少算 26.7%。

    /// 扩展记录在基础记录**之后**到达：尺寸并入（取最大值，不累加）。
    ///
    /// 用 max 而非 sum 的理由：同一文件的 `$DATA` 被拆到多个记录时，**每个分片都会
    /// 重复携带相同的 AllocatedSize/DataSize**（同一逻辑属性的物理分片）。累加会把
    /// 同一文件计两次——实测曾导致 MFT 汇总 90.15 GiB 反超系统已用 76.98 GiB（1.171 倍）。
    #[test]
    fn extension_size_takes_max_not_sum() {
        let mut b = TreeBuilder::new("C:\\");
        b.push_record(&rec(5, 1, 0, "C:\\", 0, true));
        b.push_record(&rec(100, 1, 5, "big.bin", 1000, false));
        let mut ext = rec(200, 1, 5, "", 0, false);
        ext.base_ref = 100;
        ext.is_extension = true;
        ext.size = 2500;
        ext.alloc = 4096;
        ext.name.clear();
        b.push_record(&ext);

        let merged = b.merged_extensions();
        let t = b.finish();
        let e = t.entries.iter().find(|x| x.name == "big.bin").expect("应存在");
        assert_eq!(e.size, 2500, "取较大值，而不是 1000+2500");
        assert_eq!(e.alloc, 4096);
        assert_eq!(t.entries.len(), 2, "扩展记录不应新建条目");
        assert_eq!(merged, 1);
    }

    /// 基础记录没带 `$DATA`（尺寸 0）、只有扩展记录带尺寸：必须拿到扩展记录的值。
    ///
    /// 这正是原始缺陷要解决的场景——不能因为改成 max 而丢掉它。
    #[test]
    fn extension_supplies_size_when_base_has_none() {
        let mut b = TreeBuilder::new("C:\\");
        b.push_record(&rec(5, 1, 0, "C:\\", 0, true));
        b.push_record(&rec(100, 1, 5, "onlyext.bin", 0, false));
        let mut ext = rec(200, 1, 5, "", 0, false);
        ext.base_ref = 100;
        ext.is_extension = true;
        ext.size = 7_000;
        ext.alloc = 8_192;
        b.push_record(&ext);

        let t = b.finish();
        let e = t.entries.iter().find(|x| x.name == "onlyext.bin").expect("应存在");
        assert_eq!(e.size, 7_000, "基础记录无 $DATA 时应取扩展记录的值");
        assert_eq!(e.alloc, 8_192);
    }

    /// 扩展记录在基础记录**之前**到达：先暂存，等基础记录插入时合并。
    #[test]
    fn extension_before_base_is_applied_later() {
        let mut b = TreeBuilder::new("C:\\");
        b.push_record(&rec(5, 1, 0, "C:\\", 0, true));
        let mut ext = rec(200, 1, 5, "", 0, false);
        ext.base_ref = 100;
        ext.is_extension = true;
        ext.size = 2500;
        ext.alloc = 4096;
        b.push_record(&ext); // 先到
        b.push_record(&rec(100, 1, 5, "big.bin", 1000, false)); // 后到

        let t = b.finish();
        let e = t.entries.iter().find(|x| x.name == "big.bin").expect("应存在");
        assert_eq!(e.size, 2500, "扩展记录先到时也要合并（取最大值）");
        assert_eq!(e.alloc, 4096);
    }

    /// 多条扩展记录指向同一基础记录且携带**相同**尺寸（真实 NTFS 的分片情形）：
    /// 结果必须等于该尺寸本身，而不是 N 倍。
    #[test]
    fn split_data_attribute_is_not_double_counted() {
        const S: u64 = 5_000_000_000;
        const A: u64 = 5_200_000_000;
        let mut b = TreeBuilder::new("C:\\");
        b.push_record(&rec(5, 1, 0, "C:\\", 0, true));
        // 基础记录也带同一尺寸（分片会重复携带）
        let mut base = rec(100, 1, 5, "huge.bin", S, false);
        base.alloc = A;
        b.push_record(&base);
        for i in 0..3u64 {
            let mut ext = rec(300 + i, 1, 5, "", 0, false);
            ext.base_ref = 100;
            ext.is_extension = true;
            ext.size = S;      // 同一份尺寸重复出现
            ext.alloc = A;
            b.push_record(&ext);
        }
        let t = b.finish();
        let e = t.entries.iter().find(|x| x.name == "huge.bin").expect("应存在");
        assert_eq!(e.size, S, "同一份 $DATA 尺寸不得被重复计数");
        assert_eq!(e.alloc, A);
    }
}
