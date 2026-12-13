//! 扫描会话上下文：把事件发送、取消、进度节流收敛到一处。

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crossbeam_channel::Sender;

use crate::model::Tree;

use super::{ScanEvent, ScanMode, ScanSummary};

/// 扫描过程中向 UI 上报进度与结果的上下文。
pub struct Ctx<'a> {
    tx: &'a Sender<ScanEvent>,
    cancel: &'a Arc<AtomicBool>,
    pub mode: ScanMode,
    start: Instant,
    last_progress: Instant,
    interval: Duration,
    pub files: u64,
    pub dirs: u64,
    pub bytes: u64,
    pub skipped: u64,
}

impl<'a> Ctx<'a> {
    pub fn new(
        tx: &'a Sender<ScanEvent>,
        cancel: &'a Arc<AtomicBool>,
        mode: ScanMode,
        interval_ms: u64,
    ) -> Self {
        let now = Instant::now();
        Self {
            tx,
            cancel,
            mode,
            start: now,
            last_progress: now,
            interval: Duration::from_millis(interval_ms.max(10)),
            files: 0,
            dirs: 0,
            bytes: 0,
            skipped: 0,
        }
    }

    #[inline]
    pub fn elapsed_ms(&self) -> u64 {
        self.start.elapsed().as_millis() as u64
    }

    #[inline]
    pub fn is_cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    /// 按节流间隔上报进度。
    ///
    /// 参数：
    /// - `entries_done` / `entries_total`：进度条比例（语义见 [`ScanEvent::Progress`]）；
    /// - `items_done`：真实已处理条目数（文件 + 目录），单调不减。调用方负责保证单调性，
    ///   本函数不做钳制——钳制会掩盖上游口径错误，而这类错误正是本次要修的问题。
    pub fn progress(
        &mut self,
        entries_done: u64,
        entries_total: Option<u64>,
        items_done: u64,
        force: bool,
    ) {
        let now = Instant::now();
        if !force && now.duration_since(self.last_progress) < self.interval {
            return;
        }
        self.last_progress = now;
        let _ = self.tx.send(ScanEvent::Progress {
            entries_done,
            entries_total,
            items_done,
            files: self.files,
            bytes: self.bytes,
            elapsed_ms: self.elapsed_ms(),
        });
    }

    pub fn send(&self, ev: ScanEvent) {
        let _ = self.tx.send(ev);
    }
}

/// 由定稿后的 [`Tree`] 生成 [`ScanSummary`]。
///
/// 口径（两条路径一致）：
/// - `files` / `bytes` / `alloc` 取根节点的后序汇总值；
/// - `dirs` = 目录节点数 **不含根**；
/// - `skipped` 由调用方给出（回退路径的不可访问项 + MFT 路径的坏记录）。
pub fn summarize(mode: ScanMode, elapsed_ms: u64, tree: &Tree, skipped: u64) -> ScanSummary {
    let root = tree.entries.first();
    // 目录数只统计**真实目录**：MFT 路径会为「父记录缺失」的父引用创建合成占位节点
    // （`name` 为空、按目录处理）。它们不是磁盘上真实存在的目录，计入会虚增目录数
    // （实测 C: 上有 6,156 个占位，使 dirs 从 ~158,708 虚增到 164,864）。
    let dirs = tree
        .entries
        .iter()
        .filter(|e| e.is_dir() && !e.name.is_empty())
        .count()
        .saturating_sub(1) as u64;
    ScanSummary {
        mode,
        elapsed_ms,
        files: root.map(|e| e.files).unwrap_or(0),
        dirs,
        bytes: root.map(|e| e.size).unwrap_or(0),
        alloc: root.map(|e| e.alloc).unwrap_or(0),
        skipped,
        mft_records: None,
        mft_batches: None,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{attrs, Entry};

    fn entry(name: &str, size: u64, dir: bool) -> Entry {
        Entry {
            name: name.to_string(),
            size,
            alloc: size,
            attrs: if dir { attrs::DIR } else { 0 },
            ..Default::default()
        }
    }

    #[test]
    fn summarize_counts_dirs_without_root() {
        let mut tree = Tree {
            entries: vec![
                entry("C:\\", 0, true),
                entry("a", 0, true),
                entry("f.bin", 10, false),
            ],
            ..Default::default()
        };
        tree.entries[1].parent = Some(0);
        tree.entries[2].parent = Some(1);
        tree.finalize();

        let s = summarize(ScanMode::Directory, 12, &tree, 3);
        assert_eq!(s.mode, ScanMode::Directory);
        assert_eq!(s.elapsed_ms, 12);
        assert_eq!(s.files, 1);
        assert_eq!(s.dirs, 1, "不含根目录");
        assert_eq!(s.bytes, 10);
        assert_eq!(s.alloc, 10);
        assert_eq!(s.skipped, 3);
        assert_eq!(s.mft_records, None);
    }

    #[test]
    fn summarize_empty_tree_is_safe() {
        let tree = Tree::default();
        let s = summarize(ScanMode::Mft, 0, &tree, 0);
        assert_eq!(s.files, 0);
        assert_eq!(s.dirs, 0);
    }
}
