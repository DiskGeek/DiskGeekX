//! 导出：把扫描结果写入 JSON / CSV。
//!
//! 字段与列定义见仓库根的 `AGENTS.md`。
//!
//! # 设计要点
//! - **流式写出**：逐条写 entry，不在内存里拼整棵树。
//! - **路径按需构造**：CSV 的 `name` 列是"相对根的路径"，按需沿父链上溯拼出，
//!   复用一个 `String` 缓冲 + 一个 `Vec<u32>` 下标栈；内存占用只与"单条最深路径长度"相关，
//!   与节点总数无关。**绝不**为每条记录常驻完整长路径（大卷会爆内存）。
//! - **零额外写操作**（只读边界）：只写调用方给的 `path`；不建目录、不写日志、不写临时文件。
//! - **不 panic**：IO / 序列化错误一律转 `Err(std::io::Error)`；父链有环或越界时按"尽力而为"处理。
//!
//! # CSV 格式（导出格式）
//! - 表头 1 行：`id,parent,name,size,alloc,files,mtime,attrs`
//! - `name` 为相对根目录的路径，**根自身为空串**；分隔符为平台分隔符（Windows 下为 `\`）
//! - RFC 4180 转义：字段含 `,` / `"` / `\r` / `\n` 或首尾空白时用 `"` 包裹，内部 `"` 双写为 `""`
//! - 行结束符 `\r\n`
//! - 文件开头写 UTF-8 BOM（`EF BB BF`）：Windows Excel / PowerShell 5.1 据此判定 UTF-8，
//!   否则中文路径会被按 ANSI 解析成乱码。不需要 BOM 时用 [`write_csv`] 传 `bom = false`。
//!
//! # JSON 格式（导出格式）
//! ```json
//! { "root": "<label>", "summary": { ... }, "entries": [ {id,parent,name,size,alloc,files,mtime,attrs}, ... ] }
//! ```
//! `parent` 为 `entries` 下标，根为 `null`，因此树关系可无损重建。

use std::fmt::Write as _;
use std::fs::File;
use std::io::{self, BufWriter, Write};
use std::path::Path;

use crate::model::Tree;

/// CSV 文件开头的 UTF-8 BOM（Windows Excel 兼容）。
pub const CSV_UTF8_BOM: &[u8] = b"\xef\xbb\xbf";

/// CSV 表头（与 [`write_csv`] 输出一致，便于测试与外部工具校验）。
pub const CSV_HEADER: &str = "id,parent,name,size,alloc,files,mtime,attrs";

/// CSV v2 表头（与 [`write_csv_agent`] 输出一致）：在 v1 八列之后追加
/// `path_abs`（绝对路径）与 `reclaim_class`（可回收分类，见 [`crate::reclaim`]）。
///
/// v1 的 [`write_csv`] **保持不变**（A9/A10 依赖），v2 仅供 CLI / Agent 报告使用。
pub const CSV_HEADER_V2: &str =
    "id,parent,name,size,alloc,files,mtime,attrs,path_abs,reclaim_class";

/// CSV 行结束符（RFC 4180）。
const CSV_EOL: &str = "\r\n";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExportFormat {
    Json,
    Csv,
}

impl ExportFormat {
    /// 文件扩展名（不含点）。
    pub fn extension(self) -> &'static str {
        match self {
            ExportFormat::Json => "json",
            ExportFormat::Csv => "csv",
        }
    }

    /// 给 UI 菜单用的展示名。
    pub fn display_name(self) -> &'static str {
        match self {
            ExportFormat::Json => "JSON",
            ExportFormat::Csv => "CSV",
        }
    }

    /// 由扩展名（大小写不敏感，可带或不带点）反查格式。
    pub fn from_extension(ext: &str) -> Option<Self> {
        let e = ext.trim().trim_start_matches('.');
        if e.eq_ignore_ascii_case("json") {
            Some(ExportFormat::Json)
        } else if e.eq_ignore_ascii_case("csv") {
            Some(ExportFormat::Csv)
        } else {
            None
        }
    }

    /// 由路径的扩展名推断格式（UI 在"保存对话框"返回值上直接调用）。
    pub fn from_path(path: &Path) -> Option<Self> {
        path.extension()
            .and_then(|e| e.to_str())
            .and_then(Self::from_extension)
    }
}

/// 导出整棵树到 `path`。
///
/// 只写 `path` 本身：不创建父目录、不改动被扫描卷（只读边界）。
/// 父目录不存在或不可写时返回 `Err`，不会 panic。
///
/// JSON：`{ "root": "<label>", "summary": {...}, "entries": [ ... ] }`
/// CSV ：列 `id,parent,name,size,alloc,files,mtime,attrs`，`name` 为相对根的路径，根自身为空串。
pub fn export_tree(tree: &Tree, path: &Path, fmt: ExportFormat) -> io::Result<()> {
    let file = File::create(path)?;
    let mut out = BufWriter::with_capacity(64 * 1024, file);
    match fmt {
        ExportFormat::Json => write_json(&mut out, tree)?,
        ExportFormat::Csv => write_csv(&mut out, tree, true)?,
    }
    out.flush()?;
    // 拿回 File 以把 flush/close 阶段的错误也上报（BufWriter::into_inner 会做最终 flush）。
    out.into_inner().map_err(|e| e.into_error())?.sync_all()?;
    Ok(())
}

/// 写出 JSON 主体（不含文件名/格式推断）。`out` 由调用方决定（文件、Vec<u8>、测试缓冲）。
pub fn write_json<W: Write>(out: &mut W, tree: &Tree) -> io::Result<()> {
    out.write_all(b"{\n  \"root\": ")?;
    serde_json::to_writer(&mut *out, &tree.root_label).map_err(json_err)?;
    out.write_all(b",\n  \"summary\": ")?;
    serde_json::to_writer(&mut *out, &tree.summary).map_err(json_err)?;
    out.write_all(b",\n  \"entries\": [")?;
    for (i, e) in tree.entries.iter().enumerate() {
        if i > 0 {
            out.write_all(b",")?;
        }
        out.write_all(b"\n    ")?;
        // Entry 的 serde 字段顺序即契约列顺序：id,parent,name,size,alloc,files,mtime,attrs
        serde_json::to_writer(&mut *out, e).map_err(json_err)?;
    }
    out.write_all(b"\n  ]\n}\n")?;
    Ok(())
}

/// 写出 CSV 主体。`bom = true` 时先写 UTF-8 BOM。
///
/// 相对路径按需从父链上溯构造，内存只与最深路径相关（见模块文档）。
pub fn write_csv<W: Write>(out: &mut W, tree: &Tree, bom: bool) -> io::Result<()> {
    if bom {
        out.write_all(CSV_UTF8_BOM)?;
    }
    // 可复用缓冲：只与"单条最深路径"相关，不随节点数增长。
    let mut path_buf = String::with_capacity(256);
    let mut chain: Vec<u32> = Vec::with_capacity(32);
    let mut row = String::with_capacity(320);

    row.push_str(CSV_HEADER);
    row.push_str(CSV_EOL);
    out.write_all(row.as_bytes())?;

    for (i, e) in tree.entries.iter().enumerate() {
        row.clear();
        let _ = write!(&mut row, "{}", e.id);
        row.push(',');
        if let Some(p) = e.parent {
            let _ = write!(&mut row, "{}", p);
        }
        row.push(',');
        relative_path_into(&mut path_buf, &mut chain, tree, i);
        push_csv_field(&mut row, &path_buf);
        let _ = write!(
            &mut row,
            ",{},{},{},{},{}",
            e.size, e.alloc, e.files, e.mtime, e.attrs
        );
        row.push_str(CSV_EOL);
        out.write_all(row.as_bytes())?;
    }
    Ok(())
}

