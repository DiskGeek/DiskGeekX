//! 扫描子系统对外 API。
//!
//! 对外暴露扫描入口、事件契约与错误类型；GUI 与 CLI 共用这条路径。

pub mod ctx;
pub mod fallback;
pub mod mft;
pub mod mftscan;
pub mod tree;
pub mod volume;
pub mod win;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use crossbeam_channel::Receiver;

use crate::model::Tree;

/// 扫描路径选择。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum ScanMode {
    /// NTFS MFT 直读快扫（需管理员 + 本地 NTFS 卷）。
    Mft,
    /// 目录枚举（回退路径）。
    Directory,
    /// 由实现自动选择（默认）。
    #[default]
    Auto,
}

impl ScanMode {
    pub fn label(self) -> &'static str {
        match self {
            ScanMode::Mft => "MFT 快扫",
            ScanMode::Directory => "目录枚举",
            ScanMode::Auto => "自动",
        }
    }
}

#[derive(Clone, Debug)]
pub struct ScanOptions {
    /// 目标，如 `C:\` 或 `D:\Work`。
    pub target: String,
    pub mode: ScanMode,
    /// 进度回调最小间隔，毫秒（默认 100）。
    pub progress_interval_ms: u64,
    /// 每批提交 UI 的最大节点数（默认 8192）。
    pub batch_max: usize,
    /// 上次扫描同一目标得到的条目总数，用作目录枚举模式的进度分母。
    ///
    /// 目录枚举拿不到「共有多少条目」的元数据，只有预先知道总数才能画确定进度条。
    /// `None` 表示没有历史（首次扫描），此时目录枚举退回「按顶层目录数」的粗进度。
    pub known_total: Option<u64>,
    /// 保留 NTFS 元文件（`$MFT` 等）。默认 `false`：剔除，不计入总量。
    /// 仅对照核验（与系统「已用」比较）时置 `true`。
    pub keep_metafiles: bool,
}

impl Default for ScanOptions {
    fn default() -> Self {
        Self {
            target: "C:\\".to_string(),
            mode: ScanMode::Auto,
            progress_interval_ms: 100,
            batch_max: 8192,
            known_total: None,
            keep_metafiles: false,
        }
    }
}

/// 扫描错误分类（UI 需据此给出可读文案）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ScanErrorKind {
    PermissionDenied,
    NotNtfs,
    VolumeNotFound,
    MftParseFailed,
    IoError,
    Unsupported,
    Internal,
}

impl ScanErrorKind {
    pub fn message(self) -> &'static str {
        match self {
            ScanErrorKind::PermissionDenied => "权限不足：NTFS 快扫需要以管理员身份运行",
            ScanErrorKind::NotNtfs => "目标不是本地 NTFS 卷",
            ScanErrorKind::VolumeNotFound => "卷不存在或未就绪",
            ScanErrorKind::MftParseFailed => "MFT 记录解析失败",
            ScanErrorKind::IoError => "读取卷时发生 I/O 错误",
            ScanErrorKind::Unsupported => "当前环境不支持该扫描方式",
            ScanErrorKind::Internal => "内部错误",
        }
    }
}

/// 扫描摘要。
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct ScanSummary {
    pub mode: ScanMode,
    pub elapsed_ms: u64,
    pub files: u64,
    pub dirs: u64,
    pub bytes: u64,
    pub alloc: u64,
    /// 无法访问/跳过项数。
    pub skipped: u64,
    pub mft_records: Option<u64>,
    pub mft_batches: Option<u64>,
    /// 被剔除的 NTFS 元文件统计（节点数 / 逻辑字节 / 分配字节），供对账用。
    #[serde(default)]
    pub pruned_nodes: u64,
    #[serde(default)]
    pub pruned_bytes: u64,
    #[serde(default)]
    pub pruned_alloc: u64,

}

