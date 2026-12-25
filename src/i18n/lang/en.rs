//! English — **源语言与兜底**。
//!
//! 所有其它语言都以此文件为基准；新增 key 时先在这里补齐语义，再翻译到其它语言。
//! 占位符用 `{name}` 命名式（可调整语序）。

use crate::i18n::Key;

pub fn t(k: Key) -> &'static str {
    match k {
        // ---------- 命令条 ----------
        Key::Scan => "Scan",
        Key::Stop => "Stop",
        Key::Refresh => "Refresh",
        Key::Export => "Export",
        Key::ScanningNow => "Scanning…",
        Key::ChooseFolder => "Choose folder…",
        Key::ChooseFolderTitle => "Choose a folder to scan",
        Key::Unit => "Unit: {unit}",
        Key::ExpandLabel => "Expand: {level}",
        Key::FilterHint => "Filter name: *.txt / .exe / a;b",
        Key::DrivesRefreshed => "Drive list refreshed",
        Key::NoDrives => "No drives detected",
        // ---------- 展开级别 ----------
        Key::Level1 => "Level 1",
        Key::Level2 => "Level 2",
        Key::All => "All",
        Key::CollapseAll => "Collapse all",
        // ---------- 首页 ----------
        Key::ChooseDisk => "Choose a disk to analyze",
        Key::HomeHint => {
            "Click a drive card to scan the whole volume; or pick a folder via “Scan → Choose folder…” in the toolbar."
        }
        Key::RecentScans => "Recent scans",
        Key::NoHistory => "No scan history yet",
        Key::CommonPlaces => "Common locations",
        Key::Downloads => "Downloads",
        Key::Desktop => "Desktop",
        Key::Documents => "Documents",
        Key::TempFiles => "Temporary files",
        Key::RecycleBin => "Recycle Bin",
        Key::ClickToScan => "Click to scan",
        Key::NoPlaces => "No locations available",
        Key::NoLocalDisks => {
            "No local disks detected. Make sure a disk is connected, or try again later."
        }
        Key::UsedPrefix => "Used ",
        Key::FreePrefix => "Free ",
        Key::SpaceLow => "Low disk space",
        Key::Unreadable => "Unreadable",
        Key::DemoData => "Demo data (UI preview only)",
        // ---------- 结果表 ----------
        Key::Name => "Name",
        Key::Size => "Size",
        Key::SpaceUsed => "Space used",
        Key::FileCount => "Files",
        Key::Modified => "Modified",
        Key::PctOfParent => "% parent",
        Key::NoResult => "No scan result yet",
        Key::NoMatches => "No matches",
        Key::ScanningTable => "Scanning…",
        Key::LooseFiles => "Loose files ({files})",
        // ---------- Treemap ----------
        Key::NoSubitems => "No subitems to show",
        Key::DrillHint => "Double-click a tile to drill down",
        // ---------- 右键菜单 ----------
        Key::OpenInExplorer => "Open in Explorer",
        Key::CopyName => "Copy name",
        Key::CopyFullPath => "Copy full path",
        Key::ExpandSubtree => "Expand subtree",
        Key::Rescan => "Rescan",
        Key::ExcludeTemp => "Exclude for this session",
        Key::ExcludePermanent => "Always exclude",
        Key::MoreCommands => "More Windows commands",
        Key::DeleteToRecycleBin => "Delete to Recycle Bin",
        Key::ShellMenuFailed => "Could not open the Windows menu: {e}",
        Key::RootUnexcludable => "The scan root cannot be excluded",
        Key::ExcludedTemp => "Excluded for this session: {name}",
        Key::ExcludedPermanent => "Permanently excluded: {name} (saved to settings)",
        Key::ExcludeFailed => "Could not save the exclusion list: {e}",
        Key::Exclusions => "Exclusions",
        Key::ExclusionsEmpty => "No exclusions",
        Key::ExclusionsHelp => {
            "Only “Always exclude” rules are managed here; session exclusions clear when the app exits. Restoring a rule does not change files on disk."
        }
        Key::ExcludedCount => "{n} excluded",
        Key::ExcludedCountHover => {
            "This session: {session} (clears on exit) · Always: {permanent}\nManage always-exclusions in Settings → Exclusions."
        }
        Key::ScopeSession => "This session",
        Key::ScopePermanent => "Always",
        Key::Restore => "Restore",
        Key::RestoreAllSession => "Restore all session ({n})",
        Key::RestoreAll => "Reset all",
        Key::ExclusionsPending => "Exclusion rules changed. Rescan to apply.",
        Key::RescanNow => "Rescan now",
        Key::ExclusionUpdateFailed => "Could not update exclusions: {e}",
        Key::ExclusionCoveredBy => {
            "Restored, but this path is still covered by the parent rule: {path}"
        }
        Key::DeleteConfirm => {
            "Move \"{name}\" to the Recycle Bin?\n\nIt can be restored from the Recycle Bin."
        }
        // ---------- 删除（Shell） ----------
        Key::DeleteFailed => {
            "Delete failed (Shell error 0x{rc}): the target may be in use or access was denied"
        }
        Key::DeleteCancelled => "Delete cancelled (some items were not processed)",
        Key::NothingToDelete => "Nothing to delete (the target does not exist or has been moved)",
        Key::RootUndeletable => "The scan root cannot be deleted",
        Key::MovedToRecycleBin => {
            "Moved {n} item(s) to the Recycle Bin (restorable); the results view has been updated."
        }
        // ---------- 状态栏 ----------
        Key::Ready => "Ready",
        Key::Scanning => "Scanning…",
        Key::ScanFailed => "Scan failed",
        Key::ScanFailedDetail => "Scan failed: {msg}",
        Key::StandardUser => "Standard user",
        Key::Administrator => "Administrator",
        Key::ZeroSelected => "0 selected",
        Key::SelectedWith => "{n} selected · {detail}",
        Key::ScanningNamed => "Scanning {name}",
        Key::ScanningElapsed => "Scanning · {elapsed}",
        Key::ScanningSecs => "Scanning · {secs} s",
        Key::Exporting => "Exporting {name}…",
        Key::StoppedPartial => "Stopped (partial result)",
        Key::StoppedPartialElapsed => "Stopped (partial result) · {elapsed}",
        Key::StoppedPartialDetail => "Stopped (partial result) · {elapsed} · {files} files",
        Key::StoppedNoPartial => "Stopped (no partial result) · {secs} s",
        Key::ScanElapsedSkipped => "Scan {elapsed} · {skipped} skipped",
        Key::ScanFilesSkipped => "Scan {elapsed} · {files} files · {skipped} skipped",
        Key::FellBack => "Fell back: {reason}",
        Key::FallbackSuffix => " · Fell back: {reason}",
        Key::NoFallbackStopped => " · No fallback this run (scan was stopped)",
        Key::ProcessedSuffix => " · {n} items processed",
        Key::RootUsed => "{root} used ",
        Key::RootScan => "{root} this scan ",
        Key::FreeSuffix => " / {free} free",
        // ---------- 设备类型 ----------
        Key::LocalDisk => "Local disk",
        Key::RemovableDisk => "Removable disk",
        Key::NetworkDrive => "Network drive",
        Key::OpticalDrive => "Optical drive",
        Key::RamDisk => "RAM disk",
        Key::UnknownDevice => "Unknown device",
        Key::DeviceNotReady => "Device not ready",
        Key::CapacityUnavailable => "{name} (capacity unavailable)",
        // ---------- 时间 ----------
        Key::JustNow => "Just now",
        Key::MinutesAgo => "{n} minutes ago",
        Key::HoursAgo => "{n} hours ago",
        Key::DaysAgo => "{n} days ago",
        // ---------- Toast / 提示 ----------
        Key::ExportedTo => "Exported to: {path}",
        Key::ExportedNodes => "Exported {nodes} nodes ({size}) → {path}",
        Key::ExportAs => "Export as {fmt}",
        Key::ExportingBackground => "Exporting in the background…",
        Key::NoExportableResult => "No scan result to export",
        Key::ExportFailed => "Export failed: {e} (target: {path})",
        Key::ExportAborted => {
            "The export thread terminated unexpectedly; export did not complete"
        }
        Key::ExportThreadFailed => "Could not start the export thread: {e}",
        Key::DesktopMissing => {
            "Could not locate the Desktop folder (%USERPROFILE% unavailable); export cancelled"
        }
        Key::CopiedName => "Copied name: {name}",
        Key::CopiedPath => "Copied path: {path}",
        Key::LocatedInExplorer => "Revealed in Explorer: {name}",
        Key::ExplorerFailed => "Could not select the item in File Explorer: {e}",
        Key::SubtreeExpanded => "Expanded subtree ({n} folders)",
        Key::NotImplemented => "“{what}” is not implemented yet and has been deferred",
        Key::Auto => "Auto",
        Key::FsChanged => "File system change detected; rescanning to refresh results…",
        Key::RescanningVolume => {
            "Rescanning the whole volume to refresh “{name}” (branch-level incremental refresh is not implemented; deferred)"
        }
        Key::FilterTooMany => "Filter has more than 32 segments; the extra ones were ignored",
        Key::ExtFiles => "{ext} files",
        // ---------- 设置 ----------
        Key::AppDataMissing => "APPDATA is not set; cannot locate %APPDATA%/SpaceLens/settings.json",
        Key::Feedback => "Feedback",
        Key::FeedbackIntro => "Tell us what we can improve",
        Key::FeedbackType => "Feedback type",
        Key::FeedbackContent => "Your feedback",
        Key::FeedbackBug => "Report a bug",
        Key::FeedbackFeature => "Feature request",
        Key::FeedbackUx => "User experience",
        Key::FeedbackTranslation => "Translation issue",
        Key::FeedbackHint => "Describe what happened and what you expected, or suggest an improvement.",
        Key::FeedbackInclude => "Include basic system information",
        Key::FeedbackPreview => "Preview",
        Key::FeedbackNotice => "GitHub issues are public. Leave out private details.",
        Key::FeedbackPrivacy => "Opening GitHub shares the draft with GitHub. Issues are public once posted. Omit private details.",
        Key::FeedbackFailed => "Could not open the link. Copy the draft instead.",
        Key::FeedbackOpen => "Continue on GitHub",
        Key::FeedbackEmail => "Email draft",
        Key::FeedbackBrowse => "View issues",
        Key::FeedbackCopy => "Copy draft",
        Key::FeedbackLong => "Too long for a link. Copy the draft, then paste it into the form or email.",
        Key::FeedbackCopied => "Draft copied",
        Key::FeedbackClear => "Clear",
        Key::Settings => "Settings",
        Key::Language => "Language",
        Key::FollowSystem => "Follow system",
        Key::About => "About",
        Key::AboutVersion => "Version {version}",
        Key::StarOnGitHub => "Star on GitHub",
        Key::Theme => "Theme",
        Key::ThemeAuto => "Follow system",
        Key::ThemeLight => "Light",
        Key::ThemeDark => "Dark",
        Key::ThemeSwitched => "Theme changed to {theme}",
        // ---------- 自动更新 ----------
        Key::UpdateTitle => "Software update",
        Key::CheckForUpdates => "Check for updates",
        Key::UpdateChecking => "Checking for updates…",
        Key::UpdateAvailable => "Version {version} is available",
        Key::UpdateUpToDate => "You're up to date ({version})",
        Key::UpdateDownload => "Download update",
        Key::UpdateDownloading => "Downloading…",
        Key::UpdateReady => "Update {version} is ready",
        Key::UpdateRestart => "Restart and update",
        Key::UpdateLater => "Later",
        Key::UpdateSkipVersion => "Skip this version",
        Key::UpdateAutoCheck => "Check for updates at startup",
        Key::UpdateFailed => "Update failed: {e}",
        Key::UpdateNoWrite => "Cannot write to the program folder: {path}",
        Key::UpdateNotes => "Release notes",
        Key::UpdateCurrent => "Current version {version}",
        Key::UpdateManualDownload => "Download manually",
    }
}