/// 把「扫描根绝对路径」与「相对根的路径」拼成绝对路径（纯字符串运算，无 IO）。
///
/// # 规则
/// - 根归一化：`/` → `\`；折叠连续分隔符；去掉末尾分隔符；**分区根补回 `\`**
///   （`C:` / `C:\` / `C:/` → `C:\`；`D:\data\` → `D:\data`）。
/// - `rel` 归一化：`/` → `\`；折叠连续分隔符；去掉首尾分隔符。
/// - `rel` 为空 → 返回归一化后的根本身（分区根即 `C:\`，目录根即 `D:\data`）。
/// - 根为空 → 直接返回归一化后的 `rel`（尽力而为，不 panic）。
/// - 否则 `根` + （必要时补一个 `\`）+ `rel`，不会出现重复分隔符。
///
/// # 例
/// ```text
/// join_abs("C:",      r"a\b")   -> r"C:\a\b"
/// join_abs(r"C:\",    r"a\b")   -> r"C:\a\b"
/// join_abs(r"D:\data","x")      -> r"D:\data\x"
/// join_abs("C:",      "")       -> r"C:\"
/// join_abs(r"D:\data","")       -> r"D:\data"
/// ```
pub(crate) fn join_abs(root: &str, rel: &str) -> String {
    const SEP: char = '\\';
    let root_norm = normalize_abs_root(root);
    let rel_norm = normalize_rel(rel);
    if rel_norm.is_empty() {
        return root_norm;
    }
    if root_norm.is_empty() {
        return rel_norm;
    }
    if root_norm.ends_with(SEP) {
        format!("{root_norm}{rel_norm}")
    } else {
        format!("{root_norm}{SEP}{rel_norm}")
    }
}

/// 归一化绝对根：统一分隔符、折叠重复、去尾分隔符、分区根补 `\`。
///
/// 保留 UNC 前缀（`\\server\share`）的双反斜杠语义。
fn normalize_abs_root(root: &str) -> String {
    if root.is_empty() {
        return String::new();
    }
    let is_unc = root.starts_with("\\\\") || root.starts_with("//");
    let collapsed = collapse_separators(root);
    let body = collapsed.trim_end_matches('\\');
    let mut out = String::with_capacity(body.len() + 2);
    // collapse_separators 会把 UNC 的双前缀折成单个，这里补回。
    if is_unc && !body.starts_with("\\\\") {
        out.push('\\');
    }
    out.push_str(body);
    // 分区根（"C:"）补回末尾分隔符，使其成为 "C:\"
    if is_drive_root(&out) {
        out.push('\\');
    }
    out
}

/// 归一化相对路径：统一分隔符、折叠重复、去首尾分隔符。
fn normalize_rel(rel: &str) -> String {
    let collapsed = collapse_separators(rel);
    collapsed.trim_matches('\\').to_string()
}

/// `/` → `\` 并折叠连续的 `\`（保留 UNC 前缀的双前缀，由调用方判断）。
fn collapse_separators(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut prev_sep = false;
    for ch in s.chars() {
        let ch = if ch == '/' { '\\' } else { ch };
        if ch == '\\' {
            if prev_sep {
                continue;
            }
            prev_sep = true;
        } else {
            prev_sep = false;
        }
        out.push(ch);
    }
    out
}

/// 是否为盘符根（`X:`，单个 ASCII 字母 + 冒号）。
fn is_drive_root(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 2 && b[1] == b':' && b[0].is_ascii_alphabetic()
}

/// 写出 CSV v2（10 列，供 CLI / Agent 报告使用）。
///
/// 列：`id,parent,name,size,alloc,files,mtime,attrs,path_abs,reclaim_class`
///
/// - `name` 与 v1 一致：**相对根的路径**（根自身为空串），复用 [`relative_path_into`] 按需上溯构造。
/// - `path_abs`：由 [`join_abs`] 拼出的绝对路径（同样按需构造，不常驻）。
/// - `reclaim_class`：由 [`crate::reclaim::classify`] 计算，取值见其 `as_str()`。
/// - `top`：`Some(n)` 时按 `size` **降序**取前 n 条（文件与目录一视同仁，父下标字段保持原值，
///   不改变树关系）；`size` 相同的条目保持原树顺序，输出可复现。`None` 时按树顺序全量输出。
/// - `bom`：`true` 时先写 UTF-8 BOM；转义/行结束符与 v1 完全一致（复用 [`push_csv_field`]）。
///
/// 返回**写出的数据行数**（不含表头）。
///
/// 只写调用方给的 `out`，不打开任何文件、不读磁盘（只读边界）。
pub fn write_csv_agent<W: Write>(
    out: &mut W,
    tree: &Tree,
    bom: bool,
    root_abs: &str,
    exe_dir: &str,
    now_unix: i64,
    top: Option<usize>,
) -> io::Result<usize> {
    if bom {
        out.write_all(CSV_UTF8_BOM)?;
    }
    let mut row = String::with_capacity(CSV_HEADER_V2.len() + CSV_EOL.len());
    row.push_str(CSV_HEADER_V2);
    row.push_str(CSV_EOL);
    out.write_all(row.as_bytes())?;

    // 选择要写出的下标。top=None 时零额外分配，按树顺序流式写出。
    let selected: Option<Vec<usize>> = top.map(|n| {
        let mut idx: Vec<usize> = (0..tree.entries.len()).collect();
        // 稳定排序：size 降序，相同大小保持原树顺序（输出可复现）。
        idx.sort_by(|&a, &b| tree.entries[b].size.cmp(&tree.entries[a].size));
        idx.truncate(n);
        idx
    });

    // 可复用缓冲：只与"单条最深路径"相关，不随节点数增长。
    let mut path_buf = String::with_capacity(256);
    let mut abs_buf = String::with_capacity(256);
    let mut chain: Vec<u32> = Vec::with_capacity(32);

    let mut wrote = 0usize;
    match &selected {
        Some(rows) => {
            for &i in rows {
                write_agent_row(
                    out, tree, i, root_abs, exe_dir, now_unix, &mut path_buf, &mut abs_buf,
                    &mut chain, &mut row,
                )?;
                wrote += 1;
            }
        }
        None => {
            for i in 0..tree.entries.len() {
                write_agent_row(
                    out, tree, i, root_abs, exe_dir, now_unix, &mut path_buf, &mut abs_buf,
                    &mut chain, &mut row,
                )?;
                wrote += 1;
            }
        }
    }
    Ok(wrote)
}

