//! 目录枚举回退路径。
//!
//! 用于非 NTFS 卷、网络盘、非管理员会话或 MFT 路径失败后的兜底，不依赖 `$MFT`。
//!
//! 实现要点：
//! - **迭代式**遍历（显式栈），不用递归，深目录不会爆栈；
//! - 每个目录项一次 `ReadDir` + 一次 `metadata()`（Windows 上是 `GetFileAttributesExW`，
//!   批量枚举 + 单次属性查询，避免逐文件打开句柄）；
//! - 重解析点（junction / symlink）默认**不跟随**，只标记 `REPARSE`，避免环；
//! - 每 [`CANCEL_CHECK_EVERY`] 个目录项检查取消并按节流上报 `Progress`；
//! - 不可访问的目录/项计入 `skipped`，不中断整体扫描。
//!
//! 已知口径差异：回退路径拿不到"分配大小"，
//! `alloc` 取逻辑大小近似值；MFT 路径的 `alloc` 来自 `$DATA` 非驻留头，是真实值。

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::UNIX_EPOCH;

use crossbeam_channel::Sender;

use crate::model::{attrs, Entry, Tree};

use super::ctx::{self, Ctx};
use super::{ScanError, ScanErrorKind, ScanEvent, ScanMode, ScanOptions, ScanResult};

/// 每处理多少个目录项检查一次取消。
pub const CANCEL_CHECK_EVERY: u32 = 256;

/// 把一个目录项分类并写入 `entries`。
///
/// 返回 `(是否目录, 是否可深入, 条目下标)`；分类失败（权限/IO）计入 `skipped` 并返回 `None`。
/// 抽出来是为了让「根的直接子项」与「子树项」共用同一套判定，避免两处逻辑漂移。
fn push_entry(
    ctx: &mut Ctx,
    entries: &mut Vec<Entry>,
    ent: &fs::DirEntry,
    parent_idx: u32,
) -> Option<(bool, bool, u32)> {
    let file_type = match ent.file_type() {
        Ok(t) => t,
        Err(_) => {
            ctx.skipped += 1;
            return None;
        }
    };
    let md = match ent.metadata() {
        Ok(m) => m,
        Err(_) => {
            ctx.skipped += 1;
            return None;
        }
    };

    // 注意：Windows 上 junction（目录型重解析点）经 `file_type.is_dir()`
    // 判定并不可靠（重解析点会被归到 symlink 分支之外），因此有重解析标记时
    // 统一回退到 Win32 属性位判断是否为目录，否则 junction 会被当成文件计数。
    let is_link = file_type.is_symlink() || is_reparse(&md);
    let is_dir = if is_link {
        dir_attribute(&md, &file_type)
    } else {
        file_type.is_dir()
    };
    let size = if is_dir || is_link { 0 } else { md.len() };

    let mut a = file_attrs(&md);
    if is_dir {
        a |= attrs::DIR;
    }
    if is_link {
        a |= attrs::REPARSE;
    }

    let idx = entries.len() as u32;
    entries.push(Entry {
        id: path_hash(&ent.path()),
        parent: Some(parent_idx),
        name: ent.file_name().to_string_lossy().into_owned(),
        size,
        // 回退路径无分配大小信息，用逻辑大小近似（见模块文档）。
        alloc: size,
        files: 0,
        mtime: mtime_of(&md),
        attrs: a,
    });

    if is_dir {
        ctx.dirs += 1;
    } else {
        ctx.files += 1;
        // 饱和加法：与 model.rs / mft.rs 保持一致，避免 release 下静默回绕。
        ctx.bytes = ctx.bytes.saturating_add(size);
    }
    Some((is_dir, is_dir && !is_link, idx))
}

/// 首扫进度的时间常数（毫秒）。方案 C 的可调参数。
///
/// 一个顶层目录里停留越久，`1 - exp(-dt / TAU)` 越接近 1，进度条就会一直缓升。
/// 取 14 s 是对真实 trace 拟合的结果（C: 最后一个大目录单独占 14 s）。
pub const TAU_MS: f64 = 14_000.0;

/// 首扫进度的条目饱和尺度（条）。方案 C 的可调参数。
///
/// 当前目录内新增条目数达到该值即把"目录内份额"顶到 1（再受 0.98 上限约束）。
/// 1,000,000 是"整卷量级"的保守上限，保证条目猛涨时百分比跟着涨。
pub const ITEMS_CAP: f64 = 1_000_000.0;

/// 扫描过程中的比例上限：只有 `Done` 之前那条"完成强推"才允许到 1.0。
pub const SUB_CAP: f64 = 0.98;

/// 千分度分母：首扫把比例转成 `entries_done / 1000` 上报，UI 侧零改动。
pub const PERMILLE_TOTAL: u64 = 1000;

/// 首扫（无历史分母）时，**当前顶层目录内**的完成份额，钳在 `[0.0, 0.98]`。
///
/// ```text
/// sub = min(0.98, max(1 - exp(-dt_ms / TAU_MS), items_in_cur / ITEMS_CAP))
/// ```
///
/// 两个分量的分工（方案 C，用户已批准）：
/// - **时间**项保证"大目录里也一直在动"（旧实现 93% 段停 14 s 就是因为没有它）；
/// - **条目**项保证"条目猛涨时百分比跟着涨"（对上用户要的"和扫描项数对齐"）。
///
/// 纯算术，无 I/O；每条进度事件约几十 ns。
#[inline]
pub fn blend_within_dir(dt_ms: u64, items_in_cur: u64) -> f32 {
    let by_time = 1.0 - (-(dt_ms as f64) / TAU_MS).exp();
    let by_items = items_in_cur as f64 / ITEMS_CAP;
    let sub = by_time.max(by_items).min(SUB_CAP);
    sub as f32
}

/// 首扫当前比例（0.0–0.98）：`(done_top_dirs + sub) / top_dirs`。
///
/// `dt_ms` 是**扫描开始至今**的毫秒数（`Ctx::elapsed_ms()`）——这样算出来的曲线与
/// 批准方案 §2 的重放表一致（3.1 s→94.8%、6.0 s→95.5%、10.1 s→96.6%、16.9 s→98.0%）。
/// 注意不是"进入当前目录至今"：那样早期目录会偏慢，与已批准的重放数字不符。
#[inline]
fn first_scan_ratio(
    done_top_dirs: u64,
    top_dirs: u64,
    dt_ms: u64,
    items_in_cur: u64,
) -> f64 {
    if top_dirs == 0 {
        return 0.0;
    }
    let sub = blend_within_dir(dt_ms, items_in_cur) as f64;
    ((done_top_dirs as f64 + sub) / top_dirs as f64).min(SUB_CAP)
}

