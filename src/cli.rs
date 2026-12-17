//! 命令行入口：既服务自动化脚本，也服务 AI Agent 调用（v0.3.0 起）。
//!
//! 用法（两种等价写法）：
//! ```text
//! DiskGeekX.exe <TARGET> <OUT.csv>                 # Agent 首选：位置参数
//! DiskGeekX.exe --scan <TARGET> --out <OUT.csv>    # 等价长选项
//! DiskGeekX.exe --scan <T> --csv <OUT.csv>         # 兼容旧写法（8 列 CSV）
//! DiskGeekX.exe --print-contract <OUT.json>        # 只输出自描述契约，不扫描
//! DiskGeekX.exe --check-update <OUT.json>          # 检查更新（写 JSON，不启动 GUI）
//! ```
//!
//! 退出码：`0` 成功；`1` 运行期错误；`2` 参数错误；`3` 被取消。
//!
//! 因 Release 构建为 GUI 子系统（无控制台），本模块**不写 stdout**，
//! 一切结果通过输出文件（CSV + 报告 JSON）与退出码传达。
//!
//! **有任意参数即进入 CLI 模式**，只有零参数才启动 GUI —— 否则
//! `DiskGeekX.exe --c: -d:\r.csv` 这类调用会弹出窗口并挂住调用方（实测事故）。

use std::path::{Path, PathBuf};

use crate::scan::{self, ScanEvent, ScanMode, ScanOptions};

/// 解析到的 CLI 参数。
#[derive(Debug, Clone)]
pub struct CliArgs {
    pub target: String,
    pub mode: ScanMode,
    /// 旧版报告（`CliReport`，字段名与 agent 报告不同）。保留以兼容自动化脚本。
    pub json_out: Option<PathBuf>,
    /// 旧版 8 列 CSV（`--csv`）。现有自动化脚本依赖此格式，不得改变。
    pub csv_out: Option<PathBuf>,
    /// Agent 版 10 列 CSV（`--out` 或第 2 个位置参数）。
    pub csv_v2_out: Option<PathBuf>,
    /// Agent 报告 JSON；不给时默认与 CSV 同名 `.json`。
    pub report_out: Option<PathBuf>,
    /// 只输出前 N 行（按 size 降序），用于控制调用方上下文。
    pub top: Option<usize>,
    /// 只写自描述契约，不扫描。
    pub print_contract: Option<PathBuf>,
    /// 诊断用：把每个进度事件写成 TSV（`elapsed_ms<TAB>done<TAB>total<TAB>items`）。
    pub progress_trace: Option<PathBuf>,
    /// 对照核验用：保留 NTFS 元文件（`$MFT` 等）。默认剔除，不计入总量。
    pub include_metafiles: bool,
}

fn parse_mode(s: &str) -> Option<ScanMode> {
    match s.to_ascii_lowercase().as_str() {
        "mft" => Some(ScanMode::Mft),
        "dir" | "directory" => Some(ScanMode::Directory),
        "auto" => Some(ScanMode::Auto),
        _ => None,
    }
}

/// 判断参数是否其实是「被误当成选项的路径」，例如 `-d:\out\r.csv`。
///
/// 支持用户直觉写法：`-` 后紧跟盘符 `X:` 的一律当作路径（去掉前导 `-`）。
/// 这样 `DiskGeekX.exe --c: -d:\out\r.csv` 不会报未知参数。
fn strip_leading_dash_path(a: &str) -> Option<String> {
    let rest = a.strip_prefix('-')?;
    let b: Vec<char> = rest.chars().collect();
    if b.len() >= 2 && b[1] == ':' && b[0].is_ascii_alphabetic() {
        Some(rest.to_string())
    } else {
        None
    }
}

fn set_once(slot: &mut Option<String>, v: String, what: &str) -> Result<(), String> {
    match slot {
        Some(old) if old != &v => Err(format!(
            "{what}冲突：「{old}」与「{v}」不一致，只保留一个"
        )),
        _ => {
            *slot = Some(v);
            Ok(())
        }
    }
}

fn set_path_once(
    slot: &mut Option<PathBuf>,
    v: PathBuf,
    what: &str,
) -> Result<(), String> {
    match slot {
        Some(old) if old != &v => Err(format!(
            "{what} 冲突：「{}」与「{}」，只保留一个",
            old.display(),
            v.display()
        )),
        _ => {
            *slot = Some(v);
            Ok(())
        }
    }
}

/// 把「位置参数给的第 2 个路径」落实为 10 列 CSV 输出，并检查与 `--out`/`--csv` 的冲突。
fn assign_v2_output(
    csv_v2_out: &mut Option<PathBuf>,
    csv_out: &mut Option<PathBuf>,
    out_path: PathBuf,
) -> Result<(), String> {
    if let Some(existing) = csv_v2_out.as_ref() {
        if existing != &out_path {
            return Err(format!(
                "输出 CSV 冲突：位置参数给了「{}」，--out 给了「{}」，只保留一个",
                out_path.display(),
                existing.display()
            ));
        }
    }
    if let Some(existing) = csv_out.as_ref() {
        if existing != &out_path {
            return Err(format!(
                "输出 CSV 冲突：位置参数给了「{}」，--csv 给了「{}」，只保留一个",
                out_path.display(),
                existing.display()
            ));
        }
    }
    *csv_v2_out = Some(out_path);
    Ok(())
}

