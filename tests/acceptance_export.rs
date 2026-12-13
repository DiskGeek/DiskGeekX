//! A6 导出验收夹具（qa-verifier 所有）。
//!
//! 这个集成测试**不是**产品单测的替代品：它只负责把「一棵形状已知的树」导出成
//! JSON / CSV 落到磁盘，并写一份 `manifest.json` 描述期望值；真正的
//! 「`Import-Csv` 能解析 / 行数 = 节点数 + 1 / 字段完整 / 树关系可重建」由
//! `scripts/a6-export.ps1` 用 PowerShell 独立复核（不复用 Rust 侧的判断逻辑）。
//!
//! 运行方式（由脚本调用）：
//! ```text
//! $env:SPACELENS_A6_DIR = <输出目录>
//! cargo test --test acceptance_export -- --nocapture
//! ```
//! 未设置该环境变量时测试直接返回（避免污染 `cargo test` 全量跑）。

use std::path::{Path, PathBuf};

use spacelens::export::{export_tree, ExportFormat};
use spacelens::model::{attrs, Entry, Tree};
use spacelens::scan::{ScanMode, ScanSummary};

/// 造一棵 4 层、含特殊字符名称的树。
///
/// 结构：
/// ```text
/// C:\                        (0, dir)
/// ├─ 文档                     (1, dir)
/// │  ├─ 报告.txt               (2, file 1000)
/// │  ├─ a,b "c".txt           (3, file 2000)   ← 逗号 + 双引号
/// │  └─ 子目录                 (4, dir)
/// │     └─ deep.bin            (5, file 3000)   ← 第 4 层
/// └─ Program Files            (6, dir)
///    └─ app.exe                (7, file 4096)
/// ```
fn fixture_tree() -> Tree {
    let mut t = Tree {
        entries: Vec::new(),
        children: Vec::new(),
        root_label: "C:\\".to_string(),
        summary: ScanSummary::default(),
        pruned: Default::default(),
    };

    fn entry(id: u64, parent: Option<u32>, name: &str, size: u64, dir: bool) -> Entry {
        Entry {
            id,
            parent,
            name: name.to_string(),
            size,
            alloc: size,
            files: 0,
            mtime: 1_700_000_000,
            attrs: if dir { attrs::DIR } else { 0 },
        }
    }

    t.entries.push(entry(5, None, "C:\\", 0, true));
    t.entries.push(entry(10, Some(0), "文档", 0, true));
    t.entries.push(entry(11, Some(1), "报告.txt", 1000, false));
    t.entries.push(entry(12, Some(1), "a,b \"c\".txt", 2000, false));
    t.entries.push(entry(13, Some(1), "子目录", 0, true));
    t.entries.push(entry(14, Some(4), "deep.bin", 3000, false));
    t.entries.push(entry(15, Some(0), "Program Files", 0, true));
    t.entries.push(entry(16, Some(6), "app.exe", 4096, false));

    t.build_children();
    t.finalize();
    t.summary = ScanSummary {
        mode: ScanMode::Directory,
        elapsed_ms: 12,
        files: 4,
        dirs: 3,
        bytes: 1000 + 2000 + 3000 + 4096,
        alloc: 1000 + 2000 + 3000 + 4096,
        skipped: 0,
        mft_records: None,
        mft_batches: None,
        ..Default::default()
    };
    t
}

fn out_dir() -> Option<PathBuf> {
    match std::env::var("SPACELENS_A6_DIR") {
        Ok(d) if !d.trim().is_empty() => Some(PathBuf::from(d)),
        _ => None,
    }
}

#[test]
fn a6_export_fixture() {
    let dir = match out_dir() {
        Some(d) => d,
        None => {
            println!("[a6] 未设置 SPACELENS_A6_DIR，跳过（由 scripts/a6-export.ps1 设置后运行）");
            return;
        }
    };
    std::fs::create_dir_all(&dir).expect("创建输出目录");

    let tree = fixture_tree();
    let json_path = dir.join("a6-tree.json");
    let csv_path = dir.join("a6-tree.csv");

    export_tree(&tree, &json_path, ExportFormat::Json).expect("JSON 导出应成功");
    export_tree(&tree, &csv_path, ExportFormat::Csv).expect("CSV 导出应成功");

    // 负面用例：父目录不存在时必须返回 Err，而不是 panic
    let missing_parent = dir.join("no-such-parent").join("x.json");
    let negative_ok = match export_tree(&tree, &missing_parent, ExportFormat::Json) {
        Ok(()) => false,
        Err(_) => !missing_parent.exists(),
    };

    // 期望的相对路径（CSV 的 name 列；根为空串）
    let expected_rel: Vec<String> = vec![
        String::new(),
        "文档".into(),
        "文档\\报告.txt".into(),
        "文档\\a,b \"c\".txt".into(),
        "文档\\子目录".into(),
        "文档\\子目录\\deep.bin".into(),
        "Program Files".into(),
        "Program Files\\app.exe".into(),
    ];

    let manifest = serde_json::json!({
        "root": tree.root_label,
        "entries": tree.entries.len(),
        "csv_header": "id,parent,name,size,alloc,files,mtime,attrs",
        "expected_relative_paths": expected_rel,
        "summary": {
            "files": tree.summary.files,
            "dirs": tree.summary.dirs,
            "bytes": tree.summary.bytes,
            "alloc": tree.summary.alloc,
        },
        "json_path": json_path.to_string_lossy(),
        "csv_path": csv_path.to_string_lossy(),
        "negative_case": {
            "target": missing_parent.to_string_lossy(),
            "returned_err_without_creating_file": negative_ok,
        },
    });
    let manifest_path = dir.join("manifest.json");
    std::fs::write(&manifest_path, serde_json::to_string_pretty(&manifest).unwrap())
        .expect("写 manifest");

    println!("[a6] 已导出：{}", manifest_path.display());
    assert!(negative_ok, "父目录不存在时必须返回 Err 且不落盘");
    assert!(Path::new(&json_path).exists());
    assert!(Path::new(&csv_path).exists());
}
