//! 应用层：持有全局状态，把 UI 与扫描引擎解耦。
//!
//! 扫描器通过 `Scanner` trait 注入，便于测试时替换为 mock。
//!
//! # 本模块职责（S3）
//! - **事件泵**：[`AppState::pump_events`] 每帧最多消费 [`PUMP_LIMIT`] 条 [`ScanEvent`]，
//!   避免大卷扫描时 UI 掉帧；扫描中由界面层按 [`REPAINT_AFTER_MS`] 请求重绘。
//! - **错误可见**：[`ScanEvent::Error`] 一律转成可读文案（[`ScanErrorKind::message`] +
//!   原始细节 + 是否已回退），存入 [`ScanRuntime::error_text`]，**不得静默吞掉**。
//! - **取消**：[`ScanEvent::Cancelled`] 保留部分结果（可浏览），复位按钮状态，
//!   记录「停止请求 → 终止事件」延迟（取消时延 ≤ 500 ms）供状态栏展示。
//! - **设置**：启动时 [`Settings::load_or_default`] 注入默认扫描模式与单位。
//! - **磁盘卡片真数据**：[`DrivesProvider`] / [`AppState::drives`]，UI 只读不碰 Win32。
//! - **导出**：[`AppState::export_result`] → `crate::export::export_tree`，默认写到
//!   `%USERPROFILE%\Desktop\`，结果以 [`Toast`] 提示。
//!
//! # 写操作边界
//! 本模块自身不写被扫描卷：扫描/浏览/导出都是只读枚举。设置写盘在 `crate::settings`
//! （`%APPDATA%/SpaceLens/settings.json`）；「删除到回收站」由界面显式确认后交给
//! `crate::shell`（Shell），CLI/Agent 契约仍是只读。
//!
//! # 不 panic
//! 生产代码路径不使用 `unwrap` / `expect` / 索引越界访问；所有 Win32 调用失败都降级为
//! 「卡片禁用 + 原因」或 `Err(String)`，不把 panic 抛给 UI。

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use crate::export::{self, ExportFormat};
use crate::model::Tree;
use crate::scan::{self, ScanErrorKind, ScanEvent, ScanHandle, ScanMode, ScanOptions, ScanSummary};
use crate::settings::Settings;

/// 每帧最多消费的扫描事件数（契约 §6：N = 256）。
pub const PUMP_LIMIT: usize = 256;

/// 扫描中的重绘间隔（毫秒）。
pub const REPAINT_AFTER_MS: u64 = 50;

/// Toast 默认存活时长（毫秒）。
pub const TOAST_TTL_MS: u64 = 6_000;

/// 1 GiB（字节）。
pub const GIB: f64 = 1024.0 * 1024.0 * 1024.0;

// ---------------------------------------------------------------------------
// Scanner 注入点
// ---------------------------------------------------------------------------

/// UI 只依赖此 trait 启动扫描，从而可在 mock 与真实引擎之间切换。
///
/// - 演示模式：注入 `MockScanner`（用示例数据合成事件流）。
/// - S3 集成后：注入 [`RealScanner`]。
pub trait Scanner: Send + Sync {
    fn start(&self, opts: ScanOptions) -> ScanHandle;
}

/// 真实扫描引擎。
pub struct RealScanner;

impl Scanner for RealScanner {
    fn start(&self, opts: ScanOptions) -> ScanHandle {
        scan::start(opts)
    }
}

// ---------------------------------------------------------------------------
// 驱动器枚举（首页磁盘卡片的真实数据源）
// ---------------------------------------------------------------------------

/// 逻辑驱动器类型（`GetDriveTypeW` 的返回值）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DriveKind {
    #[default]
    Unknown,
    /// `DRIVE_NO_ROOT_DIR`：根目录无效。
    NoRootDir,
    /// `DRIVE_REMOVABLE`：可移动磁盘（U 盘 / 存储卡）。
    Removable,
    /// `DRIVE_FIXED`：本地固定磁盘。
    Fixed,
    /// `DRIVE_REMOTE`：网络驱动器。
    Remote,
    /// `DRIVE_CDROM`：光盘。
    CdRom,
    /// `DRIVE_RAMDISK`：内存盘。
    RamDisk,
}

impl DriveKind {
    /// `GetDriveTypeW` 返回值 → 枚举（未知值按 [`DriveKind::Unknown`] 处理）。
    pub fn from_code(code: u32) -> Self {
        // 取值来自 Win32 `winbase.h`（稳定 ABI）；windows-sys 0.59 未导出这些常量。
        const DRIVE_REMOVABLE: u32 = 2;
        const DRIVE_FIXED: u32 = 3;
        const DRIVE_REMOTE: u32 = 4;
        const DRIVE_CDROM: u32 = 5;
        const DRIVE_RAMDISK: u32 = 6;
        const DRIVE_NO_ROOT_DIR: u32 = 1;
        match code {
            DRIVE_REMOVABLE => DriveKind::Removable,
            DRIVE_FIXED => DriveKind::Fixed,
            DRIVE_REMOTE => DriveKind::Remote,
            DRIVE_CDROM => DriveKind::CdRom,
            DRIVE_RAMDISK => DriveKind::RamDisk,
            DRIVE_NO_ROOT_DIR => DriveKind::NoRootDir,
            _ => DriveKind::Unknown,
        }
    }

    /// 中文标签（卷标为空时的占位文本）。
    pub fn label(self) -> &'static str {
        match self {
            DriveKind::Fixed => crate::i18n::t(crate::i18n::Key::LocalDisk),
            DriveKind::Removable => crate::i18n::t(crate::i18n::Key::RemovableDisk),
            DriveKind::Remote => crate::i18n::t(crate::i18n::Key::NetworkDrive),
            DriveKind::CdRom => crate::i18n::t(crate::i18n::Key::OpticalDrive),
            DriveKind::RamDisk => crate::i18n::t(crate::i18n::Key::RamDisk),
            DriveKind::NoRootDir => crate::i18n::t(crate::i18n::Key::DeviceNotReady),
            DriveKind::Unknown => crate::i18n::t(crate::i18n::Key::UnknownDevice),
        }
    }

    pub fn is_fixed(self) -> bool {
        matches!(self, DriveKind::Fixed)
    }
}

/// 首页一张磁盘卡片的后端数据（**UI 不得自己读盘**，一律用 [`AppState::drives`]）。
///
/// 字段形状：`letter` 带冒号（`"C:"`），容量用字节，
/// 比例/着色由 UI 自行计算；`disabled` 为真时 `reason` 一定有可读文案。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Drive {
    /// 盘符，**带冒号**：`"C:"`。
    pub letter: String,
    /// 卷标（可能为空串）。
    pub volume: String,
    /// 文件系统名（`NTFS` / `exFAT` / `FAT32` …；可能为空串）。
    pub fs: String,
    /// 卷总容量（字节）。
    pub total_bytes: u64,
    /// 已用容量（字节）= 总容量 − 剩余容量。
    pub used_bytes: u64,
    /// 是否不可用（无介质 / 设备未就绪 / 容量查询失败）。
    pub disabled: bool,
    /// 不可用原因（`disabled` 为真时非空）。
    pub reason: String,
    /// 驱动器类型。
    pub kind: DriveKind,
}

impl Drive {
    /// 扫描目标路径：`"C:" → "C:\\"`。
    pub fn root_path(&self) -> String {
        format!("{}\\", self.letter)
    }

    pub fn free_bytes(&self) -> u64 {
        self.total_bytes.saturating_sub(self.used_bytes)
    }

    /// 已用比例（0.0–1.0；容量未知时为 0）。
    pub fn used_ratio(&self) -> f64 {
        if self.total_bytes == 0 {
            0.0
        } else {
            (self.used_bytes as f64 / self.total_bytes as f64).clamp(0.0, 1.0)
        }
    }

    /// 已用百分比（0–100）。
    pub fn pct(&self) -> f64 {
        self.used_ratio() * 100.0
    }

    pub fn total_gb(&self) -> f64 {
        self.total_bytes as f64 / GIB
    }

    pub fn used_gb(&self) -> f64 {
        self.used_bytes as f64 / GIB
    }

    pub fn free_gb(&self) -> f64 {
        self.free_bytes() as f64 / GIB
    }

    /// 卷标为空时回退到驱动器类型标签（`"本地磁盘"`）——避免卡片显示空白。
    pub fn display_volume(&self) -> &str {
        if self.volume.is_empty() {
            self.kind.label()
        } else {
            &self.volume
        }
    }

    /// 文件系统为空时的展示文本。
    pub fn display_fs(&self) -> &str {
        if self.fs.is_empty() {
            "—"
        } else {
            &self.fs
        }
    }

    /// 是否显示「空间不足」旗标（原型阈值 > 90%）。
    pub fn is_low_space(&self) -> bool {
        !self.disabled && self.pct() > 90.0
    }
}

/// 磁盘卡片数据源。UI 只看到 [`Drive`]，不接触 Win32。
pub trait DrivesProvider: Send + Sync {
    /// 枚举当前可用逻辑驱动器（失败返回空表，不 panic）。
    fn list(&self) -> Vec<Drive>;
}

/// 真实实现：`GetLogicalDrives` + `GetDriveTypeW` + `GetDiskFreeSpaceExW` + `GetVolumeInformationW`。
pub struct WinDrivesProvider;

impl DrivesProvider for WinDrivesProvider {
    fn list(&self) -> Vec<Drive> {
        list_logical_drives()
    }
}

/// 直接枚举逻辑驱动器（只读；任何单项失败只影响该卡片，不影响其余）。
///
/// 返回按盘符升序排列。非 Windows 平台返回空表（本项目只交付 Windows x64）。
#[cfg(windows)]
pub fn list_logical_drives() -> Vec<Drive> {
    use windows_sys::Win32::Foundation::GetLastError;
    use windows_sys::Win32::Storage::FileSystem::{
        GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW,
    };

    let mask = unsafe { GetLogicalDrives() };
    let mut out = Vec::new();
    if mask == 0 {
        return out;
    }

    for bit in 0..26u32 {
        if mask & (1u32 << bit) == 0 {
            continue;
        }
        let letter = char::from(b'A' + bit as u8);
        let letter = format!("{letter}:");
        let root = format!("{letter}\\");
        let wroot = crate::scan::win::wide(&root);

        let kind = DriveKind::from_code(unsafe { GetDriveTypeW(wroot.as_ptr()) });

        // 卷标 + 文件系统（失败不代表驱动器不可用：FAT/exFAT/无介质都会失败）。
        let mut vol_buf = [0u16; 261];
        let mut fs_buf = [0u16; 64];
        let mut serial = 0u32;
        let mut max_component = 0u32;
        let mut fs_flags = 0u32;
        let vol_ok = unsafe {
            GetVolumeInformationW(
                wroot.as_ptr(),
                vol_buf.as_mut_ptr(),
                vol_buf.len() as u32,
                &mut serial,
                &mut max_component,
                &mut fs_flags,
                fs_buf.as_mut_ptr(),
                fs_buf.len() as u32,
            )
        } != 0;

        // 容量：total / free_total 才是「卷」口径；free_avail 受配额影响，仅作参考。
        let mut free_avail = 0u64;
        let mut total = 0u64;
        let mut free_total = 0u64;
        let space_ok = unsafe {
            GetDiskFreeSpaceExW(wroot.as_ptr(), &mut free_avail, &mut total, &mut free_total)
        } != 0;

        let mut drive = Drive {
            letter,
            kind,
            ..Drive::default()
        };
        if vol_ok {
            drive.volume = crate::scan::win::from_wide(&vol_buf);
            drive.fs = crate::scan::win::from_wide(&fs_buf);
        }
        if space_ok && total > 0 {
            drive.total_bytes = total;
            drive.used_bytes = total.saturating_sub(free_total);
        } else {
            // 设备未就绪（空读卡器 / 无介质光驱 / 断开的网络盘）→ 卡片禁用 + 原因。
            drive.disabled = true;
            let code = unsafe { GetLastError() };
            drive.reason = if code == 0 {
                crate::tf!(crate::i18n::Key::CapacityUnavailable, name = kind.label())
            } else {
                format!("{}（{}）", kind.label(), crate::scan::win::error_text(code))
            };
        }
        out.push(drive);
    }

    out.sort_by(|a, b| a.letter.cmp(&b.letter));
    out
}