/// 把首扫比例转成千分度整数，并**强制单调不减**（浮点兜底）。
#[inline]
fn first_scan_permille(
    prev: u64,
    done_top_dirs: u64,
    top_dirs: u64,
    dt_ms: u64,
    items_in_cur: u64,
) -> u64 {
    // 注意：`SUB_CAP as u64` 会截断成 0，必须先乘 1000 再转整数。
    const CAP_PERMILLE: u64 = (SUB_CAP * 1000.0) as u64; // = 980
    let ratio = first_scan_ratio(done_top_dirs, top_dirs, dt_ms, items_in_cur);
    // 截断而非四舍五入：宁可略慢也不要"虚高"。
    let cur = ((ratio * PERMILLE_TOTAL as f64) as u64).min(CAP_PERMILLE);
    cur.max(prev)
}

/// 有历史分母（`known_total = Some(t)`）时的进度：**按条目数线性、精确**，与旧实现一致。
#[inline]
fn history_point(entries_so_far: u64, known_total: u64) -> (u64, Option<u64>) {
    (entries_so_far, Some(known_total))
}

/// 已枚举的**真实条目数**（不含根节点自身）。
///
/// `entries[0]` 是目标根，它不是「被处理过的条目」——把它算进去会让空目录显示
/// 「已处理 1 项」。这里与 `ctx::summarize` 的 `dirs`（同样不含根）保持同一口径。
///
/// 取长度是 O(1)，不新增任何文件系统调用。
#[inline]
fn enumerated_items(entries: &[Entry]) -> u64 {
    (entries.len() as u64).saturating_sub(1)
}

/// 执行目录枚举扫描。
///
/// 契约与 [`super::mftscan::scan_mft`] 相同：`Started` 已由 `scan::dispatch` 发出，
/// 本函数负责发出恰好一个终止事件（`Done` / `Cancelled` / `Error`）。
pub fn scan_directory(
    opts: &ScanOptions,
    tx: &Sender<ScanEvent>,
    cancel: &Arc<AtomicBool>,
) -> ScanResult<()> {
    let mut ctx = Ctx::new(tx, cancel, ScanMode::Directory, opts.progress_interval_ms);

    let root = PathBuf::from(&opts.target);
    let root_md = fs::metadata(&root).map_err(|e| map_io_error(&root, e))?;
    if !root_md.is_dir() {
        return Err(ScanError::new(
            ScanErrorKind::IoError,
            format!("目标不是目录：{}", root.display()),
        ));
    }

    let root_label = opts.target.clone();
    let mut entries: Vec<Entry> = Vec::with_capacity(1024);
    entries.push(Entry {
        id: path_hash(&root),
        parent: None,
        name: root_label.clone(),
        size: 0,
        alloc: 0,
        files: 0,
        mtime: mtime_of(&root_md),
        attrs: attrs::DIR | file_attrs(&root_md),
    });

    if ctx.is_cancelled() {
        let _ = tx.send(ScanEvent::Cancelled { partial: None });
        return Ok(());
    }

    // 进度分母（目录枚举拿不到"共有多少条目"的元数据）：
    //   1. **有历史**（a 方案）：用上次扫描同一目标的条目总数 —— 一遍扫描即可画出准确
    //      百分比，零额外 I/O；
    //   2. **无历史**（b 方案）：用根的直接子目录数 —— 单遍、真实、单调，但粒度较粗。
    // 两种都只遍历一次；不再为了分母跑第二遍（实测两遍会让目录扫描慢约一倍）。
    let known_total = opts.known_total.filter(|n| *n > 0);

    // 先读根的直接子项：立刻建条目，并把子目录收集起来逐个子树处理（b 方案需要）。
    let mut top_dirs: Vec<(PathBuf, u32)> = Vec::new();
    match fs::read_dir(&root) {
        Ok(rd) => {
            for ent in rd {
                let ent = match ent {
                    Ok(e) => e,
                    Err(_) => {
                        ctx.skipped += 1;
                        continue;
                    }
                };
                if let Some((_, descend, idx)) = push_entry(&mut ctx, &mut entries, &ent, 0) {
                    if descend {
                        top_dirs.push((ent.path(), idx));
                    }
                }
            }
        }
        Err(_) => ctx.skipped += 1,
    }

    let top_total = top_dirs.len() as u64;
    let mut cancelled = false;
    // 首扫（无历史分母）走方案 C 的混合比例，用千分度上报：`done/1000`。
    // 有历史时仍按条目数线性上报（精确），两者互不影响。
    // `items_done` 始终是真实条目数，与进度比例**口径不同**。
    let mut last_permille: u64 = 0;
    // 立刻上报 0%：让界面知道扫描已开始（分母此时已确定）。
    let (init_done, init_total) = match known_total {
        Some(total) => history_point(0, total),
        None => (0, Some(PERMILLE_TOTAL)),
    };
    ctx.progress(init_done, init_total, enumerated_items(&entries), true);
    // 根下没有子目录：内容已经全部读完了，进度立刻满格。
    // 这里用 1/1（等价于旧的"完成强推"），紧随其后的 `Done` 会给出真实分母。
    if top_total == 0 && known_total.is_none() {
        ctx.progress(1, Some(1), enumerated_items(&entries), true);
    }

    for (i, (dir, parent_idx)) in top_dirs.iter().enumerate() {
        if ctx.is_cancelled() {
            cancelled = true;
            break;
        }
        // 当前顶层目录的条目起点快照（O(1)，用于方案 C 的 `items_in_cur`）。
        let dir_start_items = entries.len() as u64;
        // 显式栈：(目录路径, 该目录在 entries 中的下标)
        let mut stack: Vec<(PathBuf, u32)> = vec![(dir.clone(), *parent_idx)];
        let mut since_check: u32 = 0;
        'sub: while let Some((d, pidx)) = stack.pop() {
            if ctx.is_cancelled() {
                cancelled = true;
                break 'sub;
            }
            let read_dir = match fs::read_dir(&d) {
                Ok(rd) => rd,
                Err(_) => {
                    // 无权限/已删除的目录：计入 skipped，继续其它分支。
                    ctx.skipped += 1;
                    continue;
                }
            };
            for ent in read_dir {
                let ent = match ent {
                    Ok(e) => e,
                    Err(_) => {
                        ctx.skipped += 1;
                        continue;
                    }
                };
                if let Some((_, descend, idx)) = push_entry(&mut ctx, &mut entries, &ent, pidx) {
                    if descend {
                        stack.push((ent.path(), idx));
                    }
                }
                since_check += 1;
                if since_check >= CANCEL_CHECK_EVERY {
                    since_check = 0;
                    // 每 256 项上报一次（真正的发送频率由 Ctx 的 10 ms 节流控制）。
                    // 首扫用方案 C 的混合比例：时间缓升 + 当前目录条目占比，避免
                    // "93% 时项数一直涨、百分比不动"。有历史时仍按条目数线性推进。
                    let items = enumerated_items(&entries);
                    let (done, total) = match known_total {
                        Some(total) => history_point(entries.len() as u64, total),
                        None => {
                            last_permille = first_scan_permille(
                                last_permille,
                                i as u64,
                                top_total,
                                ctx.elapsed_ms(),
                                entries.len() as u64 - dir_start_items,
                            );
                            (last_permille, Some(PERMILLE_TOTAL))
                        }
                    };
                    ctx.progress(done, total, items, false);
                    if ctx.is_cancelled() {
                        cancelled = true;
                        break 'sub;
                    }
                }
            }
        }
        if cancelled {
            break;
        }
        // 每个顶层目录收尾推进一次进度：`done_top_dirs = i + 1`。
        // 首扫仍走方案 C（此时 sub 由时间项主导），保证与目录内的上报连续、单调。
        let items = enumerated_items(&entries);
        let (done, total) = match known_total {
            Some(total) => history_point(entries.len() as u64, total),
            None => {
                last_permille = first_scan_permille(
                    last_permille,
                    i as u64 + 1,
                    top_total,
                    ctx.elapsed_ms(),
                    entries.len() as u64 - dir_start_items,
                );
                (last_permille, Some(PERMILLE_TOTAL))
            }
        };
        ctx.progress(done, total, items, false);
    }

    // 枚举阶段结束：先把「已枚举条目数」定格（`entries` 随后会被 `build_tree_with` 移走，
    // 且剔除元文件后 `tree.entries.len()` 会变小 —— items_done 要反映**实际做过的工作量**）。
    let enumerated = enumerated_items(&entries);
    let mut tree = build_tree_with(entries, root_label, opts.keep_metafiles);
    let summary = ctx::summarize(ScanMode::Directory, ctx.elapsed_ms(), &tree, ctx.skipped);
    let mut summary = summary;
    summary.pruned_nodes = tree.pruned.nodes;
    summary.pruned_bytes = tree.pruned.bytes;
    summary.pruned_alloc = tree.pruned.alloc;
    tree.summary = summary.clone();

    if cancelled {
        let _ = tx.send(ScanEvent::Cancelled { partial: Some(tree) });
    } else {
        // 完成时一律上报 100%（done == total），不依赖分母是否精确。
        let n = tree.entries.len() as u64;
        ctx.progress(n, Some(n), enumerated, true);
        let _ = tx.send(ScanEvent::Done { tree, summary });
    }
    Ok(())
}

