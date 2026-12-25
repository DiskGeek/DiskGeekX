//! 翻译键定义。
//!
//! 所有语言文件都必须对 [`Key`] 做**穷尽 match**，因此：
//! - 新增一个 key，忘记在某个语言里翻译 → **编译失败**（non-exhaustive match）
//! - 多写一个不存在的 key → **编译失败**（unknown variant）
//!
//! 这就是"漏翻"的防线：不靠人眼查表，靠编译器。

macro_rules! define_keys {
    ($($variant:ident),* $(,)?) => {
        /// 一条可翻译文案的键。
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        #[repr(usize)]
        pub enum Key {
            $($variant),*
        }

        /// key 总数（供测试与语言表长度校验使用）。
        pub const KEY_COUNT: usize = [$(stringify!($variant)),*].len();

        /// 全部 key（顺序与枚举声明一致，供测试遍历）。
        pub const ALL_KEYS: [Key; KEY_COUNT] = [$(Key::$variant),*];

        /// key 的调试名（不含模块路径，便于错误信息阅读）。
        pub fn key_name(k: Key) -> &'static str {
            match k {
                $(Key::$variant => stringify!($variant)),*
            }
        }
    };
}

define_keys! {
    // ---------- 命令条 ----------
    Scan,
    Stop,
    Refresh,
    Export,
    ScanningNow,
    ChooseFolder,
    ChooseFolderTitle,
    Unit,
    ExpandLabel,
    FilterHint,
    DrivesRefreshed,
    NoDrives,
    // ---------- 展开级别 ----------
    Level1,
    Level2,
    All,
    CollapseAll,
    // ---------- 首页 ----------
    ChooseDisk,
    HomeHint,
    RecentScans,
    NoHistory,
    CommonPlaces,
    Downloads,
    Desktop,
    Documents,
    TempFiles,
    RecycleBin,
    ClickToScan,
    NoPlaces,
    NoLocalDisks,
    UsedPrefix,
    FreePrefix,
    SpaceLow,
    Unreadable,
    DemoData,
    // ---------- 结果表 ----------
    Name,
    Size,
    SpaceUsed,
    FileCount,
    Modified,
    PctOfParent,
    NoResult,
    NoMatches,
    ScanningTable,
    LooseFiles,
    // ---------- Treemap ----------
    NoSubitems,
    DrillHint,
    // ---------- 右键菜单 ----------
    OpenInExplorer,
    CopyName,
    CopyFullPath,
    ExpandSubtree,
    Rescan,
    ExcludeTemp,
    ExcludePermanent,
    MoreCommands,
    DeleteToRecycleBin,
    ShellMenuFailed,
    // ---------- 排除 ----------
    RootUnexcludable,
    ExcludedTemp,
    ExcludedPermanent,
    ExcludeFailed,
    Exclusions,
    ExclusionsEmpty,
    ExclusionsHelp,
    ExcludedCount,
    ExcludedCountHover,
    ScopeSession,
    ScopePermanent,
    Restore,
    RestoreAllSession,
    RestoreAll,
    ExclusionsPending,
    RescanNow,
    ExclusionUpdateFailed,
    ExclusionCoveredBy,
    // ---------- 删除（Shell） ----------
    DeleteConfirm,
    DeleteFailed,
    DeleteCancelled,
    NothingToDelete,
    RootUndeletable,
    MovedToRecycleBin,
    // ---------- 状态栏 ----------
    Ready,
    Scanning,
    ScanFailed,
    ScanFailedDetail,
    StandardUser,
    Administrator,
    ZeroSelected,
    SelectedWith,
    ScanningNamed,
    ScanningElapsed,
    ScanningSecs,
    Exporting,
    StoppedPartial,
    StoppedPartialElapsed,
    StoppedPartialDetail,
    StoppedNoPartial,
    ScanElapsedSkipped,
    ScanFilesSkipped,
    FellBack,
    FallbackSuffix,
    NoFallbackStopped,
    ProcessedSuffix,
    RootUsed,
    RootScan,
    FreeSuffix,
    // ---------- 设备类型 ----------
    LocalDisk,
    RemovableDisk,
    NetworkDrive,
    OpticalDrive,
    RamDisk,
    UnknownDevice,
    DeviceNotReady,
    CapacityUnavailable,
    // ---------- 时间 ----------
    JustNow,
    MinutesAgo,
    HoursAgo,
    DaysAgo,
    // ---------- Toast / 提示 ----------
    ExportedTo,
    ExportedNodes,
    ExportAs,
    ExportingBackground,
    NoExportableResult,
    ExportFailed,
    ExportAborted,
    ExportThreadFailed,
    DesktopMissing,
    CopiedName,
    CopiedPath,
    LocatedInExplorer,
    ExplorerFailed,
    SubtreeExpanded,
    NotImplemented,
    Auto,
    FsChanged,
    RescanningVolume,
    FilterTooMany,
    ExtFiles,
    // ---------- 设置 ----------
    AppDataMissing,
    Feedback,
    FeedbackIntro,
    FeedbackType,
    FeedbackContent,
    FeedbackBug,
    FeedbackFeature,
    FeedbackUx,
    FeedbackTranslation,
    FeedbackHint,
    FeedbackInclude,
    FeedbackPreview,
    FeedbackNotice,
    FeedbackPrivacy,
    FeedbackOpen,
    FeedbackEmail,
    FeedbackBrowse,
    FeedbackCopy,
    FeedbackLong,
    FeedbackCopied,
    FeedbackClear,
    FeedbackFailed,
    Settings,
    Language,
    FollowSystem,
    About,
    AboutVersion,
    StarOnGitHub,
    // ---------- 主题 ----------
    Theme,
    ThemeAuto,
    ThemeLight,
    ThemeDark,
    ThemeSwitched,
    // ---------- 自动更新 ----------
    UpdateTitle,
    CheckForUpdates,
    UpdateChecking,
    UpdateAvailable,
    UpdateUpToDate,
    UpdateDownload,
    UpdateDownloading,
    UpdateReady,
    UpdateRestart,
    UpdateLater,
    UpdateSkipVersion,
    UpdateAutoCheck,
    UpdateFailed,
    UpdateNoWrite,
    UpdateNotes,
    UpdateCurrent,
    UpdateManualDownload,
}
