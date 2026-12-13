//! 演示用示例数据（仅开发模式）。
//!
//! 包含一棵小型示例树，以及磁盘卡片 / 最近扫描 / 常用位置的占位数据。
//!
//! **只在开发演示模式下使用**（环境变量 `SPACELENS_DEMO=home|result|scanning`，
//! 由 `SpaceLensApp::new` 读取）。正常运行路径是 `AppState.tree` 有值即渲染真实树。

use crate::model::{attrs, Entry, Tree};
use crate::scan::{ScanMode, ScanSummary};

const GB: f64 = 1024.0 * 1024.0 * 1024.0;

fn gb_to_bytes(gb: f64) -> u64 {
    (gb * GB).round() as u64
}

/// 首页磁盘卡片（原型 521–528 行）。
pub struct Drive {
    pub letter: &'static str,
    pub volume: &'static str,
    pub fs: &'static str,
    pub total_gb: f64,
    pub used_gb: f64,
    pub disabled: bool,
    pub reason: &'static str,
}

pub const DRIVES: &[Drive] = &[
    Drive {
        letter: "C:",
        volume: "系统",
        fs: "NTFS",
        total_gb: 399.0,
        used_gb: 373.3,
        disabled: false,
        reason: "",
    },
    Drive {
        letter: "D:",
        volume: "Data",
        fs: "NTFS",
        total_gb: 1863.0,
        used_gb: 1042.6,
        disabled: false,
        reason: "",
    },
    Drive {
        letter: "E:",
        volume: "Work",
        fs: "NTFS",
        total_gb: 931.0,
        used_gb: 412.8,
        disabled: false,
        reason: "",
    },
    Drive {
        letter: "F:",
        volume: "Backup",
        fs: "exFAT",
        total_gb: 3726.0,
        used_gb: 2861.4,
        disabled: false,
        reason: "",
    },
    Drive {
        letter: "G:",
        volume: "工具",
        fs: "NTFS",
        total_gb: 476.0,
        used_gb: 188.2,
        disabled: false,
        reason: "",
    },
    Drive {
        letter: "H:",
        volume: "未就绪",
        fs: "—",
        total_gb: 0.0,
        used_gb: 0.0,
        disabled: true,
        reason: "设备未就绪",
    },
];

/// 最近扫描（原型 559–563 行）：路径、大小、时间。
pub const RECENT: &[(&str, &str, &str)] = &[
    ("C:\\Users\\Me\\Downloads", "18.6 GB", "今天 09:02"),
    ("C:\\Windows", "92.4 GB", "昨天 21:14"),
    ("D:\\素材库", "412.8 GB", "10-26"),
    ("E:\\Work\\release", "88.3 GB", "10-22"),
];

/// 常用位置（原型 568–573 行）。
pub const QUICK: &[(&str, &str)] = &[
    ("下载", "18.6 GB"),
    ("桌面", "2.4 GB"),
    ("文档", "12.4 GB"),
    ("临时文件夹", "8.2 GB"),
    ("视频", "6.8 GB"),
    ("回收站", "38.4 GB"),
];

// ---------- 示例树 ----------

struct MockNode {
    name: &'static str,
    gb: f64,
    files: u64,
    time: &'static str,
    /// 原型里的 `fg()`：聚合的「N 个文件」占位行，渲染为文件图标、无子项。
    file_group: bool,
    kids: Vec<MockNode>,
}

fn dir(name: &'static str, gb: f64, files: u64, time: &'static str) -> MockNode {
    MockNode {
        name,
        gb,
        files,
        time,
        file_group: false,
        kids: Vec::new(),
    }
}

fn dir_with(
    name: &'static str,
    gb: f64,
    files: u64,
    time: &'static str,
    kids: Vec<MockNode>,
) -> MockNode {
    MockNode {
        name,
        gb,
        files,
        time,
        file_group: false,
        kids,
    }
}