/// 非 Windows：没有逻辑驱动器枚举，返回空表（不 panic）。
#[cfg(not(windows))]
pub fn list_logical_drives() -> Vec<Drive> {
    Vec::new()
}

// ---------------------------------------------------------------------------
// 视图状态
// ---------------------------------------------------------------------------

/// 顶层视图状态机。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ViewState {
    #[default]
    Home,
    Scanning,
    Result,
}

/// 一次扫描的运行时状态。
#[derive(Default)]
pub struct ScanRuntime {
    pub handle: Option<ScanHandle>,
    /// 请求扫描时指定的模式（可能是 Auto）。
    pub mode: ScanMode,
    /// Auto 解析后的实际模式与原因，用于状态栏徽标。
    pub started_mode: Option<ScanMode>,
    pub started_reason: Option<String>,
    pub entries_done: u64,
    pub entries_total: Option<u64>,
    /// 真实已处理条目数（文件 + 目录），来自 `ScanEvent::Progress::items_done`。
    ///
    /// 与 `entries_done` **口径不同**：`entries_done` 只服务进度条比例（目录枚举无历史
    /// 分母时会退化为「已完成顶层目录数」），状态栏的「已处理 N 项」必须显示本字段。
    pub items_done: u64,
    pub files_seen: u64,
    pub bytes_seen: u64,
    pub elapsed_ms: u64,
    /// 结构化错误：`(分类, 状态栏短文案)`。
    pub error: Option<(ScanErrorKind, String)>,
    /// 完整可读错误文案（含「是否已回退」），供提示条/状态栏使用。
    pub error_text: Option<String>,
    pub cancelled: bool,
    /// 已收到终止事件（`Done` / `Cancelled` / `Error`）。
    pub finished: bool,
    /// 用户点击「停止」的时刻（用于 A7 的 ≤500ms 判定）。
    pub cancel_requested_at: Option<Instant>,
    /// 停止请求 → `Cancelled` 事件的实际延迟（毫秒）。
    pub cancel_latency_ms: Option<u64>,
}

impl ScanRuntime {
    /// 实际使用的扫描模式（优先 `Started` 回报值）。
    pub fn actual_mode(&self) -> ScanMode {
        self.started_mode.unwrap_or(self.mode)
    }

    /// 进度比例（0.0–1.0）；预算未知时返回 `None`（界面用不确定进度样式）。
    pub fn progress_ratio(&self) -> Option<f32> {
        match self.entries_total {
            Some(total) if total > 0 => {
                Some((self.entries_done as f32 / total as f32).clamp(0.0, 1.0))
            }
            _ => None,
        }
    }

    /// 是否已点了停止但还没等到终止事件（按钮可显示「停止中…」）。
    pub fn is_cancelling(&self) -> bool {
        self.cancel_requested_at.is_some() && !self.finished
    }
}

/// Toast 语义。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToastKind {
    Info,
    Error,
}

/// 一次性提示（导出结果 / 取消 / 错误）。
#[derive(Clone, Debug)]
pub struct Toast {
    pub kind: ToastKind,
    pub text: String,
    pub at: Instant,
    pub ttl_ms: u64,
}

impl Toast {
    pub fn info(text: impl Into<String>) -> Self {
        Self {
            kind: ToastKind::Info,
            text: text.into(),
            at: Instant::now(),
            ttl_ms: TOAST_TTL_MS,
        }
    }

    pub fn error(text: impl Into<String>) -> Self {
        Self {
            kind: ToastKind::Error,
            text: text.into(),
            at: Instant::now(),
            ttl_ms: TOAST_TTL_MS,
        }
    }

    pub fn is_expired(&self) -> bool {
        self.at.elapsed() >= Duration::from_millis(self.ttl_ms)
    }
}

/// 一次导出的记录（供 UI 展示「已导出到 …」与后续复跑证据）。
#[derive(Clone, Debug)]
pub struct ExportRecord {
    pub path: PathBuf,
    pub format: ExportFormat,
    /// 导出的节点数（不含 CSV 表头）。
    pub nodes: usize,
    /// 目标文件大小（字节）。
    pub bytes: u64,
    /// 导出耗时（毫秒）。
    pub elapsed_ms: u64,
    pub at: Instant,
}

/// 后台导出任务的句柄（结果通过 `rx` 回传）。
pub struct ExportJob {
    rx: std::sync::mpsc::Receiver<Result<ExportOutcome, String>>,
    /// 目标路径（完成时用于提示与记录）。
    pub path: PathBuf,
    pub format: ExportFormat,
    /// 导出条目数（不含 CSV 表头）。
    pub nodes: usize,
    pub started: Instant,
}

/// 后台导出完成后的统计。
pub struct ExportOutcome {
    pub bytes: u64,
    pub elapsed_ms: u64,
}

/// 首页「最近扫描」的一条记录（**内存级**，不写盘，进程退出即消失）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecentScan {
    /// 扫描根，如 `C:\` 或 `C:\example\src`。
    pub root: String,
    /// 递归文件数。
    pub files: u64,
    /// 条目总数（文件 + 目录，含根）；下次扫描同一目标时作为进度分母。
    pub entries: u64,
    /// 总字节数。
    pub bytes: u64,
    /// 扫描耗时（毫秒）。
    pub elapsed_ms: u64,
    /// 完成（或被取消）的时刻，供 UI 自己算「3 分钟前」。
    pub finished_at: SystemTime,
    /// 是否被用户取消（UI 显示「已停止」）。
    pub cancelled: bool,
}

/// 归一化扫描根用于比较：去尾部 `\` / `/`、统一小写。
///
/// 同一目标可能以 `C:\`、`C:`、`c:\` 三种写法出现，比较前必须归一。
fn normalize_root(root: &str) -> String {
    root.trim_end_matches(['\\', '/']).to_ascii_lowercase()
}
impl RecentScan {
    /// 距今多久（UI 用它算相对时间；系统时钟回拨时返回 0）。
    pub fn age(&self) -> Duration {
        SystemTime::now()
            .duration_since(self.finished_at)
            .unwrap_or_default()
    }

    /// 便捷展示文本：`3 分钟前` / `2 小时前` / `5 天前`。
    ///
    /// 只是**兜底**文案，UI 若想做得更细（如「今天 09:02」）请直接用 `finished_at`。
    pub fn relative_label(&self) -> String {
        let secs = self.age().as_secs();
        if secs < 60 {
            crate::i18n::t(crate::i18n::Key::JustNow).to_string()
        } else if secs < 3_600 {
            crate::tf!(crate::i18n::Key::MinutesAgo, n = secs / 60)
        } else if secs < 86_400 {
            crate::tf!(crate::i18n::Key::HoursAgo, n = secs / 3_600)
        } else {
            crate::tf!(crate::i18n::Key::DaysAgo, n = secs / 86_400)
        }
    }
}

/// 「最近扫描」最多保留的条数（FIFO 淘汰）。
pub const RECENT_SCAN_LIMIT: usize = 8;

fn normalize_exclusion(path: &str) -> String {
    path.trim().trim_end_matches(['\\', '/']).to_string()
}

/// 一条 GUI 排除规则（路径 + 生效范围）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExclusionRule {
    pub path: String,
    /// `true` = 始终排除（写入设置）；`false` = 仅本次运行。
    pub permanent: bool,
}

/// 全局应用状态。UI 只读/写自己关心的字段，不直接碰扫描线程。
pub struct AppState {
    pub view: ViewState,
    pub scanner: Arc<dyn Scanner>,
    /// 磁盘卡片数据源（可注入，便于测试与后续刷新）。
    pub drives_provider: Arc<dyn DrivesProvider>,
    /// 最近一次枚举到的驱动器（按盘符升序）。
    pub drives: Vec<Drive>,
    pub runtime: ScanRuntime,
    /// 最近一次完成的扫描结果；`None` 表示尚无结果。
    pub tree: Option<Tree>,
    pub summary: Option<ScanSummary>,
    /// 根显示标签（首页状态下为占位）。
    pub root_label: String,
    /// 是否以管理员权限运行（状态栏徽标）。
    pub is_admin: bool,
    /// 启动时加载的用户设置（默认扫描模式 + 单位）。
    pub settings: Settings,
    /// 最近一次导出记录。
    pub last_export: Option<ExportRecord>,
    /// 正在进行的后台导出（`None` = 空闲）。
    pub export_job: Option<ExportJob>,
    /// 是否有导出在进行（UI 置灰用）。
    pub export_busy: bool,
    /// 上次成功导出的目录（下次对话框的默认位置）。
    pub last_export_dir: Option<PathBuf>,
    /// 本次会话内的扫描历史（最新在前，最多 [`RECENT_SCAN_LIMIT`] 条，**不写盘**）。
    pub recent: Vec<RecentScan>,
    /// 本次运行内的临时排除路径（「临时排除」写入；**不落盘**，重启清空）。
    pub session_exclusions: Vec<String>,
    /// 当前结果树是在旧规则下剪枝的；恢复规则后需重扫才能看到被排除项。
    /// 仅成功取得新结果时清除；取消/失败保持。
    pub exclusions_pending_refresh: bool,
    /// 一次性提示（导出/取消/错误）；`None` 或已过期时 UI 不显示。
    pub toast: Option<Toast>,
}

impl AppState {
    /// 用真实扫描器 + 真实驱动器枚举构造（`main.rs` 使用）。
    pub fn new(scanner: Arc<dyn Scanner>) -> Self {
        Self::with_drives(scanner, Arc::new(WinDrivesProvider))
    }

    /// 注入自定义 [`DrivesProvider`]（测试 / 未来模拟）。
    pub fn with_drives(
        scanner: Arc<dyn Scanner>,
        drives_provider: Arc<dyn DrivesProvider>,
    ) -> Self {
        let settings = Settings::load_or_default();
        let mut drives = drives_provider.list();
        drives.sort_by(|a, b| a.letter.cmp(&b.letter));

        // 首页默认目标：第一个可用固定盘，否则 C:\。
        let root_label = drives
            .iter()
            .find(|d| !d.disabled && d.kind.is_fixed())
            .map(Drive::root_path)
            .unwrap_or_else(|| "C:\\".to_string());

        Self {
            view: ViewState::Home,
            scanner,
            drives_provider,
            drives,
            runtime: ScanRuntime {
                mode: settings.default_mode,
                ..ScanRuntime::default()
            },
            tree: None,
            summary: None,
            root_label,
            is_admin: detect_admin(),
            settings,
            last_export: None,
            export_job: None,
            export_busy: false,
            last_export_dir: None,
            recent: Vec::new(),
            session_exclusions: Vec::new(),
            exclusions_pending_refresh: false,
            toast: None,
        }
    }

    // -- 驱动器 -------------------------------------------------------------

    /// 首页磁盘卡片数据（UI 只读；**不要**在 `src/ui/**` 里自己调 Win32）。
    pub fn drives(&self) -> &[Drive] {
        &self.drives
    }

    /// 重新枚举驱动器（U 盘插拔后由 UI「刷新」调用）。
    pub fn refresh_drives(&mut self) {
        let mut drives = self.drives_provider.list();
        drives.sort_by(|a, b| a.letter.cmp(&b.letter));
        self.drives = drives;
    }

    /// 某个根标签（`C:\`、`D:\Work`）所在卷的总容量；找不到返回 `None`。
    pub fn drive_total_bytes_for(&self, label: &str) -> Option<u64> {
        let letter = root_letter(label)?;
        self.drives
            .iter()
            .find(|d| d.letter.eq_ignore_ascii_case(&letter))
            .map(|d| d.total_bytes)
    }

    /// 当前根所在卷的总容量（结果态状态栏「已用 / 剩余」用）。
    pub fn drive_total_bytes(&self) -> Option<u64> {
        self.drive_total_bytes_for(&self.root_label)
    }

