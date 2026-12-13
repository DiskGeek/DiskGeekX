//! A7 取消扫描验收夹具（qa-verifier 所有）。
//!
//! 只测**引擎侧**的取消响应：从调用 `ScanHandle::cancel()` 到收到终止事件（`Cancelled` /
//! `Done` / `Error`）的延迟，以及 `Cancelled{partial}` 是否带回了已完成的部分结果。
//!
//! **不测**（属 GUI 人工项，见 `docs/acceptance-report.md` §A7）：
//! 按钮状态复位、「停止」禁用、「已停止（部分结果）」状态栏文案、部分结果在表格里可浏览。
//!
//! 产出 `<SPACELENS_A7_DIR>/cancel-result.json>`，由 `scripts/a7-cancel.ps1` 汇总判定。
//! 未设置该环境变量时直接返回（不干扰 `cargo test` 全量跑）。

use std::time::{Duration, Instant};

use spacelens::scan::{start, ScanEvent, ScanMode, ScanOptions};

fn out_dir() -> Option<std::path::PathBuf> {
    match std::env::var("SPACELENS_A7_DIR") {
        Ok(d) if !d.trim().is_empty() => Some(std::path::PathBuf::from(d)),
        _ => None,
    }
}

/// 对单个目标做一次「启动 → 收到首个进度事件即取消 → 计时」。
/// 返回 (是否观察到 Cancelled, 延迟 ms, 详情)。
fn try_cancel(target: &str) -> (bool, u64, serde_json::Value) {
    let handle = start(ScanOptions {
        target: target.to_string(),
        mode: ScanMode::Directory,
        progress_interval_ms: 10, // 尽快拿到进度事件，便于在扫描早期取消
        batch_max: 8192,
        known_total: None,
        keep_metafiles: false,
    });

    let mut cancel_sent_at: Option<Instant> = None;
    let mut first_progress_at: Option<Instant> = None;
    let terminal: String;
    let mut partial_present = false;
    let mut partial_entries = 0u64;
    let mut partial_files = 0u64;
    let mut entries_seen_at_cancel = 0u64;
    let deadline = Instant::now() + Duration::from_secs(120);

    loop {
        if Instant::now() > deadline {
            terminal = "Timeout".into();
            break;
        }
        match handle.events.recv_timeout(Duration::from_millis(5)) {
            Ok(ScanEvent::Started { .. }) => {}
            Ok(ScanEvent::Progress { entries_done, .. }) => {
                if first_progress_at.is_none() {
                    first_progress_at = Some(Instant::now());
                }
                if cancel_sent_at.is_none() {
                    entries_seen_at_cancel = entries_done;
                    handle.cancel();
                    cancel_sent_at = Some(Instant::now());
                }
            }
            Ok(ScanEvent::Batch { nodes, .. }) => {
                if cancel_sent_at.is_none() {
                    entries_seen_at_cancel = nodes.len() as u64;
                    handle.cancel();
                    cancel_sent_at = Some(Instant::now());
                }
            }
            Ok(ScanEvent::Done { tree, .. }) => {
                terminal = "Done".into();
                partial_present = true;
                partial_entries = tree.entries.len() as u64;
                partial_files = tree.entries.first().map(|e| e.files).unwrap_or(0);
                break;
            }
            Ok(ScanEvent::Cancelled { partial }) => {
                terminal = "Cancelled".into();
                if let Some(t) = partial {
                    partial_present = true;
                    partial_entries = t.entries.len() as u64;
                    partial_files = t.entries.first().map(|e| e.files).unwrap_or(0);
                }
                break;
            }
            Ok(ScanEvent::Error { message, .. }) => {
                terminal = format!("Error: {message}");
                break;
            }
            Err(crossbeam_channel::RecvTimeoutError::Timeout) => continue,
            Err(crossbeam_channel::RecvTimeoutError::Disconnected) => {
                terminal = "ChannelClosed".into();
                break;
            }
        }
    }

    let latency_ms = cancel_sent_at
        .map(|t| t.elapsed().as_millis() as u64)
        .unwrap_or(0);
    let observed_cancel = terminal == "Cancelled";

    let detail = serde_json::json!({
        "target": target,
        "terminal": terminal,
        "cancel_issued": cancel_sent_at.is_some(),
        "entries_seen_at_cancel": entries_seen_at_cancel,
        "latency_ms": latency_ms,
        "partial_present": partial_present,
        "partial_entries": partial_entries,
        "partial_root_files": partial_files,
        "first_progress_after_ms": first_progress_at
            .zip(cancel_sent_at)
            .map(|(p, c)| if c >= p { (c - p).as_millis() as u64 } else { 0 }),
    });

    (observed_cancel, latency_ms, detail)
}

#[test]
fn a7_cancel_latency() {
    let dir = match out_dir() {
        Some(d) => d,
        None => {
            println!("[a7] 未设置 SPACELENS_A7_DIR，跳过（设置该环境变量后运行）");
            return;
        }
    };
    std::fs::create_dir_all(&dir).expect("创建输出目录");

    // 目标顺序：环境变量覆盖 → C:\Windows（文件多，扫描耗时可观测）→ 系统盘根目录
    let mut targets: Vec<String> = Vec::new();
    if let Ok(t) = std::env::var("SPACELENS_A7_TARGET") {
        if !t.trim().is_empty() {
            targets.push(t);
        }
    }
    targets.push("C:\\Windows".to_string());
    let system_root = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".to_string());
    targets.push(format!("{system_root}\\"));

    let mut attempts: Vec<serde_json::Value> = Vec::new();
    let mut best: Option<serde_json::Value> = None;

    for t in &targets {
        if !std::path::Path::new(t).exists() {
            attempts.push(serde_json::json!({ "target": t, "skipped": "目标不存在" }));
            continue;
        }
        let (observed, _latency, detail) = try_cancel(t);
        attempts.push(detail.clone());
        if observed {
            best = Some(detail);
            break; // 拿到一次真实 Cancelled 就够了
        }
    }

    let result = serde_json::json!({
        "schema": "spacelens.a7-cancel/1",
        "generated_at": std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0),
        "note": "只测引擎取消延迟；GUI 按钮状态/状态栏文案/部分结果可浏览属人工项",
        "attempts": attempts,
        "best": best,
    });
    let path = dir.join("cancel-result.json");
    std::fs::write(&path, serde_json::to_string_pretty(&result).unwrap()).expect("写结果");
    println!("[a7] 结果：{}", path.display());
}