/// 写出一行 CSV v2。`path_buf` / `abs_buf` / `chain` / `row` 为复用缓冲。
#[allow(clippy::too_many_arguments)]
fn write_agent_row<W: Write>(
    out: &mut W,
    tree: &Tree,
    i: usize,
    root_abs: &str,
    exe_dir: &str,
    now_unix: i64,
    path_buf: &mut String,
    abs_buf: &mut String,
    chain: &mut Vec<u32>,
    row: &mut String,
) -> io::Result<()> {
    let e = &tree.entries[i];
    row.clear();
    let _ = write!(row, "{}", e.id);
    row.push(',');
    if let Some(p) = e.parent {
        let _ = write!(row, "{}", p);
    }
    row.push(',');
    // name：相对根路径（根自身为空串）
    relative_path_into(path_buf, chain, tree, i);
    push_csv_field(row, path_buf);
    let _ = write!(
        row,
        ",{},{},{},{},{}",
        e.size, e.alloc, e.files, e.mtime, e.attrs
    );
    // path_abs：绝对路径
    row.push(',');
    abs_buf.clear();
    abs_buf.push_str(&join_abs(root_abs, path_buf));
    push_csv_field(row, abs_buf);
    // reclaim_class
    row.push(',');
    let class = crate::reclaim::classify(
        abs_buf,
        &e.name,
        e.is_dir(),
        e.size,
        e.mtime,
        root_abs,
        exe_dir,
        now_unix,
    );
    push_csv_field(row, class.as_str());
    row.push_str(CSV_EOL);
    out.write_all(row.as_bytes())
}

/// 供 UI 用的默认文件名：`<品牌前缀>_<根标签>_<YYYYMMDD-HHMM>.<ext>`。
///
/// 前缀取自 [`crate::brand::EXPORT_PREFIX`]（`DiskGeekX`，不含空格，便于脚本与命令行使用）；
/// 产品改名时只改 `brand` 一处。
/// 只做字符串运算，不落盘。时间取当前 UTC（避免引入本地时区依赖）。
pub fn default_export_name(root_label: &str, fmt: ExportFormat) -> String {
    let stamp = crate::export::fmt::format_compact_stamp_now();
    format!(
        "{}_{}_{}.{}",
        crate::brand::EXPORT_PREFIX,
        sanitize_label(root_label),
        stamp,
        fmt.extension()
    )
}

/// 把卷标签清洗成文件名安全片段：`C:\` → `C`，`D:\Work` → `D_Work`。
fn sanitize_label(label: &str) -> String {
    const BAD: &[char] = &[
        '\\', '/', ':', '*', '?', '"', '<', '>', '|', ' ', '\t', '\r', '\n',
    ];
    let mut s = String::with_capacity(label.len());
    for ch in label.chars() {
        if BAD.contains(&ch) {
            // 连续非法字符折叠成单个下划线（"D:\Work" → "D_Work" 而不是 "D__Work"）。
            if !s.ends_with('_') {
                s.push('_');
            }
        } else {
            s.push(ch);
        }
    }
    let trimmed = s.trim_matches('_').to_string();
    if trimmed.is_empty() {
        "export".to_string()
    } else {
        trimmed
    }
}

/// 构造节点 `idx` 相对根的路径，写入 `buf`（调用前 `buf` 内容会被清空）。
///
/// **按需上溯**：先把父链下标压进复用的 `chain`，再倒序追加名字。
/// 父链有环 / 越界时提前终止，绝不 panic 也绝不死循环。
fn relative_path_into(buf: &mut String, chain: &mut Vec<u32>, tree: &Tree, idx: usize) {
    buf.clear();
    chain.clear();
    if idx == 0 || idx >= tree.entries.len() {
        // 根自身：空串（契约要求）；越界下标同样按"相对根"无法定义处理为空串。
        return;
    }
    let mut cur = idx;
    let mut guard = 0usize;
    loop {
        match tree.entries[cur].parent {
            None => break, // 到达根（或孤儿链的断点）
            Some(p) => {
                let pi = p as usize;
                if pi >= tree.entries.len() || pi == cur {
                    break; // 越界或自指，停止上溯
                }
                chain.push(cur as u32);
                cur = pi;
                if cur == 0 {
                    break;
                }
                guard += 1;
                if guard > tree.entries.len() {
                    break; // 环守卫
                }
            }
        }
    }
    if chain.is_empty() {
        // 父链断在根之前（孤儿 / 自指 / 越界）：尽力而为，只显示自身名字。
        buf.push_str(&tree.entries[idx].name);
        return;
    }
    for (n, &node) in chain.iter().rev().enumerate() {
        if n > 0 {
            buf.push(std::path::MAIN_SEPARATOR);
        }
        buf.push_str(&tree.entries[node as usize].name);
    }
}

/// 追加一个 RFC 4180 字段（必要时加引号并把内部 `"` 双写）。
fn push_csv_field(out: &mut String, field: &str) {
    let needs_quote = field
        .chars()
        .any(|c| c == ',' || c == '"' || c == '\r' || c == '\n')
        || field.starts_with(' ')
        || field.ends_with(' ');
    if !needs_quote {
        out.push_str(field);
        return;
    }
    out.push('"');
    for c in field.chars() {
        if c == '"' {
            out.push('"');
        }
        out.push(c);
    }
    out.push('"');
}

fn json_err(e: serde_json::Error) -> io::Error {
    if e.is_io() {
        io::Error::new(
            e.io_error_kind().unwrap_or(io::ErrorKind::Other),
            e.to_string(),
        )
    } else {
        io::Error::new(io::ErrorKind::InvalidData, e.to_string())
    }
}

/// 纯函数格式化工具（无 IO、无全局状态、可独立单测）。
///
/// 路径固定为 `crate::export::fmt::*`：`main.rs` 没有 `mod format;`，因此格式化工具
/// 作为 `export` 的子模块提供。
pub mod fmt {
    use crate::settings::UnitMode;

    /// 未知时间的占位符（与原型一致）。
    pub const UNKNOWN_TIME: &str = "—";

    const KB: f64 = 1024.0;
    const MB: f64 = 1024.0 * 1024.0;
    const GB: f64 = 1024.0 * 1024.0 * 1024.0;

    /// 对齐原型 `fmt(bytes, unit)` 的语义。
    ///
    /// - `Auto`：`>= 0.95 GB` → `x.x GB`；`>= 0.95 MB` → `x MB`；否则 `x KB`
    /// - `Gb` / `Mb` / `Kb`：强制单位，分别 `x.x GB` / `x MB` / `x KB`
    ///
    /// 纯函数，行为只取决于入参。
    pub fn format_bytes(bytes: u64, unit: UnitMode) -> String {
        let b = bytes as f64;
        let g = b / GB;
        let m = b / MB;
        let k = b / KB;
        match unit {
            UnitMode::Gb => format!("{g:.1} GB"),
            UnitMode::Mb => format!("{m:.0} MB"),
            UnitMode::Kb => format!("{k:.0} KB"),
            UnitMode::Auto => {
                if b >= 0.95 * GB {
                    format!("{g:.1} GB")
                } else if b >= 0.95 * MB {
                    format!("{m:.0} MB")
                } else {
                    format!("{k:.0} KB")
                }
            }
        }
    }

