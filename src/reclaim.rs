//! `reclaim_class`：对单个条目做「可回收类别」分类，供 CSV v2 / Agent 报告使用。
//!
//! 本模块**只有纯函数**：不读磁盘、不写文件、不取系统时间
//! （当前时间由调用方以 `now_unix` 传入），因此可被任意单测直接驱动，也满足只读边界 的只读边界。
//!
//! # 分类口径
//! 命中顺序即优先级，**先命中先返回**（高优先级在前）：
//!
//! 1. [`ReclaimClass::SystemProtected`]：扫描根自身、系统目录、以及程序自身安装目录
//! 2. [`ReclaimClass::Cache`]：缓存/临时目录（`\cache\`、`\temp\`、`\tmp\`、WU 下载缓存、`.cache`）
//! 3. [`ReclaimClass::Temp`]：临时文件（名字以 `~` 开头，或扩展名 `tmp`/`temp`/`bak`）
//! 4. [`ReclaimClass::Log`]：日志/转储（`log`/`etl`/`dmp`，或 `memory.dmp`）
//! 5. [`ReclaimClass::Installer`]：安装包（`msi`/`msu`/`msp`）
//! 6. [`ReclaimClass::LargeOld`]：大且旧的文件（见 [`LARGE_OLD_MIN_BYTES`] / [`LARGE_OLD_MIN_AGE_DAYS`]）
//! 7. [`ReclaimClass::Unknown`]：其余
//!
//! 大小写一律不敏感：路径与文件名在比对前转小写。

/// 判定 `LargeOld` 的最小体积：500 MiB。
///
/// **可调参**：如需收紧/放宽"大文件"门槛，只改这里即可，分类逻辑无需改动。
pub const LARGE_OLD_MIN_BYTES: u64 = 500 * 1024 * 1024;

/// 判定 `LargeOld` 的最小年龄（天）。
///
/// **可调参**：180 天是保守默认值；改这里即可整体调整"旧文件"口径。
pub const LARGE_OLD_MIN_AGE_DAYS: i64 = 180;

/// 一天对应的秒数（`LargeOld` 边界计算用）。
pub const SECS_PER_DAY: i64 = 86_400;

/// 可回收类别。`as_str()` 的字符串即 CSV v2 `reclaim_class` 列的取值。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ReclaimClass {
    /// 系统/程序自身依赖，**不建议清理**。
    SystemProtected,
    /// 缓存目录，可重建。
    Cache,
    /// 临时文件。
    Temp,
    /// 日志与内存转储。
    Log,
    /// 安装包残留。
    Installer,
    /// 体积大且长期未修改的文件。
    LargeOld,
    /// 未能归类。
    Unknown,
}

impl ReclaimClass {
    /// CSV / 报告中的稳定字符串标识（小写蛇形，**契约值不可随意改**）。
    pub fn as_str(&self) -> &'static str {
        match self {
            ReclaimClass::SystemProtected => "system_protected",
            ReclaimClass::Cache => "cache",
            ReclaimClass::Temp => "temp",
            ReclaimClass::Log => "log",
            ReclaimClass::Installer => "installer",
            ReclaimClass::LargeOld => "large_old",
            ReclaimClass::Unknown => "unknown",
        }
    }

    /// 全部类别（固定顺序：优先级从高到低），供 UI/报告枚举。
    pub fn all() -> [ReclaimClass; 7] {
        [
            ReclaimClass::SystemProtected,
            ReclaimClass::Cache,
            ReclaimClass::Temp,
            ReclaimClass::Log,
            ReclaimClass::Installer,
            ReclaimClass::LargeOld,
            ReclaimClass::Unknown,
        ]
    }
}

/// 受保护的系统路径片段（小写，含前后分隔符），命中即 `SystemProtected`。
///
/// 注意 `\windows\installer` 是**目录本身**（安装缓存），与 `Installer`（安装包文件）不同。
const PROTECTED_PATH_MARKERS: &[&str] = &[
    r"\windows\system32",
    r"\windows\syswow64",
    r"\windows\winsxs",
    r"\windows\installer",
    r"\$recycle.bin",
    r"\system volume information",
];

/// 缓存目录路径片段（小写）。
const CACHE_PATH_MARKERS: &[&str] = &[
    r"\cache\",
    r"\temp\",
    r"\tmp\",
    r"\softwaredistribution\download",
    r"\.cache\",
    r"\node_modules\.cache\",
];