    /// 某个根标签所在卷的**已用**容量（权威值，来自卷查询 `GetDiskFreeSpaceEx`）。
    ///
    /// 与「扫描得到的文件大小之和」是**不同口径**：
    /// - 目录枚举路径拿不到分配大小（`alloc` 用逻辑大小近似），且硬链接会被重复计数；
    /// - MFT 路径的 `alloc` 只统计文件 `$DATA`，不含目录索引等元数据开销。
    ///
    /// 实测 C:：目录枚举 80.1 GB / Windows 报告 77.75 GB，直接用扫描总量会让状态栏的
    /// 「剩余」比真实值少约 2.3 GB。因此状态栏优先用这里的权威值。
    pub fn drive_used_bytes_for(&self, label: &str) -> Option<u64> {
        let letter = root_letter(label)?;
        self.drives
            .iter()
            .find(|d| d.letter.eq_ignore_ascii_case(&letter))
            .map(|d| d.used_bytes)
    }

    /// 当前根所在卷的已用容量。
    pub fn drive_used_bytes(&self) -> Option<u64> {
        self.drive_used_bytes_for(&self.root_label)
    }

    /// 当前根是否就是卷根（`C:\`），而不是子目录。
    ///
    /// 只有卷根时，「卷已用 / 卷容量」与这次扫描才有可比性。
    pub fn root_is_volume_root(&self) -> bool {
        let trimmed = self.root_label.trim_end_matches('\\');
        trimmed.len() == 2 && trimmed.ends_with(':')
    }

    // -- 设置 ---------------------------------------------------------------

    /// 设置里的默认扫描模式（命令条「扫描」下拉可作为默认项）。
    pub fn default_mode(&self) -> ScanMode {
        self.settings.default_mode
    }

    /// 设置里的默认单位。
    pub fn default_unit(&self) -> crate::settings::UnitMode {
        self.settings.unit
    }

    // -- 排除列表 -----------------------------------------------------------

    /// 合并「永久排除（设置）」与「临时排除（本会话）」的路径前缀（去重、去尾部斜杠）。
    pub fn exclusion_prefixes(&self) -> Vec<String> {
        let mut out: Vec<String> =
            Vec::with_capacity(self.settings.excluded_paths.len() + self.session_exclusions.len());
        for p in self
            .settings
            .excluded_paths
            .iter()
            .chain(self.session_exclusions.iter())
        {
            let p = p.trim().trim_end_matches(['\\', '/']);
            if p.is_empty() || out.iter().any(|q| q.eq_ignore_ascii_case(p)) {
                continue;
            }
            out.push(p.to_string());
        }
        out
    }

    /// 加入一条**临时**排除路径；返回是否有变化（不落盘）。
    pub fn add_session_exclusion(&mut self, path: &str) -> bool {
        let path = path.trim().trim_end_matches(['\\', '/']);
        if path.is_empty() || self.settings.is_excluded(path) {
            return false;
        }
        if self
            .session_exclusions
            .iter()
            .any(|p| crate::model::path_is_under(path, p))
        {
            return false;
        }
        self.session_exclusions.push(path.to_string());
        true
    }

    /// 当前是否存在任何排除路径。
    pub fn has_exclusions(&self) -> bool {
        !self.settings.excluded_paths.is_empty() || !self.session_exclusions.is_empty()
    }

    /// 管理页展示用的规则列表：路径去重（大小写不敏感），同一路径永久优先。
    /// 永久规则排在临时规则之前，组内按路径排序，保证列表稳定。
    pub fn exclusion_rules(&self) -> Vec<ExclusionRule> {
        let mut rules: Vec<ExclusionRule> = Vec::new();
        for (paths, permanent) in [
            (&self.settings.excluded_paths, true),
            (&self.session_exclusions, false),
        ] {
            for raw in paths {
                let path = normalize_exclusion(raw);
                if path.is_empty()
                    || rules
                        .iter()
                        .any(|r| r.path.eq_ignore_ascii_case(&path))
                {
                    continue;
                }
                rules.push(ExclusionRule { path, permanent });
            }
        }
        rules.sort_by(|a, b| {
            b.permanent
                .cmp(&a.permanent)
                .then_with(|| a.path.to_lowercase().cmp(&b.path.to_lowercase()))
        });
        rules
    }

    /// 当前规则条数（去重后；状态栏「已排除 N 项」）。
    pub fn exclusion_rule_count(&self) -> usize {
        self.exclusion_rules().len()
    }

    /// 当前结果是否需要因恢复规则而重扫。
    pub fn exclusions_need_rescan(&self) -> bool {
        self.exclusions_pending_refresh && self.tree.is_some()
    }

    /// 恢复一条规则（移除该路径在两种范围里的所有精确匹配）。
    ///
    /// 返回 `Ok(Some(parent))` 表示恢复成功，但该路径仍被上级规则覆盖；
    /// 永久规则落盘失败时不做任何修改并返回错误。
    pub fn restore_exclusion(&mut self, path: &str) -> Result<Option<String>, String> {
        let path = normalize_exclusion(path);
        if path.is_empty() {
            return Err("empty exclusion path".to_string());
        }
        let had_permanent = self
            .settings
            .excluded_paths
            .iter()
            .any(|p| normalize_exclusion(p).eq_ignore_ascii_case(&path));
        let had_session = self
            .session_exclusions
            .iter()
            .any(|p| normalize_exclusion(p).eq_ignore_ascii_case(&path));
        if !had_permanent && !had_session {
            return Err("exclusion rule not found".to_string());
        }

        if had_permanent {
            let mut next = self.settings.clone();
            next.excluded_paths
                .retain(|p| !normalize_exclusion(p).eq_ignore_ascii_case(&path));
            next.save().map_err(|e| e.to_string())?;
            self.settings = next;
        }
        self.session_exclusions
            .retain(|p| !normalize_exclusion(p).eq_ignore_ascii_case(&path));
        if self.tree.is_some() {
            self.exclusions_pending_refresh = true;
        }
        Ok(self.strict_parent_cover(&path))
    }

    /// 恢复所有临时规则；返回移除条数。不写设置。
    pub fn restore_all_session_exclusions(&mut self) -> usize {
        let removed = self.session_exclusions.len();
        self.session_exclusions.clear();
        if removed > 0 && self.tree.is_some() {
            self.exclusions_pending_refresh = true;
        }
        removed
    }

    /// 恢复全部规则；返回移除条数。永久规则落盘失败时回滚。
    pub fn restore_all_exclusions(&mut self) -> Result<usize, String> {
        let removed = self.settings.excluded_paths.len() + self.session_exclusions.len();
        if removed == 0 {
            return Ok(0);
        }
        let old_settings = self.settings.clone();
        let old_session = self.session_exclusions.clone();
        let had_permanent = !self.settings.excluded_paths.is_empty();
        self.settings.excluded_paths.clear();
        self.session_exclusions.clear();
        if had_permanent {
            if let Err(e) = self.settings.save() {
                self.settings = old_settings;
                self.session_exclusions = old_session;
                return Err(e.to_string());
            }
        }
        if self.tree.is_some() {
            self.exclusions_pending_refresh = true;
        }
        Ok(removed)
    }

    /// 恢复所有**永久**规则；临时规则不动。落盘失败时回滚。
    pub fn restore_all_permanent_exclusions(&mut self) -> Result<usize, String> {
        let removed = self.settings.excluded_paths.len();
        if removed == 0 {
            return Ok(0);
        }
        let old_settings = self.settings.clone();
        self.settings.excluded_paths.clear();
        if let Err(e) = self.settings.save() {
            self.settings = old_settings;
            return Err(e.to_string());
        }
        if self.tree.is_some() {
            self.exclusions_pending_refresh = true;
        }
        Ok(removed)
    }

    /// 切换一条规则的范围。只改变保留时长，不改变当前结果、不触发重扫。
    pub fn set_exclusion_scope(&mut self, path: &str, permanent: bool) -> Result<(), String> {
        let path = normalize_exclusion(path);
        if path.is_empty() {
            return Err("empty exclusion path".to_string());
        }
        let had_permanent = self
            .settings
            .excluded_paths
            .iter()
            .any(|p| normalize_exclusion(p).eq_ignore_ascii_case(&path));
        let had_session = self
            .session_exclusions
            .iter()
            .any(|p| normalize_exclusion(p).eq_ignore_ascii_case(&path));
        if !had_permanent && !had_session {
            return Err("exclusion rule not found".to_string());
        }

        if permanent {
            if had_permanent {
                // 已有永久规则（可能同时有临时重复项）→ 只去掉临时重复项。
                self.session_exclusions
                    .retain(|p| !normalize_exclusion(p).eq_ignore_ascii_case(&path));
                return Ok(());
            }
            let mut next = self.settings.clone();
            next.excluded_paths.push(path.clone());
            next.save().map_err(|e| e.to_string())?;
            self.settings = next;
            self.session_exclusions
                .retain(|p| !normalize_exclusion(p).eq_ignore_ascii_case(&path));
        } else {
            if had_permanent {
                let mut next = self.settings.clone();
                next.excluded_paths
                    .retain(|p| !normalize_exclusion(p).eq_ignore_ascii_case(&path));
                next.save().map_err(|e| e.to_string())?;
                self.settings = next;
            }
            if !self
                .session_exclusions
                .iter()
                .any(|p| normalize_exclusion(p).eq_ignore_ascii_case(&path))
            {
                self.session_exclusions.push(path);
            }
        }
        Ok(())
    }

    /// 恢复后，仍严格覆盖该路径的上级规则（不含路径自身）。
    fn strict_parent_cover(&self, path: &str) -> Option<String> {
        self.exclusion_prefixes().into_iter().find(|p| {
            !p.eq_ignore_ascii_case(path) && crate::model::path_is_under(path, p)
        })
    }

    /// 按当前树的汇总口径重新生成 [`ScanSummary`]（排除剪枝后调用）。
    pub fn recompute_summary(&mut self) {
        let Some(tree) = self.tree.as_mut() else {
            return;
        };
        let old = tree.summary.clone();
        let mut summary = crate::scan::ctx::summarize(old.mode, old.elapsed_ms, tree, old.skipped);
        summary.pruned_nodes = old.pruned_nodes;
        summary.pruned_bytes = old.pruned_bytes;
        summary.pruned_alloc = old.pruned_alloc;
        summary.mft_records = old.mft_records;
        summary.mft_batches = old.mft_batches;
        tree.summary = summary.clone();
        self.summary = Some(summary);
    }

    // -- 扫描 ---------------------------------------------------------------

    pub fn is_scanning(&self) -> bool {
        self.view == ViewState::Scanning
    }

    /// 同一目标上次扫描得到的条目总数（用作进度分母）；没有历史时返回 `None`。
    ///
    /// 只查未被取消的历史记录；目录枚举模式靠它把进度条变成确定的（见 `ScanOptions::known_total`）。
    pub fn known_total_for(&self, root: &str) -> Option<u64> {
        let want = normalize_root(root);
        self.recent
            .iter()
            .find(|r| !r.cancelled && normalize_root(&r.root) == want)
            .map(|r| r.entries)
            .filter(|n| *n > 0)
    }

    /// 请求开始扫描（由 UI 调用）。
    ///
    /// `mode` 为 [`ScanMode::Auto`] 且设置里配置了非 Auto 的默认模式时，按设置执行
    /// （「启动时注入默认扫描模式」）；否则按调用方给定模式执行，语义不改变。
    pub fn request_scan(&mut self, target: String, mode: ScanMode) {
        if self.view == ViewState::Scanning {
            return;
        }
        let mode = if mode == ScanMode::Auto && self.settings.default_mode != ScanMode::Auto {
            self.settings.default_mode
        } else {
            mode
        };
        let known_total = self.known_total_for(&target);
        let opts = ScanOptions {
            target: target.clone(),
            mode,
            known_total,
            // 界面按 60fps 重绘；上报间隔取 16ms 让进度条每帧都有新值可跟。
            // 扫描器内部还有 10ms 下限，实际约 60 次/秒，对 UI 线程无压力。
            progress_interval_ms: 16,
            ..Default::default()
        };
        self.root_label = target;
        self.tree = None;
        self.summary = None;
        self.runtime = ScanRuntime {
            mode,
            ..ScanRuntime::default()
        };
        self.toast = None;
        self.runtime.handle = Some(self.scanner.start(opts));
        self.view = ViewState::Scanning;
    }