/// 由条目数组定稿成 [`Tree`]（构建 children + 后序汇总；默认剔除 NTFS 元文件）。
pub fn build_tree(entries: Vec<Entry>, root_label: String) -> Tree {
    build_tree_with(entries, root_label, false)
}

/// 同 [`build_tree`]，但可指定是否保留 NTFS 元文件（对账用）。
pub fn build_tree_with(entries: Vec<Entry>, root_label: String, keep_metafiles: bool) -> Tree {
    let mut tree = Tree {
        entries,
        children: Vec::new(),
        root_label,
        summary: Default::default(),
        pruned: Default::default(),
    };
    tree.build_children();
    // 剔除 NTFS 元文件（$MFT 等）后再定稿，避免汇总含它们。
    if !keep_metafiles {
        tree.prune_metafiles();
    }
    tree.finalize_totals();
    tree
}

/// 路径哈希代理值（回退路径没有 NTFS 文件引用号）。
///
/// 用 FNV-1a 对"小写化后的完整路径"取值，保证同一路径稳定、不同路径基本不冲突。
pub fn path_hash(path: &std::path::Path) -> u64 {
    let s = path.to_string_lossy().to_lowercase();
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for b in s.as_bytes() {
        hash ^= *b as u64;
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    // 避免与 NTFS 根记录号 5 之类的值混淆：置最高位标记"路径哈希"。
    hash | (1u64 << 63)
}

fn mtime_of(md: &fs::Metadata) -> i64 {
    md.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

#[cfg(windows)]
fn is_reparse(md: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    md.file_attributes() & 0x0000_0400 != 0
}

/// 重解析点是否为目录（Win32 `FILE_ATTRIBUTE_DIRECTORY`）。
#[cfg(windows)]
fn dir_attribute(md: &fs::Metadata, file_type: &fs::FileType) -> bool {
    use std::os::windows::fs::MetadataExt;
    file_type.is_dir() || md.file_attributes() & 0x0000_0010 != 0
}

#[cfg(not(windows))]
fn dir_attribute(_md: &fs::Metadata, file_type: &fs::FileType) -> bool {
    file_type.is_dir()
}

#[cfg(not(windows))]
fn is_reparse(_md: &fs::Metadata) -> bool {
    false
}

#[cfg(windows)]
fn file_attrs(md: &fs::Metadata) -> u16 {
    use std::os::windows::fs::MetadataExt;
    let fa = md.file_attributes();
    let mut out = 0u16;
    if fa & 0x0000_0002 != 0 {
        out |= attrs::HIDDEN;
    }
    if fa & 0x0000_0004 != 0 {
        out |= attrs::SYSTEM;
    }
    if fa & 0x0000_0800 != 0 {
        out |= attrs::COMPRESSED;
    }
    if fa & 0x0000_0200 != 0 {
        out |= attrs::SPARSE;
    }
    out
}

#[cfg(not(windows))]
fn file_attrs(_md: &fs::Metadata) -> u16 {
    0
}

fn map_io_error(path: &std::path::Path, e: std::io::Error) -> ScanError {
    let kind = match e.kind() {
        std::io::ErrorKind::PermissionDenied => ScanErrorKind::PermissionDenied,
        std::io::ErrorKind::NotFound => ScanErrorKind::VolumeNotFound,
        _ => ScanErrorKind::IoError,
    };
    ScanError::new(kind, format!("无法访问 {}：{e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::Ordering;

    fn unique_dir(tag: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        std::env::temp_dir().join(format!(
            "spacelens-{tag}-{}-{nanos}",
            std::process::id()
        ))
    }

    fn collect(rx: crossbeam_channel::Receiver<ScanEvent>) -> Vec<ScanEvent> {
        rx.into_iter().collect()
    }

    /// 对真实小目录做枚举统计：文件数 / 总大小 / 目录数 / 树结构。
    #[test]
    fn scans_real_small_directory() {
        let base = unique_dir("fallback");
        fs::create_dir_all(base.join("sub").join("deep")).unwrap();
        fs::write(base.join("a.txt"), b"abc").unwrap();
        fs::write(base.join("sub").join("b.bin"), b"12345").unwrap();
        fs::write(base.join("sub").join("deep").join("c.dat"), b"").unwrap();

        let (tx, rx) = crossbeam_channel::unbounded();
        let cancel = Arc::new(AtomicBool::new(false));
        let opts = ScanOptions {
            target: base.to_string_lossy().into_owned(),
            mode: ScanMode::Directory,
            progress_interval_ms: 10,
            batch_max: 8192,
            known_total: None,
            keep_metafiles: false,
        };
        scan_directory(&opts, &tx, &cancel).expect("目录枚举不应失败");
        drop(tx);

        let events = collect(rx);
        let (tree, summary) = events
            .into_iter()
            .find_map(|ev| match ev {
                ScanEvent::Done { tree, summary } => Some((tree, summary)),
                _ => None,
            })
            .expect("应收到 Done 事件");

        assert_eq!(summary.files, 3, "3 个文件");
        assert_eq!(summary.bytes, 8, "3 + 5 + 0 字节");
        assert_eq!(summary.dirs, 2, "sub 与 deep（不含根）");
        assert_eq!(summary.mode, ScanMode::Directory);
        assert_eq!(summary.skipped, 0);
        assert_eq!(tree.entries.len(), 6, "根 + 2 目录 + 3 文件");
        assert_eq!(tree.entries[0].files, 3);
        assert_eq!(tree.entries[0].size, 8);
        assert_eq!(tree.entries[0].parent, None);
        assert!(tree.entries[0].is_dir());
        // 每个非根节点都能沿 parent 链回到根
        for i in 1..tree.entries.len() {
            let mut cur = i as u32;
            let mut hops = 0;
            while let Some(p) = tree.entries[cur as usize].parent {
                cur = p;
                hops += 1;
                assert!(hops < 16, "parent 链异常");
            }
            assert_eq!(cur, 0);
        }

        fs::remove_dir_all(&base).ok();
    }

    /// 取消：开始前已请求取消 → 立即 `Cancelled`，不产生 `Done`。
    #[test]
    fn cancel_before_start() {
        let base = unique_dir("cancel");
        fs::create_dir_all(&base).unwrap();
        fs::write(base.join("x"), b"1").unwrap();

        let (tx, rx) = crossbeam_channel::unbounded();
        let cancel = Arc::new(AtomicBool::new(true));
        let opts = ScanOptions {
            target: base.to_string_lossy().into_owned(),
            mode: ScanMode::Directory,
            ..Default::default()
        };
        scan_directory(&opts, &tx, &cancel).unwrap();
        drop(tx);

        let events = collect(rx);
        assert_eq!(events.len(), 1);
        assert!(matches!(events[0], ScanEvent::Cancelled { partial: None }));

        fs::remove_dir_all(&base).ok();
    }

    /// 重解析点（junction）默认不跟随：标记 REPARSE、不进入目标，避免环与重复计数。
    /// 若当前环境不允许创建 junction（权限/文件系统），本用例自动跳过。
    #[test]
    fn reparse_point_is_not_followed() {
        let base = unique_dir("reparse");
        let outside = unique_dir("reparse-outside");
        fs::create_dir_all(&base).unwrap();
        fs::create_dir_all(&outside).unwrap();
        fs::write(outside.join("outside.bin"), b"0123456789").unwrap();
        fs::write(base.join("inside.bin"), b"abc").unwrap();

        let link = base.join("link");
        let created = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(&link)
            .arg(&outside)
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
            && link.exists();
        if !created {
            // 环境不支持 junction → 跳过（不算失败）
            fs::remove_dir_all(&base).ok();
            fs::remove_dir_all(&outside).ok();
            return;
        }

        let (tx, rx) = crossbeam_channel::unbounded();
        let cancel = Arc::new(AtomicBool::new(false));
        let opts = ScanOptions {
            target: base.to_string_lossy().into_owned(),
            mode: ScanMode::Directory,
            ..Default::default()
        };
        scan_directory(&opts, &tx, &cancel).unwrap();
        drop(tx);

        let tree = rx
            .into_iter()
            .find_map(|ev| match ev {
                ScanEvent::Done { tree, .. } => Some(tree),
                _ => None,
            })
            .expect("应收到 Done");

        let link_entry = tree
            .entries
            .iter()
            .find(|e| e.name == "link")
            .expect("junction 应作为条目出现");
        assert_ne!(link_entry.attrs & attrs::REPARSE, 0, "应标记 REPARSE");
        assert_eq!(link_entry.size, 0, "不跟随，不计目标内容");
        assert_eq!(
            tree.entries[0].files, 1,
            "只统计本目录内的 inside.bin，不进入 junction 目标"
        );
        assert_eq!(tree.entries[0].size, 3);
        assert!(!tree.entries.iter().any(|e| e.name == "outside.bin"));

        fs::remove_dir_all(&base).ok();
        fs::remove_dir_all(&outside).ok();
    }

    /// 目标不存在 → 返回可读错误（不 panic）。
    #[test]
    fn missing_target_returns_error() {
        let (tx, _rx) = crossbeam_channel::unbounded();
        let cancel = Arc::new(AtomicBool::new(false));
        let opts = ScanOptions {
            target: unique_dir("missing").to_string_lossy().into_owned(),
            mode: ScanMode::Directory,
            ..Default::default()
        };
        let err = scan_directory(&opts, &tx, &cancel).expect_err("应返回错误");
        assert_eq!(err.0, ScanErrorKind::VolumeNotFound);
    }

    /// 路径哈希稳定且带标记位。
    #[test]
    fn path_hash_is_stable() {
        let p = std::path::Path::new("C:\\Windows\\System32");
        assert_eq!(path_hash(p), path_hash(p));
        assert_ne!(path_hash(p), path_hash(std::path::Path::new("C:\\Windows")));
        assert_ne!(path_hash(p) & (1u64 << 63), 0);
    }

    /// 取消令牌在扫描过程中被置位时，最多再处理 256 项就停。
    #[test]
    fn cancel_mid_scan_yields_partial() {
        let base = unique_dir("midcancel");
        fs::create_dir_all(&base).unwrap();
        for i in 0..300 {
            fs::write(base.join(format!("f{i}.bin")), b"x").unwrap();
        }
        let (tx, rx) = crossbeam_channel::unbounded();
        let cancel = Arc::new(AtomicBool::new(false));
        let cancel2 = Arc::clone(&cancel);
        let opts = ScanOptions {
            target: base.to_string_lossy().into_owned(),
            mode: ScanMode::Directory,
            progress_interval_ms: 1,
            ..Default::default()
        };
        // 在另一个线程里尽快置位取消
        let t = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(1));
            cancel2.store(true, Ordering::Relaxed);
        });
        scan_directory(&opts, &tx, &cancel).unwrap();
        t.join().ok();
        drop(tx);

        let events = collect(rx);
        let terminal = events
            .iter()
            .filter(|e| {
                matches!(
                    e,
                    ScanEvent::Done { .. } | ScanEvent::Cancelled { .. } | ScanEvent::Error { .. }
                )
            })
            .count();
        assert_eq!(terminal, 1, "终止事件必须恰好一个");
        assert!(events
            .iter()
            .any(|e| matches!(e, ScanEvent::Cancelled { .. } | ScanEvent::Done { .. })));

        fs::remove_dir_all(&base).ok();
    }

    /// a 方案：给了历史条目总数时，进度分母就用它，不再退回「顶层目录数」。
    #[test]
    fn known_total_drives_progress_denominator() {
        let base = unique_dir("known-total");
        fs::create_dir_all(base.join("d1")).unwrap();
        fs::write(base.join("f1"), b"1").unwrap();
        fs::write(base.join("d1").join("f2"), b"22").unwrap();

        let (tx, rx) = crossbeam_channel::unbounded();
        let cancel = Arc::new(AtomicBool::new(false));
        let opts = ScanOptions {
            target: base.to_string_lossy().into_owned(),
            mode: ScanMode::Directory,
            progress_interval_ms: 0,
            batch_max: 8192,
            known_total: Some(99),
            keep_metafiles: false,
        };
        scan_directory(&opts, &tx, &cancel).expect("目录枚举不应失败");
        drop(tx);

        let progresses: Vec<(u64, Option<u64>)> = collect(rx)
            .into_iter()
            .filter_map(|ev| match ev {
                ScanEvent::Progress { entries_done, entries_total, .. } => {
                    Some((entries_done, entries_total))
                }
                _ => None,
            })
            .collect();
        assert!(!progresses.is_empty(), "应有进度事件");
        // 小目录可能在 10ms 节流窗口内完成，只发最后一条；存在的非末条必须是历史分母。
        for (done, total) in &progresses[..progresses.len() - 1] {
            assert_eq!(*total, Some(99), "应使用历史分母，实际 done={done} total={total:?}");
        }
        let (last_done, last_total) = progresses[progresses.len() - 1];
        assert_eq!(last_total, Some(last_done), "最后一条应为 100%");

        fs::remove_dir_all(&base).ok();
    }

    /// 无历史（首扫）：方案 C —— 千分度上报，`entries_total = Some(1000)`，
/// 比例单调不减；完成态给真实分母。
    #[test]
    fn without_history_progress_is_permille_and_monotone() {
        let base = unique_dir("top-dirs");
        fs::create_dir_all(base.join("d1")).unwrap();
        fs::create_dir_all(base.join("d2")).unwrap();
        fs::write(base.join("d1").join("a"), b"1").unwrap();
        fs::write(base.join("d2").join("b"), b"22").unwrap();

        let (tx, rx) = crossbeam_channel::unbounded();
        let cancel = Arc::new(AtomicBool::new(false));
        let opts = ScanOptions {
            target: base.to_string_lossy().into_owned(),
            mode: ScanMode::Directory,
            progress_interval_ms: 0,
            batch_max: 8192,
            known_total: None,
            keep_metafiles: false,
        };
        scan_directory(&opts, &tx, &cancel).expect("目录枚举不应失败");
        drop(tx);

        let progresses: Vec<(u64, Option<u64>)> = collect(rx)
            .into_iter()
            .filter_map(|ev| match ev {
                ScanEvent::Progress { entries_done, entries_total, .. } => {
                    Some((entries_done, entries_total))
                }
                _ => None,
            })
            .collect();
        assert!(!progresses.is_empty(), "应有进度事件");
        let body = &progresses[..progresses.len() - 1];
        for (done, total) in body {
            assert_eq!(
                *total,
                Some(PERMILLE_TOTAL),
                "首扫应采用千分度分母（方案 C），实际 total={total:?}"
            );
            assert!(*done <= 980, "扫描中比例不得超过 0.98：{done}‰");
        }
        for w in body.windows(2) {
            assert!(w[0].0 <= w[1].0, "首扫比例必须单调不减（不得回退）：{body:?}");
        }
        // 完成态给真实分母（此时分母=真实节点数）。
        let (last_done, last_total) = progresses[progresses.len() - 1];
        assert_eq!(last_total, Some(last_done), "完成态应为 100%");

        fs::remove_dir_all(&base).ok();
    }

    /// 根下没有子目录：内容当场读完，立即上报满格（1/1），随后完成强推给真实分母。
    #[test]
    fn without_history_and_no_subdirs_reports_progress() {
        let base = unique_dir("no-dirs");
        fs::create_dir_all(&base).unwrap();
        fs::write(base.join("only.txt"), b"x").unwrap();

        let (tx, rx) = crossbeam_channel::unbounded();
        let cancel = Arc::new(AtomicBool::new(false));
        let opts = ScanOptions {
            target: base.to_string_lossy().into_owned(),
            mode: ScanMode::Directory,
            progress_interval_ms: 0,
            batch_max: 8192,
            known_total: None,
            keep_metafiles: false,
        };
        scan_directory(&opts, &tx, &cancel).expect("目录枚举不应失败");
        drop(tx);

        let events: Vec<(u64, Option<u64>)> = collect(rx)
            .into_iter()
            .filter_map(|ev| match ev {
                ScanEvent::Progress { entries_done, entries_total, .. } => {
                    Some((entries_done, entries_total))
                }
                _ => None,
            })
            .collect();
        assert!(!events.is_empty(), "应有进度事件");
        // 第一条是「扫描已开始」：首扫千分度分母。
        assert_eq!(events[0], (0, Some(PERMILLE_TOTAL)), "首条应为 0‰");
        // 紧接着内容读完 → 1/1 满格。
        assert!(
            events.iter().any(|(d, t)| *d == 1 && *t == Some(1)),
            "空根应立即报满格，实际 {events:?}"
        );
        // 完成态：真实分母。
        let (last_done, last_total) = events[events.len() - 1];
        assert_eq!(last_total, Some(last_done), "最后一条应为 100%");

        fs::remove_dir_all(&base).ok();
    }

    /// 纯函数：有历史分母时走线性逻辑（**方案 C 不影响这条路径**）。
    #[test]
    fn known_total_path_unchanged() {
        assert_eq!(history_point(0, 1000), (0, Some(1000)));
        assert_eq!(history_point(250, 1000), (250, Some(1000)));
        // 历史值可能偏小：done 可以超过 total，钳制交给 progress_ratio（clamp 到 1.0）。
        assert_eq!(history_point(140, 100), (140, Some(100)));
    }

    // ---------- 方案 C：首扫混合比例（时间缓升 + 目录内条目占比） ----------

    /// 时间项与条目项各自单调递增 → 混合结果单调不减。
    #[test]
    fn blend_within_dir_monotone() {
        let mut prev = 0.0f32;
        for dt in [0u64, 1, 100, 1_000, 5_000, 14_000, 30_000] {
            let v = blend_within_dir(dt, 0);
            assert!(v >= prev, "时间递增时 blend 不得下降：{prev} -> {v}（dt={dt}）");
            prev = v;
        }
        let mut prev = 0.0f32;
        for items in [0u64, 1_000, 100_000, 500_000, 1_000_000, 5_000_000] {
            let v = blend_within_dir(0, items);
            assert!(v >= prev, "条目递增时 blend 不得下降：{prev} -> {v}（items={items}）");
            prev = v;
        }
        // 两个分量同时为 0 时是起点。
        assert_eq!(blend_within_dir(0, 0), 0.0);
    }

    /// 极大输入 → 恰好钳到 0.98，永不越界（0.98 是给 Done 留的缓冲）。
    #[test]
    fn blend_capped_below_one() {
        let v = blend_within_dir(u64::MAX, u64::MAX);
        assert_eq!(v, SUB_CAP as f32, "极大输入必须恰好钳到 0.98，实际 {v}");
        // 也覆盖"只极大一个分量"的情形
        assert_eq!(blend_within_dir(u64::MAX, 0), SUB_CAP as f32);
        assert_eq!(blend_within_dir(0, u64::MAX), SUB_CAP as f32);
    }

    /// 目录刚进入（dt=0、items=0）时份额为 0，比例正好等于「已完成目录数 / 目录总数」。
    #[test]
    fn blend_is_zero_at_dir_start() {
        assert_eq!(blend_within_dir(0, 0), 0.0);
        assert_eq!(first_scan_ratio(14, 15, 0, 0), 14.0 / 15.0);
        assert_eq!(first_scan_permille(0, 0, 15, 0, 0), 0);
        // 第 14 个目录完成（done=14/15）时正好是 93.3%
        assert_eq!(first_scan_permille(0, 14, 15, 0, 0), 933);
    }

    /// 根下没有顶层目录时比例恒为 0（不出现 0/0）。
    #[test]
    fn first_scan_ratio_handles_zero_top_dirs() {
        assert_eq!(first_scan_ratio(0, 0, 12_345, 999), 0.0);
        // prev 兜底：一旦有过值就不再下降
        assert_eq!(first_scan_permille(500, 0, 0, 0, 0), 500);
    }

    // ---------- items_done：真实条目数（与进度条分子口径不同） ----------

    /// 收集 `(entries_done, entries_total, items_done)` 三元组。
    fn collect_items(total_dirs: usize) -> (Vec<(u64, Option<u64>, u64)>, usize) {
        let base = unique_dir("items");
        // 顶层 3 个目录 + 1 个顶层文件；每个顶层目录里再放 2 个文件。
        for d in 0..total_dirs {
            fs::create_dir_all(base.join(format!("d{d}"))).unwrap();
            for f in 0..2 {
                fs::write(base.join(format!("d{d}")).join(format!("f{f}")), b"x").unwrap();
            }
        }
        fs::write(base.join("top.txt"), b"x").unwrap();

        let (tx, rx) = crossbeam_channel::unbounded();
        let cancel = Arc::new(AtomicBool::new(false));
        let opts = ScanOptions {
            target: base.to_string_lossy().into_owned(),
            mode: ScanMode::Directory,
            progress_interval_ms: 0,
            batch_max: 8192,
            known_total: None,
            keep_metafiles: false,
        };
        scan_directory(&opts, &tx, &cancel).expect("目录枚举不应失败");
        drop(tx);

        let series = collect(rx)
            .into_iter()
            .filter_map(|ev| match ev {
                ScanEvent::Progress {
                    entries_done,
                    entries_total,
                    items_done,
                    ..
                } => Some((entries_done, entries_total, items_done)),
                _ => None,
            })
            .collect::<Vec<_>>();
        let entries_total = series.last().map(|t| t.2).unwrap_or(0) as usize;
        fs::remove_dir_all(&base).ok();
        (series, entries_total)
    }

    /// **本任务的核心回归**：无历史分母时，`entries_done` 是「顶层目录数」（C: 只有 15），
    /// 而 `items_done` 必须是真实枚举条目数。
    ///
    /// 回归背景：状态栏曾直接显示 `entries_done`，于是首扫 C: 时显示「已处理 11 项」。
    #[test]
    fn items_done_tracks_entries_not_top_dirs() {
        let (series, enumerated) = collect_items(3);
        assert!(!series.is_empty(), "应有进度事件");

        // 3 目录 + 3*2 文件 + 1 顶层文件 = 10 个**非根**条目（根不计入 items_done）
        assert_eq!(enumerated, 10, "实际枚举条目数应为 10（不含根）");

        // 关键对照：**扫描过程中**的进度条分子是千分度比例（方案 C，0–980），
        // 而 items_done 是真实条目数（0–10）——两个字段口径完全不同，不能互相替代。
        // 最后一条是完成时强推的 100%（done == total == 节点数），单独判断。
        let body = &series[..series.len() - 1];
        for (done, total, _) in body {
            assert_eq!(*total, Some(PERMILLE_TOTAL), "首扫应为千分度分母");
            assert!(*done <= 980, "首扫比例不得超过 0.98：{done}‰");
        }

        let max_items = series.iter().map(|t| t.2).max().unwrap();
        assert_eq!(
            max_items, 10,
            "items_done 最终必须等于真实条目数 10（不是比例、也不是顶层目录数）"
        );

        // 完成时：比例按节点数报满格；items_done 仍是「已枚举的非根条目数」。
        let (last_done, last_total, last_items) = series[series.len() - 1];
        assert_eq!(last_total, Some(last_done), "最后一条应为 100%");
        assert_eq!(last_items, 10, "完成态 items_done 同样是 10，不含根");

        // 每条事件的 items_done 都不应超过总条目数，且单调不减。
        for (i, (_, _, items)) in series.iter().enumerate() {
            assert!(*items <= 10, "items_done 不应超过条目总数：{items}");
            if i > 0 {
                assert!(
                    series[i - 1].2 <= *items,
                    "items_done 必须单调不减：{:?}",
                    series
                );
            }
        }
    }

    /// 空目录：没有条目时 items_done 恒为 0（不因「已开始」而虚报）。
    #[test]
    fn items_done_is_zero_for_empty_root() {
        let base = unique_dir("items-empty");
        fs::create_dir_all(&base).unwrap();

        let (tx, rx) = crossbeam_channel::unbounded();
        let cancel = Arc::new(AtomicBool::new(false));
        let opts = ScanOptions {
            target: base.to_string_lossy().into_owned(),
            mode: ScanMode::Directory,
            progress_interval_ms: 0,
            batch_max: 8192,
            known_total: None,
            keep_metafiles: false,
        };
        scan_directory(&opts, &tx, &cancel).expect("目录枚举不应失败");
        drop(tx);

        let items: Vec<u64> = collect(rx)
            .into_iter()
            .filter_map(|ev| match ev {
                ScanEvent::Progress { items_done, .. } => Some(items_done),
                _ => None,
            })
            .collect();
        assert!(!items.is_empty(), "应有进度事件");
        // 空目录只有根节点，枚举到的条目数是 0。
        assert_eq!(
            *items.iter().max().unwrap(),
            0,
            "空目录 items_done 应为 0，实际 {items:?}"
        );
        fs::remove_dir_all(&base).ok();
    }

    // ---------- B1：分母语义三分（无历史 → None / 有历史 → Some / 完成 → Some(n)） ----------

    /// 跑一次扫描，返回全部 `(entries_done, entries_total)` 序列。
    fn ratio_series(known_total: Option<u64>, dirs: usize) -> Vec<(u64, Option<u64>)> {
        let base = unique_dir("b1");
        for d in 0..dirs {
            fs::create_dir_all(base.join(format!("d{d}"))).unwrap();
            fs::write(base.join(format!("d{d}")).join("f"), b"x").unwrap();
        }
        let (tx, rx) = crossbeam_channel::unbounded();
        let cancel = Arc::new(AtomicBool::new(false));
        let opts = ScanOptions {
            target: base.to_string_lossy().into_owned(),
            mode: ScanMode::Directory,
            progress_interval_ms: 0,
            batch_max: 8192,
            known_total,
            keep_metafiles: false,
        };
        scan_directory(&opts, &tx, &cancel).expect("目录枚举不应失败");
        drop(tx);
        let series = collect(rx)
            .into_iter()
            .filter_map(|ev| match ev {
                ScanEvent::Progress {
                    entries_done,
                    entries_total,
                    ..
                } => Some((entries_done, entries_total)),
                _ => None,
            })
            .collect();
        fs::remove_dir_all(&base).ok();
        series
    }

    /// 三分语义（无历史）：中途分母恒为**千分度 1000**（方案 C），完成态收成真实节点数 `Some(n)`。
    #[test]
    fn without_history_reports_permille_until_completion() {
        let series = ratio_series(None, 4);
        assert!(series.len() >= 2, "至少有开始 + 完成两条事件，实际 {series:?}");
        let body = &series[..series.len() - 1];
        for (done, total) in body {
            assert_eq!(
                *total,
                Some(PERMILLE_TOTAL),
                "首扫中途应为千分度分母（方案 C），实际 done={done} total={total:?}"
            );
            assert!(*done <= 980, "扫描中比例不得超过 0.98：{done}‰");
        }
        // 比例单调不减（这是用户能感知到的"进度条只会前进"）。
        for w in body.windows(2) {
            assert!(w[0].0 <= w[1].0, "首扫比例必须单调不减（不得回退）：{body:?}");
        }
        // 首扫是**缓升**的：终点应接近但不超过 98%（不会早早冲到 93% 卡住，也不会假完成）。
        // 注意：小目录在 `Ctx` 的 10 ms 节流窗口内跑完，中间帧会被丢弃，
        // 曲线形状由下面的真实 trace 回放用例覆盖，这里只校验"值域 + 单调"。
        let body_last = body.last().map(|t| t.0).unwrap_or(0);
        assert!(body_last <= 980, "首扫不得超过 0.98：{body_last}‰");
        let (last_done, last_total) = series[series.len() - 1];
        assert_eq!(last_total, Some(last_done), "完成态必须是 Some(n) 且 done==total");
        assert!(last_done > 0, "完成态分母应是真实节点数");
    }

    /// 三分语义（有历史）：全程 `Some(known_total)`，完成态收成 `Some(n)`。
    #[test]
    fn with_history_reports_known_total_until_completion() {
        let series = ratio_series(Some(99), 4);
        assert!(series.len() >= 2, "至少有开始 + 完成两条事件");
        let body = &series[..series.len() - 1];
        for (_, total) in body {
            assert_eq!(*total, Some(99), "有历史时中途分母恒为历史条目数");
        }
        let (last_done, last_total) = series[series.len() - 1];
        assert_eq!(last_total, Some(last_done), "完成态必须是 Some(n)");
    }

    /// **首扫期间 `progress_ratio()` 必须是 `Some` 且单调不减**（用户明确要百分比）。
    ///
    /// 曾实现为「无分母 → `None` → UI 画不确定进度条」，用户已改判回退；现在首扫用
    /// 方案 C 的千分度比例，`progress_ratio()` 直接是 `done/1000`。
    #[test]
    fn ratio_is_some_and_monotonic_on_first_scan() {
        use crate::app::ScanRuntime;

        let mut rt = ScanRuntime::default();
        // 首扫千分度：933‰ = 93.3%
        rt.entries_done = 933;
        rt.entries_total = Some(PERMILLE_TOTAL);
        let r = rt.progress_ratio().expect("首扫必须有百分比，不能是 None");
        assert!((r - 0.933).abs() < 1e-6, "比例应为 0.933，实际 {r}");

        // 收尾：done == total → 1.0
        rt.entries_done = 1000;
        assert_eq!(rt.progress_ratio(), Some(1.0));

        // 单调性：把真实扫描序列喂进 runtime，比例不得回退。
        let series = ratio_series(None, 4);
        let mut last = 0.0f32;
        for (done, total) in series {
            rt.entries_done = done;
            rt.entries_total = total;
            let r = rt.progress_ratio().expect("序列中每一帧都应有比例");
            assert!(r >= last - 1e-6, "比例不得回退：{last} -> {r}");
            last = r;
        }
        assert!((last - 1.0).abs() < 1e-6, "最终应到 1.0，实际 {last}");
    }

    // ---------- 方案 C：真实 trace 回放（回归测试） ----------

    /// 首扫 C: 的真实进度轨迹（非管理员，`--scan C:\ --mode dir`）。
    ///
    /// 三元组 = `(elapsed_ms, 已完成顶层目录数, 已枚举条目数)`，取自基准实测记录
    /// （末行的"完成强推"已剔除）。
    /// 关键特征：顶层目录只有 15 个，而 93.3%（14/15）段持续 13.7 s、占 63% 条目。
    const TRACE: &[(u64, u64, u64)] = &[
        (0, 0, 23),
        (106, 8, 8156),
        (213, 9, 16909),
        (314, 9, 26125),
        (415, 9, 39949),
        (521, 10, 50128),
        (628, 13, 58056),
        (730, 13, 61640),
        (849, 13, 63432),
        (950, 13, 64456),
        (1055, 13, 65480),
        (1156, 13, 67272),
        (1264, 13, 76488),
        (1367, 13, 85192),
        (1470, 13, 91848),
        (1572, 13, 97224),
        (1674, 13, 104648),
        (1783, 13, 107464),
        (1892, 13, 117448),
        (1996, 13, 120776),
        (2097, 13, 130504),
        (2200, 13, 141000),
        (2300, 13, 194504),
        (2406, 13, 205512),
        (2508, 13, 209608),
        (2608, 13, 214472),
        (2710, 13, 224200),
        (2811, 13, 231368),
        (2911, 14, 254908),
        (3023, 14, 258748),
        (3124, 14, 261308),
        (3232, 14, 263356),
        (3337, 14, 265404),
        (3443, 14, 267708),
        (3557, 14, 269756),
        (3660, 14, 271548),
        (3775, 14, 279484),
        (3901, 14, 280252),
        (4024, 14, 281020),
        (4151, 14, 281788),
        (4292, 14, 282556),
        (4407, 14, 283068),
        (4537, 14, 283836),
        (4662, 14, 284604),
        (4786, 14, 285372),
        (4913, 14, 286140),
        (5050, 14, 286908),
        (5180, 14, 287676),
        (5319, 14, 288444),
        (5459, 14, 289212),
        (5559, 14, 315324),
        (5679, 14, 321980),
        (5794, 14, 324028),
        (5894, 14, 326076),
        (6002, 14, 328124),
        (6103, 14, 330940),
        (6213, 14, 333756),
        (6318, 14, 336060),
        (6427, 14, 338876),
        (6528, 14, 341180),
        (6636, 14, 343740),
        (6740, 14, 346556),
        (6847, 14, 349116),
        (6957, 14, 351420),
        (7067, 14, 353724),
        (7172, 14, 355772),
        (7280, 14, 357820),
        (7380, 14, 360892),
        (7482, 14, 363452),
        (7590, 14, 365756),
        (7690, 14, 371132),
        (7790, 14, 377276),
        (7892, 14, 391356),
        (7992, 14, 410812),
        (8092, 14, 452540),
        (8212, 14, 483516),
        (8326, 14, 484540),
        (8446, 14, 486076),
        (8553, 14, 487356),
        (8670, 14, 488636),
        (8785, 14, 490172),
        (8911, 14, 491452),
        (9021, 14, 492476),
        (9136, 14, 494012),
        (9243, 14, 496060),
        (9343, 14, 497340),
        (9461, 14, 499132),
        (9576, 14, 500412),
        (9678, 14, 501692),
        (9779, 14, 503228),
        (9893, 14, 505532),
        (10001, 14, 507324),
        (10118, 14, 509372),
        (10222, 14, 510652),
        (10329, 14, 512188),
        (10432, 14, 513468),
        (10547, 14, 515004),
        (10660, 14, 516540),
        (10769, 14, 518332),
        (10894, 14, 519612),
        (11009, 14, 520892),
        (11125, 14, 522940),
        (11241, 14, 524476),
        (11350, 14, 525756),
        (11452, 14, 527036),
        (11563, 14, 528316),
        (11683, 14, 530108),
        (11800, 14, 531644),
        (11920, 14, 533692),
        (12028, 14, 534972),
        (12139, 14, 536508),
        (12240, 14, 576956),
        (12362, 14, 613052),
        (12467, 14, 614076),
        (12576, 14, 615356),
        (12697, 14, 616380),
        (12810, 14, 617404),
        (12925, 14, 618428),
        (13035, 14, 619196),
        (13141, 14, 620220),
        (13244, 14, 621244),
        (13352, 14, 623036),
        (13453, 14, 624060),
        (13559, 14, 625340),
        (13681, 14, 626620),
        (13793, 14, 627644),
        (13901, 14, 628924),
        (14005, 14, 630716),
        (14106, 14, 631996),
        (14223, 14, 633788),
        (14338, 14, 634812),
        (14458, 14, 636348),
        (14558, 14, 637372),
        (14668, 14, 638652),
        (14775, 14, 639676),
        (14887, 14, 641468),
        (14997, 14, 642492),
        (15110, 14, 643516),
        (15229, 14, 644796),
        (15336, 14, 646588),
        (15453, 14, 648124),
        (15572, 14, 649148),
        (15678, 14, 650172),
        (15792, 14, 651708),
        (15902, 14, 652732),
        (16016, 14, 654524),
        (16132, 14, 655804),
        (16249, 14, 656828),
        (16354, 14, 661692),
        (16458, 14, 665276),
        (16574, 14, 668860),
    ];

    /// 回放真实 trace：用生产的 `first_scan_permille` 复算每一帧，返回 `(elapsed_ms, permille)`。
    fn replay_first_scan(trace: &[(u64, u64, u64)], top_dirs: u64) -> Vec<(u64, u64)> {
        let mut prev = 0u64;
        let mut last_done = 0u64;
        let mut dir_start_items = trace.first().map(|r| r.2).unwrap_or(0);
        let mut out = Vec::with_capacity(trace.len());
        for &(t, done_top, items) in trace {
            if done_top > last_done {
                last_done = done_top;
                dir_start_items = items;
            }
            // 生产代码里 dt 是"扫描开始至今"，与批准方案的重放表一致。
            prev = first_scan_permille(prev, done_top, top_dirs, t, items - dir_start_items);
            out.push((t, prev));
        }
        out
    }

    /// **测试 1**：回放真实首扫 trace，比例 0 次后退，唯一档位 ≥ 40（旧实现只有 6）。
    #[test]
    fn first_scan_ratio_never_regresses_on_real_trace() {
        let series = replay_first_scan(TRACE, 15);
        assert_eq!(series.len(), TRACE.len());

        // 0 次后退
        for w in series.windows(2) {
            assert!(
                w[0].1 <= w[1].1,
                "百分比不得后退：{}ms 的 {}‰ -> {}ms 的 {}‰",
                w[0].0,
                w[0].1,
                w[1].0,
                w[1].1
            );
        }
        // 唯一档位数 ≥ 40（旧实现 6 档）
        let mut levels: Vec<u64> = series.iter().map(|r| r.1).collect();
        levels.sort_unstable();
        levels.dedup();
        assert!(
            levels.len() >= 40,
            "唯一百分比档位应 ≥ 40（旧实现 6），实际 {}：{levels:?}",
            levels.len()
        );
        // 永不越过 0.98
        assert!(*series.last().map(|r| &r.1).unwrap() <= 980);
        // 缓升：3.1 s 刚进 93% 时应已略高于 93.3%，但远未到 98%（这是方案 C 的形状）
        let at_3s = series.iter().find(|r| r.0 >= 3078).map(|r| r.1).unwrap();
        assert!(
            (940..=960).contains(&at_3s),
            "3.1 s 时应在 94–96%（批准方案表为 94.8%），实际 {at_3s}‰"
        );
    }

    /// **测试 2**：不再有长静默——任意相邻可见变化间隔 < 2 s，且 93% 段 ≥ 5 个档位。
    #[test]
    fn first_scan_ratio_has_no_long_stall() {
        let series = replay_first_scan(TRACE, 15);

        // 相邻"可见变化"的时间间隔
        let mut last_change_t = series[0].0;
        let mut last_v = series[0].1;
        let mut max_gap = 0u64;
        for &(t, v) in &series[1..] {
            if v != last_v {
                max_gap = max_gap.max(t - last_change_t);
                last_change_t = t;
                last_v = v;
            }
        }
        max_gap = max_gap.max(series.last().unwrap().0 - last_change_t);
        assert!(
            max_gap < 2_000,
            "最长静默 {max_gap} ms，应 < 2000 ms（旧实现 14,000 ms）"
        );

        // 93% 段（done_top = 14 的那些帧）内至少 5 个不同档位
        let seg: Vec<u64> = TRACE
            .iter()
            .zip(series.iter())
            .filter(|(raw, _)| raw.1 == 14)
            .map(|(_, s)| s.1)
            .collect();
        let mut seg_levels = seg.clone();
        seg_levels.sort_unstable();
        seg_levels.dedup();
        assert!(
            seg_levels.len() >= 5,
            "93% 段内应有 ≥ 5 个不同档位（旧实现 1 个），实际 {}：{seg_levels:?}",
            seg_levels.len()
        );
    }
}