/// 归类为临时文件的扩展名（小写）。
const TEMP_EXTS: &[&str] = &["tmp", "temp", "bak"];

/// 归类为日志的扩展名（小写）。
const LOG_EXTS: &[&str] = &["log", "etl", "dmp"];

/// 归类为安装包的扩展名（小写）。
const INSTALLER_EXTS: &[&str] = &["msi", "msu", "msp"];

/// 对单个条目分类。
///
/// # 参数
/// - `path_abs`：该条目的绝对路径（由 [`crate::export::join_abs`] 构造）
/// - `name`：条目显示名（不含路径）
/// - `is_dir`：是否为目录（影响 `LargeOld`：只对文件生效）
/// - `size`：逻辑大小（字节）
/// - `mtime_unix`：修改时间（Unix 秒，0 表示未知）
/// - `root_abs`：本次扫描根的绝对路径
/// - `exe_dir`：SpaceLens 自身所在目录（其下内容一律受保护）
/// - `now_unix`：当前时间（Unix 秒），由调用方注入以保证纯函数可测
///
/// 纯函数：同参数必得同结果，无 IO、无全局状态、不 panic。
pub fn classify(
    path_abs: &str,
    name: &str,
    is_dir: bool,
    size: u64,
    mtime_unix: i64,
    root_abs: &str,
    exe_dir: &str,
    now_unix: i64,
) -> ReclaimClass {
    let lower_path = normalize_slashes_to_lower(path_abs);
    let lower_name = name.to_ascii_lowercase();
    // 关键：缓存/日志类判断只看「扫描根之下」的部分。
    // 否则扫描 `%TEMP%\<子目录>` 或 `C:\Projects\temp\...` 时，祖先目录名会把
    // 全部条目误判成 cache（实测事故：整盘 CSV 全是 cache）。
    let rel_probe = relative_probe(&lower_path, root_abs);

    // 1) 系统受保护（优先级最高：System32 下的 Cache 目录也必须算受保护）
    if is_system_protected(&lower_path, path_abs, root_abs, exe_dir) {
        return ReclaimClass::SystemProtected;
    }

    // 2) 缓存目录（只看扫描根之下；`\cache`、`\temp`、`\tmp` 目录本身也算）
    if CACHE_PATH_MARKERS.iter().any(|m| rel_probe.contains(m))
        || ends_with_any(&rel_probe, &[r"\cache", r"\temp", r"\tmp"])
    {
        return ReclaimClass::Cache;
    }

    // 3) 临时文件
    if lower_name.starts_with('~') || ext_in(&lower_name, TEMP_EXTS) {
        return ReclaimClass::Temp;
    }

    // 4) 日志 / 转储
    if ext_in(&lower_name, LOG_EXTS) || lower_name == "memory.dmp" {
        return ReclaimClass::Log;
    }

    // 5) 安装包
    if ext_in(&lower_name, INSTALLER_EXTS) {
        return ReclaimClass::Installer;
    }

    // 6) 大且旧的文件（目录不参与；mtime 未知视为不满足）
    if !is_dir && size >= LARGE_OLD_MIN_BYTES && mtime_unix > 0 {
        let age = now_unix.saturating_sub(mtime_unix);
        if age >= LARGE_OLD_MIN_AGE_DAYS.saturating_mul(SECS_PER_DAY) {
            return ReclaimClass::LargeOld;
        }
    }

    ReclaimClass::Unknown
}

/// 取「扫描根之下」的路径片段（小写、以 `\` 开头），用于匹配缓存/临时目录。
///
/// 例：root=`C:\Users\x\AppData\Local\Temp\proj`，
/// path=`C:\Users\x\AppData\Local\Temp\proj\docs\a.txt` → `\docs\a.txt`。
/// 若直接用完整路径匹配 `\temp\`，会把整个扫描结果误判为 cache（实测事故）。
fn relative_probe(lower_path: &str, root_abs: &str) -> String {
    let root = normalize_slashes_to_lower(root_abs);
    let root_trim = root.trim_end_matches('\\');
    if root_trim.is_empty() {
        return lower_path.to_string();
    }
    if lower_path == root_trim {
        return "\\".to_string();
    }
    if let Some(rest) = lower_path.strip_prefix(root_trim) {
        if rest.starts_with('\\') {
            return rest.to_string();
        }
    }
    lower_path.to_string()
}