/// 解析参数。**空参数返回 `Ok(None)`（走 GUI）**；有任何参数都按 CLI 处理。
///
/// 语法：`<TARGET> <OUT.csv>` 或 `--scan <TARGET> --out <OUT.csv>`；
/// `--csv` 保留旧 8 列语义；`--print-contract` 不需要 target。
pub fn parse_args(argv: Vec<String>) -> Result<Option<CliArgs>, String> {
    if argv.is_empty() {
        return Ok(None);
    }
    let mut it = argv.into_iter().peekable();
    let mut target: Option<String> = None;
    let mut mode = ScanMode::Auto;
    let mut json_out: Option<PathBuf> = None;
    let mut csv_out: Option<PathBuf> = None;
    let mut csv_v2_out: Option<PathBuf> = None;
    let mut report_out: Option<PathBuf> = None;
    let mut top: Option<usize> = None;
    let mut print_contract: Option<PathBuf> = None;
    let mut progress_trace: Option<PathBuf> = None;
    let mut include_metafiles = false;
    let mut positionals: Vec<String> = Vec::new();
    let mut positional_only = false;

    while let Some(a) = it.next() {
        if positional_only {
            positionals.push(a);
            continue;
        }
        if a == "--" {
            positional_only = true;
            continue;
        }
        if let Some(rest) = a.strip_prefix("--") {
            // 用户直觉写法 `--c:`：盘符误加了 `--`，按位置参数（目标）处理。
            {
                let b: Vec<char> = rest.chars().collect();
                if (b.len() == 2 && b[1] == ':' && b[0].is_ascii_alphabetic())
                    || (b.len() == 3
                        && b[1] == ':'
                        && (b[2] == '\\' || b[2] == '/')
                        && b[0].is_ascii_alphabetic())
                {
                    positionals.push(rest.to_string());
                    continue;
                }
            }
            let (name, inline) = match rest.split_once('=') {
                Some((n, v)) => (n.to_string(), Some(v.to_string())),
                None => (rest.to_string(), None),
            };
            // 统一取值：支持 `--opt value` 与 `--opt=value`。
            let take = |it: &mut std::iter::Peekable<std::vec::IntoIter<String>>| -> Result<String, String> {
                if let Some(v) = inline.clone() {
                    return Ok(v);
                }
                it.next().ok_or_else(|| format!("--{name} 需要一个参数"))
            };
            match name.as_str() {
                "scan" => {
                    let v = take(&mut it)?;
                    set_once(&mut target, v, "扫描目标")?;
                }
                "mode" => {
                    let v = take(&mut it)?;
                    mode = parse_mode(&v).ok_or_else(|| format!("未知模式：{v}"))?;
                }
                "json" => json_out = Some(PathBuf::from(take(&mut it)?)),
                "csv" => csv_out = Some(PathBuf::from(take(&mut it)?)),
                "out" => {
                    let v = PathBuf::from(take(&mut it)?);
                    set_path_once(&mut csv_v2_out, v, "输出 CSV")?;
                }
                "report" => report_out = Some(PathBuf::from(take(&mut it)?)),
                "top" => {
                    let v = take(&mut it)?;
                    let n: usize = v
                        .parse()
                        .map_err(|_| format!("--top 需要正整数，收到「{v}」"))?;
                    if n == 0 {
                        return Err("--top 必须大于 0".to_string());
                    }
                    top = Some(n);
                }
                "print-contract" => print_contract = Some(PathBuf::from(take(&mut it)?)),
                "progress-trace" => progress_trace = Some(PathBuf::from(take(&mut it)?)),
                "include-metafiles" => include_metafiles = true,
                _ => return Err(format!("未知参数：--{name}")),
            }
            continue;
        }
        // 单个 `-` 前缀：可能是「被误写成选项的路径」，也可能是未知短选项。
        if let Some(p) = strip_leading_dash_path(&a) {
            positionals.push(p);
            continue;
        }
        if a.starts_with('-') && a.len() > 1 {
            return Err(format!("未知参数：{a}"));
        }
        positionals.push(a);
    }

    // 位置参数 → target / 输出
    match positionals.len() {
        0 => {}
        1 => {
            let p = positionals.remove(0);
            if p.is_empty() {
                return Err("扫描目标不能为空".to_string());
            }
            if target.is_some() {
                // 已有目标（来自 --scan / --c:），这个位置参数就是输出。
                assign_v2_output(&mut csv_v2_out, &mut csv_out, PathBuf::from(p))?;
            } else {
                target = Some(p);
            }
        }
        2 => {
            let out = positionals.pop().expect("len=2");
            let t = positionals.pop().expect("len=2");
            if t.is_empty() {
                return Err("扫描目标不能为空".to_string());
            }
            set_once(&mut target, t, "扫描目标")?;
            assign_v2_output(&mut csv_v2_out, &mut csv_out, PathBuf::from(out))?;
        }
        n => {
            return Err(format!(
                "位置参数过多（{n} 个）：只接受 <TARGET> <OUT.csv>，其余请用 --mode/--report/--top"
            ));
        }
    }

    // 只写契约时不需要 target / 输出
    if print_contract.is_some() {
        return Ok(Some(CliArgs {
            target: target.unwrap_or_default(),
            mode,
            json_out,
            csv_out,
            csv_v2_out,
            report_out,
            top,
            print_contract,
            progress_trace,
            include_metafiles,
        }));
    }

    let target = match target {
        Some(t) => t,
        None => return Err("缺少扫描目标：给出 <TARGET> 或 --scan <TARGET>".to_string()),
    };

    // 缺输出：只在「完全用新语法/且没给任何输出」时报错。
    // 旧脚本 `--scan X --json r.json` 允许不产 CSV，这里不能拦。
    let has_any_output = csv_v2_out.is_some()
        || csv_out.is_some()
        || json_out.is_some()
        || progress_trace.is_some();
    if !has_any_output {
        return Err(
            "缺少输出路径：给出 <OUT.csv>、--out <OUT.csv> 或 --csv <OUT.csv>".to_string(),
        );
    }

    if top.is_some() && csv_v2_out.is_none() {
        return Err("--top 只能与 --out 或位置输出（10 列 CSV）一起使用".to_string());
    }

    Ok(Some(CliArgs {
        target,
        mode,
        json_out,
        csv_out,
        csv_v2_out,
        report_out,
        top,
        print_contract,
        progress_trace,
        include_metafiles,
    }))
}