    /// 千分位：`1234567` → `1,234,567`（等价原型 `toLocaleString('en-US')`）。
    pub fn format_count(n: u64) -> String {
        let digits = n.to_string();
        let len = digits.len();
        let mut out = String::with_capacity(len + len / 3);
        for (i, ch) in digits.chars().enumerate() {
            if i > 0 && (len - i) % 3 == 0 {
                out.push(',');
            }
            out.push(ch);
        }
        out
    }

    /// Unix 秒 → `YYYY-MM-DD`（UTC）。`0` 与负数（未知/非法）返回 [`UNKNOWN_TIME`]。
    ///
    /// 用 Howard Hinnant 的公历换算实现，**不引入 chrono**。
    pub fn format_time(unix_secs: i64) -> String {
        if unix_secs <= 0 {
            return UNKNOWN_TIME.to_string();
        }
        let days = unix_secs.div_euclid(86_400);
        let (y, m, d) = civil_from_days(days);
        format!("{y:04}-{m:02}-{d:02}")
    }

    /// `YYYYMMDD-HHMM`（UTC），用于导出文件名的默认时间戳。
    pub fn format_compact_stamp_now() -> String {
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        format_compact_stamp(secs)
    }

    /// `unix_secs` → `YYYYMMDD-HHMM`（UTC）；非法时间退化为 `00000000-0000`。
    pub fn format_compact_stamp(unix_secs: i64) -> String {
        if unix_secs <= 0 {
            return "00000000-0000".to_string();
        }
        let days = unix_secs.div_euclid(86_400);
        let secs_of_day = unix_secs.rem_euclid(86_400);
        let (y, m, d) = civil_from_days(days);
        let hh = secs_of_day / 3600;
        let mm = (secs_of_day % 3600) / 60;
        format!("{y:04}{m:02}{d:02}-{hh:02}{mm:02}")
    }

    /// 自 1970-01-01 起的天数 → (年, 月, 日)。Howard Hinnant `civil_from_days`。
    fn civil_from_days(z: i64) -> (i64, u32, u32) {
        let z = z + 719_468;
        let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
        let doe = z - era * 146_097; // [0, 146096]
        let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365; // [0, 399]
        let y = yoe + era * 400;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100); // [0, 365]
        let mp = (5 * doy + 2) / 153; // [0, 11]
        let d = (doy - (153 * mp + 2) / 5 + 1) as u32; // [1, 31]
        let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32; // [1, 12]
        (if m <= 2 { y + 1 } else { y }, m, d)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{attrs, Entry};
    use crate::scan::{ScanMode, ScanSummary};
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    static SEQ: AtomicU64 = AtomicU64::new(0);

    /// 测试用临时目录守卫：Drop 时清理，失败断言也不留垃圾。
    struct TempDir(PathBuf);

