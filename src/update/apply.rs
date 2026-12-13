//! 就地替换与回滚（更新器进程模式）。
//!
//! # 为什么需要独立进程
//! Windows 不允许覆盖正在运行的 EXE。做法是：
//! 1. 主进程把**自己**复制成 `%TEMP%\DiskGeekX-updater-<pid>-<tick>.exe`；
//! 2. 用隐藏参数 `--apply-update <parent_pid> <src> <dst> <sha256>` 启动这份副本；
//! 3. 主进程退出，副本等待父进程结束（此时原 EXE 已无进程占用）；
//! 4. 副本把原文件改名为 `<exe>.old`，把新文件移到原位置，失败则把 `.old` 换回；
//! 5. 启动新版本、退出。
//!
//! 替换前会**重新计算** `src` 的 SHA-256，防止 `--apply-update` 被当成任意文件覆盖工具。
//!
//! # 回滚
//! 旧的 `DiskGeekX.exe.old` 保留到下一次更新；需要回滚时关闭程序，把 `.old` 改回原名即可。

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use super::sha256;
use super::UpdateError;

/// 更新器子命令（隐藏参数，不出现在 `--help`/文档的公开 CLI 里）。
pub const APPLY_FLAG: &str = "--apply-update";

/// 等待父进程退出的上限（30 秒足够，扫描线程回收通常 <1 秒）。
const WAIT_PARENT_MS: u32 = 30_000;

/// 更新器诊断日志：`%TEMP%\spacelens-update-diag.txt`。
pub fn diag_path() -> PathBuf {
    std::env::temp_dir().join("spacelens-update-diag.txt")
}

/// 追加一行诊断（GUI 子系统没有 stdout，出问题只能看这个文件）。
pub fn diag(msg: &str) {
    use std::io::Write;
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(diag_path())
    {
        let _ = writeln!(f, "[{stamp}] {msg}");
    }
}

/// 目标文件的回滚副本：`<exe>.old`。
pub fn sidecar(target: &Path) -> PathBuf {
    let mut s = target.as_os_str().to_os_string();
    s.push(".old");
    PathBuf::from(s)
}