impl CliArgs {
    fn agent_report_path(&self) -> Option<PathBuf> {
        self.report_out.clone().or_else(|| {
            self.csv_v2_out.as_deref().map(crate::report::default_report_path)
        })
    }

    /// 在启动扫描、创建目录或打开任何输出前检查整组输出。
    fn validate_outputs(&self, agent_report: Option<&Path>) -> Result<(), String> {
        let scan_outputs = [
            ("--out", self.csv_v2_out.as_deref()),
            ("--csv", self.csv_out.as_deref()),
            ("--json", self.json_out.as_deref()),
            ("--report（含默认路径）", agent_report),
            ("--progress-trace", self.progress_trace.as_deref()),
        ];
        let contract_output = [("--print-contract", self.print_contract.as_deref())];
        let outputs = if self.print_contract.is_some() {
            &contract_output[..]
        } else {
            &scan_outputs[..]
        };
        let mut seen: Vec<(&str, &Path, PathBuf, PathBuf, Option<FileIdentity>)> = Vec::new();
        for &(label, path) in outputs {
            let Some(path) = path else { continue };
            let full = std::path::absolute(path)
                .map_err(|e| format!("{label} 输出路径无效「{}」：{e}", path.display()))?;
            if full.file_name().is_none() {
                return Err(format!("{label} 需要文件路径：「{}」", path.display()));
            }
            let resolved = resolve_output_alias(&full);
            let identity = file_identity(&resolved);
            for (prev_label, prev_path, prev_full, prev_resolved, prev_id) in &seen {
                if same_output_path(prev_full, &full)
                    || same_output_path(prev_resolved, &resolved)
                    || (identity.is_some() && identity == *prev_id)
                {
                    return Err(format!(
                        "输出路径冲突：{prev_label}「{}」与 {label}「{}」指向同一文件，请使用不同路径",
                        prev_path.display(), path.display()
                    ));
                }
            }
            seen.push((label, path, full, resolved, identity));
        }
        Ok(())
    }
}

/// 文件可能尚不存在：对最深能解析的祖先做 canonicalize，再拼回剩余部分。
/// 这样新建输出也能识别它们父目录中的 junction / symlink 别名。
fn resolve_output_alias(full: &Path) -> PathBuf {
    for ancestor in full.ancestors() {
        if let Ok(resolved) = ancestor.canonicalize() {
            let tail = full.strip_prefix(ancestor).expect("ancestor is a prefix");
            return if tail.as_os_str().is_empty() { resolved } else { resolved.join(tail) };
        }
    }
    full.to_path_buf()
}

