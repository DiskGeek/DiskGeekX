//! 面向 AI Agent 的机器可读报告与自描述契约。
//!
//! 背景：Agent 无法从 GUI 子系统程序的 stdout 读到任何东西（实测恒为空），
//! 因此「扫描完成」这件事必须靠 **文件 + 退出码** 传达。本模块负责两件事：
//!
//! 1. [`AgentReport`]：一次扫描的完整结果快照（成功/失败/取消都写），
//!    额外给出 `is_admin`、`warnings` 与 `csv` 元信息，让调用方判断
//!    「这次结果可不可信、全不全」。
//! 2. [`write_contract`]：自描述契约（用法、退出码、列定义、schema 版本），
//!    调用方读一次即可，不必猜文档。
//!
//! 此模块以同目录独占临时文件 + rename **原子写出**：即便调用方没有正确等待
//! （PowerShell `&` 调 GUI 子系统程序会立即返回），也不会读到半截 JSON。

use std::io;
use std::path::Path;

use crate::scan::ScanMode;

/// 报告 schema 版本。字段语义变化时递增。
pub const REPORT_SCHEMA: &str = "spacelens.agent-report/1";
/// CSV schema 版本（CLI 十列变体）。
pub const CSV_SCHEMA: &str = "spacelens.csv/2";
/// 旧版 CSV schema（八列，`--csv` 兼容路径）。
pub const CSV_SCHEMA_LEGACY: &str = "spacelens.csv/1";
/// 契约 schema 版本。
pub const CONTRACT_SCHEMA: &str = "spacelens.contract/1";

/// CSV 元信息，供调用方核对「报告说的行数」与「文件实际内容」。
#[derive(Debug, Clone, serde::Serialize)]
pub struct CsvInfo {
    pub schema: &'static str,
    pub path: String,
    pub rows: usize,
    pub bytes: u64,
    pub columns: Vec<&'static str>,
}

/// 一次扫描的机器可读结果。
#[derive(Debug, Clone, serde::Serialize)]
pub struct AgentReport {
    pub schema: &'static str,
    pub tool_version: &'static str,
    pub status: String,
    pub exit_code: i32,
    pub error: Option<String>,
    pub error_kind: Option<String>,
    pub target: String,
    pub target_abs: String,
    pub mode_requested: String,
    pub mode_actual: String,
    pub fallback_reason: Option<String>,
    pub is_admin: bool,
    pub elapsed_ms: u64,
    pub files: u64,
    pub dirs: u64,
    pub bytes: u64,
    pub alloc: u64,
    pub skipped: u64,
    pub csv: Option<CsvInfo>,
    pub warnings: Vec<String>,
}

impl AgentReport {
    /// 空报告骨架（字段在扫描过程中逐步填充）。
    pub fn new(target: &str, requested: ScanMode) -> io::Result<Self> {
        Ok(Self {
            schema: REPORT_SCHEMA,
            tool_version: env!("CARGO_PKG_VERSION"),
            status: "error".to_string(),
            exit_code: 1,
            error: None,
            error_kind: None,
            target: target.to_string(),
            target_abs: target_abs(target)?,
            mode_requested: mode_str(requested).to_string(),
            mode_actual: mode_str(requested).to_string(),
            fallback_reason: None,
            is_admin: is_admin(),
            elapsed_ms: 0,
            files: 0,
            dirs: 0,
            bytes: 0,
            alloc: 0,
            skipped: 0,
            csv: None,
            warnings: Vec::new(),
        })
    }
}

/// `ScanMode` → 稳定的机器字符串（**不要**用 UI 展示文案，会被本地化）。
pub fn mode_str(m: ScanMode) -> &'static str {
    match m {
        ScanMode::Mft => "mft",
        ScanMode::Directory => "dir",
        ScanMode::Auto => "auto",
    }
}

/// 把扫描目标变成绝对路径，不要求目标存在，也不解析 symlink。
/// 保留 CLI 的特殊语义：裸盘符 `C:` 指卷根，不指 C 盘当前工作目录。
pub fn target_abs(target: &str) -> io::Result<String> {
    let t = target.as_bytes();
    if matches!(t, [letter, b':'] | [letter, b':', b'\\' | b'/'] if letter.is_ascii_alphabetic()) {
        return Ok(format!("{}:\\", t[0].to_ascii_uppercase() as char));
    }
    std::path::absolute(target).map(|p| p.to_string_lossy().into_owned())
}

/// 生成给调用方看的 warnings（`[]` 表示这次结果完整可信）。
///
/// 参数刻意做成纯值，便于单测：
/// - `is_admin`：当前进程是否提权
/// - `requested` / `actual`：请求模式与真正走的模式
/// - `skipped`：目录模式为跳过的文件系统项；MFT 模式为跳过的记录（含正常的未使用记录）
pub fn warnings_for(
    is_admin: bool,
    requested: ScanMode,
    actual: ScanMode,
    skipped: u64,
) -> Vec<String> {
    let mut out = Vec::new();
    if !is_admin && requested == ScanMode::Auto && actual == ScanMode::Directory {
        out.push(
            "非管理员：已回退到目录枚举（较慢，可能漏掉无权限目录；提权后可用 MFT 快扫）"
                .to_string(),
        );
    }
    if skipped > 0 {
        let n = thousands(skipped);
        out.push(match actual {
            ScanMode::Mft => format!(
                "跳过 {n} 条 MFT 记录（可能包含未使用、不可读或无法解析的记录）；若有有效记录被跳过，结果可能不完整"
            ),
            _ => format!("跳过 {n} 个文件系统项（例如无权限或读取失败）；结果可能不完整"),
        });
    }
    out
}