/// UI 与扫描线程之间唯一的事件流。
#[derive(Debug)]
pub enum ScanEvent {
    /// 已确定实际扫描模式（Auto 解析后必发，作为第一条事件）。
    Started {
        mode: ScanMode,
        reason: Option<String>,
    },
    Progress {
        /// 进度条分子——**只用于比例** `entries_done / entries_total`，不是条目数。
        ///
        /// 单位随扫描路径与分母来源而变（见 `entries_total`）：
        /// - 目录枚举**首扫**（无历史分母）：方案 C 的混合比例，**千分度**，
        ///   `entries_done ∈ [0, 980]`、`entries_total = Some(1000)`；
        /// - 目录枚举**二次扫描**（有历史分母）：已建条目数 / 历史条目总数；
        /// - MFT：已读 MFT 记录数 / 记录总数。
        entries_done: u64,
        /// 进度条分母（`None` 表示不确定进度；当前两条路径都会给出 `Some`）。
        ///
        /// 首扫目录枚举时为 `Some(1000)`（千分度，方案 C），完成强推时切换为 `Some(真实节点数)`。
        entries_total: Option<u64>,
        /// **真实已处理条目数**（文件 + 目录），单调不减。
        ///
        /// 与 `entries_done` 的区别是口径而非精度：`entries_done` 服务于进度比例，
        /// 无历史分母时会退化到「顶层目录数」（C: 只有 15 个，UI 曾把它当条目数显示为
        /// 「已处理 11 项」）；`items_done` 始终是实际枚举/解析出的条目数。
        /// 两条路径都不新增任何 I/O：目录枚举取 `entries.len()`（O(1)），
        /// MFT 取解析线程每批一次的 `Relaxed` 原子批量累加。
        items_done: u64,
        files: u64,
        bytes: u64,
        elapsed_ms: u64,
    },
    /// 增量结果；MVP 允许 UI 忽略，仅在 `Done` 时取全量。
    Batch {
        nodes: Vec<crate::model::Entry>,
        total_files: u64,
    },
    Done {
        tree: Tree,
        summary: ScanSummary,
    },
    Error {
        kind: ScanErrorKind,
        message: String,
    },
    Cancelled {
        partial: Option<Tree>,
    },
}

/// 扫描句柄：持有取消令牌与事件接收端。
pub struct ScanHandle {
    pub events: Receiver<ScanEvent>,
    cancel: Arc<AtomicBool>,
}

impl ScanHandle {
    pub fn new(events: Receiver<ScanEvent>, cancel: Arc<AtomicBool>) -> Self {
        Self { events, cancel }
    }

    /// 请求取消；线程在下一批边界检查并发送 `Cancelled`。
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }
}

/// 唯一入口。非阻塞：立即返回 `ScanHandle`，扫描在后台线程进行。
///
/// 契约：永不向调用方 panic；失败一律通过 [`ScanEvent::Error`] 上报。
/// 事件顺序：`Started` → (`Progress` | `Batch`)* → (`Done` | `Cancelled` | `Error`)，终止事件恰好一个。
pub fn start(opts: ScanOptions) -> ScanHandle {
    let (tx, rx) = crossbeam_channel::unbounded();
    let cancel = Arc::new(AtomicBool::new(false));
    let cancel_worker = Arc::clone(&cancel);

    // 线程创建可能失败（内存/句柄耗尽）。契约要求永不 panic 到调用方，
    // 因此失败时退化为只发一条 Error 的事件流。
    let spawned = std::thread::Builder::new()
        .name("spacelens-scan".into())
        .spawn(move || {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                dispatch(opts, &tx, &cancel_worker)
            }));
            if result.is_err() {
                let _ = tx.send(ScanEvent::Error {
                    kind: ScanErrorKind::Internal,
                    message: "扫描线程发生内部错误".into(),
                });
            }
            // tx 在此 drop：终止事件之后 channel 关闭，调用方不会永久阻塞。
        });

    if spawned.is_err() {
        let (etx, erx) = crossbeam_channel::unbounded();
        let _ = etx.send(ScanEvent::Error {
            kind: ScanErrorKind::Internal,
            message: "无法创建扫描线程".into(),
        });
        drop(etx);
        return ScanHandle::new(erx, cancel);
    }

    ScanHandle::new(rx, cancel)
}

/// 模式解析 + 分派。
fn dispatch(
    opts: ScanOptions,
    tx: &crossbeam_channel::Sender<ScanEvent>,
    cancel: &Arc<AtomicBool>,
) {
    let target: PathBuf = PathBuf::from(&opts.target);

    let (mode, reason) = match opts.mode {
        ScanMode::Mft => (ScanMode::Mft, None),
        ScanMode::Directory => (ScanMode::Directory, None),
        ScanMode::Auto => volume::resolve_mode(&target),
    };

    let _ = tx.send(ScanEvent::Started {
        mode,
        reason: reason.clone(),
    });

    if cancel.load(Ordering::Relaxed) {
        let _ = tx.send(ScanEvent::Cancelled { partial: None });
        return;
    }

    let outcome = match mode {
        ScanMode::Mft => mftscan::scan_mft(&opts, tx, cancel),
        _ => fallback::scan_directory(&opts, tx, cancel),
    };

    match outcome {
        Ok(()) => {}
        Err(e) => {
            let _ = tx.send(ScanEvent::Error {
                kind: e.0,
                message: e.1,
            });
        }
    }
}

/// 扫描内部错误：错误分类 + 可读文案。
#[derive(Debug)]
pub struct ScanError(pub ScanErrorKind, pub String);

impl ScanError {
    pub fn new(kind: ScanErrorKind, msg: impl Into<String>) -> Self {
        Self(kind, msg.into())
    }
}

pub type ScanResult<T> = Result<T, ScanError>;
