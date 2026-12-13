//! 高层流程：检查清单、下载并校验、发起替换。
//!
//! 这一层不碰界面的状态机（那在 `crate::ui::update`），只提供同步函数，
//! 便于 CLI 与 GUI 共用，也便于单元测试逐段验证。

use std::path::{Path, PathBuf};

use super::{apply, http, manifest, sha256, Release, UpdateError, MAX_ASSET_BYTES, MAX_MANIFEST_BYTES};

/// 拉取并校验更新清单。
pub fn fetch_release() -> Result<Release, UpdateError> {
    let url = super::manifest_url()?;
    fetch_release_from(&url)
}

/// 从指定地址拉取并校验清单（测试与排障用；生产路径走 [`fetch_release`]）。
pub fn fetch_release_from(url: &str) -> Result<Release, UpdateError> {
    let net = http::Net::new();
    let bytes = net.get_bytes(url, MAX_MANIFEST_BYTES)?;
    manifest::parse(&bytes)
}

/// 下载资产到 `%LOCALAPPDATA%\DiskGeekX\updates\DiskGeekX-<ver>.exe`。
///
/// 同一版本已存在且校验通过时直接复用（断网重试/重复点击都不会重复下载）。
/// 大小或哈希不符时删除文件并返回错误——**绝不把未校验的文件交给替换流程**。
pub fn download(release: &Release, progress: &mut dyn FnMut(u64)) -> Result<PathBuf, UpdateError> {
    download_to(release, &super::updates_dir(), progress)
}

/// 下载到指定目录（测试用；生产路径走 [`download`]）。
pub fn download_to(
    release: &Release,
    dir: &Path,
    progress: &mut dyn FnMut(u64),
) -> Result<PathBuf, UpdateError> {
    std::fs::create_dir_all(dir)
        .map_err(|e| UpdateError::Io(format!("创建下载目录失败：{e}")))?;

    let dest = dir.join(format!("DiskGeekX-{}.exe", release.version));
    if dest.is_file() {
        let same_size = std::fs::metadata(&dest)
            .map(|m| m.len() == release.size)
            .unwrap_or(false);
        if same_size && verify_file(&dest, &release.sha256).is_ok() {
            return Ok(dest);
        }
        let _ = std::fs::remove_file(&dest);
    }

    let limit = release.size.min(MAX_ASSET_BYTES);
    let net = http::Net::new();
    net.get_to_file(&release.url, &dest, limit, progress)?;

    let size = std::fs::metadata(&dest)
        .map_err(|e| UpdateError::Io(format!("读取下载文件失败：{e}")))?
        .len();
    if size != release.size {
        let _ = std::fs::remove_file(&dest);
        return Err(UpdateError::Io(format!(
            "下载大小不一致：期望 {} 字节，实际 {size} 字节",
            release.size
        )));
    }

    if let Err(e) = verify_file(&dest, &release.sha256) {
        let _ = std::fs::remove_file(&dest);
        return Err(e);
    }
    Ok(dest)
}

/// 校验文件 SHA-256（大小写不敏感）。
pub fn verify_file(path: &Path, expected: &str) -> Result<(), UpdateError> {
    let actual = sha256::hex_of_file(path)
        .map_err(|e| UpdateError::Io(format!("计算文件哈希失败：{e}")))?;
    if actual.eq_ignore_ascii_case(expected.trim()) {
        Ok(())
    } else {
        Err(UpdateError::HashMismatch {
            expected: expected.trim().to_ascii_lowercase(),
            actual,
        })
    }
}

/// 当前程序所在目录是否可写（决定"能否自动替换"）。
pub fn can_apply_in_place() -> Result<(), UpdateError> {
    let exe = std::env::current_exe()
        .map_err(|e| UpdateError::Io(format!("取当前程序路径失败：{e}")))?;
    let dir = exe
        .parent()
        .ok_or_else(|| UpdateError::Io("程序路径没有父目录".to_string()))?;
    if apply::dir_writable(dir) {
        Ok(())
    } else {
        Err(UpdateError::NoWriteAccess(dir.display().to_string()))
    }
}

/// 校验通过后启动更新器（调用方应立即退出程序）。
pub fn start_apply(downloaded: &Path, sha256_hex: &str) -> Result<(), UpdateError> {
    can_apply_in_place()?;
    if !downloaded.is_file() {
        return Err(UpdateError::Io(format!(
            "下载文件不存在：{}",
            downloaded.display()
        )));
    }
    let target = std::env::current_exe()
        .map_err(|e| UpdateError::Io(format!("取当前程序路径失败：{e}")))?;
    apply::spawn_apply(downloaded, &target, sha256_hex)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::update::Version;

    fn temp_file(tag: &str, data: &[u8]) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("spacelens-check-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("建临时目录");
        let path = dir.join("asset.exe");
        std::fs::write(&path, data).expect("写临时文件");
        path
    }

    #[test]
    fn verify_file_accepts_matching_hash_any_case() {
        let path = temp_file("ok", b"abc");
        let expected = sha256::hex_of_bytes(b"abc");
        assert!(verify_file(&path, &expected).is_ok());
        assert!(verify_file(&path, &expected.to_ascii_uppercase()).is_ok());
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn verify_file_rejects_mismatch() {
        let path = temp_file("bad", b"abc");
        let err = verify_file(&path, &"00".repeat(32)).unwrap_err();
        assert!(matches!(err, UpdateError::HashMismatch { .. }), "{err:?}");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn verify_file_reports_missing_file() {
        let missing = std::env::temp_dir().join("spacelens-no-such-file.exe");
        let _ = std::fs::remove_file(&missing);
        assert!(matches!(
            verify_file(&missing, &"00".repeat(32)),
            Err(UpdateError::Io(_))
        ));
    }

    /// 下载缓存目录与版本号拼接（不触发网络）。
    #[test]
    fn cached_name_includes_version() {
        let v = Version::parse("0.6.0").unwrap();
        assert_eq!(format!("DiskGeekX-{v}.exe"), "DiskGeekX-0.6.0.exe");
    }
}