    /// 用设置里的默认模式扫描（「扫描」主按钮可直接调用）。
    pub fn request_scan_default(&mut self, target: String) {
        let mode = self.settings.default_mode;
        self.request_scan(target, mode);
    }

    /// 请求停止（由 UI 调用）；记录时刻用于 A7 的延迟统计。
    pub fn request_cancel(&mut self) {
        if self.runtime.cancel_requested_at.is_none() {
            self.runtime.cancel_requested_at = Some(Instant::now());
        }
        if let Some(h) = &self.runtime.handle {
            h.cancel();
        }
    }

    /// 每帧消费扫描事件：**最多 `limit` 条**（契约 §6，默认 [`PUMP_LIMIT`]）。
    ///
    /// 返回本次消费统计，UI 可据此决定是否立刻再泵一次（`more_pending`）。
    /// 与 `SpaceLensApp::pump_events` 等价；界面层可直接委托给本方法。
    pub fn pump_events(&mut self, limit: usize) -> PumpOutcome {
        if limit == 0 {
            return PumpOutcome::default();
        }
        let mut batch: Vec<ScanEvent> = Vec::new();
        let mut more_pending = false;
        if let Some(handle) = &self.runtime.handle {
            for ev in handle.events.try_iter().take(limit) {
                batch.push(ev);
            }
            more_pending = !handle.events.is_empty();
        }

        let consumed = batch.len();
        let mut terminal = false;
        for ev in batch {
            if matches!(
                ev,
                ScanEvent::Done { .. } | ScanEvent::Cancelled { .. } | ScanEvent::Error { .. }
            ) {
                terminal = true;
            }
            self.on_scan_event(ev);
        }
        if terminal {
            // 终止事件之后 channel 关闭，不再有积压。
            more_pending = false;
        }
        PumpOutcome {
            consumed,
            terminal,
            more_pending,
        }
    }

    /// 下一秒需要立刻重绘吗（扫描中 / 有待消费事件 / 有未过期 toast）。
    pub fn needs_repaint(&self) -> bool {
        self.view == ViewState::Scanning
            || self.runtime.handle.is_some()
            || self.toast.as_ref().is_some_and(|t| !t.is_expired())
    }

    /// 建议的重绘间隔：扫描中 [`REPAINT_AFTER_MS`]，有 toast 时 250ms，否则 `None`。
    pub fn repaint_after(&self) -> Option<Duration> {
        if self.view == ViewState::Scanning || self.runtime.handle.is_some() {
            Some(Duration::from_millis(REPAINT_AFTER_MS))
        } else if self.toast.as_ref().is_some_and(|t| !t.is_expired()) {
            Some(Duration::from_millis(250))
        } else {
            None
        }
    }

    /// 消费一条扫描事件（由帧循环调用）。
    pub fn on_scan_event(&mut self, ev: ScanEvent) {
        match ev {
            ScanEvent::Started { mode, reason } => {
                self.runtime.started_mode = Some(mode);
                self.runtime.started_reason = reason;
            }
            ScanEvent::Progress {
                entries_done,
                entries_total,
                items_done,
                files,
                bytes,
                elapsed_ms,
            } => {
                self.runtime.entries_done = entries_done;
                self.runtime.entries_total = entries_total;
                self.runtime.items_done = items_done;
                self.runtime.files_seen = files;
                self.runtime.bytes_seen = bytes;
                self.runtime.elapsed_ms = elapsed_ms;
            }
            ScanEvent::Batch { total_files, .. } => {
                self.runtime.files_seen = total_files;
            }
            ScanEvent::Done {
                mut tree,
                mut summary,
            } => {
                apply_exclusions_to(&mut tree, &mut summary, &self.exclusion_prefixes());
                self.runtime.elapsed_ms = summary.elapsed_ms;
                self.root_label = tree.root_label.clone();
                self.push_recent(RecentScan {
                    root: tree.root_label.clone(),
                    files: summary.files,
                    entries: tree.entries.len() as u64,
                    bytes: summary.bytes,
                    elapsed_ms: summary.elapsed_ms,
                    finished_at: SystemTime::now(),
                    cancelled: false,
                });
                self.tree = Some(tree);
                self.summary = Some(summary);
                self.runtime.handle = None;
                self.runtime.finished = true;
                self.runtime.cancelled = false;
                self.view = ViewState::Result;
                // 新结果已按当前规则剪枝，旧的「待重扫」提示到此结束。
                self.exclusions_pending_refresh = false;
            }
            ScanEvent::Error { kind, message } => {
                let detail = message.trim().to_string();
                let fallback = self.runtime.started_reason.clone();
                let suffix = error_status_suffix(fallback.as_deref());
                // 状态栏短文案：细节 + 是否回退（保证旧状态栏也能显示全信息）。
                let short = if detail.is_empty() {
                    suffix.trim_start_matches(" · ").to_string()
                } else {
                    format!("{detail}{suffix}")
                };
                let text = compose_error_text(kind, &detail, fallback.as_deref());
                self.runtime.error = Some((kind, short));
                self.runtime.error_text = Some(text.clone());
                self.runtime.handle = None;
                self.runtime.finished = true;
                self.toast = Some(Toast::error(text));
                // 有部分结果则展示结果态，否则回首页。
                self.view = if self.tree.is_some() {
                    ViewState::Result
                } else {
                    ViewState::Home
                };
            }
            ScanEvent::Cancelled { partial } => {
                self.runtime.cancelled = true;
                self.runtime.finished = true;
                self.runtime.handle = None;
                if let Some(at) = self.runtime.cancel_requested_at {
                    self.runtime.cancel_latency_ms = Some(at.elapsed().as_millis() as u64);
                }
                if let Some(mut tree) = partial {
                    // 部分结果可浏览：沿用树自带摘要，缺失字段用运行时数据补齐。
                    let mut summary = tree.summary.clone();
                    if summary.elapsed_ms == 0 {
                        summary.elapsed_ms = self.runtime.elapsed_ms;
                    }
                    if summary.mode == ScanMode::Auto {
                        summary.mode = self.runtime.actual_mode();
                    }
                    if summary.files == 0 {
                        if let Some(root) = tree.entries.first() {
                            summary.files = root.files;
                        }
                    }
                    apply_exclusions_to(&mut tree, &mut summary, &self.exclusion_prefixes());
                    self.root_label = tree.root_label.clone();
                    self.push_recent(RecentScan {
                        root: tree.root_label.clone(),
                        files: summary.files,
                        entries: tree.entries.len() as u64,
                        bytes: summary.bytes,
                        elapsed_ms: summary.elapsed_ms,
                        finished_at: SystemTime::now(),
                        cancelled: true,
                    });
                    self.summary = Some(summary);
                    self.tree = Some(tree);
                    self.view = ViewState::Result;
                } else {
                    let elapsed = if self.runtime.elapsed_ms > 0 {
                        self.runtime.elapsed_ms
                    } else {
                        self.runtime.cancel_latency_ms.unwrap_or(0)
                    };
                    self.view = ViewState::Home;
                    self.toast = Some(Toast::info(crate::tf!(
                        crate::i18n::Key::StoppedNoPartial,
                        secs = format!("{:.1}", elapsed as f64 / 1000.0)
                    )));
                }
            }
        }
    }

    // -- 扫描历史（内存级） --------------------------------------------------

    /// 本次会话内完成的扫描，**最近的在最前**，最多 [`RECENT_SCAN_LIMIT`] 条。
    ///
    /// MVP 明确不做持久化：进程退出即清空（只读边界 只读边界不因此改变）。
    pub fn recent_scans(&self) -> &[RecentScan] {
        &self.recent
    }

    /// 追加一条历史并做 FIFO 淘汰（最新在前）。
    fn push_recent(&mut self, entry: RecentScan) {
        self.recent.insert(0, entry);
        if self.recent.len() > RECENT_SCAN_LIMIT {
            self.recent.truncate(RECENT_SCAN_LIMIT);
        }
    }

    // -- 错误文案 -----------------------------------------------------------

    /// 完整可读错误文案（含「是否已回退」）；无错误时 `None`。**不得静默吞掉**。
    pub fn status_error_text(&self) -> Option<String> {
        if let Some(text) = &self.runtime.error_text {
            return Some(text.clone());
        }
        self.runtime.error.as_ref().map(|(kind, detail)| {
            compose_error_text(*kind, detail, self.runtime.started_reason.as_deref())
        })
    }

    /// 提示条文案（与 [`Self::status_error_text`] 同义）。
    ///
    /// UI 侧建议用它画错误提示条，避免状态栏左右两处重复。
    pub fn error_banner(&self) -> Option<String> {
        self.status_error_text()
    }

    /// 回退提示（Auto 模式下引擎改了实现路径时非空），如
    /// 「已回退：需要管理员权限才能直读 MFT，改用目录枚举」。
    pub fn fallback_notice(&self) -> Option<String> {
        self.runtime
            .started_reason
            .as_deref()
            .map(str::trim)
            .filter(|r| !r.is_empty())
            .map(|r| crate::tf!(crate::i18n::Key::FellBack, reason = r))
    }

    /// 结果态/扫描态的一行摘要（状态栏右侧用；取消时显示「已停止（部分结果）」）。
    pub fn scan_status_text(&self) -> Option<String> {
        match self.view {
            ViewState::Home => None,
            ViewState::Scanning => Some(crate::tf!(
                crate::i18n::Key::ScanningSecs,
                secs = format!("{:.1}", self.runtime.elapsed_ms as f64 / 1000.0)
            )),
            ViewState::Result => {
                let summary = self.summary.as_ref()?;
                let elapsed = format!("{:.1} s", summary.elapsed_ms as f64 / 1000.0);
                let mut text = if self.runtime.cancelled {
                    crate::tf!(crate::i18n::Key::StoppedPartialElapsed, elapsed = elapsed)
                } else {
                    crate::tf!(
                        crate::i18n::Key::ScanElapsedSkipped,
                        elapsed = elapsed,
                        skipped = summary.skipped
                    )
                };
                if let Some(reason) = self
                    .runtime
                    .started_reason
                    .as_deref()
                    .map(str::trim)
                    .filter(|r| !r.is_empty())
                {
                    text.push_str(" · ");
                    text.push_str(reason);
                }
                Some(text)
            }
        }
    }

    // -- Toast --------------------------------------------------------------

    /// 当前应显示的 toast（已过期的返回 `None`）。
    pub fn toast(&self) -> Option<&Toast> {
        self.toast.as_ref().filter(|t| !t.is_expired())
    }

    pub fn toast_text(&self) -> Option<&str> {
        self.toast().map(|t| t.text.as_str())
    }

    pub fn dismiss_toast(&mut self) {
        self.toast = None;
    }

    /// 弹一条提示（导出/取消等一次性反馈）。
    pub fn note(&mut self, kind: ToastKind, text: impl Into<String>) {
        let text = text.into();
        self.toast = Some(Toast {
            kind,
            text,
            at: Instant::now(),
            ttl_ms: TOAST_TTL_MS,
        });
    }

    // -- 导出 ---------------------------------------------------------------

    /// 默认导出目录：`%USERPROFILE%\Desktop\`（不存在时回退 `%USERPROFILE%`）。
    pub fn export_dir() -> Option<PathBuf> {
        let profile = PathBuf::from(std::env::var_os("USERPROFILE")?);
        let desktop = profile.join("Desktop");
        if desktop.is_dir() {
            Some(desktop)
        } else if profile.is_dir() {
            Some(profile)
        } else {
            None
        }
    }

    /// 默认导出路径（不落盘）：`<桌面>\SpaceLens_<root>_<YYYYMMDD-HHMM>.<ext>`。
    pub fn default_export_path(&self, fmt: ExportFormat) -> Option<PathBuf> {
        let tree = self.tree.as_ref()?;
        let dir = Self::export_dir()?;
        Some(dir.join(export::default_export_name(&tree.root_label, fmt)))
    }