/// 千分位分隔（只用半角逗号，不依赖 locale）。
pub fn thousands(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    let bytes = s.as_bytes();
    for (i, b) in bytes.iter().enumerate() {
        if i > 0 && (bytes.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(*b as char);
    }
    out
}

/// 先写同目录的独占临时文件，再一次性 rename 替换目标。
/// 不使用固定 `<path>.tmp`，避免碰到另一个输出、已有文件或并发调用。
pub fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    use std::io::Write;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT: AtomicU64 = AtomicU64::new(0);
    let dir = path.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new("."));
    std::fs::create_dir_all(dir)?;
    loop {
        let seq = NEXT.fetch_add(1, Ordering::Relaxed);
        let tmp = dir.join(format!(".diskgeekx-{}-{seq}.tmp", std::process::id()));
        if path.file_name().is_some_and(|name| name.eq_ignore_ascii_case(tmp.file_name().unwrap())) {
            continue;
        }
        let mut file = match std::fs::File::create_new(&tmp) {
            Ok(file) => file,
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        };
        let written = file.write_all(bytes);
        drop(file);
        let result = written.and_then(|()| std::fs::rename(&tmp, path));
        if result.is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
        return result;
    }
}

/// 原子写一份 JSON 报告。
pub fn write_report(path: &Path, report: &AgentReport) -> io::Result<()> {
    let s = serde_json::to_string_pretty(report)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    write_atomic(path, s.as_bytes())
}

/// 默认 Agent 报告路径：将 10 列 CSV 的扩展名换成 `.json`。
pub fn default_report_path(csv: &Path) -> std::path::PathBuf {
    let mut p = csv.to_path_buf();
    p.set_extension("json");
    p
}

/// 自描述契约：调用方读一次就知道怎么调、退出码含义、CSV 有哪些列。
pub fn contract() -> serde_json::Value {
    serde_json::json!({
        "schema": CONTRACT_SCHEMA,
        "tool_version": env!("CARGO_PKG_VERSION"),
        "usage": {
            "positional": ["<TARGET>", "<OUT.csv>"],
            "options": {
                "--scan <TARGET>": "扫描目标（分区 C: 或目录），与第 1 个位置参数等价",
                "--out <OUT.csv>": "输出 10 列 CSV，与第 2 个位置参数等价",
                "--csv <OUT.csv>": "输出旧版 8 列 CSV",
                "--report <PATH>": "报告 JSON 路径；默认将 --out 的扩展名替换为 .json，须与所有其他输出不同",
                "--top <N>": "按 size 降序只输出前 N 行（用于控制调用方上下文）",
                "--mode <mft|dir|auto>": "扫描模式，默认 auto",
                "--json <PATH>": "兼容旧写法：输出旧版 CliReport（字段名不同，勿与新报告混用）",
                "--progress-trace <PATH>": "诊断用：进度事件 TSV",
                "--include-metafiles": "保留 NTFS 元文件（默认剔除）",
                "--print-contract <PATH>": "只写本契约，不扫描",
                "--": "其后全部视为位置参数（支持以 - 开头的路径）"
            }
        },
        "exit_codes": {
            "0": "成功（skipped > 0 时仍为 0，但要读 warnings）",
            "1": "运行期错误（目标不存在/不是目录/权限不足/写盘失败）",
            "2": "参数错误",
            "3": "被取消"
        },
        "csv": {
            "schema": CSV_SCHEMA,
            "columns": ["id","parent","name","size","alloc","files","mtime","attrs","path_abs","reclaim_class"],
            "encoding": "UTF-8 with BOM",
            "line_ending": "CRLF",
            "note": "name 为相对路径（根为空串）；path_abs 为绝对路径；reclaim_class 只给事实分类，不建议删除"
        },
        "report_schema": REPORT_SCHEMA,
        "modes": ["mft", "dir", "auto"],
        "notes": [
            "本程序为 GUI 子系统：PowerShell 的 & 调用不会等待，请用 cmd /c 或 Start-Process -Wait",
            "CSV、Agent 报告和契约使用临时文件 + rename；仍应等待进程退出后再消费输出",
            "本工具只读扫描；不提供任何删除/清理能力"
        ]
    })
}

/// 原子写契约文件。
pub fn write_contract(path: &Path) -> io::Result<()> {
    let s = serde_json::to_string_pretty(&contract())
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    write_atomic(path, s.as_bytes())
}