#[cfg(windows)]
fn same_output_path(a: &Path, b: &Path) -> bool {
    use windows_sys::Win32::Globalization::{CompareStringOrdinal, CSTR_EQUAL};

    // Win32 常规路径大小写不敏感，并忽略文件名末尾的点和空格。
    // 统一 verbatim / Win32 路径命名空间，兼容 canonicalize 返回的前缀。
    fn key(p: &Path) -> Vec<u16> {
        let path = p.as_os_str().to_string_lossy().replace('/', "\\");
        let path = if let Some(unc) = path.strip_prefix(r"\\?\UNC\") {
            format!(r"\\{unc}")
        } else {
            path.strip_prefix(r"\\?\").unwrap_or(&path).to_string()
        };
        path.split('\\')
            .map(|part| part.trim_end_matches([' ', '.']))
            .collect::<Vec<_>>().join("\\").encode_utf16().collect()
    }

    let (a, b) = (key(a), key(b));
    // 两个向量在调用期间存活，长度按 UTF-16 单元传入（不需要 NUL）。
    unsafe { CompareStringOrdinal(a.as_ptr(), a.len() as i32, b.as_ptr(), b.len() as i32, 1) == CSTR_EQUAL }
}

#[cfg(not(windows))]
fn same_output_path(a: &Path, b: &Path) -> bool {
    a == b
}

// 同卷文件 ID 用于区分两个路径是否是同一文件的硬链接。
type FileIdentity = (u64, u128);

#[cfg(windows)]
fn file_identity(path: &Path) -> Option<FileIdentity> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        FileIdInfo, GetFileInformationByHandleEx, FILE_ID_INFO,
    };
    if !path.is_file() {
        return None;
    }
    let file = std::fs::File::open(path).ok()?;
    let mut info = std::mem::MaybeUninit::<FILE_ID_INFO>::uninit();
    // file 在调用时保持打开；成功时 Win32 会初始化整个 FILE_ID_INFO。
    unsafe {
        let ok = GetFileInformationByHandleEx(
            file.as_raw_handle(),
            FileIdInfo,
            info.as_mut_ptr().cast(),
            std::mem::size_of::<FILE_ID_INFO>() as u32,
        );
        if ok == 0 {
            return None;
        }
        let info = info.assume_init();
        Some((info.VolumeSerialNumber, u128::from_le_bytes(info.FileId.Identifier)))
    }
}

#[cfg(unix)]
fn file_identity(path: &Path) -> Option<FileIdentity> {
    use std::os::unix::fs::MetadataExt;
    let md = path.metadata().ok()?;
    Some((md.dev(), u128::from(md.ino())))
}

#[cfg(not(any(windows, unix)))]
fn file_identity(_: &Path) -> Option<FileIdentity> {
    None
}

/// 机器可读的扫描结果。
#[derive(Debug, serde::Serialize)]
pub struct CliReport {
    pub target: String,
    pub requested_mode: ScanMode,
    pub actual_mode: ScanMode,
    pub fallback_reason: Option<String>,
    pub elapsed_ms: u64,
    pub files: u64,
    pub dirs: u64,
    pub bytes: u64,
    pub alloc: u64,
    pub skipped: u64,
    pub mft_records: Option<u64>,
    pub mft_batches: Option<u64>,
    pub entries: usize,
    /// 合成占位节点数（父记录缺失时创建，非真实目录）。
    ///
    /// 诊断用：`entries − placeholder_nodes` 才是真实条目数；再结合
    /// `mft_records − skipped` 可反推出被归并的扩展记录数，用来核对
    /// 「扩展记录里的 `$DATA` 是否真的并入了基础记录」。
    pub placeholder_nodes: u64,
    /// 被剔除的 NTFS 元文件统计（`--include-metafiles` 时为空）。
    #[serde(default)]
    pub pruned_nodes: u64,
    #[serde(default)]
    pub pruned_bytes: u64,
    #[serde(default)]
    pub pruned_alloc: u64,
    pub outcome: String,
    pub error: Option<String>,
}

/// 有任何参数即按 CLI 执行并返回退出码；**零参数才返回 `None` 交给 GUI**。
///
/// 这条判据修掉一个实测事故：`DiskGeekX.exe --c: -d:\r.csv`（旧逻辑要求含
/// `--scan`）会落到 GUI 分支，弹出窗口并永远不返回，调用方直接挂死。
pub fn maybe_run_cli() -> Option<i32> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        return None;
    }

    // 内部更新器模式：由主进程复制自身后以 `--apply-update ...` 启动。
    // 必须先于常规解析——它不接受 target/输出，且绝不能落到 GUI 分支。
    if args[0] == crate::update::apply::APPLY_FLAG {
        return Some(crate::update::apply::run_apply(&args));
    }

    // 更新检查：服务脚本与发版验收，结果写文件（GUI 子系统没有 stdout）。
    if args[0] == "--check-update" {
        return Some(run_check_update(&args[1..]));
    }

    let parsed = match parse_args(args) {
        Ok(Some(p)) => p,
        Ok(None) => return None,
        Err(e) => {
            let _ = write_err(&e);
            return Some(2);
        }
    };

    let agent_report = parsed.agent_report_path();
    if let Err(e) = parsed.validate_outputs(agent_report.as_deref()) {
        let _ = write_err(&e);
        return Some(2);
    }

    // 只输出契约：不扫描，直接写文件退出。
    if let Some(path) = &parsed.print_contract {
        return Some(match crate::report::write_contract(path) {
            Ok(()) => 0,
            Err(e) => {
                let _ = write_err(&format!("写入契约失败：{e}"));
                1
            }
        });
    }

    Some(run(parsed, agent_report.as_deref()))
}

