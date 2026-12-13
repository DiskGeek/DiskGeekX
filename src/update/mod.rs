//! 自动更新（检查 → 下载 → 校验 → 重启替换）。
//!
//! # 设计边界
//! - **单文件便携形态不变**：只替换 EXE 本身，设置（`%APPDATA%\SpaceLens` 或 EXE 旁的
//!   `settings.json`）、`DiskGeekX.portable` 标记、语言与扫描数据都不动。
//! - **不引入新 crate**：HTTPS 走 WinHTTP（`windows-sys`），SHA-256 自实现。
//! - **只允许 HTTPS**，且响应最终地址必须落在白名单主机（GitHub 资产域名）。
//! - **下载必需校验 SHA-256**，校验不过不落盘、不替换。
//! - 目录不可写（如 Program Files、只读介质）时**不尝试提权**，降级为提示手动下载。
//!
//! # 更新源配置
//! 默认地址在 [`DEFAULT_MANIFEST_URL`]，其中 `OWNER` 是占位符。发布前二选一：
//! - 构建时设置环境变量 `DGX_UPDATE_URL`（推荐，`option_env!` 编译进产物）；
//! - 或直接改 [`DEFAULT_MANIFEST_URL`] 常量。
//!
//! 地址未配置时，自动检查静默跳过，手动检查返回 [`UpdateError::NotConfigured`]。
//!
//! 调试构建（`debug_assertions`）允许用 `SPACELENS_UPDATE_URL` 覆盖，便于本地联调；
//! Release 构建**忽略**该环境变量，避免运行期被改更新源。

pub mod apply;
pub mod check;
#[cfg(windows)]
pub mod http;
/// 非 Windows 平台：更新传输不可用（项目只分发 Windows 版本，这里仅为可编译）。
#[cfg(not(windows))]
pub mod http {
    use std::path::{Path, PathBuf};

    use super::UpdateError;

    pub struct Net;

    impl Net {
        pub fn new() -> Self {
            Net
        }
        pub fn get_bytes(&self, _url: &str, _max: u64) -> Result<Vec<u8>, UpdateError> {
            Err(UpdateError::Unsupported)
        }
        pub fn get_to_file(
            &self,
            _url: &str,
            _path: &Path,
            _max: u64,
            _progress: &mut dyn FnMut(u64),
        ) -> Result<u64, UpdateError> {
            Err(UpdateError::Unsupported)
        }
    }

    pub fn part_path(path: &Path) -> PathBuf {
        let mut s = path.as_os_str().to_os_string();
        s.push(".part");
        PathBuf::from(s)
    }
}
pub mod manifest;
pub mod sha256;
pub mod url;
pub mod version;

pub use manifest::Release;
pub use version::Version;

/// 更新清单 schema（`latest.json`）。
pub const MANIFEST_SCHEMA: &str = "spacelens.update/1";

/// `--check-update` 输出文件的 schema。
pub const CHECK_SCHEMA: &str = "spacelens.update-check/1";

/// 清单体积上限（正常 <4 KB，留足余量）。
pub const MAX_MANIFEST_BYTES: u64 = 256 * 1024;

/// 安装包体积上限（当前约 5 MiB）。
pub const MAX_ASSET_BYTES: u64 = 64 * 1024 * 1024;

/// 自动检查的最小间隔：24 小时。
pub const AUTO_CHECK_INTERVAL_SECS: u64 = 24 * 60 * 60;

/// 默认更新清单地址（占位符 `OWNER` 必须在发布前替换）。
pub const DEFAULT_MANIFEST_URL: &str =
    "https://github.com/OWNER/DiskGeekX/releases/latest/download/latest.json";

/// 占位符标记：含此串说明更新源未配置。
const PLACEHOLDER: &str = "OWNER";

/// 更新流程错误。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateError {
    /// 更新源地址还是占位符（构建时没给 `DGX_UPDATE_URL`）。
    NotConfigured,
    /// 网络层失败：DNS、TLS、超时、连接被拒等。
    Network(String),
    /// HTTP 非 2xx。
    HttpStatus(u32),
    /// 响应体超过上限。
    TooLarge(u64),
    /// 清单内容不合法。
    InvalidManifest(String),
    /// 下载文件哈希与清单不一致。
    HashMismatch { expected: String, actual: String },
    /// 本地文件读写失败。
    Io(String),
    /// 目标目录不可写（需要手动下载）。
    NoWriteAccess(String),
    /// 当前平台不支持（非 Windows）。
    Unsupported,
}