/// 当前进程是否提权（与 GUI 状态栏徽标同源逻辑，不做静默提权）。
#[cfg(windows)]
pub fn is_admin() -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY};
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    unsafe {
        let mut token: HANDLE = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return false;
        }
        let mut elevation = TOKEN_ELEVATION { TokenIsElevated: 0 };
        let mut ret_len: u32 = 0;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            &mut elevation as *mut _ as *mut std::ffi::c_void,
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut ret_len,
        );
        CloseHandle(token);
        ok != 0 && elevation.TokenIsElevated != 0
    }
}

#[cfg(not(windows))]
pub fn is_admin() -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn target_abs_normalizes_drive() {
        assert_eq!(target_abs("C:").unwrap(), "C:\\");
        assert_eq!(target_abs("c:\\").unwrap(), "C:\\");
        assert_eq!(target_abs("c:/").unwrap(), "C:\\");
        assert!(target_abs("").is_err());
        let path = target_abs("nonexistent-fixture-path").unwrap();
        assert!(Path::new(&path).is_absolute());
    }

    #[test]
    fn thousands_groups_digits() {
        assert_eq!(thousands(0), "0");
        assert_eq!(thousands(999), "999");
        assert_eq!(thousands(1000), "1,000");
        assert_eq!(thousands(144), "144");
        assert_eq!(thousands(1234567), "1,234,567");
    }

    #[test]
    fn warnings_clean_run_is_empty() {
        let w = warnings_for(true, ScanMode::Auto, ScanMode::Mft, 0);
        assert!(w.is_empty(), "干净运行不应有 warning：{w:?}");
    }

    #[test]
    fn warnings_nonadmin_fallback() {
        let w = warnings_for(false, ScanMode::Auto, ScanMode::Directory, 0);
        assert_eq!(w.len(), 1);
        assert!(w[0].contains("非管理员"), "{w:?}");
        // 用户显式要求 dir 时不应提示「回退」
        let w2 = warnings_for(false, ScanMode::Directory, ScanMode::Directory, 0);
        assert!(w2.is_empty(), "显式 dir 不叫回退：{w2:?}");
    }

    #[test]
    fn warnings_distinguish_mft_records_from_directory_entries() {
        let w = warnings_for(true, ScanMode::Auto, ScanMode::Mft, 1712);
        assert_eq!(w.len(), 1);
        assert!(w[0].contains("1,712"), "需要千分位：{w:?}");
        assert!(w[0].contains("条 MFT 记录"), "{w:?}");
        assert!(!w[0].contains("个目录"), "{w:?}");
        let dir = warnings_for(true, ScanMode::Directory, ScanMode::Directory, 1);
        assert!(dir[0].contains("1 个文件系统项"), "{dir:?}");
    }

    #[test]
    fn report_serializes_expected_fields() {
        let mut r = AgentReport::new("C:", ScanMode::Auto).unwrap();
        r.status = "ok".into();
        r.exit_code = 0;
        r.mode_actual = mode_str(ScanMode::Directory).into();
        r.csv = Some(CsvInfo {
            schema: CSV_SCHEMA,
            path: "out.csv".into(),
            rows: 3,
            bytes: 100,
            columns: vec!["id", "parent"],
        });
        let v: serde_json::Value = serde_json::to_value(&r).expect("序列化失败");
        assert_eq!(v["schema"], REPORT_SCHEMA);
        assert_eq!(v["status"], "ok");
        assert_eq!(v["exit_code"], 0);
        assert_eq!(v["csv"]["schema"], CSV_SCHEMA);
        assert_eq!(v["csv"]["rows"], 3);
        assert!(v["tool_version"].is_string());
        assert!(v["warnings"].is_array());
        assert_eq!(v["target_abs"], "C:\\");
    }

    #[test]
    fn write_report_atomic_replaces_existing() {
        let dir = std::env::temp_dir().join("spacelens-report-test");
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("r.json");
        let mut a = AgentReport::new("C:", ScanMode::Auto).unwrap();
        a.status = "ok".into();
        write_report(&path, &a).expect("首次写失败");
        let mut b = AgentReport::new("C:", ScanMode::Auto).unwrap();
        b.status = "cancelled".into();
        write_report(&path, &b).expect("覆盖写失败");
        let s = std::fs::read_to_string(&path).expect("读回失败");
        assert!(s.contains("\"cancelled\""), "应被新内容覆盖");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1, "不得残留临时文件");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn contract_contains_exit_codes() {
        let c = contract();
        assert_eq!(c["schema"], CONTRACT_SCHEMA);
        for code in ["0", "1", "2", "3"] {
            assert!(c["exit_codes"][code].is_string(), "缺退出码 {code}");
        }
        assert_eq!(c["csv"]["columns"].as_array().map(|a| a.len()), Some(10));
        assert_eq!(c["report_schema"], REPORT_SCHEMA);
    }

    #[test]
    fn default_report_path_swaps_extension() {
        let p = default_report_path(Path::new("D:\\out\\result.csv"));
        assert_eq!(p, Path::new("D:\\out\\result.json"));
    }
}