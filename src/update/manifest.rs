//! 更新清单（`latest.json`）解析与校验。
//!
//! # 格式（`spacelens.update/1`）
//! ```json
//! {
//!   "schema": "spacelens.update/1",
//!   "version": "0.6.0",
//!   "published_at": "2026-12-20T00:00:00Z",
//!   "notes_url": "https://github.com/<owner>/DiskGeekX/releases/tag/v0.6.0",
//!   "notes": {
//!     "en": "### What's new\n- …",
//!     "zh-CN": "### 更新内容\n- …"
//!   },
//!   "mandatory": false,
//!   "asset": {
//!     "url": "https://github.com/<owner>/DiskGeekX/releases/download/v0.6.0/DiskGeekX.exe",
//!     "size": 5189120,
//!     "sha256": "…64 位十六进制…"
//!   }
//! }
//! ```
//!
//! # 校验原则
//! 清单来自网络，属于**不可信输入**：字段缺失、类型不符、scheme 不是 https、
//! 主机不在白名单、大小越界、哈希格式不对——一律拒绝，绝不让后续流程"尽量继续"。
//! 未知字段允许存在（便于以后加字段而不破坏旧客户端）。

use super::url;
use super::{UpdateError, MAX_ASSET_BYTES, MANIFEST_SCHEMA, Version};
use std::collections::BTreeMap;

/// 单个语言的发布说明上限（防止不可信清单塞入超大文本）。
const MAX_NOTE_BYTES: usize = 8 * 1024;
/// 所有语言的发布说明总上限。
const MAX_NOTES_BYTES: usize = 32 * 1024;
/// 发布说明语言数量上限。
const MAX_NOTE_LANGS: usize = 24;

#[derive(Debug, Clone, serde::Deserialize)]
struct RawManifest {
    schema: String,
    version: String,
    #[serde(default)]
    channel: Option<String>,
    #[serde(default)]
    published_at: Option<String>,
    #[serde(default)]
    notes_url: Option<String>,
    #[serde(default)]
    notes: Option<BTreeMap<String, String>>,
    #[serde(default)]
    mandatory: Option<bool>,
    asset: RawAsset,
}

#[derive(Debug, Clone, serde::Deserialize)]
struct RawAsset {
    url: String,
    size: u64,
    sha256: String,
}

/// 校验通过的发布信息。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    /// 解析后的版本号（用于比较）。
    pub version: Version,
    /// 清单里的原始版本文本（展示用）。
    pub version_text: String,
    /// 资产下载地址（已校验 https + 主机白名单）。
    pub url: String,
    /// 资产字节数。
    pub size: u64,
    /// 小写十六进制 SHA-256。
    pub sha256: String,
    /// 发布说明页（可选，https）。
    pub notes_url: Option<String>,
    /// 按 BCP-47 标签分语言的发布说明；缺失语言时客户端回退英文。
    pub notes: BTreeMap<String, String>,
    /// 发布时间（清单原样保留，展示用）。
    pub published_at: Option<String>,
    /// 是否强制更新（稳定版恒为 false；字段预留给将来的安全更新）。
    pub mandatory: bool,
}

impl Release {
    /// 相对于当前版本是否"更新"。
    pub fn is_newer_than(&self, current: Version) -> bool {
        self.version > current
    }

    /// 取当前语言的发布说明；该语言没有时回退英文，再没有返回 `None`。
    pub fn notes_for(&self, lang: &str) -> Option<&str> {
        let wanted = lang.trim();
        if !wanted.is_empty() {
            if let Some((_, text)) = self
                .notes
                .iter()
                .find(|(key, _)| key.eq_ignore_ascii_case(wanted))
            {
                return Some(text);
            }
        }
        self.notes
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case("en"))
            .map(|(_, text)| text.as_str())
    }
}