/// 目录是否可写（用真实创建-删除探测，比看权限位可靠）。
pub fn dir_writable(dir: &Path) -> bool {
    let probe = dir.join(format!(".dwg-write-test-{}", std::process::id()));
    match std::fs::File::create(&probe) {
        Ok(_) => {
            let _ = std::fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

/// 把 `new` 放到 `target` 位置，原文件留作 `target.old`。
///
/// 返回回滚副本路径。任何一步失败都会尽量把原文件换回，避免"程序消失"。
pub fn replace(target: &Path, new: &Path) -> Result<PathBuf, String> {
    let old = sidecar(target);

    if !target.is_file() {
        return Err(format!("目标程序不存在：{}", target.display()));
    }
    if !new.is_file() {
        return Err(format!("新版本文件不存在：{}", new.display()));
    }
    if !dir_writable(target.parent().unwrap_or_else(|| Path::new("."))) {
        return Err(format!(
            "目标目录不可写：{}",
            target.parent().unwrap_or_else(|| Path::new(".")).display()
        ));
    }

    // 上一轮留下的 .old 先删掉（删不掉通常是被杀软短暂占用）。
    if old.exists() {
        std::fs::remove_file(&old).map_err(|e| {
            format!("无法删除上次的回滚副本「{}」：{e}", old.display())
        })?;
    }

    std::fs::rename(target, &old)
        .map_err(|e| format!("移走原程序失败（{}）：{e}", target.display()))?;

    if let Err(e) = move_into_place(new, target) {
        // 回滚：原文件必须回到原位，否则用户就没有程序了。
        let restored = std::fs::rename(&old, target);
        return Err(match restored {
            Ok(()) => format!("安装新版本失败，已恢复原程序：{e}"),
            Err(re) => format!(
                "安装新版本失败且回滚也失败（{e}；回滚错误：{re}）；原程序在「{}」，请手工改回「{}」",
                old.display(),
                target.display()
            ),
        });
    }

    Ok(old)
}

/// 把 `new` 移到 `target`（同一卷直接改名；跨卷退化为复制 + 改名）。
fn move_into_place(new: &Path, target: &Path) -> std::io::Result<()> {
    match std::fs::rename(new, target) {
        Ok(()) => Ok(()),
        // ERROR_NOT_SAME_DEVICE：下载缓存在 C:，程序可能在 E:/U 盘。
        Err(e) if e.raw_os_error() == Some(17) => {
            let mut tmp = target.as_os_str().to_os_string();
            tmp.push(".new.tmp");
            let tmp = PathBuf::from(tmp);
            std::fs::copy(new, &tmp)?;
            std::fs::rename(&tmp, target)?;
            let _ = std::fs::remove_file(new);
            Ok(())
        }
        Err(e) => Err(e),
    }
}

/// 回滚：把 `target.old` 换回 `target`（需要先退出程序；本函数不处理"正在运行"）。
pub fn restore(target: &Path) -> Result<(), String> {
    let old = sidecar(target);
    if !old.is_file() {
        return Err(format!("没有可回滚的副本：{}", old.display()));
    }
    std::fs::rename(&old, target)
        .map_err(|e| format!("回滚失败（{}）：{e}", target.display()))
}

/// 由主进程调用：复制自身为更新器并启动，随后调用方应尽快退出。
pub fn spawn_apply(new_exe: &Path, target: &Path, expected_sha256: &str) -> Result<(), UpdateError> {
    let current = std::env::current_exe()
        .map_err(|e| UpdateError::Io(format!("取当前程序路径失败：{e}")))?;

    let tick = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let updater = std::env::temp_dir().join(format!(
        "DiskGeekX-updater-{}-{tick}.exe",
        std::process::id()
    ));

    std::fs::copy(&current, &updater)
        .map_err(|e| UpdateError::Io(format!("复制更新器失败：{e}")))?;

    let child = std::process::Command::new(&updater)
        .arg(APPLY_FLAG)
        .arg(std::process::id().to_string())
        .arg(new_exe)
        .arg(target)
        .arg(expected_sha256)
        .spawn();

    match child {
        Ok(_) => {
            diag(&format!(
                "已启动更新器：{} → {}",
                updater.display(),
                target.display()
            ));
            Ok(())
        }
        Err(e) => {
            let _ = std::fs::remove_file(&updater);
            Err(UpdateError::Io(format!("启动更新器失败：{e}")))
        }
    }
}

/// 更新器入口（由 [`spawn_apply`] 启动的副本执行）。
///
/// 参数：`--apply-update <parent_pid> <src> <dst> <sha256>`。
pub fn run_apply(args: &[String]) -> i32 {
    diag("更新器启动");
    if args.len() != 5 {
        diag(&format!("参数个数错误：{}", args.len()));
        return 2;
    }
    let (pid_text, src, dst, expected) = (&args[1], Path::new(&args[2]), Path::new(&args[3]), &args[4]);
    let Ok(parent_pid) = pid_text.parse::<u32>() else {
        diag(&format!("父进程号无效：{pid_text}"));
        return 2;
    };

    if !wait_for_process_exit(parent_pid, WAIT_PARENT_MS) {
        diag("等待主程序退出超时，放弃替换");
        return 1;
    }
    diag("主程序已退出");

    // 二次校验：绝不相信命令行给的哈希之外的任何信息。
    match sha256::hex_of_file(src) {
        Ok(actual) if actual == expected.to_ascii_lowercase() => {}
        Ok(actual) => {
            diag(&format!("哈希不匹配：期望 {expected}，实际 {actual}"));
            return 1;
        }
        Err(e) => {
            diag(&format!("读取新版本失败：{e}"));
            return 1;
        }
    }

    match replace(dst, src) {
        Ok(old) => {
            diag(&format!(
                "替换成功：{}（回滚副本 {}）",
                dst.display(),
                old.display()
            ));
        }
        Err(e) => {
            diag(&format!("替换失败：{e}"));
            return 1;
        }
    }

    match std::process::Command::new(dst).spawn() {
        Ok(_) => {
            diag("新版本已启动");
            0
        }
        Err(e) => {
            diag(&format!("启动新版本失败：{e}"));
            1
        }
    }
}

/// 等待指定进程退出；进程已不存在视为已退出。
fn wait_for_process_exit(pid: u32, timeout_ms: u32) -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
    use windows_sys::Win32::Storage::FileSystem::SYNCHRONIZE;
    use windows_sys::Win32::System::Threading::{OpenProcess, WaitForSingleObject};

    // SAFETY: 只请求 SYNCHRONIZE；句柄立即在下方关闭。
    let handle = unsafe { OpenProcess(SYNCHRONIZE, 0, pid) };
    if handle.is_null() {
        return true;
    }
    let rc = unsafe { WaitForSingleObject(handle, timeout_ms) };
    unsafe {
        CloseHandle(handle);
    }
    rc == WAIT_OBJECT_0
}

/// 清理过期的更新器副本与 `.part` 残留（启动时调用，失败忽略）。
pub fn cleanup_stale() {
    let tmp = std::env::temp_dir();
    let Ok(entries) = std::fs::read_dir(&tmp) else {
        return;
    };
    let now = SystemTime::now();
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        let is_updater = name.starts_with("DiskGeekX-updater-") && name.ends_with(".exe");
        if !is_updater {
            continue;
        }
        let Ok(meta) = entry.metadata() else { continue };
        let Ok(modified) = meta.modified() else { continue };
        // 只删 1 天前的：可能还有正在运行的更新器（它自己删不掉）。
        if now.duration_since(modified).map(|d| d.as_secs()).unwrap_or(0) > 24 * 3600 {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("spacelens-apply-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("建临时目录");
        dir
    }

    #[test]
    fn replace_swaps_files_and_keeps_rollback_copy() {
        let dir = temp_dir("replace");
        let target = dir.join("DiskGeekX.exe");
        let new = dir.join("new.exe");
        std::fs::write(&target, b"OLD").unwrap();
        std::fs::write(&new, b"NEW").unwrap();

        let old = replace(&target, &new).expect("替换应成功");
        assert_eq!(std::fs::read(&target).unwrap(), b"NEW");
        assert_eq!(std::fs::read(&old).unwrap(), b"OLD");
        assert_eq!(old, sidecar(&target));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn replace_refuses_missing_target_or_new() {
        let dir = temp_dir("missing");
        let target = dir.join("DiskGeekX.exe");
        let new = dir.join("new.exe");
        std::fs::write(&new, b"NEW").unwrap();
        assert!(replace(&target, &new).is_err(), "目标不存在必须报错");
        std::fs::write(&target, b"OLD").unwrap();
        assert!(
            replace(&target, &dir.join("nope.exe")).is_err(),
            "新文件不存在必须报错"
        );
        // 失败不能破坏原程序
        assert_eq!(std::fs::read(&target).unwrap(), b"OLD");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn restore_brings_back_previous_version() {
        let dir = temp_dir("restore");
        let target = dir.join("DiskGeekX.exe");
        let new = dir.join("new.exe");
        std::fs::write(&target, b"OLD").unwrap();
        std::fs::write(&new, b"NEW").unwrap();

        replace(&target, &new).unwrap();
        restore(&target).expect("回滚应成功");
        assert_eq!(std::fs::read(&target).unwrap(), b"OLD");
        assert!(!sidecar(&target).exists());

        assert!(restore(&target).is_err(), "没有副本时回滚应报错");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn dir_writable_is_true_for_temp() {
        let dir = temp_dir("writable");
        assert!(dir_writable(&dir));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sidecar_appends_old_suffix() {
        assert_eq!(
            sidecar(Path::new(r"C:\x\DiskGeekX.exe")),
            Path::new(r"C:\x\DiskGeekX.exe.old")
        );
    }

    #[test]
    fn apply_rejects_wrong_argument_count() {
        assert_eq!(run_apply(&["--apply-update".to_string()]), 2);
    }
}
