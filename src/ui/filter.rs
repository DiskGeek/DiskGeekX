//! 文件名筛选语法（搜索框）。
//!
//! 支持（全部不区分大小写）：
//!
//! | 输入 | 语义 |
//! |---|---|
//! | `report` | 文件名**子串**包含 `report`（保持 2026-11 之前的旧手感） |
//! | `*.txt` / `img_*.png` | 通配符（`*` 任意串、`?` 任意 1 字符），**整名**匹配 |
//! | `.exe` | **扩展名简写**，等价 `*.exe` |
//! | `*.jpg;*.png` / `*.jpg,*.png` | 多模式，命中任一即显示 |
//!
//! 规则细节：
//! - 含 `*` / `?` 的段一律按通配符处理（即使以 `.` 开头）；
//! - 不含通配符且以 `.` 开头的段按扩展名后缀匹配；
//! - 其余按子串匹配（兼容旧行为）；
//! - **空文件名永不匹配**（避免占位节点被 `*` 命中后出现空行）；
//! - 段数上限 [`MAX_PATTERNS`]，超出部分忽略（防止误粘贴长文本）。
//!
//! 本模块是纯函数，不依赖 egui，便于单测。

/// 单次筛选最多接受的模式段数。
pub const MAX_PATTERNS: usize = 32;

/// 单段模式的解析结果。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pattern {
    /// 子串匹配（小写）。
    Contains(String),
    /// 通配符整名匹配（小写模式串，可含 `*` / `?`）。
    Glob(String),
    /// 扩展名后缀匹配（小写，含前导 `.`）。
    Ext(String),
}

/// 解析后的筛选条件。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Filter {
    patterns: Vec<Pattern>,
    /// 是否因为超过 [`MAX_PATTERNS`] 而有段被忽略。
    truncated: bool,
}

impl Filter {
    /// 解析搜索框文本；空白或全是分隔符时得到「未启用」的筛选。
    pub fn parse(raw: &str) -> Self {
        let mut patterns = Vec::new();
        let mut truncated = false;
        for seg in raw.split([';', ',']) {
            let t = seg.trim();
            if t.is_empty() {
                continue;
            }
            if patterns.len() >= MAX_PATTERNS {
                truncated = true;
                break;
            }
            patterns.push(Self::classify(t));
        }
        Self {
            patterns,
            truncated,
        }
    }

    fn classify(seg: &str) -> Pattern {
        let lower = seg.to_lowercase();
        if lower.contains('*') || lower.contains('?') {
            Pattern::Glob(lower)
        } else if lower.starts_with('.') {
            Pattern::Ext(lower)
        } else {
            Pattern::Contains(lower)
        }
    }

    /// 是否有任何有效模式。
    pub fn is_active(&self) -> bool {
        !self.patterns.is_empty()
    }

    /// 是否因段数超限被截断（UI 可提示一次）。
    pub fn truncated(&self) -> bool {
        self.truncated
    }

    /// 名字是否命中（任一模式命中即可）。空名字恒为 `false`。
    pub fn matches_name(&self, name: &str) -> bool {
        if name.is_empty() || self.patterns.is_empty() {
            return false;
        }
        let lower = name.to_lowercase();
        self.patterns.iter().any(|p| match p {
            Pattern::Contains(s) => lower.contains(s.as_str()),
            Pattern::Ext(e) => lower.ends_with(e.as_str()),
            Pattern::Glob(g) => glob_match(g, &lower),
        })
    }

    /// 仅当「唯一模式且为子串」时返回要高亮的子串；其它情况返回 `None`
    /// （由调用方决定是否整名高亮）。
    pub fn plain_highlight(&self) -> Option<&str> {
        match self.patterns.as_slice() {
            [Pattern::Contains(s)] => Some(s.as_str()),
            _ => None,
        }
    }
}