impl std::fmt::Display for UpdateError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            UpdateError::NotConfigured => {
                write!(f, "尚未配置更新源（构建时未设置 DGX_UPDATE_URL）")
            }
            UpdateError::Network(msg) => write!(f, "网络请求失败：{msg}"),
            UpdateError::HttpStatus(code) => write!(f, "服务器返回 HTTP {code}"),
            UpdateError::TooLarge(limit) => write!(f, "响应超过大小上限（{limit} 字节）"),
            UpdateError::InvalidManifest(msg) => write!(f, "更新清单无效：{msg}"),
            UpdateError::HashMismatch { expected, actual } => {
                write!(f, "下载文件校验失败（期望 {expected}，实际 {actual}）")
            }
            UpdateError::Io(msg) => write!(f, "本地文件操作失败：{msg}"),
            UpdateError::NoWriteAccess(path) => {
                write!(f, "没有写入权限，无法自动更新：{path}")
            }
            UpdateError::Unsupported => write!(f, "当前平台不支持自动更新"),
        }
    }
}

impl std::error::Error for UpdateError {}

/// 当前程序版本（`Cargo.toml`）。
pub fn current_version() -> Version {
    Version::parse(env!("CARGO_PKG_VERSION")).expect("CARGO_PKG_VERSION 必须能解析")
}

/// 解析本次构建使用的更新清单地址。
///
/// 返回 [`UpdateError::NotConfigured`] 表示仍是占位符——调用方应把自动检查当作
/// "无事发生"，手动检查则提示未配置。
pub fn manifest_url() -> Result<String, UpdateError> {
    // 调试构建允许运行期覆盖，便于本地起测试服务；Release 只认编译期常量。
    #[cfg(debug_assertions)]
    let runtime_override = std::env::var("SPACELENS_UPDATE_URL")
        .ok()
        .filter(|s| !s.trim().is_empty());

    #[cfg(debug_assertions)]
    let configured: Option<&str> = runtime_override.as_deref().or(option_env!("DGX_UPDATE_URL"));

    #[cfg(not(debug_assertions))]
    let configured: Option<&str> = option_env!("DGX_UPDATE_URL");

    let raw = configured.unwrap_or(DEFAULT_MANIFEST_URL).trim();
    if raw.is_empty() || raw.contains(PLACEHOLDER) {
        return Err(UpdateError::NotConfigured);
    }
    Ok(raw.to_string())
}

/// 下载缓存目录：`%LOCALAPPDATA%\DiskGeekX\updates`（拿不到时退回临时目录）。
pub fn updates_dir() -> std::path::PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    base.join("DiskGeekX").join("updates")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn current_version_is_parseable_and_matches_cargo() {
        let v = current_version();
        assert_eq!(v, Version::parse(env!("CARGO_PKG_VERSION")).unwrap());
    }

    #[test]
    fn default_url_is_https_and_has_placeholder() {
        assert!(DEFAULT_MANIFEST_URL.starts_with("https://"));
        // 占位符必须还在默认常量里，否则 manifest_url 的"未配置"判定会失效。
        assert!(DEFAULT_MANIFEST_URL.contains(PLACEHOLDER));
    }

    #[test]
    fn updates_dir_is_absolute_and_branded() {
        let dir = updates_dir();
        assert!(dir.is_absolute(), "{}", dir.display());
        assert_eq!(dir.file_name().unwrap(), "updates");
        assert_eq!(
            dir.parent().unwrap().file_name().unwrap(),
            "DiskGeekX",
            "缓存目录用产品名"
        );
    }

    #[test]
    fn error_messages_are_readable() {
        assert!(UpdateError::NotConfigured.to_string().contains("更新源"));
        assert_eq!(UpdateError::HttpStatus(404).to_string(), "服务器返回 HTTP 404");
        let h = UpdateError::HashMismatch {
            expected: "aa".into(),
            actual: "bb".into(),
        };
        assert!(h.to_string().contains("校验失败"));
    }
}