/// 参数错误/写盘错误的落盘位置（GUI 子系统无 stdout，只能落文件）。
fn cli_error_path() -> std::path::PathBuf {
    std::env::temp_dir().join("spacelens-cli-error.txt")
}

/// `--check-update <OUT.json>` 的结果。
///
/// 这是**只读查询**：不上传任何标识，不改设置、不下下载、不替换程序。
/// `status` 取值：`up_to_date` / `update_available` / `error`。
#[derive(Debug, serde::Serialize)]
pub struct CheckReport {
    pub schema: &'static str,
    pub current_version: String,
    pub status: String,
    pub latest_version: Option<String>,
    pub mandatory: bool,
    pub size: Option<u64>,
    pub sha256: Option<String>,
    pub url: Option<String>,
    pub notes_url: Option<String>,
    pub published_at: Option<String>,
    pub error: Option<String>,
    pub checked_at: u64,
}

/// 根据检查结果构造报告（纯函数，便于单测）。
pub fn build_check_report(result: Result<crate::update::Release, crate::update::UpdateError>) -> CheckReport {
    let current = crate::update::current_version();
    let checked_at = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let base = CheckReport {
        schema: crate::update::CHECK_SCHEMA,
        current_version: current.to_string(),
        status: "error".to_string(),
        latest_version: None,
        mandatory: false,
        size: None,
        sha256: None,
        url: None,
        notes_url: None,
        published_at: None,
        error: None,
        checked_at,
    };

    match result {
        Ok(release) => CheckReport {
            status: if release.is_newer_than(current) {
                "update_available".to_string()
            } else {
                "up_to_date".to_string()
            },
            latest_version: Some(release.version_text.clone()),
            mandatory: release.mandatory,
            size: Some(release.size),
            sha256: Some(release.sha256.clone()),
            url: Some(release.url.clone()),
            notes_url: release.notes_url.clone(),
            published_at: release.published_at.clone(),
            ..base
        },
        Err(e) => CheckReport {
            error: Some(e.to_string()),
            ..base
        },
    }
}

/// `--check-update <OUT.json>`：检查更新并写报告。
///
/// 退出码：`0` 已是最新或可更新（查询本身成功）；`1` 网络/清单/写盘错误；`2` 参数错误。
fn run_check_update(args: &[String]) -> i32 {
    if args.len() != 1 {
        let _ = write_err("--check-update 需要一个输出路径：--check-update <OUT.json>");
        return 2;
    }
    let path = PathBuf::from(&args[0]);
    let report = build_check_report(crate::update::check::fetch_release());
    let is_error = report.status == "error";
    let body = match serde_json::to_vec_pretty(&report) {
        Ok(mut bytes) => {
            bytes.push(b'\n');
            bytes
        }
        Err(e) => {
            let _ = write_err(&format!("序列化更新报告失败：{e}"));
            return 1;
        }
    };
    if let Some(dir) = path.parent() {
        if !dir.as_os_str().is_empty() {
            let _ = std::fs::create_dir_all(dir);
        }
    }
    if let Err(e) = crate::report::write_atomic(&path, &body) {
        let _ = write_err(&format!("写入更新报告失败：{e}"));
        return 1;
    }
    if is_error {
        1
    } else {
        0
    }
}

/// 把错误与用法一起写盘：第一行原因，第二行用法示例，第三行文件路径。
fn write_err(msg: &str) -> std::io::Result<()> {
    let path = cli_error_path();
    let body = format!(
        "{msg}\n\
         usage: DiskGeekX.exe <TARGET> <OUT.csv> | --scan <TARGET> --out <OUT.csv> [--mode mft|dir|auto] [--report <r.json>] [--top N]\n\
                DiskGeekX.exe --check-update <OUT.json>\n\
         see: {}\n",
        path.display()
    );
    std::fs::write(&path, body)
}