fn fg(name: &'static str, gb: f64, files: u64, time: &'static str) -> MockNode {
    MockNode {
        name,
        gb,
        files,
        time,
        file_group: true,
        kids: Vec::new(),
    }
}

/// 原型 `root`（`C:\`，373.3 GB / 684,231 文件）。
fn mock_root() -> MockNode {
    dir_with(
        "C:\\",
        373.3,
        684_231,
        "2026-10-29",
        vec![
            dir_with(
                "Windows",
                92.4,
                231_842,
                "2026-10-27",
                vec![
                    dir_with(
                        "WinSxS",
                        18.2,
                        84_210,
                        "2026-10-20",
                        vec![
                            dir("ManifestCache", 3.4, 12_400, "2026-10-18"),
                            dir("Backup", 2.1, 6_100, "2026-09-30"),
                            fg("[5,214 个文件]", 12.7, 5_214, "2026-10-19"),
                        ],
                    ),
                    dir_with(
                        "System32",
                        9.8,
                        28_342,
                        "2026-10-25",
                        vec![
                            dir_with(
                                "DriverStore",
                                3.3,
                                3_629,
                                "2026-10-11",
                                vec![
                                    fg("[2,180 个文件]", 2.6, 2_180, "2026-10-11"),
                                    dir("FileRepository", 0.7, 1_449, "2026-10-01"),
                                ],
                            ),
                            dir("catroot", 0.9, 3_100, "2026-10-02"),
                            fg("[19,868 个文件]", 5.6, 19_868, "2026-10-25"),
                        ],
                    ),
                    dir_with(
                        "SoftwareDistribution",
                        6.4,
                        9_840,
                        "2026-10-26",
                        vec![dir("Download", 5.9, 8_200, "2026-10-26")],
                    ),
                    dir("Installer", 4.1, 4_120, "2026-08-14"),
                    dir("assembly", 2.9, 7_300, "2026-07-22"),
                    fg("[146,830 个文件]", 48.0, 146_830, "2026-10-27"),
                ],
            ),
            dir_with(
                "Users",
                69.3,
                154_200,
                "2026-10-29",
                vec![
                    dir_with(
                        "Me",
                        69.0,
                        153_100,
                        "2026-10-29",
                        vec![
                            dir_with(
                                "AppData",
                                28.4,
                                91_200,
                                "2026-10-29",
                                vec![
                                    dir_with(
                                        "Local",
                                        24.1,
                                        74_200,
                                        "2026-10-29",
                                        vec![
                                            dir("Temp", 8.2, 14_200, "2026-10-29"),
                                            dir("Packages", 6.9, 38_400, "2026-10-28"),
                                            dir("Microsoft", 4.1, 12_600, "2026-10-28"),
                                            fg("[9,000 个文件]", 4.9, 9_000, "2026-10-29"),
                                        ],
                                    ),
                                    dir("Roaming", 3.2, 12_100, "2026-10-27"),
                                    dir("LocalLow", 1.1, 4_900, "2026-10-20"),
                                ],
                            ),
                            dir_with(
                                "Downloads",
                                18.6,
                                2_240,
                                "2026-10-28",
                                vec![
                                    fg("[1,840 个文件]", 17.9, 1_840, "2026-10-28"),
                                    dir("旧项目备份", 0.7, 400, "2026-09-12"),
                                ],
                            ),
                            dir("Documents", 12.4, 18_600, "2026-10-26"),
                            dir("Videos", 6.8, 320, "2026-10-15"),
                            fg("[38,740 个文件]", 2.9, 38_740, "2026-10-29"),
                        ],
                    ),
                    dir("Public", 0.3, 1_100, "2026-09-05"),
                ],
            ),
            dir("$Recycle.Bin", 38.4, 12_840, "2026-10-28"),
            dir("Windows.old", 28.4, 96_400, "2026-09-02"),
            dir_with(
                "Program Files",
                22.8,
                74_100,
                "2026-10-24",
                vec![
                    dir("Adobe", 8.4, 12_400, "2026-10-12"),
                    dir("Microsoft Office", 4.2, 9_800, "2026-09-20"),
                    dir("JetBrains", 3.1, 16_200, "2026-10-18"),
                    fg("[35,700 个文件]", 7.1, 35_700, "2026-10-24"),
                ],
            ),
            dir("System Volume Information", 22.6, 240, "2026-10-28"),
            dir("Program Files (x86)", 8.6, 42_100, "2026-10-22"),
            dir("ProgramData", 5.2, 18_900, "2026-10-27"),
            fg("[12,481 个文件]", 41.2, 12_481, "2026-10-29"),
            dir("其他文件夹", 44.4, 62_819, "2026-10-20"),
        ],
    )
}