/// 解析并校验清单 JSON。
pub fn parse(bytes: &[u8]) -> Result<Release, UpdateError> {
    // 容忍 UTF-8 BOM（某些编辑器/托管平台会加）。
    let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    let raw: RawManifest = serde_json::from_slice(bytes)
        .map_err(|e| UpdateError::InvalidManifest(format!("JSON 解析失败：{e}")))?;

    if raw.schema != MANIFEST_SCHEMA {
        return Err(UpdateError::InvalidManifest(format!(
            "schema 应为 {MANIFEST_SCHEMA}，实际 {}",
            raw.schema
        )));
    }

    // 只发稳定版（决策 8A）；清单若标了别的渠道，说明发布流程串了，直接拒绝。
    if let Some(channel) = raw.channel.as_deref() {
        if !channel.eq_ignore_ascii_case("stable") {
            return Err(UpdateError::InvalidManifest(format!(
                "不支持的更新渠道：{channel}"
            )));
        }
    }

    let version = Version::parse(&raw.version)
        .ok_or_else(|| UpdateError::InvalidManifest(format!("版本号无效：{}", raw.version)))?;

    // 资产地址：https + 白名单主机。
    let parsed = url::parse(&raw.asset.url)
        .map_err(|e| UpdateError::InvalidManifest(format!("下载地址无效：{e}")))?;
    if !url::host_allowed(&parsed.host) {
        return Err(UpdateError::InvalidManifest(format!(
            "下载地址不在允许的主机内：{}",
            parsed.host
        )));
    }

    if raw.asset.size == 0 {
        return Err(UpdateError::InvalidManifest("资产大小不能为 0".to_string()));
    }
    if raw.asset.size > MAX_ASSET_BYTES {
        return Err(UpdateError::InvalidManifest(format!(
            "资产大小 {} 超过上限 {MAX_ASSET_BYTES}",
            raw.asset.size
        )));
    }

    let sha = raw.asset.sha256.trim().to_ascii_lowercase();
    if sha.len() != 64 || !sha.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(UpdateError::InvalidManifest(format!(
            "sha256 必须是 64 位十六进制，实际 {} 位",
            sha.len()
        )));
    }

    // 说明页可选，但给了就必须是 https（避免客户端去开不安全的页面）。
    if let Some(notes) = raw.notes_url.as_deref() {
        if !notes.trim().is_empty() {
            url::parse(notes)
                .map_err(|e| UpdateError::InvalidManifest(format!("说明页地址无效：{e}")))?;
        }
    }

    let mut notes = BTreeMap::new();
    if let Some(raw_notes) = raw.notes {
        if raw_notes.len() > MAX_NOTE_LANGS {
            return Err(UpdateError::InvalidManifest(format!(
                "发布说明语言数 {} 超过上限 {MAX_NOTE_LANGS}",
                raw_notes.len()
            )));
        }
        let mut total = 0usize;
        for (lang, text) in raw_notes {
            let lang = lang.trim();
            if lang.is_empty() {
                continue;
            }
            if lang.len() > 32 {
                return Err(UpdateError::InvalidManifest(format!(
                    "发布说明语言标签过长：{lang}"
                )));
            }
            let text = text.replace("\r\n", "\n").replace('\r', "\n");
            let text = text.trim();
            if text.is_empty() {
                continue;
            }
            if text.len() > MAX_NOTE_BYTES {
                return Err(UpdateError::InvalidManifest(format!(
                    "语言 {lang} 的发布说明超过 {MAX_NOTE_BYTES} 字节"
                )));
            }
            total += text.len();
            notes.insert(lang.to_string(), text.to_string());
        }
        if total > MAX_NOTES_BYTES {
            return Err(UpdateError::InvalidManifest(format!(
                "发布说明总大小 {total} 超过上限 {MAX_NOTES_BYTES}"
            )));
        }
    }

    Ok(Release {
        version,
        version_text: raw.version.trim().to_string(),
        url: parsed.as_string(),
        size: raw.asset.size,
        sha256: sha,
        notes_url: raw
            .notes_url
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty()),
        notes,
        published_at: raw
            .published_at
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty()),
        mandatory: raw.mandatory.unwrap_or(false),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> String {
        r#"{
            "schema": "spacelens.update/1",
            "version": "0.6.0",
            "published_at": "2026-12-20T00:00:00Z",
            "notes_url": "https://github.com/o/r/releases/tag/v0.6.0",
            "mandatory": false,
            "asset": {
                "url": "https://github.com/o/r/releases/download/v0.6.0/DiskGeekX.exe",
                "size": 5189120,
                "sha256": "0123456789abcdef0123456789abcdef0123456789abcdef0123456789ABCDEF"
            }
        }"#
        .to_string()
    }

    #[test]
    fn parses_valid_manifest() {
        let r = parse(sample().as_bytes()).expect("应解析成功");
        assert_eq!(r.version_text, "0.6.0");
        assert_eq!(r.version, Version::parse("0.6.0").unwrap());
        assert_eq!(r.size, 5_189_120);
        assert_eq!(r.sha256, r.sha256.to_ascii_lowercase(), "哈希统一小写");
        assert_eq!(r.sha256.len(), 64);
        assert!(!r.mandatory);
        assert!(r.is_newer_than(Version::parse("0.5.0").unwrap()));
    }

    fn sample_with_notes(notes: &str) -> String {
        sample().replace("\"mandatory\"", &format!("\"notes\": {notes}, \"mandatory\""))
    }

    #[test]
    fn localized_notes_match_language_and_fall_back_to_english() {
        let body = sample_with_notes(
            r####"{"en":"### English notes\n- Fix","zh-CN":"### 中文说明\n- 修复"}"####,
        );
        let r = parse(body.as_bytes()).expect("应解析成功");
        assert_eq!(r.notes_for("en"), Some("### English notes\n- Fix"));
        assert_eq!(r.notes_for("zh-CN"), Some("### 中文说明\n- 修复"));
        assert_eq!(
            r.notes_for("zh-TW"),
            Some("### English notes\n- Fix"),
            "没有繁体说明时必须回退英文，不能拿简体顶替"
        );
        assert_eq!(
            r.notes_for("ja"),
            Some("### English notes\n- Fix"),
            "没有对应语言时回退英文"
        );
    }

    #[test]
    fn empty_notes_are_ignored() {
        let body = sample_with_notes(r####"{"en":"   ","zh-CN":""}"####);
        let r = parse(body.as_bytes()).expect("空说明不应让清单失效");
        assert!(r.notes.is_empty());
        assert_eq!(r.notes_for("zh-CN"), None);
    }

    #[test]
    fn rejects_oversized_notes() {
        let huge = "x".repeat(MAX_NOTE_BYTES + 1);
        let body = sample_with_notes(&format!(r#"{{"en":"{huge}"}}"#));
        let err = parse(body.as_bytes()).unwrap_err();
        assert!(err.to_string().contains("超过"), "{err}");
    }

    #[test]
    fn tolerates_bom_and_unknown_fields() {
        let mut body = sample();
        body = body.replace("\"version\"", "\"extra\": 1, \"version\"");
        let mut bytes = vec![0xEF, 0xBB, 0xBF];
        bytes.extend_from_slice(body.as_bytes());
        assert!(parse(&bytes).is_ok());
    }

    #[test]
    fn rejects_wrong_schema() {
        let body = sample().replace("spacelens.update/1", "spacelens.update/2");
        let err = parse(body.as_bytes()).unwrap_err();
        assert!(err.to_string().contains("schema"), "{err}");
    }

    #[test]
    fn rejects_bad_version() {
        let body = sample().replace("\"0.6.0\"", "\"six\"");
        assert!(parse(body.as_bytes()).is_err());
    }

    #[test]
    fn rejects_http_and_foreign_hosts() {
        let http = sample().replace(
            "https://github.com/o/r/releases/download/v0.6.0/DiskGeekX.exe",
            "http://github.com/o/r/x.exe",
        );
        assert!(parse(http.as_bytes()).is_err(), "必须拒绝 http");

        let evil = sample().replace(
            "https://github.com/o/r/releases/download/v0.6.0/DiskGeekX.exe",
            "https://evil.example.com/x.exe",
        );
        assert!(parse(evil.as_bytes()).is_err(), "必须拒绝非白名单主机");

        let lookalike = sample().replace(
            "https://github.com/o/r/releases/download/v0.6.0/DiskGeekX.exe",
            "https://evilgithubusercontent.com/x.exe",
        );
        assert!(parse(lookalike.as_bytes()).is_err(), "后缀匹配必须带点");
    }

    #[test]
    fn rejects_bad_size_and_hash() {
        for (from, to) in [
            ("\"size\": 5189120", "\"size\": 0"),
            ("\"size\": 5189120", "\"size\": 999999999999"),
            (
                "\"sha256\": \"0123456789abcdef0123456789abcdef0123456789abcdef0123456789ABCDEF\"",
                "\"sha256\": \"abc\"",
            ),
            (
                "\"sha256\": \"0123456789abcdef0123456789abcdef0123456789abcdef0123456789ABCDEF\"",
                "\"sha256\": \"zz3456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef\"",
            ),
        ] {
            let body = sample().replace(from, to);
            assert!(parse(body.as_bytes()).is_err(), "应拒绝：{to}");
        }
    }

    #[test]
    fn rejects_unknown_channel() {
        let body = sample().replace("\"version\"", "\"channel\": \"beta\", \"version\"");
        let err = parse(body.as_bytes()).unwrap_err();
        assert!(err.to_string().contains("渠道"), "{err}");
    }

    #[test]
    fn optional_fields_default_sanely() {
        let body = r#"{
            "schema": "spacelens.update/1",
            "version": "0.6.0",
            "asset": {
                "url": "https://github.com/o/r/releases/download/v0.6.0/DiskGeekX.exe",
                "size": 1,
                "sha256": "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
            }
        }"#;
        let r = parse(body.as_bytes()).expect("最小清单应可解析");
        assert!(r.notes_url.is_none());
        assert!(!r.mandatory);
    }

    #[test]
    fn rejects_non_https_notes_url() {
        let body = sample().replace(
            "https://github.com/o/r/releases/tag/v0.6.0",
            "http://example.com/notes",
        );
        assert!(parse(body.as_bytes()).is_err());
    }

    #[test]
    fn rejects_truncated_json() {
        assert!(parse(b"").is_err());
        assert!(parse(b"{").is_err());
    }
}
