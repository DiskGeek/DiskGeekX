#![cfg(windows)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "dgx-cli-{}-{stamp}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&root).unwrap();
        fs::create_dir(root.join("中文 样本")).unwrap();
        fs::write(root.join("中文 样本").join(" 文件.txt"), b"content").unwrap();
        Self(root)
    }

    fn run(&self, args: &[&str]) -> i32 {
        Command::new(env!("CARGO_BIN_EXE_DiskGeekX"))
            .current_dir(&self.0)
            .env("TEMP", &self.0)
            .env("TMP", &self.0)
            .args(args)
            .status()
            .expect("start DiskGeekX CLI")
            .code()
            .expect("DiskGeekX CLI exit code")
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn conflicting_outputs_fail_before_creating_or_touching_outputs() {
    let f = Fixture::new();
    let sentinel = f.0.join("result.csv");
    fs::write(&sentinel, b"existing CSV").unwrap();
    for args in [
        vec!["中文 样本", "result.csv", "--report", "result.csv"],
        vec!["中文 样本", "result.csv", "--report", r"unused\..\RESULT.CSV"],
        vec!["中文 样本", "implicit.JSON"],
        vec!["中文 样本", "result.csv", "--json", "result.json"],
        vec!["中文 样本", "result.csv", "--progress-trace", "result.csv"],
        vec!["中文 样本", "result.csv", "--csv", "result.csv"],
    ] {
        assert_eq!(f.run(&args), 2, "{args:?}");
        let error = fs::read_to_string(f.0.join("spacelens-cli-error.txt")).unwrap();
        assert!(error.contains("输出路径冲突"), "{error}");
        assert_eq!(fs::read(&sentinel).unwrap(), b"existing CSV");
        for path in ["implicit.JSON", "result.json", "unused"] {
            assert!(!f.0.join(path).exists(), "unexpected output: {path}");
        }
    }
}

#[test]
fn output_aliases_are_rejected_without_writing() {
    let f = Fixture::new();
    let result = f.0.join("result.csv");
    fs::write(&result, b"existing CSV").unwrap();
    fs::hard_link(&result, f.0.join("alias.json")).unwrap();
    assert_eq!(f.run(&["中文 样本", "result.csv", "--report", "alias.json"]), 2);
    assert_eq!(fs::read(&result).unwrap(), b"existing CSV");

    let folder = f.0.join("outputs");
    fs::create_dir(&folder).unwrap();
    let junction = f.0.join("junction");
    let status = Command::new("cmd.exe")
        .args(["/d", "/c", "mklink", "/J"])
        .arg(&junction)
        .arg(&folder)
        .output()
        .expect("run mklink")
        .status;
    if status.success() {
        assert_eq!(f.run(&["中文 样本", r"outputs\new.csv", "--report", r"junction\new.csv"]), 2);
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 0);
    }
}

#[test]
fn separate_outputs_can_use_the_old_temp_name() {
    let f = Fixture::new();
    fs::write(f.0.join("out.csv.tmp"), b"existing temp-like file").unwrap();
    assert_eq!(f.run(&["中文 样本", "out.csv", "--mode", "dir"]), 0);
    assert_eq!(fs::read(f.0.join("out.csv.tmp")).unwrap(), b"existing temp-like file");
    // Legacy JSON is written before the CSV; the CSV writer must not consume it as its temp file.
    assert_eq!(f.run(&["中文 样本", "out.csv", "--mode", "dir", "--json", "out.csv.tmp"]), 0);
    let legacy: serde_json::Value =
        serde_json::from_slice(&fs::read(f.0.join("out.csv.tmp")).unwrap()).unwrap();
    assert_eq!(legacy["outcome"], "done");
    assert_eq!(f.run(&["中文 样本", "named.json", "--mode", "dir", "--report", "separate.json"]), 0);
    assert!(fs::read_to_string(f.0.join("named.json")).unwrap().contains("path_abs,reclaim_class"));
    assert!(f.0.join("separate.json").is_file());
}

#[test]
fn relative_target_yields_absolute_paths_and_distinct_outputs() {
    let f = Fixture::new();
    assert_eq!(f.run(&[r".\中文 样本", "out.csv", "--mode", "dir"]), 0);
    let csv = fs::read_to_string(f.0.join("out.csv")).unwrap();
    let report: serde_json::Value =
        serde_json::from_slice(&fs::read(f.0.join("out.json")).unwrap()).unwrap();
    assert_eq!(report["target"], r".\中文 样本");
    assert_eq!(report["status"], "ok");
    assert_eq!(report["csv"]["rows"], 2);
    assert_eq!(report["csv"]["bytes"], csv.len());
    let target = report["target_abs"].as_str().unwrap();
    assert!(Path::new(target).is_absolute());
    assert_eq!(
        fs::canonicalize(target).unwrap(),
        fs::canonicalize(f.0.join("中文 样本")).unwrap()
    );
    let expected = format!("{target}\\ 文件.txt");
    assert!(
        csv.lines().any(|row| row.split(',').nth(8) == Some(expected.as_str())),
        "{csv}"
    );
}