    /// 用默认路径（桌面）导出当前结果；返回**最终写入的路径**。
    ///
    /// 失败返回中文可读消息（UI 直接展示），同时弹错误 toast。
    pub fn export_result(&mut self, fmt: ExportFormat) -> Result<PathBuf, String> {
        if self.tree.is_none() {
            let msg = crate::i18n::t(crate::i18n::Key::NoExportableResult).to_string();
            self.note(ToastKind::Error, msg.clone());
            return Err(msg);
        }
        let Some(dir) = Self::export_dir() else {
            let msg = crate::i18n::t(crate::i18n::Key::DesktopMissing).to_string();
            self.note(ToastKind::Error, msg.clone());
            return Err(msg);
        };
        let name = match self.tree.as_ref() {
            Some(tree) => export::default_export_name(&tree.root_label, fmt),
            None => {
                let msg = crate::i18n::t(crate::i18n::Key::NoExportableResult).to_string();
                self.note(ToastKind::Error, msg.clone());
                return Err(msg);
            }
        };
        let path = unique_path(dir.join(name));
        self.export_to(&path, fmt)
    }

    /// 导出到指定路径（`rfd` 对话框或多格式批量时使用）。只写这一个文件。
    pub fn export_to(&mut self, path: &Path, fmt: ExportFormat) -> Result<PathBuf, String> {
        let nodes = match self.tree.as_ref() {
            Some(tree) => tree.entries.len(),
            None => {
                let msg = crate::i18n::t(crate::i18n::Key::NoExportableResult).to_string();
                self.note(ToastKind::Error, msg.clone());
                return Err(msg);
            }
        };
        let started = Instant::now();
        let result = match self.tree.as_ref() {
            Some(tree) => export::export_tree(tree, path, fmt),
            None => Err(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                crate::i18n::t(crate::i18n::Key::NoExportableResult),
            )),
        };
        match result {
            Ok(()) => {
                let bytes = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
                let elapsed_ms = started.elapsed().as_millis() as u64;
                self.last_export = Some(ExportRecord {
                    path: path.to_path_buf(),
                    format: fmt,
                    nodes,
                    bytes,
                    elapsed_ms,
                    at: Instant::now(),
                });
                self.note(
                    ToastKind::Info,
                    crate::tf!(
                        crate::i18n::Key::ExportedNodes,
                        nodes = nodes,
                        size = fmt.display_name(),
                        path = path.display()
                    ),
                );
                Ok(path.to_path_buf())
            }
            Err(e) => {
                let msg = crate::tf!(crate::i18n::Key::ExportFailed, e = e, path = path.display());
                self.note(ToastKind::Error, msg.clone());
                Err(msg)
            }
        }
    }

    /// 默认导出目录：优先上次导出目录（仍存在），其次桌面，其次用户主目录。
    pub fn export_default_dir(&self) -> Option<PathBuf> {
        self.last_export_dir
            .clone()
            .filter(|p| p.is_dir())
            .or_else(Self::export_dir)
    }

    /// 启动**后台**导出，立即返回、不阻塞 UI。
    ///
    /// 返回 `false` 表示未启动（已在导出中 / 没有结果 / 线程创建失败），
    /// 原因已通过 toast 呈现。
    pub fn start_export_to(&mut self, path: &Path, fmt: ExportFormat) -> bool {
        if self.export_busy {
            return false;
        }
        let Some(tree) = self.tree.clone() else {
            self.note(
                ToastKind::Error,
                crate::i18n::t(crate::i18n::Key::NoExportableResult),
            );
            return false;
        };
        let nodes = tree.entries.len();
        let target = path.to_path_buf();
        let worker_path = target.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        let spawn = std::thread::Builder::new()
            .name("spacelens-export".into())
            .spawn(move || {
                let t0 = Instant::now();
                let res = export::export_tree(&tree, &worker_path, fmt)
                    .map(|()| ExportOutcome {
                        bytes: std::fs::metadata(&worker_path)
                            .map(|m| m.len())
                            .unwrap_or(0),
                        elapsed_ms: t0.elapsed().as_millis() as u64,
                    })
                    .map_err(|e| {
                        crate::tf!(
                            crate::i18n::Key::ExportFailed,
                            e = e,
                            path = worker_path.display()
                        )
                    });
                let _ = tx.send(res);
            });
        if let Err(e) = spawn {
            self.note(
                ToastKind::Error,
                crate::tf!(crate::i18n::Key::ExportThreadFailed, e = e),
            );
            return false;
        }
        self.export_job = Some(ExportJob {
            rx,
            path: target,
            format: fmt,
            nodes,
            started: Instant::now(),
        });
        self.export_busy = true;
        true
    }

    /// 每帧调用：非阻塞地收集后台导出结果。返回本帧是否刚有导出结束。
    pub fn poll_export(&mut self) -> bool {
        let Some(res) = self.export_job.as_ref().map(|j| j.rx.try_recv()) else {
            return false;
        };
        if matches!(res, Err(std::sync::mpsc::TryRecvError::Empty)) {
            return false;
        }
        let Some(job) = self.export_job.take() else {
            return false;
        };
        self.export_busy = false;
        match res {
            Ok(Ok(out)) => {
                self.last_export_dir = job.path.parent().map(|p| p.to_path_buf());
                self.last_export = Some(ExportRecord {
                    path: job.path.clone(),
                    format: job.format,
                    nodes: job.nodes,
                    bytes: out.bytes,
                    elapsed_ms: out.elapsed_ms,
                    at: Instant::now(),
                });
                self.note(
                    ToastKind::Info,
                    crate::tf!(crate::i18n::Key::ExportedTo, path = job.path.display()),
                );
            }
            Ok(Err(msg)) => self.note(ToastKind::Error, msg),
            Err(_) => self.note(
                ToastKind::Error,
                crate::i18n::t(crate::i18n::Key::ExportAborted),
            ),
        }
        true
    }
}

/// [`AppState::pump_events`] 的返回值。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PumpOutcome {
    /// 本次消费的事件条数。
    pub consumed: usize,
    /// 是否收到了终止事件（`Done` / `Cancelled` / `Error`）。
    pub terminal: bool,
    /// channel 里是否还有积压（本帧达到上限时通常为真）。
    pub more_pending: bool,
}

impl PumpOutcome {
    /// 本帧是否达到上限（UI 可据此提示「正在追上进度」）。
    pub fn hit_limit(&self, limit: usize) -> bool {
        limit > 0 && self.consumed >= limit && self.more_pending
    }
}

// ---------------------------------------------------------------------------
// 小工具
// ---------------------------------------------------------------------------

/// 从根标签取出盘符：`"C:\"` → `"C:"`，`"D:\Work"` → `"D:"`；不是盘符路径时 `None`。
pub fn root_letter(label: &str) -> Option<String> {
    let mut chars = label.trim().chars();
    let c = chars.next()?;
    if !c.is_ascii_alphabetic() {
        return None;
    }
    let colon = chars.next();
    if colon != Some(':') {
        return None;
    }
    Some(format!("{}:", c.to_ascii_uppercase()))
}

/// 错误状态栏后缀：说明「是否已回退」。
fn error_status_suffix(fallback: Option<&str>) -> String {
    match fallback.map(str::trim).filter(|r| !r.is_empty()) {
        Some(reason) => crate::tf!(crate::i18n::Key::FallbackSuffix, reason = reason),
        None => crate::i18n::t(crate::i18n::Key::NoFallbackStopped).to_string(),
    }
}

/// 完整可读错误文案：`<分类文案>（<细节>）<是否回退>`。
///
/// 例：`权限不足：NTFS 快扫需要以管理员身份运行（打开卷 \\.\E: 失败：拒绝访问 (5)）· 本次未回退（扫描已终止）`
pub fn compose_error_text(kind: ScanErrorKind, detail: &str, fallback: Option<&str>) -> String {
    let headline = kind.message();
    let detail = detail.trim();
    let mut text = String::with_capacity(headline.len() + detail.len() + 48);
    text.push_str(headline);
    if !detail.is_empty() && !detail.contains(headline) {
        text.push('（');
        text.push_str(detail);
        text.push('）');
    }
    text.push_str(&error_status_suffix(fallback));
    text
}

/// 若目标文件已存在则追加 `_2`、`_3` …（**不覆盖**用户已有文件）。
fn unique_path(path: PathBuf) -> PathBuf {
    if !path.exists() {
        return path;
    }
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let ext = path.extension().map(|e| e.to_string_lossy().into_owned());
    let parent = path.parent().map(Path::to_path_buf).unwrap_or_default();
    for n in 2..=999u32 {
        let file = match &ext {
            Some(e) => format!("{stem}_{n}.{e}"),
            None => format!("{stem}_{n}"),
        };
        let candidate = parent.join(file);
        if !candidate.exists() {
            return candidate;
        }
    }
    path
}

/// 检测当前进程是否具有管理员权限（状态栏徽标，不做静默提权）。
#[cfg(windows)]
fn detect_admin() -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::Security::{
        GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY,
    };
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
fn detect_admin() -> bool {
    false
}

/// 对刚完成的扫描结果应用排除列表，并按剪枝后的树重算摘要。
///
/// 没有排除项 / 没有命中时保持原摘要不变（避免每次扫描都多一次 O(n) 汇总）。
fn apply_exclusions_to(tree: &mut Tree, summary: &mut ScanSummary, prefixes: &[String]) {
    if prefixes.is_empty() || tree.prune_paths(prefixes).is_empty() {
        return;
    }
    let old = summary.clone();
    let mut next = crate::scan::ctx::summarize(old.mode, old.elapsed_ms, tree, old.skipped);
    next.pruned_nodes = old.pruned_nodes;
    next.pruned_bytes = old.pruned_bytes;
    next.pruned_alloc = old.pruned_alloc;
    next.mft_records = old.mft_records;
    next.mft_batches = old.mft_batches;
    tree.summary = next.clone();
    *summary = next;
}