    impl TempDir {
        fn new(tag: &str) -> Self {
            let n = SEQ.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!(
                "spacelens_data_dev_{}_{}_{}",
                std::process::id(),
                n,
                tag
            ));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).expect("创建测试临时目录");
            TempDir(dir)
        }

        fn file(&self, name: &str) -> PathBuf {
            self.0.join(name)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn dir_entry(id: u64, parent: Option<u32>, name: &str, files: u64, size: u64) -> Entry {
        Entry {
            id,
            parent,
            name: name.to_string(),
            size,
            alloc: size,
            files,
            mtime: 1_700_000_000,
            attrs: attrs::DIR,
        }
    }

    fn file_entry(id: u64, parent: Option<u32>, name: &str, size: u64) -> Entry {
        Entry {
            id,
            parent,
            name: name.to_string(),
            size,
            alloc: size + 4096,
            files: 1,
            mtime: 1_700_000_000,
            attrs: 0,
        }
    }

    /// 0 根 / 1 Users / 2 Me / 3 a.txt
    /// 另含：逗号、引号、换行、非 ASCII、深层嵌套分支。
    fn sample_tree() -> Tree {
        let entries = vec![
            dir_entry(5, None, "C:\\", 5, 0),
            dir_entry(6, Some(0), "Users", 4, 0),
            dir_entry(7, Some(1), "Me", 3, 0),
            file_entry(8, Some(2), "a.txt", 100),
            file_entry(9, Some(2), "comma,name.txt", 200),
            file_entry(10, Some(2), "say \"hi\".txt", 300),
            file_entry(11, Some(2), "line\nbreak.log", 400),
            dir_entry(12, Some(2), "中文 目录", 1, 0),
            file_entry(13, Some(7), "深层.bin", 500),
        ];
        let mut tree = Tree {
            entries,
            children: Vec::new(),
            root_label: "C:\\".to_string(),
            pruned: Default::default(),
            summary: ScanSummary {
                mode: ScanMode::Mft,
                elapsed_ms: 1234,
                files: 5,
                dirs: 4,
                bytes: 1500,
                alloc: 1596,
                skipped: 0,
                mft_records: Some(9),
                mft_batches: Some(1),
                ..Default::default()
            },
        };
        tree.build_children();
        tree.finalize_totals();
        tree
    }

    // ---------------- JSON ----------------

    #[test]
    fn json_roundtrip_preserves_entries_and_topology() {
        let tree = sample_tree();
        let tmp = TempDir::new("json");
        let path = tmp.file("out.json");
        export_tree(&tree, &path, ExportFormat::Json).expect("JSON 导出应成功");

        let text = std::fs::read_to_string(&path).expect("读取导出文件");
        let v: serde_json::Value = serde_json::from_str(&text).expect("JSON 应可解析");

        assert_eq!(v["root"], serde_json::json!("C:\\"));
        assert_eq!(v["summary"]["mode"], serde_json::json!("Mft"));
        assert_eq!(v["summary"]["elapsed_ms"], serde_json::json!(1234));

        let entries = v["entries"].as_array().expect("entries 应为数组");
        assert_eq!(entries.len(), tree.entries.len(), "entry 数应与树节点数一致");

        // 字段完整（serde_json 默认按字母序存放对象键，故比较集合；文本顺序另行断言）。
        let mut keys: Vec<&str> = entries[0]
            .as_object()
            .expect("entry 应为对象")
            .keys()
            .map(|k| k.as_str())
            .collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            vec!["alloc", "attrs", "files", "id", "mtime", "name", "parent", "size"],
            "JSON entry 字段应与契约一致"
        );
        // 写出顺序即契约顺序：id,parent,name,...
        assert!(
            text.contains("{\"id\":5,\"parent\":null,\"name\":"),
            "JSON 字段书写顺序应为 id,parent,name,...：\n{text}"
        );
        assert!(entries[0]["parent"].is_null(), "根节点 parent 应为 null");

        // 树关系可重建：每个非根节点的 parent 下标指向真实节点，且能上溯到根。
        for (i, e) in entries.iter().enumerate() {
            if i == 0 {
                continue;
            }
            let p = e["parent"].as_u64().expect("非根节点应有 parent") as usize;
            assert!(p < entries.len(), "parent 下标必须有效");
            let mut cur = i;
            let mut guard = 0;
            while cur != 0 {
                let pp = entries[cur]["parent"]
                    .as_u64()
                    .expect("链上节点应有 parent") as usize;
                cur = pp;
                guard += 1;
                assert!(guard <= entries.len(), "父链不应成环");
            }
        }
    }

    #[test]
    fn json_escapes_special_names() {
        let tree = sample_tree();
        let tmp = TempDir::new("json_escape");
        let path = tmp.file("out.json");
        export_tree(&tree, &path, ExportFormat::Json).expect("JSON 导出应成功");
        let text = std::fs::read_to_string(&path).expect("读取导出文件");
        let v: serde_json::Value = serde_json::from_str(&text).expect("JSON 应可解析");
        let names: Vec<String> = v["entries"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e["name"].as_str().unwrap().to_string())
            .collect();
        assert!(names.contains(&"say \"hi\".txt".to_string()));
        assert!(names.contains(&"line\nbreak.log".to_string()));
        assert!(names.contains(&"中文 目录".to_string()));
    }

    #[test]
    fn json_empty_tree_is_valid() {
        let tree = Tree::default();
        let mut buf: Vec<u8> = Vec::new();
        write_json(&mut buf, &tree).expect("空树也应写出合法 JSON");
        let v: serde_json::Value = serde_json::from_slice(&buf).expect("空树 JSON 应可解析");
        assert_eq!(v["entries"].as_array().unwrap().len(), 0);
    }

    // ---------------- CSV ----------------

    /// 极简 RFC 4180 解析器（测试专用）：支持引号包裹、`""` 转义、CRLF/LF。
    fn parse_csv(text: &str) -> Vec<Vec<String>> {
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        let mut rows = Vec::new();
        let mut row = Vec::new();
        let mut field = String::new();
        let mut in_quotes = false;
        let mut chars = text.chars().peekable();
        while let Some(c) = chars.next() {
            if in_quotes {
                if c == '"' {
                    if chars.peek() == Some(&'"') {
                        chars.next();
                        field.push('"');
                    } else {
                        in_quotes = false;
                    }
                } else {
                    field.push(c);
                }
                continue;
            }
            match c {
                '"' => in_quotes = true,
                ',' => {
                    row.push(std::mem::take(&mut field));
                }
                '\r' => {
                    if chars.peek() == Some(&'\n') {
                        chars.next();
                    }
                    row.push(std::mem::take(&mut field));
                    rows.push(std::mem::take(&mut row));
                }
                '\n' => {
                    row.push(std::mem::take(&mut field));
                    rows.push(std::mem::take(&mut row));
                }
                _ => field.push(c),
            }
        }
        if !field.is_empty() || !row.is_empty() {
            row.push(field);
            rows.push(row);
        }
        rows
    }

    #[test]
    fn csv_row_count_and_header() {
        let tree = sample_tree();
        let tmp = TempDir::new("csv");
        let path = tmp.file("out.csv");
        export_tree(&tree, &path, ExportFormat::Csv).expect("CSV 导出应成功");

        let text = std::fs::read_to_string(&path).expect("读取导出文件");
        assert!(text.starts_with('\u{feff}'), "CSV 应带 UTF-8 BOM（Excel 兼容）");
        let rows = parse_csv(&text);
        assert_eq!(rows.len(), tree.entries.len() + 1, "行数 = 节点数 + 1");
        assert_eq!(
            rows[0],
            vec!["id", "parent", "name", "size", "alloc", "files", "mtime", "attrs"]
        );
        for r in &rows[1..] {
            assert_eq!(r.len(), 8, "每行固定 8 列：{r:?}");
        }
    }

    #[test]
    fn csv_name_column_is_relative_path() {
        let tree = sample_tree();
        let mut buf: Vec<u8> = Vec::new();
        write_csv(&mut buf, &tree, false).expect("CSV 写出应成功");
        let text = String::from_utf8(buf).expect("CSV 应可被当作 UTF-8 读取");
        assert!(!text.starts_with('\u{feff}'), "bom=false 时不应带 BOM");
        let rows = parse_csv(&text);

        let sep = std::path::MAIN_SEPARATOR;
        // 根自身为空串
        assert_eq!(rows[1][2], "", "根节点的 name 应为空串");
        // Users / Me / a.txt
        assert_eq!(rows[2][2], "Users");
        assert_eq!(rows[3][2], format!("Users{sep}Me"));
        assert_eq!(rows[4][2], format!("Users{sep}Me{sep}a.txt"));
    }

    #[test]
    fn csv_escapes_comma_quote_and_newline() {
        let tree = sample_tree();
        let mut buf: Vec<u8> = Vec::new();
        write_csv(&mut buf, &tree, false).expect("CSV 写出应成功");
        let text = String::from_utf8(buf).expect("CSV 应可被当作 UTF-8 读取");
        let sep = std::path::MAIN_SEPARATOR;

        // 原始文本里，含特殊字符的字段必须被引号包裹；内部引号双写。
        assert!(
            text.contains(&format!("\"Users{sep}Me{sep}comma,name.txt\"")),
            "含逗号的路径应被引号包裹"
        );
        assert!(
            text.contains("say \"\"hi\"\".txt"),
            "内部双引号应双写为 \"\""
        );

        // 用标准解析器读回：值应与原始名字一致（含换行与引号）。
        let rows = parse_csv(&text);
        let by_path = |p: &str| -> &Vec<String> {
            rows.iter().find(|r| r[2] == p).expect("应能找到该路径行")
        };
        assert_eq!(by_path(&format!("Users{sep}Me{sep}comma,name.txt"))[1], "2");
        assert_eq!(by_path(&format!("Users{sep}Me{sep}say \"hi\".txt"))[1], "2");
        assert_eq!(
            by_path(&format!("Users{sep}Me{sep}line\nbreak.log"))[1],
            "2",
            "含换行的路径解析后应还原为单个字段"
        );
        // 数字列以十进制文本形式写出
        assert_eq!(by_path(&format!("Users{sep}Me{sep}a.txt"))[3], "100");
    }

    #[test]
    fn csv_empty_tree_only_header() {
        let tree = Tree::default();
        let mut buf: Vec<u8> = Vec::new();
        write_csv(&mut buf, &tree, true).expect("空树 CSV 应成功");
        let text = String::from_utf8(buf).unwrap();
        let rows = parse_csv(&text);
        assert_eq!(rows.len(), 1, "空树只有表头一行");
        assert_eq!(rows[0].len(), 8);
    }

    // ---------------- CSV v2（10 列 + reclaim_class） ----------------

    /// v2 测试用树：根 + Users + 4 个文件（含同大小两条，用于验证排序稳定性）。
    ///
    /// 下标：0 根 / 1 Users / 2 a.txt(100) / 3 b.bin(5000) / 4 c.tmp(300)
    ///       / 5 same1.bin(500) / 6 same2.bin(500)
    fn agent_tree() -> Tree {
        Tree {
            entries: vec![
                dir_entry(1, None, "C:\\", 1, 0),
                dir_entry(2, Some(0), "Users", 4, 0),
                file_entry(3, Some(1), "a.txt", 100),
                file_entry(4, Some(1), "b.bin", 5000),
                file_entry(5, Some(1), "c.tmp", 300),
                file_entry(6, Some(1), "same1.bin", 500),
                file_entry(7, Some(1), "same2.bin", 500),
            ],
            children: Vec::new(),
            root_label: "C:\\".to_string(),
            summary: ScanSummary::default(),
            pruned: Default::default(),
        }
    }

    /// 把 v2 输出解析成 (表头, 数据行) —— 复用本模块的 RFC 4180 解析器。
    fn parse_agent(buf: Vec<u8>) -> (Vec<String>, Vec<Vec<String>>) {
        let text = String::from_utf8(buf).expect("v2 CSV 应为 UTF-8");
        let mut rows = parse_csv(&text);
        let header = rows.remove(0);
        (header, rows)
    }

    #[test]
    fn join_abs_partition_root() {
        // 分区根：C: / C:\ / C:/ 三种写法都补成 C:\ 再拼
        assert_eq!(join_abs("C:", r"a\b"), r"C:\a\b");
        assert_eq!(join_abs(r"C:\", r"a\b"), r"C:\a\b");
        assert_eq!(join_abs("C:/", r"a\b"), r"C:\a\b");
        assert_eq!(join_abs("C:", "a"), r"C:\a");
        // 小写盘符原样保留（不做大小写归一，保持可读）
        assert_eq!(join_abs("d:", r"x\y"), r"d:\x\y");
        // rel 自身带前导分隔符 / 重复分隔符时折叠，不产生 C:\\a
        assert_eq!(join_abs("C:", r"\a\\b"), r"C:\a\b");
        assert_eq!(join_abs("C:", "a/b"), r"C:\a\b");
    }

    #[test]
    fn join_abs_dir_root() {
        // 目录根（非分区根）：直接接一个分隔符，不加尾分隔符
        assert_eq!(join_abs(r"D:\data", "x"), r"D:\data\x");
        assert_eq!(join_abs(r"D:\data\", r"x\y"), r"D:\data\x\y");
        assert_eq!(join_abs("D:/data", "x/y"), r"D:\data\x\y");
        // 前缀相同的兄弟目录不会互相污染（纯拼接，不做前缀判断）
        assert_eq!(join_abs(r"D:\database", "x"), r"D:\database\x");
    }

    #[test]
    fn join_abs_empty_rel_is_root() {
        // rel 为空 → 根本身；分区根补 \，目录根保持原样
        assert_eq!(join_abs("C:", ""), r"C:\");
        assert_eq!(join_abs(r"C:\", ""), r"C:\");
        assert_eq!(join_abs(r"D:\data", ""), r"D:\data");
        assert_eq!(join_abs(r"D:\data\", ""), r"D:\data");
        // 根为空时不 panic，直接返回 rel
        assert_eq!(join_abs("", r"a\b"), r"a\b");
        assert_eq!(join_abs("", ""), "");
    }

    #[test]
    fn write_csv_agent_header_and_rows() {
        let tree = agent_tree();
        let mut buf: Vec<u8> = Vec::new();
        let n = write_csv_agent(
            &mut buf,
            &tree,
            true,
            "C:",
            r"C:\Apps\SpaceLens",
            1_700_000_000,
            None,
        )
        .expect("v2 CSV 写出应成功");
        assert_eq!(n, tree.entries.len(), "返回数据行数应等于节点数");

        assert!(
            buf.starts_with(CSV_UTF8_BOM),
            "bom=true 时应以 UTF-8 BOM 开头"
        );
        let (header, rows) = parse_agent(buf);
        assert_eq!(header.len(), 10, "v2 必须 10 列");
        assert_eq!(header.join(","), CSV_HEADER_V2);
        assert_eq!(
            &header[..8],
            CSV_HEADER.split(',').collect::<Vec<_>>().as_slice(),
            "v2 前 8 列必须与 v1 表头一致"
        );
        assert_eq!(rows.len(), 7);
        for r in &rows {
            assert_eq!(r.len(), 10, "每行 10 列：{r:?}");
        }

        // 根行：name 空串、path_abs 为分区根、类别为 system_protected
        assert_eq!(rows[0][0], "1", "id");
        assert_eq!(rows[0][1], "", "根无 parent");
        assert_eq!(rows[0][2], "", "根 name 为空串");
        assert_eq!(rows[0][8], r"C:\", "根 path_abs");
        assert_eq!(rows[0][9], "system_protected", "扫描根自身受保护");

        // 子目录 / 文件：相对 name + 绝对 path_abs
        assert_eq!(rows[1][2], "Users");
        assert_eq!(rows[1][8], r"C:\Users");
        assert_eq!(rows[1][9], "unknown");

        assert_eq!(rows[2][2], r"Users\a.txt");
        assert_eq!(rows[2][8], r"C:\Users\a.txt");
        assert_eq!(rows[2][9], "unknown");
        assert_eq!(rows[2][3], "100", "size 列");

        // .tmp → temp
        assert_eq!(rows[4][9], "temp");

        // bom=false 时不写 BOM，且行内容一致
        let mut buf2: Vec<u8> = Vec::new();
        let n2 = write_csv_agent(
            &mut buf2,
            &tree,
            false,
            "C:",
            r"C:\Apps\SpaceLens",
            1_700_000_000,
            None,
        )
        .expect("v2 CSV 写出应成功");
        assert_eq!(n2, 7);
        assert!(!buf2.starts_with(CSV_UTF8_BOM), "bom=false 不应有 BOM");
        assert_eq!(parse_agent(buf2).1, rows);
    }

    #[test]
    fn write_csv_agent_top_limits_and_sorts() {
        let tree = agent_tree();
        let run = |top: Option<usize>| -> (usize, Vec<Vec<String>>) {
            let mut buf: Vec<u8> = Vec::new();
            let n = write_csv_agent(
                &mut buf,
                &tree,
                false,
                "C:",
                r"C:\Apps\SpaceLens",
                1_700_000_000,
                top,
            )
            .expect("v2 CSV 写出应成功");
            (n, parse_agent(buf).1)
        };

        // top=None：全量，保持树顺序
        let (n_all, rows_all) = run(None);
        assert_eq!(n_all, 7);
        assert_eq!(rows_all.len(), 7);
        assert_eq!(rows_all[2][2], r"Users\a.txt", "None 时按树顺序");

        // top=Some(4)：按 size 降序，同大小保持原树顺序（same1 在 same2 前）
        let (n4, rows4) = run(Some(4));
        assert_eq!(n4, 4);
        assert_eq!(rows4.len(), 4);
        let names: Vec<&str> = rows4.iter().map(|r| r[2].as_str()).collect();
        assert_eq!(
            names,
            vec![
                r"Users\b.bin",     // 5000
                r"Users\same1.bin", // 500（稳定：原树顺序在前）
                r"Users\same2.bin", // 500
                r"Users\c.tmp",     // 300
            ],
            "top 应按 size 降序且同大小稳定"
        );
        // 排序不改变父子关系字段：b.bin 的 parent 仍是 1
        assert_eq!(rows4[0][1], "1");

        // top=Some(0)：只有表头，返回 0
        let (n0, rows0) = run(Some(0));
        assert_eq!(n0, 0);
        assert!(rows0.is_empty());

        // top 大于节点数：全量
        let (n99, rows99) = run(Some(99));
        assert_eq!(n99, 7);
        assert_eq!(rows99.len(), 7);
        // 全量 top 输出也应是 size 降序（第一行 5000）
        assert_eq!(rows99[0][2], r"Users\b.bin");
    }

    #[test]
    fn legacy_write_csv_unchanged() {
        // A10/A9 守卫：v1 表头仍为 8 列，且输出逐字节等于固定黄金串。
        assert_eq!(CSV_HEADER.split(',').count(), 8, "v1 表头必须仍是 8 列");
        assert!(!CSV_HEADER.contains("path_abs"), "v1 表头不得出现 v2 列");
        assert_eq!(CSV_HEADER_V2.split(',').count(), 10, "v2 表头必须 10 列");

        let tree = Tree {
            entries: vec![
                dir_entry(1, None, "C:\\", 1, 0),
                file_entry(2, Some(0), "a.txt", 100),
            ],
            children: Vec::new(),
            root_label: "C:\\".to_string(),
            summary: ScanSummary::default(),
            pruned: Default::default(),
        };
        let mut buf: Vec<u8> = Vec::new();
        write_csv(&mut buf, &tree, false).expect("v1 CSV 写出应成功");
        let text = String::from_utf8(buf).expect("v1 CSV 应为 UTF-8");

        let expected = concat!(
            "id,parent,name,size,alloc,files,mtime,attrs\r\n",
            "1,,,0,0,1,1700000000,1\r\n",
            "2,0,a.txt,100,4196,1,1700000000,0\r\n",
        );
        assert_eq!(text, expected, "v1 CSV 输出必须与黄金串逐字节一致");

        // 行数 = 节点数 + 1，列数 = 8
        let rows = parse_csv(&text);
        assert_eq!(rows.len(), tree.entries.len() + 1);
        assert!(rows.iter().all(|r| r.len() == 8));
    }

    // ---------------- 健壮性 ----------------

    #[test]
    fn export_to_missing_dir_returns_err() {
        let tree = sample_tree();
        let tmp = TempDir::new("missing");
        let path = tmp.file("no_such_dir").join("out.json");
        let err = export_tree(&tree, &path, ExportFormat::Json)
            .expect_err("父目录不存在时应返回 Err 而不是 panic");
        assert_eq!(err.kind(), std::io::ErrorKind::NotFound);
        assert!(!path.exists(), "失败时不应留下文件");
    }

    #[test]
    fn relative_path_survives_broken_parent_chain() {
        // 自指父节点 + 越界父节点：不得死循环、不得 panic。
        let entries = vec![
            dir_entry(1, None, "root", 0, 0),
            dir_entry(2, Some(1), "selfref", 0, 0),
            dir_entry(3, Some(99), "dangling", 0, 0),
        ];
        let tree = Tree {
            entries,
            children: Vec::new(),
            root_label: "X:\\".into(),
            summary: ScanSummary::default(),
            pruned: Default::default(),
        };
        let mut buf: Vec<u8> = Vec::new();
        write_csv(&mut buf, &tree, false).expect("异常父链不应导致失败");
        let text = String::from_utf8(buf).unwrap();
        let rows = parse_csv(&text);
        assert_eq!(rows.len(), 4);
        // 自指：上溯立即停止，路径只有自身名字
        assert_eq!(rows[2][2], "selfref");
    }

    #[test]
    fn export_does_not_touch_victim_paths() {
        // A8：导出只在目标文件产生写入；同目录下不出现其它文件。
        let tree = sample_tree();
        let tmp = TempDir::new("a8");
        let path = tmp.file("out.csv");
        export_tree(&tree, &path, ExportFormat::Csv).expect("CSV 导出应成功");
        let mut names: Vec<String> = std::fs::read_dir(&tmp.0)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
            .collect();
        names.sort();
        assert_eq!(names, vec!["out.csv".to_string()], "除目标文件外不应有任何写操作");
    }

    #[test]
    fn large_tree_export_is_linear_and_paths_are_built_on_demand() {
        // 200k 节点、深 3 层的扁平卷：导出应完成且不因"常驻长路径"而爆内存。
        let mut entries = vec![dir_entry(1, None, "D:\\", 0, 0)];
        let mut id = 2u64;
        entries.push(dir_entry(id, Some(0), "dir0", 0, 0));
        id += 1;
        let dir0 = 1u32;
        for i in 0..200_000u32 {
            entries.push(file_entry(id, Some(dir0), &format!("f{i}.bin"), i as u64));
            id += 1;
        }
        let tree = Tree {
            entries,
            children: Vec::new(),
            root_label: "D:\\".into(),
            summary: ScanSummary::default(),
            pruned: Default::default(),
        };
        let mut buf: Vec<u8> = Vec::new();
        write_csv(&mut buf, &tree, false).expect("大卷 CSV 应成功");
        let text = String::from_utf8(buf).unwrap();
        assert_eq!(text.lines().count(), tree.entries.len() + 1);
    }

    // ---------------- 便捷入口 ----------------

    #[test]
    fn default_export_name_is_filename_safe() {
        let name = default_export_name("C:\\", ExportFormat::Json);
        assert!(
            name.starts_with(&format!("{}_C_", crate::brand::EXPORT_PREFIX)),
            "实际：{name}"
        );
        assert!(name.ends_with(".json"), "实际：{name}");
        assert!(!name.contains('\\') && !name.contains(':'), "文件名不得含路径分隔符");
        assert_eq!(sanitize_label("C:\\"), "C");
        assert_eq!(sanitize_label("D:\\Work"), "D_Work");
        assert_eq!(sanitize_label(""), "export");
        assert!(default_export_name("D:\\素材库", ExportFormat::Csv).ends_with(".csv"));
    }

    #[test]
    fn export_format_helpers() {
        assert_eq!(ExportFormat::Json.extension(), "json");
        assert_eq!(ExportFormat::Csv.extension(), "csv");
        assert_eq!(ExportFormat::from_extension(".CSV"), Some(ExportFormat::Csv));
        assert_eq!(ExportFormat::from_extension("json"), Some(ExportFormat::Json));
        assert_eq!(ExportFormat::from_extension("txt"), None);
        assert_eq!(
            ExportFormat::from_path(Path::new("a/b/c.Csv")),
            Some(ExportFormat::Csv)
        );
        assert_eq!(ExportFormat::from_path(Path::new("noext")), None);
    }

    // ---------------- 格式化工具（纯函数） ----------------

    mod fmt_tests {
        use super::super::fmt;
        use crate::settings::UnitMode;

        const KB: u64 = 1024;
        const MB: u64 = 1024 * 1024;
        const GB: u64 = 1024 * 1024 * 1024;

        #[test]
        fn format_bytes_auto_boundaries() {
            // 原型 fmt(bytes,'auto')：>=0.95GB → x.x GB；>=0.95MB → x MB；否则 x KB
            assert_eq!(fmt::format_bytes(0, UnitMode::Auto), "0 KB");
            assert_eq!(fmt::format_bytes(1, UnitMode::Auto), "0 KB");
            assert_eq!(fmt::format_bytes(1023, UnitMode::Auto), "1 KB");
            assert_eq!(fmt::format_bytes(KB, UnitMode::Auto), "1 KB");
            assert_eq!(fmt::format_bytes(990_000, UnitMode::Auto), "967 KB");
            // 0.95 MB = 996147.2 字节 → 落在 MB 档
            assert_eq!(fmt::format_bytes(1_000_000, UnitMode::Auto), "1 MB");
            assert_eq!(fmt::format_bytes(MB, UnitMode::Auto), "1 MB");
            assert_eq!(fmt::format_bytes(1_048_576 * 500, UnitMode::Auto), "500 MB");
            // 0.95 GB = 1020055475.2 字节 → 落在 GB 档
            assert_eq!(fmt::format_bytes(1_030_000_000, UnitMode::Auto), "1.0 GB");
            assert!(fmt::format_bytes(1_010_000_000, UnitMode::Auto).ends_with(" MB"));
            assert_eq!(fmt::format_bytes(GB, UnitMode::Auto), "1.0 GB");
            assert_eq!(
                fmt::format_bytes(3 * GB / 2, UnitMode::Auto),
                "1.5 GB",
                "1.5 GB 应保留一位小数"
            );
            assert_eq!(
                fmt::format_bytes((373.3 * GB as f64) as u64, UnitMode::Auto),
                "373.3 GB"
            );
            // 极大值不溢出、不 panic
            assert!(fmt::format_bytes(u64::MAX, UnitMode::Auto).ends_with(" GB"));
        }

        #[test]
        fn format_bytes_forced_units() {
            assert_eq!(fmt::format_bytes(0, UnitMode::Gb), "0.0 GB");
            assert_eq!(fmt::format_bytes(GB, UnitMode::Gb), "1.0 GB");
            assert_eq!(fmt::format_bytes(MB, UnitMode::Gb), "0.0 GB");
            assert_eq!(fmt::format_bytes(0, UnitMode::Mb), "0 MB");
            assert_eq!(fmt::format_bytes(GB, UnitMode::Mb), "1024 MB");
            assert_eq!(fmt::format_bytes(MB, UnitMode::Mb), "1 MB");
            assert_eq!(fmt::format_bytes(0, UnitMode::Kb), "0 KB");
            assert_eq!(fmt::format_bytes(1023, UnitMode::Kb), "1 KB");
            assert_eq!(fmt::format_bytes(MB, UnitMode::Kb), "1024 KB");
        }

        #[test]
        fn format_count_grouping() {
            assert_eq!(fmt::format_count(0), "0");
            assert_eq!(fmt::format_count(7), "7");
            assert_eq!(fmt::format_count(999), "999");
            assert_eq!(fmt::format_count(1000), "1,000");
            assert_eq!(fmt::format_count(1234), "1,234");
            assert_eq!(fmt::format_count(123456), "123,456");
            assert_eq!(fmt::format_count(1234567), "1,234,567");
            assert_eq!(fmt::format_count(u64::MAX), "18,446,744,073,709,551,615");
        }

        #[test]
        fn format_time_known_values() {
            assert_eq!(fmt::format_time(0), fmt::UNKNOWN_TIME);
            assert_eq!(fmt::format_time(-1), fmt::UNKNOWN_TIME);
            assert_eq!(fmt::format_time(1), "1970-01-01");
            assert_eq!(fmt::format_time(1_700_000_000), "2023-11-14");
            assert_eq!(fmt::format_time(1_735_689_600), "2025-01-01");
            assert_eq!(fmt::format_time(951_782_400), "2000-02-29", "闰日");
            assert_eq!(fmt::format_time(1_078_012_800), "2004-02-29", "闰日");
            assert_eq!(fmt::format_time(1_709_164_800), "2024-02-29", "闰日");
            assert_eq!(fmt::format_time(2_000_000_000), "2033-05-18");
        }

        #[test]
        fn format_time_matches_expected_dates_for_spot_values() {
            // 与 PowerShell/[DateTimeOffset]::FromUnixTimeSeconds 对照过的日期
            let cases: [(i64, &str); 5] = [
                (86_400, "1970-01-02"),
                (1_234_567_890, "2009-02-13"),
                (1_600_000_000, "2020-09-13"),
                (1_800_000_000, "2027-01-15"),
                (4_102_444_800, "2100-01-01"),
            ];
            for (ts, want) in cases {
                assert_eq!(fmt::format_time(ts), want, "时间戳 {ts}");
            }
        }

        #[test]
        fn format_compact_stamp_is_stable() {
            assert_eq!(fmt::format_compact_stamp(0), "00000000-0000");
            assert_eq!(fmt::format_compact_stamp(1_700_000_000), "20231114-2213");
            assert_eq!(fmt::format_compact_stamp(1_735_689_600), "20250101-0000");
        }

        #[test]
        fn formatters_are_pure() {
            // 相同入参重复调用必须给出相同结果（无内部状态）。
            let a = fmt::format_bytes(123_456_789, UnitMode::Auto);
            let b = fmt::format_bytes(123_456_789, UnitMode::Auto);
            assert_eq!(a, b);
            assert_eq!(fmt::format_count(999_999), fmt::format_count(999_999));
            assert_eq!(fmt::format_time(1_700_000_000), fmt::format_time(1_700_000_000));
        }
    }

    // ---------------- 诊断（默认 ignore） ----------------

    /// 打印一份真实 CSV / JSON 到 stdout，供 PowerShell `Import-Csv` / `ConvertFrom-Json`
    /// 做端到端核验（导出格式 证据）。默认 `#[ignore]`，不污染常规 `cargo test`。
    ///
    /// ```text
    /// cargo test --lib dump_export_samples -- --ignored --nocapture
    /// ```
    #[test]
    #[ignore = "诊断用：手动触发，产出 PowerShell 端到端核验样本"]
    fn dump_export_samples() {
        let tree = sample_tree();
        let mut csv: Vec<u8> = Vec::new();
        write_csv(&mut csv, &tree, true).expect("CSV 写出");
        let mut json: Vec<u8> = Vec::new();
        write_json(&mut json, &tree).expect("JSON 写出");
        println!("<<<CSV_BEGIN>>>");
        print!("{}", String::from_utf8(csv).expect("CSV 为 UTF-8"));
        println!("<<<CSV_END>>>");
        println!("<<<JSON_BEGIN>>>");
        print!("{}", String::from_utf8(json).expect("JSON 为 UTF-8"));
        println!("<<<JSON_END>>>");
    }
}