/// 通配符匹配：`*` 任意串（含空）、`?` 任意单字符；两者都应是**小写**输入。
///
/// 用「两指针 + 回溯最近一个 `*`」的经典算法，最坏 O(n·m)，对文件名长度足够。
pub fn glob_match(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.chars().collect();
    let t: Vec<char> = text.chars().collect();
    let (mut pi, mut ti) = (0usize, 0usize);
    let mut star: Option<usize> = None;
    let mut star_ti = 0usize;
    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            pi += 1;
            star_ti = ti;
        } else if let Some(sp) = star {
            // 回溯：让上一个 `*` 多吞一个字符。
            pi = sp + 1;
            star_ti += 1;
            ti = star_ti;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(raw: &str, name: &str) -> bool {
        Filter::parse(raw).matches_name(name)
    }

    #[test]
    fn plain_is_substring() {
        assert!(m("report", "report.txt"));
        assert!(m("port", "report.txt"), "子串匹配是旧行为，必须保留");
        assert!(m("REPORT", "report.txt"), "大小写不敏感");
        assert!(!m("report", "warranty.txt"));
        // 无点、无通配符 → 子串（不是扩展名）
        assert!(m("txt", "a.txt"));
    }

    #[test]
    fn glob_star_and_question() {
        assert!(m("*.txt", "a.txt"));
        assert!(m("*.txt", "a.TXT"));
        assert!(!m("*.txt", "a.txt.bak"));
        assert!(m("img_*.png", "img_01.png"));
        assert!(!m("img_*.png", "photo_01.png"));
        assert!(m("a?c", "abc"));
        assert!(!m("a?c", "ac"));
        assert!(m("*a*b*", "xaxbx"));
        assert!(m("*.dll", "kernel32.dll"));
        // 多重星号与空匹配
        assert!(m("**", "a"));
        assert!(m("a*b", "ab"));
    }

    #[test]
    fn ext_shorthand() {
        assert!(m(".exe", "setup.exe"));
        assert!(m(".EXE", "setup.exe"));
        assert!(m(".exe", "setup.EXE"));
        assert!(!m(".exe", "setup.exe.bak"));
        assert!(!m(".exe", "setupexe"));
        // 等价性：`.exe` 与 `*.exe`
        for name in ["a.exe", "a.exe.bak", "b.EXE", "c"] {
            assert_eq!(m(".exe", name), m("*.exe", name), "name={name}");
        }
    }

    #[test]
    fn multi_patterns_or() {
        assert!(m("*.jpg;*.png", "a.jpg"));
        assert!(m("*.jpg;*.png", "a.PNG"));
        assert!(!m("*.jpg;*.png", "a.gif"));
        assert!(m("*.jpg,*.png", "a.png"), "逗号也是分隔符");
        assert!(m("a;;b", "xa"), "空段忽略");
        assert!(m("a; b", "b.txt"));
    }

    #[test]
    fn empty_name_never_matches() {
        assert!(!m("*", ""));
        assert!(!m("?", ""));
        assert!(!m(".exe", ""));
        assert!(m("*", "a"), "空名字之外 `*` 应匹配一切");
        assert!(!Filter::parse("   ").is_active());
        assert!(!Filter::parse(";;,").is_active());
    }

    #[test]
    fn wildcard_beats_ext() {
        // 以点开头但含通配符 → 走 Glob（整名匹配），而不是扩展名后缀
        assert!(m(".t*t", ".txt"), "整名 .txt 应命中 .t*t");
        assert!(!m(".t*t", "a.tx"), "整名不匹配");
        assert!(!m(".t*t", "a.txt"), "Glob 是整名匹配，a.txt 不以点开头");
        let f = Filter::parse(".t*t");
        assert_eq!(f.patterns.len(), 1);
        assert!(matches!(f.patterns[0], Pattern::Glob(_)));
    }

    #[test]
    fn pattern_limit_truncates() {
        let raw = (0..10)
            .map(|i| format!("p{i}"))
            .collect::<Vec<_>>()
            .join(";");
        let f = Filter::parse(&raw);
        assert!(!f.truncated, "不足上限不应标记截断");
        let raw = (0..(MAX_PATTERNS + 5))
            .map(|i| format!("p{i}"))
            .collect::<Vec<_>>()
            .join(";");
        let f = Filter::parse(&raw);
        assert_eq!(f.patterns.len(), MAX_PATTERNS);
        assert!(f.truncated());
    }

    #[test]
    fn plain_highlight_only_for_single_substring() {
        assert_eq!(Filter::parse("abc").plain_highlight(), Some("abc"));
        assert_eq!(Filter::parse("a;b").plain_highlight(), None);
        assert_eq!(Filter::parse("*.txt").plain_highlight(), None);
        assert_eq!(Filter::parse(".exe").plain_highlight(), None);
    }
}