fn flatten(node: &MockNode, parent: Option<u32>, out: &mut Vec<Entry>) -> u32 {
    let idx = out.len() as u32;
    let size = gb_to_bytes(node.gb);
    out.push(Entry {
        // 演示数据用递增 id 保证唯一（真实树里是 NTFS 文件引用号）。
        id: idx as u64 + 1,
        parent,
        name: node.name.to_string(),
        size,
        alloc: (size as f64 * 1.02).round() as u64,
        files: node.files,
        mtime: parse_date(node.time),
        attrs: if node.file_group { 0 } else { attrs::DIR },
    });
    for kid in &node.kids {
        flatten(kid, Some(idx), out);
    }
    idx
}

/// 示例树转成 `model::Tree`。
///
/// 注意：**不调用 `finalize_totals()`** —— 原型数据里的目录 `size` / `files`
/// 本身就是作者给的汇总值（与其子项之和并不自洽），重算会偏离原型显示。
pub fn tree() -> Tree {
    let root = mock_root();
    let mut entries = Vec::new();
    flatten(&root, None, &mut entries);
    let mut tree = Tree {
        entries,
        children: Vec::new(),
        root_label: "C:\\".to_string(),
        summary: summary(),
        pruned: Default::default(),
    };
    tree.build_children();
    tree
}

/// 与示例树配套的扫描摘要（结果态状态栏用）。
pub fn summary() -> ScanSummary {
    ScanSummary {
        mode: ScanMode::Mft,
        elapsed_ms: 2_430,
        files: 684_231,
        dirs: 41_882,
        bytes: gb_to_bytes(373.3),
        alloc: gb_to_bytes(373.3 * 1.02),
        skipped: 18,
        mft_records: Some(1_104_233),
        mft_batches: Some(2_157),
        ..Default::default()
    }
}

/// C: 的总容量（结果态状态栏「已用 / 剩余」用）。
pub fn drive_total_bytes() -> u64 {
    gb_to_bytes(399.0)
}

/// `2026-10-29` → Unix 秒（UTC；解析失败返回 0 = 未知时间）。
///
/// 与 `crate::export::fmt::format_time` 的 UTC 口径一致（Howard Hinnant 公历换算）。
fn parse_date(s: &str) -> i64 {
    let parts: Vec<&str> = s.split('-').collect();
    if parts.len() != 3 {
        return 0;
    }
    let (Ok(y), Ok(m), Ok(d)) = (
        parts[0].parse::<i64>(),
        parts[1].parse::<i64>(),
        parts[2].parse::<i64>(),
    ) else {
        return 0;
    };
    days_from_civil(y, m, d)
}

/// 公历 `YYYY-MM-DD` → 1970-01-01 起的天数（Howard Hinnant `days_from_civil`）。
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400; // [0, 399]
    let mp = if m > 2 { m - 3 } else { m + 9 }; // [0, 11]
    let doy = (153 * mp + 2) / 5 + d - 1; // [0, 365]
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy; // [0, 146096]
    (era * 146_097 + doe - 719_468) * 86_400
}
