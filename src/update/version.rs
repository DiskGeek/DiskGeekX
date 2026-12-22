//! 版本号解析与比较。
//!
//! 项目版本是 `MAJOR.MINOR.PATCH` 三段（`Cargo.toml`），但 PE 版本资源与更新清单
//! 允许四段。统一按**四段数字**比较，缺失段补 0：
//! `0.5.0` == `0.5.0.0` < `0.6.0` < `0.6.0.1`。
//!
//! 只做数字比较，不实现 SemVer 的预发布优先级：仓库只发稳定版（更新渠道决策 8A），
//! 清单里的 `-beta` 这类后缀会被忽略——若将来要发 beta，需要另加渠道字段而不是靠后缀。

use std::fmt;

/// 四段数字版本。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Version {
    pub major: u32,
    pub minor: u32,
    pub patch: u32,
    pub build: u32,
}

impl Version {
    /// 解析版本文本。
    ///
    /// 接受：`0.6.0`、`v0.6.0`、`0.6`、`0.6.0.1`、`0.6.0-beta.2`（后缀忽略）。
    /// 拒绝：空串、非数字段、超过四段、带空白的段。
    pub fn parse(text: &str) -> Option<Self> {
        let s = text.trim();
        let s = s
            .strip_prefix('v')
            .or_else(|| s.strip_prefix('V'))
            .unwrap_or(s);
        // 预发布/构建元数据不参与比较：取第一个 '-' 或 '+' 之前的核心段。
        let core = s.split(['-', '+']).next()?.trim();
        if core.is_empty() {
            return None;
        }
        let mut parts = [0u32; 4];
        let mut count = 0usize;
        for part in core.split('.') {
            if count >= 4 || part.is_empty() {
                return None;
            }
            if !part.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            parts[count] = part.parse().ok()?;
            count += 1;
        }
        if count == 0 {
            return None;
        }
        Some(Self {
            major: parts[0],
            minor: parts[1],
            patch: parts[2],
            build: parts[3],
        })
    }

    /// 是否是稳定的 `MAJOR.MINOR.PATCH` 形态（第四段为 0）。
    pub fn is_three_part(&self) -> bool {
        self.build == 0
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.build == 0 {
            write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
        } else {
            write!(f, "{}.{}.{}.{}", self.major, self.minor, self.patch, self.build)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(s: &str) -> Version {
        Version::parse(s).unwrap_or_else(|| panic!("应能解析：{s}"))
    }

    #[test]
    fn parses_common_forms() {
        assert_eq!(v("0.5.0"), Version { major: 0, minor: 5, patch: 0, build: 0 });
        assert_eq!(v("0.6"), Version { major: 0, minor: 6, patch: 0, build: 0 });
        assert_eq!(v("0.6.0.1"), Version { major: 0, minor: 6, patch: 0, build: 1 });
        assert_eq!(v("v1.2.3"), v("1.2.3"));
        assert_eq!(v(" V1.2.3 "), v("1.2.3"));
        assert_eq!(v("0.6.0-beta.2"), v("0.6.0"), "预发布后缀忽略");
        assert_eq!(v("0.6.0+build7"), v("0.6.0"), "构建元数据忽略");
    }

    #[test]
    fn rejects_junk() {
        for bad in ["", " ", "abc", "1..2", "1.2.3.4.5", "1.2.x", "-1.0", "1.2.-3", "1.2.3.4.5.6"] {
            assert!(Version::parse(bad).is_none(), "应拒绝：{bad:?}");
        }
    }

    #[test]
    fn orders_numerically_not_lexically() {
        assert!(v("0.10.0") > v("0.9.9"), "必须按数字比较而不是字符串");
        assert!(v("0.6.0") > v("0.5.0"));
        assert!(v("0.6.0.1") > v("0.6.0"));
        assert!(v("1.0.0") > v("0.99.99"));
        assert_eq!(v("0.5.0"), v("0.5.0.0"));
    }

    #[test]
    fn display_roundtrip() {
        assert_eq!(v("0.5.0").to_string(), "0.5.0");
        assert_eq!(v("0.6.0.1").to_string(), "0.6.0.1");
        assert_eq!(Version::parse(&v("1.2.3").to_string()), Some(v("1.2.3")));
    }

    #[test]
    fn current_crate_version_parses() {
        let cur = Version::parse(env!("CARGO_PKG_VERSION")).expect("Cargo 版本必须可解析");
        assert!(cur >= v("1.0.0"));
        assert!(cur.minor < 10 && cur.patch < 10, "发布版本逢十进位");
        assert_eq!(cur.to_string(), env!("CARGO_PKG_VERSION"));
    }
}