fn run(args: CliArgs, agent_report: Option<&Path>) -> i32 {
    let mut agent = match crate::report::AgentReport::new(&args.target, args.mode) {
        Ok(report) => report,
        Err(e) => {
            let _ = write_err(&format!("无法解析扫描目标「{}」：{e}", args.target));
            return 2;
        }
    };
    let handle = scan::start(ScanOptions {
        target: agent.target_abs.clone(),
        mode: args.mode,
        keep_metafiles: args.include_metafiles,
        ..Default::default()
    });

    let mut actual_mode = args.mode;
    let mut fallback_reason = None;
    let mut outcome = "error".to_string();
    let mut kept_tree: Option<crate::model::Tree> = None;
    let mut error = None;
    let mut report = CliReport {
        target: args.target.clone(),
        requested_mode: args.mode,
        actual_mode,
        fallback_reason: None,
        elapsed_ms: 0,
        files: 0,
        dirs: 0,
        bytes: 0,
        alloc: 0,
        skipped: 0,
        mft_records: None,
        mft_batches: None,
        entries: 0,
        placeholder_nodes: 0,
        pruned_nodes: 0,
        pruned_bytes: 0,
        pruned_alloc: 0,
        outcome: outcome.clone(),
        error: None,
    };

    // 诊断：进度曲线追踪文件（先清空，再逐条追加）。
    let mut trace = args.progress_trace.as_ref().and_then(|p| {
        if let Some(dir) = p.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        std::fs::File::create(p).ok()
    });

    for ev in handle.events.iter() {
        match ev {
            ScanEvent::Started { mode, reason } => {
                actual_mode = mode;
                fallback_reason = reason;
            }
            ScanEvent::Progress {
                entries_done,
                entries_total,
                items_done,
                elapsed_ms,
                ..
            } => {
                if let Some(f) = trace.as_mut() {
                    use std::io::Write;
                    // 列：elapsed_ms · entries_done（进度条分子）· entries_total（分母）· items_done（真实条目数）
                    // items_done 是第 4 列，用于诊断「状态栏显示的是顶层目录数而不是条目数」这类口径问题。
                    let _ = writeln!(
                        f,
                        "{}\t{}\t{}\t{}",
                        elapsed_ms,
                        entries_done,
                        entries_total
                            .map(|t| t.to_string())
                            .unwrap_or_else(|| "-".to_string()),
                        items_done
                    );
                }
            }
            ScanEvent::Batch { .. } => {}
            ScanEvent::Done { tree, summary } => {
                report.elapsed_ms = summary.elapsed_ms;
                report.files = summary.files;
                report.dirs = summary.dirs;
                report.bytes = summary.bytes;
                report.alloc = summary.alloc;
                report.skipped = summary.skipped;
                report.mft_records = summary.mft_records;
                report.mft_batches = summary.mft_batches;
                report.entries = tree.entries.len();
                report.pruned_nodes = tree.pruned.nodes;
                report.pruned_bytes = tree.pruned.bytes;
                report.pruned_alloc = tree.pruned.alloc;
                report.placeholder_nodes = tree
                    .entries
                    .iter()
                    .filter(|e| e.is_dir() && e.name.is_empty())
                    .count() as u64;
                // 需要 CSV 时先把树留住（只在 CLI 进程里，退出即释放）。
                if args.csv_out.is_some() || args.csv_v2_out.is_some() {
                    kept_tree = Some(tree);
                }
                outcome = "done".into();
                break;
            }
            ScanEvent::Cancelled { .. } => {
                outcome = "cancelled".into();
                break;
            }
            ScanEvent::Error { kind, message } => {
                error = Some(format!("{:?}: {message}", kind));
                break;
            }
        }
    }

    report.actual_mode = actual_mode;
    report.fallback_reason = fallback_reason.clone();
    report.outcome = outcome.clone();
    report.error = error.clone();

    if let Some(path) = &args.json_out {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(s) = serde_json::to_string_pretty(&report) {
            if let Err(e) = std::fs::write(path, s) {
                let _ = write_err(&format!("写入 JSON 失败：{e}"));
                return 1;
            }
        }
    }

    let exit_code = match outcome.as_str() {
        "done" => 0,
        "cancelled" => 3,
        _ => 1,
    };

    // —— Agent 报告骨架（成功/失败/取消都写）——
    agent.status = match outcome.as_str() {
        "done" => "ok",
        "cancelled" => "cancelled",
        _ => "error",
    }
    .to_string();
    agent.exit_code = exit_code;
    agent.error = error.clone();
    agent.error_kind = error
        .as_ref()
        .map(|e| e.split(':').next().unwrap_or("unknown").trim().to_string());
    agent.mode_actual = crate::report::mode_str(actual_mode).to_string();
    agent.fallback_reason = fallback_reason.clone();
    agent.elapsed_ms = report.elapsed_ms;
    agent.files = report.files;
    agent.dirs = report.dirs;
    agent.bytes = report.bytes;
    agent.alloc = report.alloc;
    agent.skipped = report.skipped;
    agent.warnings =
        crate::report::warnings_for(agent.is_admin, args.mode, actual_mode, report.skipped);

    // —— 旧 8 列 CSV（--csv）：语义与写法完全不变 ——
    if let (Some(path), Some(tree)) = (&args.csv_out, kept_tree.as_ref()) {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let mut out: Vec<u8> = Vec::new();
        if let Err(e) = crate::export::write_csv(&mut out, tree, true) {
            let _ = write_err(&format!("生成 CSV 失败：{e}"));
            return 1;
        }
        let nbytes = out.len() as u64;
        if let Err(e) = crate::report::write_atomic(path, &out) {
            let _ = write_err(&format!("写入 CSV 失败：{e}"));
            return 1;
        }
        agent.csv = Some(crate::report::CsvInfo {
            schema: crate::report::CSV_SCHEMA_LEGACY,
            path: path.to_string_lossy().into_owned(),
            rows: tree.entries.len(),
            bytes: nbytes,
            columns: crate::export::CSV_HEADER.split(',').collect(),
        });
    }

    // —— Agent 10 列 CSV（--out / 位置参数）——
    if let (Some(path), Some(tree)) = (&args.csv_v2_out, kept_tree.as_ref()) {
        if let Some(dir) = path.parent() {
            if !dir.as_os_str().is_empty() {
                let _ = std::fs::create_dir_all(dir);
            }
        }
        let exe_dir = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.to_string_lossy().into_owned()))
            .unwrap_or_default();
        let now_unix = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        let mut out: Vec<u8> = Vec::new();
        match crate::export::write_csv_agent(
            &mut out, tree, true, &agent.target_abs, &exe_dir, now_unix, args.top,
        ) {
            Ok(rows) => {
                let nbytes = out.len() as u64;
                if let Err(e) = crate::report::write_atomic(path, &out) {
                    let _ = write_err(&format!("写入 CSV 失败：{e}"));
                    return 1;
                }
                agent.csv = Some(crate::report::CsvInfo {
                    schema: crate::report::CSV_SCHEMA,
                    path: path.to_string_lossy().into_owned(),
                    rows,
                    bytes: nbytes,
                    columns: crate::export::CSV_HEADER_V2.split(',').collect(),
                });
            }
            Err(e) => {
                let _ = write_err(&format!("生成 CSV 失败：{e}"));
                return 1;
            }
        }
    }

    // —— 写报告：显式 --report 优先，否则有 10 列 CSV 时同名 .json ——
    if let Some(path) = agent_report {
        if let Err(e) = crate::report::write_report(path, &agent) {
            let _ = write_err(&format!("写入报告失败：{e}"));
            return 1;
        }
    }

    exit_code
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    fn parsed(v: &[&str]) -> CliArgs {
        parse_args(args(v))
            .expect("应解析成功")
            .expect("应返回参数")
    }

    #[test]
    fn empty_args_means_gui() {
        assert!(matches!(parse_args(args(&[])), Ok(None)));
    }

    #[test]
    fn positional_target_and_output() {
        let a = parsed(&["C:", "D:\\out\\result.csv"]);
        assert_eq!(a.target, "C:");
        assert_eq!(
            a.csv_v2_out.as_deref(),
            Some(std::path::Path::new("D:\\out\\result.csv"))
        );
        assert!(a.csv_out.is_none(), "位置输出不能用旧 8 列语义");
    }

    #[test]
    fn positional_with_long_options_equivalent() {
        let pos = parsed(&["C:", "out.csv"]);
        let long = parsed(&["--scan", "C:", "--out", "out.csv"]);
        assert_eq!(pos.target, long.target);
        assert_eq!(pos.csv_v2_out, long.csv_v2_out);
    }

    #[test]
    fn legacy_scan_csv_still_works() {
        let a = parsed(&["--scan", "C:\\", "--csv", "out.csv"]);
        assert_eq!(a.csv_out.as_deref(), Some(std::path::Path::new("out.csv")));
        assert!(a.csv_v2_out.is_none());
    }

    #[test]
    fn legacy_json_without_csv_is_allowed() {
        // a1-verify.ps1 等旧脚本只给 --json，不产 CSV，不能被"缺少输出"拦。
        let a = parsed(&["--scan", "C:\\", "--mode", "mft", "--json", "r.json"]);
        assert!(a.csv_out.is_none());
        assert!(a.csv_v2_out.is_none());
        assert_eq!(a.json_out.as_deref(), Some(std::path::Path::new("r.json")));
    }

    #[test]
    fn missing_output_is_error() {
        let e = parse_args(args(&["C:\\Windows"])).expect_err("只给目标应报错");
        assert!(e.contains("缺少输出路径"), "{e}");
    }

    #[test]
    fn three_positionals_is_error() {
        let e = parse_args(args(&["C:", "a.csv", "b.csv"])).expect_err("三个位置参数应报错");
        assert!(e.contains("位置参数过多"), "{e}");
    }

    #[test]
    fn conflicting_targets_is_error() {
        let e = parse_args(args(&["C:", "out.csv", "--scan", "D:"]))
            .expect_err("目标冲突应报错");
        assert!(e.contains("冲突"), "{e}");
    }

    #[test]
    fn conflicting_outputs_is_error() {
        let e = parse_args(args(&["C:", "a.csv", "--out", "b.csv"]))
            .expect_err("输出冲突应报错");
        assert!(e.contains("冲突"), "{e}");
    }

    #[test]
    fn same_output_twice_is_allowed() {
        let a = parsed(&["C:", "out.csv", "--out", "out.csv"]);
        assert_eq!(a.csv_v2_out.as_deref(), Some(std::path::Path::new("out.csv")));
    }

    #[test]
    fn double_dash_treats_rest_as_positional() {
        let a = parsed(&["--scan", "C:", "--", "out.csv"]);
        assert_eq!(a.target, "C:");
        assert_eq!(a.csv_v2_out.as_deref(), Some(std::path::Path::new("out.csv")));
    }

    #[test]
    fn dash_prefixed_drive_path_is_positional() {
        // 用户直觉写法 `--c: -d:\out\r.csv`：`-d:\...` 必须当作路径而不是未知选项。
        let a = parsed(&["--c:", "-d:\\out\\r.csv"]);
        assert_eq!(a.target, "c:");
        assert_eq!(
            a.csv_v2_out.as_deref(),
            Some(std::path::Path::new("d:\\out\\r.csv"))
        );
    }

    #[test]
    fn options_before_positionals() {
        let a = parsed(&["--mode", "dir", "C:", "out.csv", "--top", "10"]);
        assert_eq!(a.target, "C:");
        assert_eq!(a.mode, ScanMode::Directory);
        assert_eq!(a.top, Some(10));
    }

    #[test]
    fn inline_equals_option_value() {
        let a = parsed(&["--scan=C:", "--out=out.csv", "--top=5"]);
        assert_eq!(a.target, "C:");
        assert_eq!(a.top, Some(5));
    }

    #[test]
    fn unknown_option_is_error() {
        assert!(parse_args(args(&["--scan", "C:", "--bogus", "x"])).is_err());
        assert!(parse_args(args(&["--c:", "--bogus"])).is_err());
    }

    #[test]
    fn csv_option_requires_a_path() {
        assert!(parse_args(args(&["--scan", "C:\\", "--csv"])).is_err());
    }

    #[test]
    fn top_zero_is_error() {
        let e = parse_args(args(&["C:", "o.csv", "--top", "0"])).expect_err("--top 0 应报错");
        assert!(e.contains("大于 0"), "{e}");
    }

    #[test]
    fn top_without_v2_output_is_error() {
        let e = parse_args(args(&["--scan", "C:", "--csv", "o.csv", "--top", "5"]))
            .expect_err("--top 只配 --out");
        assert!(e.contains("--top"), "{e}");
    }

    #[test]
    fn print_contract_needs_no_target() {
        let a = parsed(&["--print-contract", "contract.json"]);
        assert!(a.print_contract.is_some());
        assert_eq!(a.target, "");
    }

    #[test]
    fn empty_target_is_error() {
        assert!(parse_args(args(&["", "out.csv"])).is_err());
    }

    #[test]
    fn report_option_parsed() {
        let a = parsed(&["C:", "out.csv", "--report", "r.json"]);
        assert_eq!(a.report_out.as_deref(), Some(std::path::Path::new("r.json")));
    }

    #[test]
    fn csv_option_requires_a_path_legacy_name_kept() {
        // 名字保持旧测试的意图：--csv 缺值必须报错
        assert!(parse_args(args(&["--scan", "C:\\", "--out"])).is_err());
    }

    // ---------- 更新检查报告 ----------

    fn sample_release(version: &str) -> crate::update::Release {
        crate::update::Release {
            version: crate::update::Version::parse(version).unwrap(),
            version_text: version.to_string(),
            url: "https://github.com/o/r/releases/download/v/x.exe".into(),
            size: 123,
            sha256: "00".repeat(32),
            notes_url: Some("https://github.com/o/r/releases/tag/v".into()),
            notes: Default::default(),
            published_at: Some("2026-12-20T00:00:00Z".into()),
            mandatory: false,
        }
    }

    #[test]
    fn check_report_marks_newer_version_available() {
        let r = build_check_report(Ok(sample_release("99.0.0")));
        assert_eq!(r.status, "update_available");
        assert_eq!(r.current_version, env!("CARGO_PKG_VERSION"));
        assert_eq!(r.latest_version.as_deref(), Some("99.0.0"));
        assert!(r.error.is_none());
        assert_eq!(r.schema, "spacelens.update-check/1");
    }

    #[test]
    fn check_report_marks_same_or_older_as_up_to_date() {
        let current = env!("CARGO_PKG_VERSION");
        let r = build_check_report(Ok(sample_release(current)));
        assert_eq!(r.status, "up_to_date", "同版本不应提示更新");
        let r = build_check_report(Ok(sample_release("0.0.1")));
        assert_eq!(r.status, "up_to_date", "旧版本不应提示更新");
    }

    #[test]
    fn check_report_surfaces_errors_without_panicking() {
        let r = build_check_report(Err(crate::update::UpdateError::NotConfigured));
        assert_eq!(r.status, "error");
        assert!(r.error.is_some());
        assert!(r.latest_version.is_none());
    }
}
