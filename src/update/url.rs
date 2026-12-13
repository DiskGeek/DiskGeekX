//! HTTPS URL 解析与主机白名单（平台无关，便于单测）。
//!
//! 只接受 `https://host[:port]/path`：
//! - 拒绝 http / file / 其它协议（更新必须走 TLS）；
//! - 拒绝带 userinfo 的地址（`https://user@host/`），避免混淆真实主机；
//! - 端口缺省 443（http 为 80）；
//! - 主机名只接受 DNS 名与 IPv4，不支持 IPv6 字面量（当前更新源用不到）。
//!
//! **例外（仅调试构建）**：`http://localhost` / `http://127.0.0.1` 被允许，用于
//! 本地集成测试验证 WinHTTP 请求、重定向与大小上限；Release 构建里该分支不存在。

/// 解析后的地址。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpsUrl {
    /// 小写主机名。
    pub host: String,
    /// 端口（https 缺省 443，http 缺省 80）。
    pub port: u16,
    /// 路径 + 查询串（至少 `/`）。
    pub path: String,
    /// 是否 TLS（仅调试构建的本地回环可能为 false）。
    pub secure: bool,
}

impl HttpsUrl {
    /// 规范化后的完整地址（用于诊断/日志）。
    pub fn as_string(&self) -> String {
        let scheme = if self.secure { "https" } else { "http" };
        let default_port = if self.secure { 443 } else { 80 };
        if self.port == default_port {
            format!("{scheme}://{}{}", self.host, self.path)
        } else {
            format!("{scheme}://{}:{}{}", self.host, self.port, self.path)
        }
    }
}

/// 调试构建允许本地回环走明文 HTTP（仅用于测试服务器）。
fn is_local_host(host: &str) -> bool {
    cfg!(debug_assertions) && matches!(host, "localhost" | "127.0.0.1")
}

/// 解析地址；失败返回中文原因。
pub fn parse(input: &str) -> Result<HttpsUrl, String> {
    let input = input.trim();
    let (scheme, rest) = input
        .split_once("://")
        .ok_or_else(|| format!("地址缺少协议头：{input}"))?;
    let scheme = scheme.to_ascii_lowercase();
    if scheme != "https" && scheme != "http" {
        return Err(format!("只允许 https 地址，收到 {scheme}"));
    }

    let (authority, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    if authority.is_empty() {
        return Err("地址缺少主机名".to_string());
    }
    if authority.contains('@') {
        return Err("地址不能包含用户信息".to_string());
    }
    if authority.contains('[') || authority.contains(']') {
        return Err("暂不支持 IPv6 字面量地址".to_string());
    }

    let default_port = if scheme == "https" { 443u16 } else { 80u16 };
    let (host, port) = match authority.rsplit_once(':') {
        Some((h, p)) if !h.is_empty() => {
            if p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit()) {
                return Err(format!("端口无效：{p}"));
            }
            let port: u16 = p.parse().map_err(|_| format!("端口超出范围：{p}"))?;
            if port == 0 {
                return Err("端口不能为 0".to_string());
            }
            (h, port)
        }
        _ => (authority, default_port),
    };

    let host = host.trim_end_matches('.').to_ascii_lowercase();
    if host.is_empty() {
        return Err("地址缺少主机名".to_string());
    }
    if !host
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.' || b == b'_')
    {
        return Err(format!("主机名含非法字符：{host}"));
    }
    if !host.contains('.') && host != "localhost" {
        return Err(format!("主机名不完整：{host}"));
    }

    // 明文只允许本地回环，且仅限调试构建。
    let secure = scheme == "https";
    if !secure && !is_local_host(&host) {
        return Err("只允许 https 地址（调试构建例外：localhost）".to_string());
    }

    Ok(HttpsUrl {
        host,
        port,
        path: path.to_string(),
        secure,
    })
}

/// 允许的更新主机。
///
/// GitHub Release 资产会 302 到 `release-assets.githubusercontent.com` /
/// `objects.githubusercontent.com`，所以按 `.githubusercontent.com` 后缀放行；
/// 注意这里是**后缀**匹配，`evilgithubusercontent.com` 不会被误放行。
pub fn host_allowed(host: &str) -> bool {
    let h = host.trim_end_matches('.').to_ascii_lowercase();
    matches!(h.as_str(), "github.com" | "api.github.com")
        || h.ends_with(".githubusercontent.com")
        || (cfg!(debug_assertions) && matches!(h.as_str(), "localhost" | "127.0.0.1"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_typical_github_urls() {
        let u = parse("https://github.com/o/r/releases/latest/download/latest.json").unwrap();
        assert_eq!(u.host, "github.com");
        assert_eq!(u.port, 443);
        assert_eq!(u.path, "/o/r/releases/latest/download/latest.json");

        let u = parse("https://GitHub.com").unwrap();
        assert_eq!(u.host, "github.com", "主机名转小写");
        assert_eq!(u.path, "/", "无路径补 /");

        let u = parse("https://example.com:8443/a?b=1").unwrap();
        assert_eq!(u.port, 8443);
        assert_eq!(u.path, "/a?b=1");
    }

    #[test]
    fn rejects_non_https_and_malformed() {
        for bad in [
            "http://github.com/x",
            "file:///C:/x",
            "github.com/x",
            "https://",
            "https://user@github.com/x",
            "https://[::1]/x",
            "https://github.com:abc/x",
            "https://github.com:70000/x",
            "https://github.com:0/x",
            "https://host with space/x",
        ] {
            assert!(parse(bad).is_err(), "应拒绝：{bad}");
        }
    }

    /// 明文只给本地回环留口子，且仅调试构建。
    #[test]
    fn plain_http_allowed_only_for_localhost_in_debug() {
        let local = parse("http://127.0.0.1:8080/x");
        if cfg!(debug_assertions) {
            let u = local.expect("调试构建应允许本地回环");
            assert!(!u.secure);
            assert_eq!(u.port, 8080);
        } else {
            assert!(local.is_err(), "Release 构建必须拒绝明文 http");
        }
        assert!(parse("http://localhost:1/x").is_ok() == cfg!(debug_assertions));
        assert!(parse("http://example.com/x").is_err(), "非回环永远拒绝");
    }

    #[test]
    fn host_allowlist_covers_github_assets_only() {
        assert!(host_allowed("github.com"));
        assert!(host_allowed("GitHub.com"));
        assert!(host_allowed("release-assets.githubusercontent.com"));
        assert!(host_allowed("objects.githubusercontent.com"));
        assert!(host_allowed("raw.githubusercontent.com"));
        assert!(!host_allowed("evilgithubusercontent.com"), "后缀必须带点");
        assert!(!host_allowed("github.com.evil.cn"));
        assert!(!host_allowed("example.com"));
    }

    #[test]
    fn debug_builds_allow_localhost_only_in_debug() {
        // Release 构建下这两条必须为 false。
        assert_eq!(host_allowed("localhost"), cfg!(debug_assertions));
        assert_eq!(host_allowed("127.0.0.1"), cfg!(debug_assertions));
    }

    #[test]
    fn as_string_roundtrips() {
        let u = parse("https://github.com/a/b").unwrap();
        assert_eq!(u.as_string(), "https://github.com/a/b");
        let u = parse("https://github.com:8443/a").unwrap();
        assert_eq!(u.as_string(), "https://github.com:8443/a");
    }
}