/// 是否属于「系统受保护」：扫描根自身、受保护系统路径、或位于程序自身目录下。
fn is_system_protected(
    lower_path: &str,
    path_abs: &str,
    root_abs: &str,
    exe_dir: &str,
) -> bool {
    // 扫描根自身（"C:\" 与 "C:" 视为同一路径）
    if same_path(path_abs, root_abs) {
        return true;
    }
    // 受保护系统目录（路径任一位置命中即算）
    if PROTECTED_PATH_MARKERS
        .iter()
        .any(|m| lower_path.contains(m))
    {
        return true;
    }
    // 程序自身目录之下
    if !exe_dir.trim().is_empty() {
        let exe_lower = normalize_slashes_to_lower(exe_dir);
        let exe_lower = exe_lower.trim_end_matches('\\');
        if !exe_lower.is_empty()
            && (same_path(path_abs, exe_dir)
                || lower_path.starts_with(&format!("{exe_lower}\\")))
        {
            return true;
        }
    }
    false
}

/// 路径归一化：`/` → `\`，转小写（ASCII 折叠，非 ASCII 保持原样）。
fn normalize_slashes_to_lower(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '/' => '\\',
            _ => c.to_ascii_lowercase(),
        })
        .collect()
}

/// 两个路径是否等价：忽略大小写、`/` 与 `\` 差异、末尾分隔符差异。
fn same_path(a: &str, b: &str) -> bool {
    let norm = |s: &str| normalize_slashes_to_lower(s).trim_end_matches('\\').to_string();
    !a.trim().is_empty() && norm(a) == norm(b)
}

/// 扩展名（小写、不含点）是否落在给定集合中。
fn ext_in(lower_name: &str, exts: &[&str]) -> bool {
    match lower_name.rsplit_once('.') {
        Some((_, ext)) if !ext.is_empty() => exts.contains(&ext),
        _ => false,
    }
}