// ---------------------------------------------------------------------------
// 测试
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{attrs, Entry};
    use crossbeam_channel::unbounded;
    use std::sync::Mutex;

    fn node(id: u64, parent: Option<u32>, name: &str, size: u64, dir: bool) -> Entry {
        Entry {
            id,
            parent,
            name: name.to_string(),
            size,
            alloc: size,
            files: 0,
            mtime: 0,
            attrs: if dir { attrs::DIR } else { 0 },
        }
    }

    fn sample_tree() -> Tree {
        let mut tree = Tree {
            entries: vec![
                node(1, None, "root", 0, true),
                node(2, Some(0), "a", 0, true),
                node(3, Some(1), "x.bin", 10, false),
                node(4, Some(0), "y.bin", 20, false),
            ],
            ..Default::default()
        };
        tree.finalize();
        tree.root_label = "C:\\test".to_string();
        tree
    }

    fn sample_summary() -> ScanSummary {
        ScanSummary {
            mode: ScanMode::Directory,
            elapsed_ms: 1_234,
            files: 2,
            dirs: 1,
            bytes: 30,
            alloc: 30,
            skipped: 0,
            mft_records: None,
            mft_batches: None,
            ..Default::default()
        }
    }

    /// 按脚本回放事件的假扫描器：每次 `start` 从共享队列里取走一份事件。
    struct ScriptedScanner {
        script: Arc<Mutex<Vec<ScanEvent>>>,
    }

    impl Scanner for ScriptedScanner {
        fn start(&self, _opts: ScanOptions) -> ScanHandle {
            let (tx, rx) = unbounded();
            let events = {
                let mut guard = match self.script.lock() {
                    Ok(g) => g,
                    Err(p) => p.into_inner(),
                };
                std::mem::take(&mut *guard)
            };
            for ev in events {
                let _ = tx.send(ev);
            }
            drop(tx);
            ScanHandle::new(rx, Arc::new(std::sync::atomic::AtomicBool::new(false)))
        }
    }

    fn scripted(events: Vec<ScanEvent>) -> (AppState, Arc<Mutex<Vec<ScanEvent>>>) {
        let script = Arc::new(Mutex::new(events));
        let scanner = Arc::new(ScriptedScanner {
            script: Arc::clone(&script),
        });
        (AppState::new(scanner), script)
    }

    // ---- 事件泵 ----

    #[test]
    fn pump_events_respects_limit_and_reports_backlog() {
        let progress = |n: u64| ScanEvent::Progress {
            entries_done: n,
            entries_total: Some(10),
            items_done: n * 7,
            files: n,
            bytes: n * 100,
            elapsed_ms: n,
        };
        let (mut state, _) = scripted((0..10).map(progress).collect());
        state.request_scan("C:\\".to_string(), ScanMode::Directory);

        let first = state.pump_events(3);
        assert_eq!(first.consumed, 3, "每帧最多消费 limit 条");
        assert!(first.more_pending, "还有积压应上报 more_pending");
        assert!(!first.terminal);

        let second = state.pump_events(3);
        assert_eq!(second.consumed, 3);

        let rest = state.pump_events(100);
        assert_eq!(rest.consumed, 4);
        assert!(!rest.more_pending);
        assert_eq!(state.runtime.entries_done, 9, "最后一条 Progress=9");
    }

    #[test]
    fn pump_events_with_zero_limit_does_nothing() {
        let (mut state, _) = scripted(vec![]);
        state.request_scan("C:\\".to_string(), ScanMode::Directory);
        let out = state.pump_events(0);
        assert_eq!(out.consumed, 0);
    }

    #[test]
    fn done_event_switches_to_result_state() {
        let tree = sample_tree();
        let (mut state, _) = scripted(vec![
            ScanEvent::Started {
                mode: ScanMode::Directory,
                reason: None,
            },
            ScanEvent::Done {
                tree,
                summary: sample_summary(),
            },
        ]);
        state.request_scan("C:\\test".to_string(), ScanMode::Auto);
        let out = state.pump_events(PUMP_LIMIT);
        assert!(out.terminal);
        assert_eq!(state.view, ViewState::Result);
        assert!(state.tree.is_some());
        assert!(
            state.runtime.handle.is_none(),
            "完成后句柄必须释放（按钮复位）"
        );
        assert_eq!(state.root_label, "C:\\test");
        assert_eq!(state.runtime.elapsed_ms, 1_234);
    }

    #[test]
    fn done_applies_temporary_and_permanent_exclusions() {
        let tree = sample_tree();
        let (mut state, _) = scripted(vec![ScanEvent::Done {
            tree,
            summary: sample_summary(),
        }]);
        state.session_exclusions.push("C:\\test\\a".to_string());
        state
            .settings
            .excluded_paths
            .push("C:\\test\\y.bin".to_string());
        state.request_scan("C:\\test".to_string(), ScanMode::Directory);
        state.pump_events(PUMP_LIMIT);

        let tree = state.tree.as_ref().expect("结果必须保留");
        assert_eq!(tree.entries.len(), 1, "a 与 y.bin 都应被排除");
        assert_eq!(tree.entries[0].size, 0);
        let summary = state.summary.as_ref().expect("摘要必须存在");
        assert_eq!(summary.files, 0);
        assert_eq!(summary.bytes, 0);
    }

    #[test]
    fn exclusion_prefixes_merges_and_deduplicates() {
        let (mut state, _) = scripted(vec![]);
        state.settings.excluded_paths.push("C:\\Temp\\".to_string());
        state.session_exclusions.push("c:\\temp".to_string());
        state.session_exclusions.push("D:\\Cache".to_string());
        let prefixes = state.exclusion_prefixes();
        assert_eq!(
            prefixes,
            vec!["C:\\Temp".to_string(), "D:\\Cache".to_string()]
        );
        assert!(state.has_exclusions());
    }

    #[test]
    fn exclusion_rules_are_deduped_and_permanent_wins() {
        let (mut state, _) = scripted(vec![]);
        state.settings.excluded_paths = vec!["C:\\Temp\\".into(), "D:\\Keep".into()];
        state.session_exclusions = vec!["c:\\temp".into(), "E:\\Session".into()];
        let rules = state.exclusion_rules();
        assert_eq!(rules.len(), 3, "同一路径只保留一条");
        assert_eq!(
            rules
                .iter()
                .find(|r| r.path.eq_ignore_ascii_case("C:\\Temp"))
                .map(|r| r.permanent),
            Some(true),
            "重复路径以永久规则为准"
        );
        assert!(rules.last().is_some_and(|r| r.path == "E:\\Session"));
    }

    #[test]
    fn restoring_session_rule_reports_covering_parent() {
        let (mut state, _) = scripted(vec![]);
        state.settings.excluded_paths = vec!["C:\\Users".into()];
        state.session_exclusions = vec!["C:\\Users\\Me".into()];
        state.tree = Some(sample_tree());
        let parent = state
            .restore_exclusion("C:\\Users\\Me")
            .expect("临时规则无需落盘，应恢复成功");
        assert_eq!(parent.as_deref(), Some("C:\\Users"));
        assert!(state.session_exclusions.is_empty());
        assert!(state.exclusions_need_rescan(), "有结果树时必须提示重扫");
        assert_eq!(state.exclusion_rules().len(), 1);
    }

    #[test]
    fn restoring_all_session_rules_keeps_pending_until_successful_rescan() {
        let (mut state, _) = scripted(vec![]);
        state.session_exclusions = vec!["C:\\A".into(), "C:\\B".into()];
        state.tree = Some(sample_tree());
        assert_eq!(state.restore_all_session_exclusions(), 2);
        assert!(state.exclusions_need_rescan());
        state.on_scan_event(ScanEvent::Done {
            tree: sample_tree(),
            summary: sample_summary(),
        });
        assert!(!state.exclusions_need_rescan(), "成功结果应结束待重扫提示");
    }

    #[test]
    fn cancelled_or_failed_scan_does_not_clear_refresh_prompt() {
        let (mut state, _) = scripted(vec![]);
        state.tree = Some(sample_tree());
        state.exclusions_pending_refresh = true;
        state.on_scan_event(ScanEvent::Error {
            kind: ScanErrorKind::IoError,
            message: "boom".into(),
        });
        assert!(state.exclusions_need_rescan(), "失败不能把旧结果标为完整");
        state.on_scan_event(ScanEvent::Cancelled { partial: None });
        assert!(state.exclusions_need_rescan(), "取消不能把旧结果标为完整");
    }

    #[test]
    fn no_tree_means_no_refresh_prompt() {
        let (mut state, _) = scripted(vec![]);
        state.session_exclusions = vec!["C:\\A".into()];
        state.restore_all_session_exclusions();
        assert!(state.tree.is_none());
        assert!(!state.exclusions_need_rescan());
    }

    // ---- 错误态 ----

    #[test]
    fn error_event_produces_readable_text_and_is_not_swallowed() {
        let (mut state, _) = scripted(vec![
            ScanEvent::Started {
                mode: ScanMode::Directory,
                reason: Some("需要管理员权限才能直读 MFT，改用目录枚举".to_string()),
            },
            ScanEvent::Error {
                kind: ScanErrorKind::PermissionDenied,
                message: "打开卷 \\\\.\\E: 失败：拒绝访问 (5)".to_string(),
            },
        ]);
        state.request_scan("E:\\".to_string(), ScanMode::Auto);
        state.pump_events(PUMP_LIMIT);

        let text = state.status_error_text().expect("错误文案必须存在");
        assert!(
            text.contains("权限不足"),
            "必须含 ScanErrorKind::message() 的可读文案：{text}"
        );
        assert!(text.contains("拒绝访问"), "必须含原始细节：{text}");
        assert!(text.contains("已回退"), "必须说明是否已回退：{text}");
        assert_eq!(state.view, ViewState::Home, "无部分结果时回首页");
        assert!(state.runtime.error.is_some());
        assert!(
            state.toast_text().is_some_and(|t| t.contains("权限不足")),
            "错误也要进 toast，不能静默"
        );
        assert!(state.runtime.handle.is_none());
    }

    #[test]
    fn error_without_fallback_says_not_fallen_back() {
        let text = compose_error_text(ScanErrorKind::IoError, "读取卷失败", None);
        assert!(text.contains("I/O 错误"), "{text}");
        assert!(text.contains("未回退"), "{text}");
        assert!(text.contains("读取卷失败"), "{text}");
    }

    #[test]
    fn error_text_does_not_duplicate_headline() {
        let headline = ScanErrorKind::Internal.message();
        let text = compose_error_text(ScanErrorKind::Internal, headline, None);
        assert_eq!(text.matches(headline).count(), 1, "文案不应重复：{text}");
    }

    // ---- 取消 ----

    #[test]
    fn cancelled_keeps_partial_result_and_records_latency() {
        let mut tree = sample_tree();
        let mut summary = sample_summary();
        summary.elapsed_ms = 2_000;
        tree.summary = summary.clone();

        let (mut state, _) = scripted(vec![
            ScanEvent::Started {
                mode: ScanMode::Directory,
                reason: None,
            },
            ScanEvent::Progress {
                entries_done: 500,
                entries_total: None,
                items_done: 42_000,
                files: 400,
                bytes: 4_000,
                elapsed_ms: 1_100,
            },
            ScanEvent::Cancelled {
                partial: Some(tree),
            },
        ]);
        state.request_scan("C:\\test".to_string(), ScanMode::Auto);
        state.runtime.cancel_requested_at = Some(Instant::now());
        state.pump_events(PUMP_LIMIT);

        assert!(state.runtime.cancelled);
        assert_eq!(state.view, ViewState::Result, "部分结果必须可浏览");
        assert!(state.tree.is_some());
        assert_eq!(state.summary.as_ref().map(|s| s.elapsed_ms), Some(2_000));
        assert!(state.runtime.handle.is_none(), "取消后句柄释放（按钮复位）");
        assert!(state.runtime.cancel_latency_ms.is_some());
        let status = state.scan_status_text().expect("结果态应有摘要");
        assert!(
            status.starts_with("已停止（部分结果）"),
            "状态栏文案：{status}"
        );
    }

    #[test]
    fn cancelled_without_partial_goes_home_and_toasts() {
        let (mut state, _) = scripted(vec![
            ScanEvent::Started {
                mode: ScanMode::Directory,
                reason: None,
            },
            ScanEvent::Cancelled { partial: None },
        ]);
        state.request_scan("C:\\test".to_string(), ScanMode::Directory);
        state.pump_events(PUMP_LIMIT);
        assert_eq!(state.view, ViewState::Home);
        assert!(state.runtime.cancelled);
        assert!(state.toast_text().is_some_and(|t| t.contains("已停止")));
    }

    // ---- 设置 ----

    #[test]
    fn settings_are_loaded_at_startup() {
        let (state, _) = scripted(vec![]);
        let expected = Settings::load_or_default();
        assert_eq!(state.settings.unit, expected.unit);
        assert_eq!(state.settings.default_mode, expected.default_mode);
        assert_eq!(state.default_unit(), expected.unit);
        assert_eq!(state.default_mode(), expected.default_mode);
    }

    #[test]
    fn default_mode_setting_overrides_auto_placeholder() {
        let (mut state, _) = scripted(vec![]);
        state.settings.default_mode = ScanMode::Directory;
        state.request_scan("C:\\".to_string(), ScanMode::Auto);
        assert_eq!(state.runtime.mode, ScanMode::Directory);
    }

    // ---- 驱动器 ----

    #[test]
    fn drive_helpers_are_consistent() {
        let d = Drive {
            letter: "C:".to_string(),
            volume: String::new(),
            fs: "NTFS".to_string(),
            total_bytes: 100 * 1024 * 1024 * 1024,
            used_bytes: 95 * 1024 * 1024 * 1024,
            disabled: false,
            reason: String::new(),
            kind: DriveKind::Fixed,
        };
        assert_eq!(d.root_path(), "C:\\");
        assert!((d.pct() - 95.0).abs() < 1e-9);
        assert_eq!(d.free_bytes(), 5 * 1024 * 1024 * 1024);
        assert_eq!(d.display_volume(), "本地磁盘", "空卷标回退类型标签");
        assert_eq!(d.display_fs(), "NTFS");
        assert!(d.is_low_space(), ">90% 应显示空间不足");
    }

    #[test]
    fn drive_kind_from_code_maps_win32_values() {
        assert_eq!(DriveKind::from_code(2), DriveKind::Removable);
        assert_eq!(DriveKind::from_code(3), DriveKind::Fixed);
        assert_eq!(DriveKind::from_code(4), DriveKind::Remote);
        assert_eq!(DriveKind::from_code(5), DriveKind::CdRom);
        assert_eq!(DriveKind::from_code(6), DriveKind::RamDisk);
        assert_eq!(DriveKind::from_code(1), DriveKind::NoRootDir);
        assert_eq!(DriveKind::from_code(99), DriveKind::Unknown);
    }

    #[test]
    fn root_letter_parsing() {
        assert_eq!(root_letter("C:\\").as_deref(), Some("C:"));
        assert_eq!(root_letter("d:\\Work").as_deref(), Some("D:"));
        assert_eq!(root_letter("\\\\server\\share"), None);
        assert_eq!(root_letter(""), None);
    }

    #[cfg(windows)]
    #[test]
    fn list_logical_drives_returns_well_formed_entries() {
        let drives = list_logical_drives();
        assert!(!drives.is_empty(), "本机至少有 C: 盘");
        for d in &drives {
            assert!(
                d.letter.len() == 2 && d.letter.ends_with(':'),
                "盘符格式应为 \"C:\"：{:?}",
                d.letter
            );
            assert!(d.total_bytes >= d.used_bytes, "已用不能超过总量");
            if d.disabled {
                assert!(!d.reason.is_empty(), "禁用卡片必须有原因");
            } else {
                assert!(d.total_bytes > 0, "可用卡片应有容量：{d:?}");
            }
        }
        assert!(
            drives.iter().any(|d| d.kind.is_fixed()),
            "本机应至少有一个固定盘"
        );
    }

    #[test]
    fn drive_total_bytes_for_matches_letter() {
        let (mut state, _) = scripted(vec![]);
        state.drives = vec![Drive {
            letter: "Z:".to_string(),
            total_bytes: 42,
            ..Drive::default()
        }];
        assert_eq!(state.drive_total_bytes_for("Z:\\sub"), Some(42));
        assert_eq!(state.drive_total_bytes_for("Y:\\"), None);
    }

    // ---- 扫描历史（recent_scans） ----

    #[test]
    fn done_appends_recent_scan_newest_first() {
        let (mut state, _) = scripted(vec![]);
        assert!(state.recent_scans().is_empty(), "初始应为空");

        for (root, elapsed) in [("C:\\a", 100u64), ("C:\\b", 200u64)] {
            let mut tree = sample_tree();
            tree.root_label = root.to_string();
            let mut summary = sample_summary();
            summary.elapsed_ms = elapsed;
            state.on_scan_event(ScanEvent::Done { tree, summary });
        }

        let recent = state.recent_scans();
        assert_eq!(recent.len(), 2);
        assert_eq!(recent[0].root, "C:\\b", "最新的在最前");
        assert_eq!(recent[1].root, "C:\\a");
        assert_eq!(recent[0].elapsed_ms, 200);
        assert_eq!(recent[0].files, sample_summary().files);
        assert!(!recent[0].cancelled);
        assert!(recent[0].age() < Duration::from_secs(60));
    }

    #[test]
    fn cancelled_partial_appends_recent_with_flag() {
        let (mut state, _) = scripted(vec![]);
        let mut tree = sample_tree();
        tree.root_label = "D:\\work".to_string();
        state.on_scan_event(ScanEvent::Cancelled {
            partial: Some(tree),
        });
        let recent = state.recent_scans();
        assert_eq!(recent.len(), 1);
        assert_eq!(recent[0].root, "D:\\work");
        assert!(recent[0].cancelled, "取消的扫描要标记 cancelled");
    }

    #[test]
    fn cancelled_without_partial_does_not_append_recent() {
        let (mut state, _) = scripted(vec![]);
        state.on_scan_event(ScanEvent::Cancelled { partial: None });
        assert!(
            state.recent_scans().is_empty(),
            "没有部分结果（未真正扫描）不应记入历史"
        );
    }

    #[test]
    fn recent_scans_is_capped_at_eight_fifo() {
        let (mut state, _) = scripted(vec![]);
        for i in 0..12u32 {
            let mut tree = sample_tree();
            tree.root_label = format!("C:\\n{i}");
            state.on_scan_event(ScanEvent::Done {
                tree,
                summary: sample_summary(),
            });
        }
        let recent = state.recent_scans();
        assert_eq!(recent.len(), RECENT_SCAN_LIMIT, "最多保留 8 条");
        assert_eq!(recent[0].root, "C:\\n11", "最新在最前");
        assert_eq!(recent[7].root, "C:\\n4", "最旧的被淘汰（FIFO）");
    }

    #[test]
    fn relative_label_is_human_readable() {
        let now = SystemTime::now();
        let mk = |offset: Duration| RecentScan {
            root: "C:\\".into(),
            files: 1,
            entries: 1,
            bytes: 1,
            elapsed_ms: 1,
            finished_at: now - offset,
            cancelled: false,
        };
        assert_eq!(mk(Duration::from_secs(5)).relative_label(), "刚刚");
        assert_eq!(mk(Duration::from_secs(180)).relative_label(), "3 分钟前");
        assert_eq!(mk(Duration::from_secs(7_200)).relative_label(), "2 小时前");
        assert_eq!(
            mk(Duration::from_secs(3 * 86_400)).relative_label(),
            "3 天前"
        );
    }

    // ---- 导出 ----

    fn temp_export_path(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join("spacelens-app-tests");
        let _ = std::fs::create_dir_all(&dir);
        dir.join(name)
    }

    /// 轮询后台导出直到完成（最多 5 秒）。
    fn wait_export(state: &mut AppState) -> bool {
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            if state.poll_export() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        false
    }

    #[test]
    fn start_export_to_writes_whole_tree_with_bom() {
        let (mut state, _) = scripted(vec![]);
        state.tree = Some(sample_tree());
        let path = temp_export_path("app-export-async.csv");
        let _ = std::fs::remove_file(&path);
        assert!(state.start_export_to(&path, ExportFormat::Csv));
        assert!(state.export_busy, "启动后应处于导出中");
        assert!(wait_export(&mut state), "导出应在 5 秒内完成");
        assert!(!state.export_busy, "完成后应复位");

        let bytes = std::fs::read(&path).expect("文件应存在");
        assert_eq!(&bytes[..3], &[0xEF, 0xBB, 0xBF], "应带 UTF-8 BOM");
        let text = String::from_utf8_lossy(&bytes[3..]);
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines[0], crate::export::CSV_HEADER, "表头必须一致");
        assert_eq!(
            lines.len(),
            sample_tree().entries.len() + 1,
            "必须导出整棵树（全部条目），与筛选/展开无关"
        );
        assert!(state.last_export.is_some(), "应记录 last_export");
        assert!(
            state.toast_text().is_some_and(|t| t.contains("已导出")),
            "应提示已导出"
        );
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn start_export_to_failure_reports_error_and_resets_busy() {
        let (mut state, _) = scripted(vec![]);
        state.tree = Some(sample_tree());
        // 不存在的盘符：创建文件必然失败。
        let bad = Path::new("Z:\\space-lens-no-such-dir\\x.csv");
        assert!(state.start_export_to(bad, ExportFormat::Csv));
        assert!(wait_export(&mut state), "失败也应在 5 秒内回传");
        assert!(!state.export_busy, "失败后必须复位");
        assert!(state.last_export.is_none(), "失败不应记录成功");
        assert!(
            state.toast_text().is_some_and(|t| t.contains("导出失败")),
            "toast={:?}",
            state.toast_text()
        );
    }

    #[test]
    fn export_busy_blocks_second_start() {
        let (mut state, _) = scripted(vec![]);
        state.tree = Some(sample_tree());
        let path = temp_export_path("app-export-double.csv");
        assert!(state.start_export_to(&path, ExportFormat::Csv));
        assert!(
            !state.start_export_to(&path, ExportFormat::Csv),
            "导出中应拒绝重复启动"
        );
        let _ = wait_export(&mut state);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn export_without_result_returns_readable_error() {
        let (mut state, _) = scripted(vec![]);
        let err = state
            .export_result(ExportFormat::Json)
            .expect_err("没有结果必须失败");
        assert!(err.contains("没有可导出的扫描结果"), "{err}");
        assert!(state.toast_text().is_some_and(|t| t.contains("没有可导出")));
    }

    #[test]
    fn export_to_writes_file_and_records_metadata() {
        let (mut state, _) = scripted(vec![]);
        state.tree = Some(sample_tree());

        let json_path = temp_export_path("app-export-test.json");
        let _ = std::fs::remove_file(&json_path);
        let out = state
            .export_to(&json_path, ExportFormat::Json)
            .expect("JSON 导出应成功");
        assert_eq!(out, json_path);
        assert!(json_path.is_file());

        let raw = std::fs::read_to_string(&json_path).expect("读取导出文件");
        let v: serde_json::Value = serde_json::from_str(&raw).expect("导出 JSON 应可解析");
        assert_eq!(
            v["entries"].as_array().map(Vec::len),
            Some(4),
            "条目数应与树一致"
        );

        let record = state.last_export.as_ref().expect("应记录一次导出");
        assert_eq!(record.nodes, 4);
        assert!(record.bytes > 0);
        assert_eq!(record.format, ExportFormat::Json);
        assert!(
            state.toast_text().is_some_and(|t| t.contains("已导出")),
            "导出成功要提示用户"
        );

        // CSV 也跑一遍（A6 手工抽查的最小闭环）。
        let csv_path = temp_export_path("app-export-test.csv");
        let _ = std::fs::remove_file(&csv_path);
        state
            .export_to(&csv_path, ExportFormat::Csv)
            .expect("CSV 导出应成功");
        let csv = std::fs::read_to_string(&csv_path).expect("读取 CSV");
        assert_eq!(csv.lines().count(), 5, "表头 + 4 行");

        let _ = std::fs::remove_file(&json_path);
        let _ = std::fs::remove_file(&csv_path);
    }

    #[test]
    fn export_to_unwritable_dir_returns_error_without_panic() {
        let (mut state, _) = scripted(vec![]);
        state.tree = Some(sample_tree());
        // Windows 上 `?` 是非法文件名，`File::create` 必然失败。
        let bad = PathBuf::from("Z:\\spacelens-no-such-volume\\x.json");
        let err = state
            .export_to(&bad, ExportFormat::Json)
            .expect_err("非法路径应失败");
        assert!(err.contains("导出失败"), "{err}");
    }

    /// `export_result`：默认路径必须是 `%USERPROFILE%\Desktop\SpaceLens_<root>_<stamp>.json`
    /// 并且真的落盘 + 弹「已导出」toast（交付要求「写到桌面并提示用户」）。
    /// 测完删掉自己写的文件，不弄脏用户桌面。
    #[test]
    fn export_result_writes_desktop_file_and_toasts() {
        let (mut state, _) = scripted(vec![]);
        state.tree = Some(sample_tree());
        let Some(dir) = AppState::export_dir() else {
            return; // 没有 USERPROFILE：跳过，不伪造通过
        };
        let path = state
            .export_result(ExportFormat::Json)
            .expect("默认导出应成功");
        assert!(path.is_file(), "导出文件应存在：{}", path.display());
        assert!(
            path.starts_with(&dir),
            "默认导出目录应为桌面：{} vs {}",
            path.display(),
            dir.display()
        );
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let prefix = format!("{}_", crate::brand::EXPORT_PREFIX);
        assert!(name.starts_with(&prefix), "{name}");
        assert!(name.ends_with(".json"), "{name}");
        let bytes = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        assert!(bytes > 0, "导出文件不应为空");
        assert!(
            state
                .toast_text()
                .is_some_and(|t| t.contains("已导出") && t.contains(&prefix)),
            "必须 toast 告知导出路径：{:?}",
            state.toast_text()
        );
        eprintln!("[export-desktop] {} bytes={bytes}", path.display());
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn default_export_path_uses_desktop_and_expected_name() {
        let (mut state, _) = scripted(vec![]);
        state.tree = Some(sample_tree());
        let Some(path) = state.default_export_path(ExportFormat::Csv) else {
            // 没有 USERPROFILE/桌面时跳过（不伪造通过）。
            return;
        };
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        assert!(
            name.starts_with(&format!("{}_", crate::brand::EXPORT_PREFIX)),
            "{name}"
        );
        assert!(name.ends_with(".csv"), "{name}");
        assert!(
            path.to_string_lossy().contains("test") || name.contains("C"),
            "{name}"
        );
    }

    // ---- 端到端（真实引擎，不 mock） ----

    /// 真实扫描 `src/` 目录：`request_scan` → `pump_events` → `Done` → 导出。
    ///
    /// 这是 S3 集成的最小真实闭环（进度/结果/导出都走生产代码路径）。
    #[cfg(windows)]
    #[test]
    fn e2e_real_scan_progress_done_then_export() {
        let target = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        assert!(target.is_dir(), "测试目标应存在：{}", target.display());

        let mut state = AppState::new(Arc::new(RealScanner));
        assert_eq!(state.view, ViewState::Home);
        assert!(!state.drives().is_empty(), "首页应有真实磁盘卡片数据");

        state.request_scan(target.display().to_string(), ScanMode::Directory);
        assert_eq!(state.view, ViewState::Scanning, "点击扫描后进入扫描态");
        assert!(state.runtime.handle.is_some());

        let deadline = Instant::now() + Duration::from_secs(120);
        let mut pumps = 0u32;
        let mut saw_progress = false;
        while Instant::now() < deadline {
            let out = state.pump_events(PUMP_LIMIT);
            pumps += 1;
            if state.runtime.entries_done > 0 {
                saw_progress = true;
            }
            if out.terminal || state.view != ViewState::Scanning {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }

        assert!(
            state.view == ViewState::Result,
            "扫描结束后应进入结果态（错误：{:?}）",
            state.status_error_text()
        );
        assert!(state.runtime.finished, "应收到终止事件");
        assert_eq!(state.runtime.actual_mode(), ScanMode::Directory);
        let tree = state.tree.as_ref().expect("结果树");
        assert!(tree.entries.len() > 10, "src/ 目录节点数应远大于 10");
        assert!(tree.entries[0].is_dir(), "根节点必须是目录");
        assert!(tree.entries[0].files > 0, "根节点应汇总到文件数");
        let entry_count = tree.entries.len();
        let summary = state.summary.as_ref().expect("摘要");
        assert!(summary.bytes > 0, "总大小应大于 0");
        eprintln!(
            "[e2e] target={} mode={:?} entries={} files={} dirs={} bytes={} elapsed_ms={} pumps={} progress_seen={}",
            target.display(),
            state.runtime.actual_mode(),
            entry_count,
            summary.files,
            summary.dirs,
            summary.bytes,
            summary.elapsed_ms,
            pumps,
            saw_progress
        );

        // 导出（A6 的最小真实闭环）：只写这一个临时文件。
        let out_json = temp_export_path("e2e-src-export.json");
        let _ = std::fs::remove_file(&out_json);
        state
            .export_to(&out_json, ExportFormat::Json)
            .expect("真实结果应可导出");
        let meta = std::fs::metadata(&out_json).expect("导出文件应存在");
        assert!(meta.len() > 1024, "导出文件不应为空");
        let record = state.last_export.as_ref().expect("导出记录");
        assert_eq!(record.nodes, entry_count);
        let _ = std::fs::remove_file(&out_json);

        // 需要留证据时，可把真实扫描结果导出到指定目录：
        //   $env:SPACELENS_EVIDENCE_DIR=<目录>
        if let Some(dir) = std::env::var_os("SPACELENS_EVIDENCE_DIR") {
            let dir = PathBuf::from(dir);
            if std::fs::create_dir_all(&dir).is_ok() {
                for (fmt, name) in [
                    (ExportFormat::Json, "export-sample.json"),
                    (ExportFormat::Csv, "export-sample.csv"),
                ] {
                    match state.export_to(&dir.join(name), fmt) {
                        Ok(path) => eprintln!(
                            "[e2e-export] {} bytes={} nodes={}",
                            path.display(),
                            std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0),
                            entry_count
                        ),
                        Err(e) => eprintln!("[e2e-export] 失败：{e}"),
                    }
                }
            }
        }
    }

    /// 真实扫描中途取消：`Cancelled` 在 500 ms 内到达，部分结果可浏览（A7）。
    #[cfg(windows)]
    #[test]
    fn e2e_real_scan_cancel_keeps_partial_and_is_fast() {
        // 选一个足够大的目录，保证取消时扫描仍在进行。
        let candidates = ["C:\\Windows\\System32", "C:\\Windows", "C:\\Program Files"];
        let target = candidates
            .iter()
            .map(Path::new)
            .find(|p| p.is_dir())
            .map(Path::to_path_buf);
        let Some(target) = target else {
            return; // 环境里没有可用的大目录：跳过，不伪造通过。
        };

        let mut state = AppState::new(Arc::new(RealScanner));
        state.request_scan(target.display().to_string(), ScanMode::Directory);

        // 先泵到扫描真正开始（看到进度）再取消，模拟用户点「停止」的时机。
        let start_deadline = Instant::now() + Duration::from_secs(30);
        while Instant::now() < start_deadline {
            let out = state.pump_events(PUMP_LIMIT);
            if out.terminal || state.view != ViewState::Scanning {
                return; // 目标太小、瞬间扫完：本次无从测取消。
            }
            if state.runtime.entries_done >= 256 {
                break;
            }
            std::thread::sleep(Duration::from_millis(2));
        }

        state.request_cancel();
        let cancel_at = Instant::now();
        let deadline = cancel_at + Duration::from_secs(5);
        while Instant::now() < deadline {
            let out = state.pump_events(PUMP_LIMIT);
            if out.terminal || state.view != ViewState::Scanning {
                break;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        let observed_ms = cancel_at.elapsed().as_millis() as u64;
        eprintln!(
            "[e2e-cancel] target={} observed_ms={} cancel_latency_ms={:?} entries_done={} view={:?} cancelled={}",
            target.display(),
            observed_ms,
            state.runtime.cancel_latency_ms,
            state.runtime.entries_done,
            state.view,
            state.runtime.cancelled
        );

        assert!(state.runtime.finished, "取消后必须收到终止事件");
        assert!(
            state.runtime.cancelled,
            "终止事件应为 Cancelled（若不是，说明扫描在取消前已完成）"
        );
        assert!(
            observed_ms <= 500,
            "A7：从点停止到 Cancelled 应 ≤ 500 ms，实测 {observed_ms} ms"
        );
        assert!(state.runtime.handle.is_none(), "取消后按钮状态必须复位");
        match state.view {
            ViewState::Result => {
                assert!(state.tree.is_some(), "保留部分结果供浏览");
                assert!(state.runtime.cancelled);
                let status = state.scan_status_text().unwrap_or_default();
                assert!(status.starts_with("已停止（部分结果）"), "{status}");
            }
            ViewState::Home => {
                // 部分结果为 None 也是合法契约，但必须给出提示。
                assert!(state.toast_text().is_some(), "无部分结果时也要提示用户");
            }
            ViewState::Scanning => panic!("取消后不应仍处于扫描态"),
        }
    }

    #[test]
    fn unique_path_avoids_overwriting_existing_file() {
        let base = temp_export_path("unique-test.json");
        let _ = std::fs::remove_file(&base);
        let _ = std::fs::remove_file(temp_export_path("unique-test_2.json"));
        assert_eq!(unique_path(base.clone()), base);
        std::fs::write(&base, b"{}").expect("写占位文件");
        let second = unique_path(base.clone());
        assert_eq!(
            second.file_name().map(|n| n.to_string_lossy().into_owned()),
            Some("unique-test_2.json".to_string())
        );
        let _ = std::fs::remove_file(&base);
    }
    #[test]
    fn root_is_volume_root_only_for_drive_letters() {
        let (mut s, _) = scripted(vec![]);
        s.root_label = "C:\\".to_string();
        assert!(s.root_is_volume_root());
        s.root_label = "C:".to_string();
        assert!(s.root_is_volume_root());
        s.root_label = "C:\\Windows".to_string();
        assert!(!s.root_is_volume_root(), "子目录不是卷根");
        s.root_label = "\\\\server\\share".to_string();
        assert!(!s.root_is_volume_root(), "UNC 不是卷根");
    }

    #[test]
    fn drive_used_bytes_matches_letter() {
        let (mut s, _) = scripted(vec![]);
        s.drives = vec![Drive {
            letter: "C:".to_string(),
            total_bytes: 100,
            used_bytes: 60,
            ..Drive::default()
        }];
        assert_eq!(s.drive_used_bytes_for("C:\\"), Some(60));
        assert_eq!(s.drive_used_bytes_for("C:\\Windows"), Some(60));
        assert_eq!(s.drive_used_bytes_for("Z:\\"), None);
    }

    /// 历史条目总数：未扫描过时为空；扫完一次后能按目标取回，并且忽略已取消的记录。
    #[test]
    fn known_total_tracks_previous_scans() {
        use std::sync::Arc;
        let mut state = AppState::with_drives(
            Arc::new(ScriptedScanner {
                script: Arc::new(Mutex::new(Vec::new())),
            }),
            Arc::new(WinDrivesProvider),
        );
        assert_eq!(state.known_total_for("C:\\"), None, "没有历史时应为空");

        let mk = |root: &str, entries: u64, cancelled: bool| RecentScan {
            root: root.to_string(),
            files: 1,
            entries,
            bytes: 1,
            elapsed_ms: 1,
            finished_at: SystemTime::now(),
            cancelled,
        };
        state.push_recent(mk("C:\\", 500, false));
        state.push_recent(mk("D:\\Work", 42, true)); // 被取消：不可作为分母

        assert_eq!(state.known_total_for("C:\\"), Some(500));
        assert_eq!(
            state.known_total_for("c:"),
            Some(500),
            "大小写与尾部分隔符应归一"
        );
        assert_eq!(
            state.known_total_for("D:\\Work"),
            None,
            "已取消的记录不能当分母"
        );
        assert_eq!(state.known_total_for("E:\\"), None);
    }

    /// `Progress` 事件里的 `items_done` 必须落到 `runtime.items_done`；
    /// 它与 `entries_done` 是两个独立字段，**不能**被混淆或互相覆盖。
    ///
    /// 回归背景：状态栏曾显示 `entries_done`，首扫 C: 时它是顶层目录数（15 个），
    /// 于是显示「已处理 11 项」。本测试锁住"两个字段各存各的"这一接线。
    #[test]
    fn runtime_stores_items_done() {
        let (mut state, _) = scripted(vec![
            ScanEvent::Started {
                mode: ScanMode::Directory,
                reason: None,
            },
            ScanEvent::Progress {
                entries_done: 11, // 无历史分母时的「顶层目录完成数」
                entries_total: Some(15),
                items_done: 667_806, // 真实条目数
                files: 500_000,
                bytes: 1_000,
                elapsed_ms: 15_978,
            },
        ]);
        state.request_scan("C:\\".to_string(), ScanMode::Directory);
        state.pump_events(PUMP_LIMIT);

        assert_eq!(state.runtime.items_done, 667_806, "items_done 应原样存入");
        assert_eq!(state.runtime.entries_done, 11, "entries_done 保持不变");
        assert_eq!(state.runtime.entries_total, Some(15));

        // 进度条比例语义不变：仍由 entries_done / entries_total 决定。
        let ratio = state.runtime.progress_ratio().expect("有分母应给出比例");
        assert!(
            (ratio - 11.0 / 15.0).abs() < 1e-6,
            "progress_ratio 必须仍用 entries_done/entries_total，实际 {ratio}"
        );
    }

    /// 多次 `Progress` 覆盖写入：`items_done` 跟随最新事件（上游保证单调不减）。
    #[test]
    fn runtime_items_done_tracks_latest_progress() {
        let (mut state, _) = scripted(vec![
            ScanEvent::Progress {
                entries_done: 1,
                entries_total: Some(15),
                items_done: 20,
                files: 10,
                bytes: 0,
                elapsed_ms: 100,
            },
            ScanEvent::Progress {
                entries_done: 5,
                entries_total: Some(15),
                items_done: 40_000,
                files: 30_000,
                bytes: 0,
                elapsed_ms: 900,
            },
        ]);
        state.request_scan("C:\\".to_string(), ScanMode::Directory);
        state.pump_events(PUMP_LIMIT);

        assert_eq!(state.runtime.items_done, 40_000, "应取最新一条");
        assert_eq!(state.runtime.entries_done, 5);
    }
}
