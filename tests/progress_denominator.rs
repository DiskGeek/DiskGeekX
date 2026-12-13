//! 目录枚举的进度分母验证（真实目录，默认 `#[ignore]`）。
//!
//! 为什么单独放一个 integration test：
//! - 进度条是否"准确"完全取决于扫描器上报的 `(done, total)` 是否真实；
//! - 小目录会在 `Ctx` 的 10ms 节流窗口内跑完，单元测试里拿不到中间事件；
//! - 所以用**真实大目录**跑一遍，检查每一批进度事件的分母。
//!
//! 运行方式（约 10 秒 × 2）：
//! ```text
//! cargo test --test progress_denominator -- --ignored --nocapture
//! ```

use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use crossbeam_channel::unbounded;
use spacelens::scan::fallback::scan_directory;
use spacelens::scan::{ScanEvent, ScanMode, ScanOptions};

/// 真实大目录：优先用环境变量指定，否则用 `C:\Windows`。
fn real_dir() -> Option<String> {
    if let Ok(dir) = std::env::var("SPACELENS_PROGRESS_DIR") {
        if std::path::Path::new(&dir).is_dir() {
            return Some(dir);
        }
    }
    let win = r"C:\Windows";
    if std::path::Path::new(win).is_dir() {
        Some(win.to_string())
    } else {
        None
    }
}

fn run(target: &str, known_total: Option<u64>) -> Vec<(u64, Option<u64>)> {
    let (tx, rx) = unbounded();
    let cancel = Arc::new(AtomicBool::new(false));
    let opts = ScanOptions {
        target: target.to_string(),
        mode: ScanMode::Directory,
        progress_interval_ms: 20,
        batch_max: 8192,
        known_total,
        keep_metafiles: false,
    };
    scan_directory(&opts, &tx, &cancel).expect("目录枚举不应失败");
    drop(tx);
    rx.into_iter()
        .filter_map(|ev| match ev {
            ScanEvent::Progress {
                entries_done,
                entries_total,
                ..
            } => Some((entries_done, entries_total)),
            _ => None,
        })
        .collect()
}

/// 无历史（首扫）：方案 C —— 千分度分母（`Some(1000)`），比例单调不减、缓升、不假完成。
///
/// 旧实现把分母设成「顶层目录数」（C: 15），93.3% 段会停 14 s；方案 C 用
/// 「时间缓升 + 目录内条目占比」混合，进度条一直在动。
#[test]
#[ignore]
fn real_dir_without_history_blends_and_never_stalls() {
    let Some(dir) = real_dir() else {
        eprintln!("跳过：找不到可用的大目录");
        return;
    };
    eprintln!("目录={dir}");

    let events = run(&dir, None);
    assert!(!events.is_empty(), "应有进度事件");
    let body = &events[..events.len() - 1];
    eprintln!("事件数={} 前若干={:?}", events.len(), &body[..body.len().min(6)]);

    for (done, total) in body {
        assert_eq!(
            *total,
            Some(1000),
            "首扫应为千分度分母（方案 C），实际 done={done} total={total:?}"
        );
        assert!(*done <= 980, "扫描中比例不得超过 0.98：{done}‰");
    }
    for w in body.windows(2) {
        assert!(w[0].0 <= w[1].0, "首扫比例必须单调不减（不得回退）");
    }
    let (last_done, last_total) = events[events.len() - 1];
    assert_eq!(last_total, Some(last_done), "最后一条应为 100%（真实分母）");
    assert!(last_done > 1000, "完成态分母应是真实条目数");

    // 关键：不再有长静默（旧实现在 93.3% 停 14 s）。
    // 注意：档位数与「顶层目录数」强相关（C:\Windows 有 81 个顶层目录，每步 12.3‰，
    // 天然比 C: 全盘的 15 个目录少）；≥40 档的硬指标由单元测试里的 C: 全盘 trace 回放覆盖，
    // 这里只要求"确实在动 + 档位明显多于旧实现"。
    let mut levels: Vec<u64> = body.iter().map(|(d, _)| *d).collect();
    levels.sort_unstable();
    levels.dedup();
    eprintln!("唯一档位数={} 最大={}‰", levels.len(), levels.last().unwrap());
    assert!(
        levels.len() >= 8,
        "首扫唯一百分比档位应明显多于旧实现（6），实际 {}",
        levels.len()
    );

    // 相邻"可见变化"仍要看后半程有没有停滞：旧实现后半程恒为 933‰。
    let half = body.len() / 2;
    let late_levels: Vec<u64> = body[half..].iter().map(|(d, _)| *d).collect();
    let mut late = late_levels;
    late.sort_unstable();
    late.dedup();
    eprintln!("后半程唯一档位数={}", late.len());
    assert!(
        late.len() >= 3,
        "后半程应仍在推进（旧实现在 93.3% 停滞），实际 {:?}",
        late
    );
}

/// 有历史：分母 = 上次条目总数（a 方案），进度按已建条目数推进。
#[test]
#[ignore]
fn real_dir_with_history_uses_known_total_denominator() {
    let Some(dir) = real_dir() else {
        eprintln!("跳过：找不到可用的大目录");
        return;
    };
    // 先跑一遍拿到真实条目数（模拟"上次扫描"的结果）。
    let first = run(&dir, None);
    let entries = first.last().map(|(d, _)| *d).unwrap_or(0);
    assert!(entries > 1000, "真实目录条目数应远大于 1000，实际 {entries}");
    eprintln!("首次扫描条目数={entries}");

    let events = run(&dir, Some(entries));
    assert!(events.len() > 3, "应有多次进度事件，实际 {}", events.len());
    let body = &events[..events.len() - 1];
    eprintln!("事件数={} 前若干={:?}", events.len(), &body[..body.len().min(6)]);

    for (done, total) in body {
        assert_eq!(*total, Some(entries), "有历史时分母应是历史条目数");
        assert!(*done <= entries + 16, "进度不应明显超过分母：done={done}");
    }
    for w in body.windows(2) {
        assert!(w[0].0 <= w[1].0, "进度必须单调不减");
    }
    let (last_done, last_total) = events[events.len() - 1];
    assert_eq!(last_total, Some(last_done), "最后一条应为 100%");
    // 关键：最后一格的百分比应接近 100%，而不是像"固定 30%"那样停在中途。
    let ratio = last_done as f64 / last_total.unwrap_or(1) as f64;
    assert!((ratio - 1.0).abs() < 1e-9, "收尾比例应为 1.0，实际 {ratio}");
}