/// 路径是否以给定后缀之一结尾（用于 `\cache`、`\temp`、`\tmp` 目录本身）。
fn ends_with_any(s: &str, suffixes: &[&str]) -> bool {
    suffixes.iter().any(|suf| s.ends_with(suf))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 便于构造调用：默认 `root="C:\"`、`exe_dir="C:\Apps\SpaceLens"`、`now` 固定。
    const NOW: i64 = 1_700_000_000;
    const ROOT: &str = "C:\\";
    const EXE_DIR: &str = "C:\\Apps\\SpaceLens";

    fn cls(path: &str, name: &str, is_dir: bool, size: u64, mtime: i64) -> ReclaimClass {
        classify(path, name, is_dir, size, mtime, ROOT, EXE_DIR, NOW)
    }

    fn aged(days: i64) -> i64 {
        NOW - days * SECS_PER_DAY
    }

    // ---------------- 优先级 ----------------

    #[test]
    fn classify_ignores_ancestor_temp_in_scan_root() {
        // 实测事故：扫描 %TEMP%\proj 时，祖先路径含 \temp\ 导致全部条目被判 cache。
        // 正确行为：只看扫描根之下，故 docs/a.txt 应为 unknown。
        let root = r"C:\Users\Me\AppData\Local\Temp\proj";
        let p = r"C:\Users\Me\AppData\Local\Temp\proj\docs\a.txt";
        assert_eq!(
            classify(p, "a.txt", false, 10, NOW, root, EXE_DIR, NOW),
            ReclaimClass::Unknown,
            "祖先目录含 temp 不应影响分类"
        );
        // 但扫描根之下的 cache 目录仍应识别
        let p2 = r"C:\Users\Me\AppData\Local\Temp\proj\app\Cache\x.bin";
        assert_eq!(
            classify(p2, "x.bin", false, 10, NOW, root, EXE_DIR, NOW),
            ReclaimClass::Cache
        );
        // 根自身仍是受保护
        assert_eq!(
            classify(root, "", true, 0, NOW, root, EXE_DIR, NOW),
            ReclaimClass::SystemProtected
        );
    }

    #[test]
    fn classify_large_old_not_hijacked_by_ancestor_temp() {
        const MB: u64 = 1024 * 1024;
        let root = r"C:\Users\Me\AppData\Local\Temp\proj";
        let p = r"C:\Users\Me\AppData\Local\Temp\proj\big-old.bin";
        assert_eq!(
            classify(p, "big-old.bin", false, 600 * MB, aged(200), root, EXE_DIR, NOW),
            ReclaimClass::LargeOld,
            "大旧文件不应因祖先 temp 被误判为 cache"
        );
    }

    #[test]
    fn classify_system_protected_beats_cache() {
        // System32 下同时含 `\cache\` 的目录：必须判为 system_protected，而不是 cache。
        let c = cls(
            r"C:\Windows\System32\Cache",
            "Cache",
            true,
            0,
            NOW,
        );
        assert_eq!(c, ReclaimClass::SystemProtected);
        assert_eq!(c.as_str(), "system_protected");

        // WinSxS / $Recycle.Bin / System Volume Information 同样受保护
        for p in [
            r"C:\Windows\WinSxS\Temp",
            r"C:\$Recycle.Bin\S-1-5-21",
            r"C:\System Volume Information\tracking.log",
        ] {
            assert_eq!(
                cls(p, "x", true, 0, NOW),
                ReclaimClass::SystemProtected,
                "{p} 应受保护"
            );
        }

        // \Windows\Installer 是目录本身 → 受保护，而不是 installer
        assert_eq!(
            cls(r"C:\Windows\Installer", "Installer", true, 0, NOW),
            ReclaimClass::SystemProtected
        );
    }

    #[test]
    fn classify_root_itself_is_protected() {
        assert_eq!(
            classify("C:\\", "C:\\", true, 0, NOW, ROOT, EXE_DIR, NOW),
            ReclaimClass::SystemProtected
        );
        // 无尾分隔符的根写法也等价
        assert_eq!(
            classify("C:", "C:", true, 0, NOW, ROOT, EXE_DIR, NOW),
            ReclaimClass::SystemProtected
        );
        // 大小写不敏感
        assert_eq!(
            classify("c:\\", "c:\\", true, 0, NOW, ROOT, EXE_DIR, NOW),
            ReclaimClass::SystemProtected
        );
    }

    #[test]
    fn classify_exe_dir_is_protected() {
        // 程序自身目录及其下内容受保护
        assert_eq!(
            classify(EXE_DIR, "SpaceLens", true, 0, NOW, ROOT, EXE_DIR, NOW),
            ReclaimClass::SystemProtected
        );
        assert_eq!(
            classify(
                r"C:\Apps\SpaceLens\logs\app.log",
                "app.log",
                false,
                1024,
                NOW,
                ROOT,
                EXE_DIR,
                NOW
            ),
            ReclaimClass::SystemProtected,
            "程序自身目录下的 log 也不得判为 log"
        );
        // 同名前缀的兄弟目录不受保护
        assert_ne!(
            classify(
                r"C:\Apps\SpaceLens2\app.log",
                "app.log",
                false,
                1024,
                NOW,
                ROOT,
                EXE_DIR,
                NOW
            ),
            ReclaimClass::SystemProtected
        );
        // exe_dir 为空时该规则不生效（不 panic、不误判）
        assert_eq!(
            classify(r"C:\x\a.bin", "a.bin", false, 10, NOW, ROOT, "", NOW),
            ReclaimClass::Unknown
        );
    }

    // ---------------- 各分类命中 ----------------

    #[test]
    fn classify_cache_temp_log_installer() {
        // cache
        for p in [
            r"C:\Users\Me\AppData\Local\Chrome\User Data\Default\Cache\data_1",
            r"C:\Users\Me\AppData\Local\Temp\a.bin",
            r"C:\Windows\SoftwareDistribution\Download\abc",
            r"C:\proj\node_modules\.cache\webpack\x",
            r"D:\data\cache",
        ] {
            assert_eq!(cls(p, "x", false, 0, NOW), ReclaimClass::Cache, "{p}");
        }

        // temp：名字以 ~ 开头，或扩展名 tmp/temp/bak
        assert_eq!(cls(r"D:\docs\~$report.docx", "~$report.docx", false, 0, NOW), ReclaimClass::Temp);
        assert_eq!(cls(r"D:\docs\scratch.tmp", "scratch.tmp", false, 0, NOW), ReclaimClass::Temp);
        assert_eq!(cls(r"D:\docs\old.TEMP", "old.TEMP", false, 0, NOW), ReclaimClass::Temp);
        assert_eq!(cls(r"D:\docs\data.BAK", "data.BAK", false, 0, NOW), ReclaimClass::Temp);

        // log / 转储
        assert_eq!(cls(r"D:\app\app.log", "app.log", false, 0, NOW), ReclaimClass::Log);
        assert_eq!(cls(r"D:\trace\boot.etl", "boot.etl", false, 0, NOW), ReclaimClass::Log);
        assert_eq!(cls(r"C:\Windows\MEMORY.DMP", "MEMORY.DMP", false, 0, NOW), ReclaimClass::Log);
        assert_eq!(cls(r"D:\crash\mini.dmp", "mini.dmp", false, 0, NOW), ReclaimClass::Log);

        // installer
        assert_eq!(cls(r"D:\dl\setup.msi", "setup.msi", false, 0, NOW), ReclaimClass::Installer);
        assert_eq!(cls(r"D:\dl\kb.msu", "kb.msu", false, 0, NOW), ReclaimClass::Installer);
        assert_eq!(cls(r"D:\dl\patch.msp", "patch.msp", false, 0, NOW), ReclaimClass::Installer);

        // unknown
        assert_eq!(cls(r"D:\proj\main.rs", "main.rs", false, 0, NOW), ReclaimClass::Unknown);
        assert_eq!(cls(r"D:\proj\src", "src", true, 0, NOW), ReclaimClass::Unknown);
    }

    #[test]
    fn classify_large_old_boundaries() {
        const MB: u64 = 1024 * 1024;
        let old = aged(200);

        // 体积边界：499MB 不满足，500MB 满足
        assert_eq!(
            cls(r"D:\big\x.bin", "x.bin", false, 499 * MB, old),
            ReclaimClass::Unknown,
            "499MB 低于门槛"
        );
        assert_eq!(
            cls(r"D:\big\x.bin", "x.bin", false, 500 * MB, old),
            ReclaimClass::LargeOld,
            "500MB 恰好达标"
        );

        // 年龄边界：179 天不满足，180 天满足
        assert_eq!(
            cls(r"D:\big\x.bin", "x.bin", false, 500 * MB, aged(179)),
            ReclaimClass::Unknown,
            "179 天不足"
        );
        assert_eq!(
            cls(r"D:\big\x.bin", "x.bin", false, 500 * MB, aged(180)),
            ReclaimClass::LargeOld,
            "180 天达标"
        );

        // 目录不参与 large_old（即使大且旧）
        assert_eq!(
            cls(r"D:\big", "big", true, 500 * MB, aged(400)),
            ReclaimClass::Unknown
        );

        // mtime 未知（0）不下结论
        assert_eq!(
            cls(r"D:\big\x.bin", "x.bin", false, 500 * MB, 0),
            ReclaimClass::Unknown
        );

        // 未来时间戳（now < mtime）不 panic、不误判
        assert_eq!(
            cls(r"D:\big\x.bin", "x.bin", false, 500 * MB, NOW + 10_000),
            ReclaimClass::Unknown
        );
    }

    // ---------------- 辅助函数 ----------------

    #[test]
    fn reclaim_class_strings_are_stable() {
        let want = [
            (ReclaimClass::SystemProtected, "system_protected"),
            (ReclaimClass::Cache, "cache"),
            (ReclaimClass::Temp, "temp"),
            (ReclaimClass::Log, "log"),
            (ReclaimClass::Installer, "installer"),
            (ReclaimClass::LargeOld, "large_old"),
            (ReclaimClass::Unknown, "unknown"),
        ];
        assert_eq!(ReclaimClass::all().len(), want.len());
        for (class, s) in want {
            assert_eq!(class.as_str(), s);
        }
    }

    #[test]
    fn classify_is_pure_and_case_insensitive() {
        let a = cls(r"C:\Windows\System32\drivers\etc\hosts", "hosts", false, 1, NOW);
        let b = cls(r"c:/WINDOWS/system32/DRIVERS/etc/hosts", "hosts", false, 1, NOW);
        assert_eq!(a, b, "路径大小写与 / 差异不应改变结果");
        assert_eq!(a, ReclaimClass::SystemProtected);
    }
}