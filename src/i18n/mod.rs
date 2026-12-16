//! 多语言支持（i18n）。
//!
//! 设计目标与取舍（v0.4.0）：
//!
//! - **默认英文**：所有翻译缺失时的兜底是 [`Lang::En`]。
//! - **跟随系统**：启动时读 Windows 的 **UI 语言**（`GetUserDefaultUILanguage`），
//!   取不到或不受支持时再用 **区域名**（`GetUserDefaultLocaleName`），
//!   最后回退 [`Lang::En`]。语言可在「设置」里切换（跟随系统或 15 种语言之一）。
//! - **无额外依赖**：仅用已启用的 `windows-sys`；不引入 ICU/rustybuzz。
//! - **不做 RTL**：`epaint 0.29` 的文本层是「一个 char → 一个 glyph」的直查
//!   （`ab_glyph::Font::glyph_id`），且源码注释明确 `TODO(emilk): heed bidi characters`，
//!   因此阿拉伯语/希伯来语会**词序颠倒且不连写**。本版本**不支持**这两种语言，
//!   详见 `docs/acceptance.md` 的已知限制。
//!
//! 调用方式：
//! ```ignore
//! use spacelens::i18n::{t, tf, Key};
//! let label = t(Key::Scan);                       // &'static str
//! let msg = tf!(Key::ProcessedSuffix, n = 12);    // String（替换 {n}）
//! ```

mod keys;
mod lang;

pub use keys::{key_name, Key, ALL_KEYS, KEY_COUNT};

/// 支持的语言。**顺序即 `TABLES` 的下标顺序**，不要随意调整。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[repr(u8)]
pub enum Lang {
    En = 0,
    ZhCn,
    ZhTw,
    Ja,
    De,
    Fr,
    Es,
    It,
    Pt,
    Nl,
    Pl,
    Cs,
    Tr,
    Ru,
    El,
}

impl Lang {
    /// 全部语言（顺序 = 枚举声明顺序）。
    pub const ALL: [Lang; 15] = [
        Lang::En,
        Lang::ZhCn,
        Lang::ZhTw,
        Lang::Ja,
        Lang::De,
        Lang::Fr,
        Lang::Es,
        Lang::It,
        Lang::Pt,
        Lang::Nl,
        Lang::Pl,
        Lang::Cs,
        Lang::Tr,
        Lang::Ru,
        Lang::El,
    ];

    /// BCP-47 风格的语言标签（用于日志与测试）。
    pub fn tag(self) -> &'static str {
        match self {
            Lang::En => "en",
            Lang::ZhCn => "zh-CN",
            Lang::ZhTw => "zh-TW",
            Lang::Ja => "ja",
            Lang::De => "de",
            Lang::Fr => "fr",
            Lang::Es => "es",
            Lang::It => "it",
            Lang::Pt => "pt",
            Lang::Nl => "nl",
            Lang::Pl => "pl",
            Lang::Cs => "cs",
            Lang::Tr => "tr",
            Lang::Ru => "ru",
            Lang::El => "el",
        }
    }

    /// 该语言的**母语名 + 英文名**，用于日志排查与诊断。
    pub fn display_name(self) -> &'static str {
        match self {
            Lang::En => "English",
            Lang::ZhCn => "简体中文 (Chinese Simplified)",
            Lang::ZhTw => "繁體中文 (Chinese Traditional)",
            Lang::Ja => "日本語 (Japanese)",
            Lang::De => "Deutsch (German)",
            Lang::Fr => "Français (French)",
            Lang::Es => "Español (Spanish)",
            Lang::It => "Italiano (Italian)",
            Lang::Pt => "Português (Portuguese)",
            Lang::Nl => "Nederlands (Dutch)",
            Lang::Pl => "Polski (Polish)",
            Lang::Cs => "Čeština (Czech)",
            Lang::Tr => "Türkçe (Turkish)",
            Lang::Ru => "Русский (Russian)",
            Lang::El => "Ελληνικά (Greek)",
        }
    }

    /// 该语言的**母语名**（设置里的语言列表用，不含英文注释）。
    pub fn native_name(self) -> &'static str {
        match self {
            Lang::En => "English",
            Lang::ZhCn => "简体中文",
            Lang::ZhTw => "繁體中文",
            Lang::Ja => "日本語",
            Lang::De => "Deutsch",
            Lang::Fr => "Français",
            Lang::Es => "Español",
            Lang::It => "Italiano",
            Lang::Pt => "Português",
            Lang::Nl => "Nederlands",
            Lang::Pl => "Polski",
            Lang::Cs => "Čeština",
            Lang::Tr => "Türkçe",
            Lang::Ru => "Русский",
            Lang::El => "Ελληνικά",
        }
    }

    /// `u8` → 语言（越界回退英文）。保留给「配置/环境变量取语言」等场景与测试。
    #[allow(dead_code)]
    fn from_u8(v: u8) -> Lang {
        match v {
            1 => Lang::ZhCn,
            2 => Lang::ZhTw,
            3 => Lang::Ja,
            4 => Lang::De,
            5 => Lang::Fr,
            6 => Lang::Es,
            7 => Lang::It,
            8 => Lang::Pt,
            9 => Lang::Nl,
            10 => Lang::Pl,
            11 => Lang::Cs,
            12 => Lang::Tr,
            13 => Lang::Ru,
            14 => Lang::El,
            _ => Lang::En,
        }
    }
}

use std::sync::atomic::{AtomicU8, Ordering};

/// 当前语言（**进程级全局**）。
///
/// 为什么不是线程局部：实测发现 `init()` 在主线程设置后，UI 渲染读到的是另一个线程的
/// 默认值，导致界面仍显示源语言。语言是进程级设置，必须全局可见。
///
/// 初值是 **源语言 简体中文**：产品要求的"默认英文"由 `init()` 探测/兜底的返回值保证；
/// 单元测试不调用 `init()`，因此停留在源语言，既有中文断言无需改写即可通过。
///
/// 代价：并行测试共享同一全局值。因此 **i18n 自身的测试一律只走 [`t_in`] / [`tf_args_in`]**，
/// 绝不写全局；其它测试也都不写。这样全局值在整个测试进程里恒为初值。
static CURRENT: AtomicU8 = AtomicU8::new(Lang::ZhCn as u8);

/// 启动时调用一次：探测系统语言并设为当前语言；返回选中的语言。
///
/// 支持**测试/诊断用**的环境变量覆盖（用户语言在设置里切换）：
/// `SPACELENS_LANG=en` / `zh-CN` / `zh-TW` / `ja` / `de` / … 便于截图测试与复现问题。
pub fn init() -> Lang {
    init_pref(None)
}

/// 按设置里的语言偏好初始化；`None` 表示跟随系统。
///
/// 优先级：`SPACELENS_LANG`（自动化/诊断覆盖）＞ 保存的偏好 ＞ 系统语言 ＞ 英文。
pub fn init_pref(pref: Option<Lang>) -> Lang {
    let l = env_override().or(pref).unwrap_or_else(detect);
    set_lang(l);
    l
}

/// 读 `SPACELENS_LANG` 覆盖（仅用于自动化脚本/诊断；非法值忽略）。
fn env_override() -> Option<Lang> {
    let raw = std::env::var("SPACELENS_LANG").ok()?;
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    // 先按 locale 名解析（en / zh-CN / de-AT …），再按 tag 精确匹配兜底。
    lang_from_locale(raw).or_else(|| Lang::ALL.into_iter().find(|l| l.tag().eq_ignore_ascii_case(raw)))
}

/// 设置当前语言（仅 `init()` 与诊断工具使用；产品不做运行期切换）。
pub fn set_lang(l: Lang) {
    CURRENT.store(l as u8, Ordering::Relaxed);
}

/// 当前语言。
pub fn lang() -> Lang {
    Lang::from_u8(CURRENT.load(Ordering::Relaxed))
}

/// 取当前语言下某 key 的文案（永远返回非空字符串）。
pub fn t(k: Key) -> &'static str {
    t_in(lang(), k)
}

/// 取**指定语言**下某 key 的文案。
///
/// 语言文件对 `Key` 做穷尽 match，因此不存在"查不到"的分支——这正是漏翻的编译期防线。
pub fn t_in(l: Lang, k: Key) -> &'static str {
    match l {
        Lang::En => lang::en::t(k),
        Lang::ZhCn => lang::zh_cn::t(k),
        Lang::ZhTw => lang::zh_tw::t(k),
        Lang::Ja => lang::ja::t(k),
        Lang::De => lang::de::t(k),
        Lang::Fr => lang::fr::t(k),
        Lang::Es => lang::es::t(k),
        Lang::It => lang::it::t(k),
        Lang::Pt => lang::pt::t(k),
        Lang::Nl => lang::nl::t(k),
        Lang::Pl => lang::pl::t(k),
        Lang::Cs => lang::cs::t(k),
        Lang::Tr => lang::tr::t(k),
        Lang::Ru => lang::ru::t(k),
        Lang::El => lang::el::t(k),
    }
}

/// 带占位符的文案：把 `{name}` 依次替换为给定值（按当前语言）。
///
/// 相比 `format!`，占位符有名字，翻译时可以调整语序（德语/日语常需调换）。
pub fn tf_args(k: Key, args: &[(&str, String)]) -> String {
    tf_args_in(lang(), k, args)
}

/// 同 [`tf_args`]，但显式指定语言（测试用，避免依赖全局状态）。
pub fn tf_args_in(l: Lang, k: Key, args: &[(&str, String)]) -> String {
    let mut s = t_in(l, k).to_string();
    for (name, val) in args {
        s = s.replace(&format!("{{{name}}}"), val);
    }
    s
}

/// [`tf_args`] 的宏包装：`tf!(Key::ProcessedSuffix, n = 12)`。
#[macro_export]
macro_rules! tf {
    ($k:expr $(, $name:ident = $val:expr)* $(,)?) => {
        $crate::i18n::tf_args($k, &[$( (stringify!($name), ::std::string::ToString::to_string(&$val)) ),*])
    };
}

// ---------------------------------------------------------------- 系统语言探测

/// 探测应使用的语言：系统 UI 语言 → 区域名 → 英文兜底。
#[cfg(windows)]
pub fn detect() -> Lang {
    use windows_sys::Win32::Globalization::{GetUserDefaultLocaleName, GetUserDefaultUILanguage};

    // 1) UI 语言（LANGID）：最贴近"用户习惯看什么语言"
    let langid = unsafe { GetUserDefaultUILanguage() };
    if let Some(l) = lang_from_langid(langid) {
        return l;
    }

    // 2) 区域名（如 "zh-Hans-CN"）：UI 语言是英文但区域是中文时也能兜住
    let mut buf = [0u16; 85];
    let n = unsafe { GetUserDefaultLocaleName(buf.as_mut_ptr(), buf.len() as i32) };
    if n > 1 {
        let s = String::from_utf16_lossy(&buf[..(n as usize - 1)]);
        if let Some(l) = lang_from_locale(&s) {
            return l;
        }
    }

    Lang::En
}

#[cfg(not(windows))]
pub fn detect() -> Lang {
    Lang::En
}

/// Windows `LANGID` → 支持的语言。
///
/// `LANGID = MAKELANGID(primary, sublang)`：低 10 位是 primary，高 6 位是 sublang。
/// 中文需要看 sublang 才能区分简繁。
pub fn lang_from_langid(langid: u16) -> Option<Lang> {
    // Windows 语言 ID 常量（winnt.h）
    const LANG_CHINESE: u16 = 0x04;
    const LANG_CZECH: u16 = 0x05;
    const LANG_GERMAN: u16 = 0x07;
    const LANG_GREEK: u16 = 0x08;
    const LANG_ENGLISH: u16 = 0x09;
    const LANG_SPANISH: u16 = 0x0A;
    const LANG_FRENCH: u16 = 0x0C;
    const LANG_ITALIAN: u16 = 0x10;
    const LANG_JAPANESE: u16 = 0x11;
    const LANG_DUTCH: u16 = 0x13;
    const LANG_POLISH: u16 = 0x15;
    const LANG_PORTUGUESE: u16 = 0x16;
    const LANG_RUSSIAN: u16 = 0x19;
    const LANG_TURKISH: u16 = 0x1F;

    // 中文子语言
    const SUBLANG_CHINESE_TRADITIONAL: u16 = 0x01;
    const SUBLANG_CHINESE_SIMPLIFIED: u16 = 0x02;
    const SUBLANG_CHINESE_HONGKONG: u16 = 0x03;
    const SUBLANG_CHINESE_SINGAPORE: u16 = 0x04;
    const SUBLANG_CHINESE_MACAU: u16 = 0x05;

    let primary = langid & 0x03FF;
    let sublang = langid >> 10;

    Some(match primary {
        LANG_CHINESE => match sublang {
            SUBLANG_CHINESE_TRADITIONAL | SUBLANG_CHINESE_HONGKONG | SUBLANG_CHINESE_MACAU => {
                Lang::ZhTw
            }
            SUBLANG_CHINESE_SIMPLIFIED | SUBLANG_CHINESE_SINGAPORE => Lang::ZhCn,
            // 未知子语言：简体更常见
            _ => Lang::ZhCn,
        },
        LANG_CZECH => Lang::Cs,
        LANG_GERMAN => Lang::De,
        LANG_GREEK => Lang::El,
        LANG_ENGLISH => Lang::En,
        LANG_SPANISH => Lang::Es,
        LANG_FRENCH => Lang::Fr,
        LANG_ITALIAN => Lang::It,
        LANG_JAPANESE => Lang::Ja,
        LANG_DUTCH => Lang::Nl,
        LANG_POLISH => Lang::Pl,
        LANG_PORTUGUESE => Lang::Pt,
        LANG_RUSSIAN => Lang::Ru,
        LANG_TURKISH => Lang::Tr,
        _ => return None,
    })
}

/// BCP-47 区域名（如 `de-AT`、`zh-Hant-TW`）→ 支持的语言。
pub fn lang_from_locale(locale: &str) -> Option<Lang> {
    let l = locale.to_ascii_lowercase();
    let mut parts = l.split(['-', '_']);

    // 中文：看脚本/地区决定简繁
    if l.starts_with("zh") {
        let has_hant = l.contains("hant") || l.contains("tw") || l.contains("hk") || l.contains("mo");
        return Some(if has_hant { Lang::ZhTw } else { Lang::ZhCn });
    }

    let primary = parts.next()?;
    Some(match primary {
        "en" => Lang::En,
        "ja" => Lang::Ja,
        "de" => Lang::De,
        "fr" => Lang::Fr,
        "es" => Lang::Es,
        "it" => Lang::It,
        "pt" => Lang::Pt,
        "nl" => Lang::Nl,
        "pl" => Lang::Pl,
        "cs" => Lang::Cs,
        "tr" => Lang::Tr,
        "ru" => Lang::Ru,
        "el" => Lang::El,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_langs_have_unique_tag_and_display_name() {
        let mut tags: Vec<&str> = Lang::ALL.iter().map(|l| l.tag()).collect();
        tags.sort_unstable();
        let n = tags.len();
        tags.dedup();
        assert_eq!(tags.len(), n, "语言 tag 不能重复");

        for l in Lang::ALL {
            assert!(!l.display_name().is_empty(), "{:?} 缺 display_name", l);
        }
    }

    #[test]
    fn native_names_are_unique_and_nonempty() {
        let mut names: Vec<&str> = Lang::ALL.iter().map(|l| l.native_name()).collect();
        for n in &names {
            assert!(!n.is_empty(), "语言列表不能出现空名称");
        }
        let total = names.len();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), total, "语言列表的母语名不能重复");
    }

    #[test]
    fn from_u8_roundtrips_and_falls_back_to_en() {
        for l in Lang::ALL {
            assert_eq!(Lang::from_u8(l as u8), l);
        }
        // 越界值必须回退英文，而不是 panic
        assert_eq!(Lang::from_u8(200), Lang::En);
    }

    #[test]
    fn detect_never_panics_and_returns_supported() {
        let l = detect();
        assert!(Lang::ALL.contains(&l), "探测结果必须是受支持语言：{l:?}");
    }

    #[test]
    fn langid_simplified_and_traditional() {
        // 0x0804 = zh-CN；0x0404 = zh-TW；0x0C04 = zh-HK；0x1004 = zh-SG
        assert_eq!(lang_from_langid(0x0804), Some(Lang::ZhCn));
        assert_eq!(lang_from_langid(0x1004), Some(Lang::ZhCn));
        assert_eq!(lang_from_langid(0x0404), Some(Lang::ZhTw));
        assert_eq!(lang_from_langid(0x0C04), Some(Lang::ZhTw));
        assert_eq!(lang_from_langid(0x1404), Some(Lang::ZhTw));
    }

    #[test]
    fn langid_primary_languages() {
        assert_eq!(lang_from_langid(0x0409), Some(Lang::En)); // en-US
        assert_eq!(lang_from_langid(0x0809), Some(Lang::En)); // en-GB
        assert_eq!(lang_from_langid(0x0411), Some(Lang::Ja));
        assert_eq!(lang_from_langid(0x0407), Some(Lang::De));
        assert_eq!(lang_from_langid(0x0807), Some(Lang::De)); // de-CH
        assert_eq!(lang_from_langid(0x040C), Some(Lang::Fr));
        assert_eq!(lang_from_langid(0x0C0A), Some(Lang::Es)); // es-ES modern
        assert_eq!(lang_from_langid(0x0410), Some(Lang::It));
        assert_eq!(lang_from_langid(0x0416), Some(Lang::Pt)); // pt-BR
        assert_eq!(lang_from_langid(0x0816), Some(Lang::Pt)); // pt-PT
        assert_eq!(lang_from_langid(0x0413), Some(Lang::Nl));
        assert_eq!(lang_from_langid(0x0415), Some(Lang::Pl));
        assert_eq!(lang_from_langid(0x0405), Some(Lang::Cs));
        assert_eq!(lang_from_langid(0x041F), Some(Lang::Tr));
        assert_eq!(lang_from_langid(0x0419), Some(Lang::Ru));
        assert_eq!(lang_from_langid(0x0408), Some(Lang::El));
    }

    #[test]
    fn langid_unsupported_returns_none() {
        // 阿拉伯语 / 希伯来语 / 韩语 / 泰语 / 印地语：本版本不支持
        assert_eq!(lang_from_langid(0x0401), None); // ar-SA
        assert_eq!(lang_from_langid(0x040D), None); // he-IL
        assert_eq!(lang_from_langid(0x0412), None); // ko-KR
        assert_eq!(lang_from_langid(0x041E), None); // th-TH
        assert_eq!(lang_from_langid(0x0439), None); // hi-IN
    }

    #[test]
    fn locale_parsing_covers_scripts_and_regions() {
        assert_eq!(lang_from_locale("en-US"), Some(Lang::En));
        assert_eq!(lang_from_locale("zh-Hans-CN"), Some(Lang::ZhCn));
        assert_eq!(lang_from_locale("zh-Hant-TW"), Some(Lang::ZhTw));
        assert_eq!(lang_from_locale("zh-HK"), Some(Lang::ZhTw));
        assert_eq!(lang_from_locale("de-AT"), Some(Lang::De));
        assert_eq!(lang_from_locale("pt-BR"), Some(Lang::Pt));
        assert_eq!(lang_from_locale("ja_JP"), Some(Lang::Ja));
        assert_eq!(lang_from_locale("ar-SA"), None);
        assert_eq!(lang_from_locale(""), None);
    }

    #[test]
    fn every_key_is_translated_in_every_language() {
        // 空字符串是"没翻"的最常见形态；这里挡住它。
        for l in Lang::ALL {
            for k in ALL_KEYS {
                let s = t_in(l, k);
                assert!(!s.is_empty(), "{:?} 的 {} 为空", l, key_name(k));
                assert!(
                    !s.contains('\u{FFFD}'),
                    "{:?} 的 {} 含替换字符（编码坏）",
                    l,
                    key_name(k)
                );
            }
        }
    }

    #[test]
    fn non_english_languages_actually_differ_from_english() {
        // 防止"整表复制英文"这种假翻译（允许少量同形词，如 OK/Auto→Auto）。
        for l in Lang::ALL {
            if l == Lang::En {
                continue;
            }
            let same = ALL_KEYS
                .iter()
                .filter(|k| t_in(l, **k) == t_in(Lang::En, **k))
                .count();
            let total = ALL_KEYS.len();
            assert!(
                same * 4 < total,
                "{:?} 有 {same}/{total} 条与英文完全相同，疑似未翻译",
                l
            );
        }
    }

    #[test]
    fn placeholders_are_preserved_across_languages() {
        // 模板里的 {name} 占位符必须原样出现在每种语言里，否则运行时替换会静默失效。
        fn placeholders(s: &str) -> Vec<String> {
            let mut out = Vec::new();
            let mut rest = s;
            while let Some(i) = rest.find('{') {
                let Some(j) = rest[i..].find('}') else { break };
                out.push(rest[i..i + j + 1].to_string());
                rest = &rest[i + j + 1..];
            }
            out.sort();
            out
        }

        for k in ALL_KEYS {
            let en = placeholders(t_in(Lang::En, k));
            if en.is_empty() {
                continue;
            }
            for l in Lang::ALL {
                let got = placeholders(t_in(l, k));
                assert_eq!(
                    got, en,
                    "{:?} 的 {} 占位符不一致：英文 {en:?} vs 本语言 {got:?}",
                    l,
                    key_name(k)
                );
            }
        }
    }

    #[test]
    fn tf_args_replaces_named_placeholders() {
        // 用显式语言，避免写全局状态（并行测试共享全局）。
        let s = tf_args_in(
            Lang::En,
            Key::ProcessedSuffix,
            &[("n", "1,712".to_string())],
        );
        assert!(s.contains("1,712"), "实际：{s}");
        assert!(!s.contains("{n}"), "占位符未被替换：{s}");
    }

    #[test]
    fn global_lang_defaults_to_source_language() {
        // 测试进程内没有任何测试写全局（i18n 测试一律走 t_in / tf_args_in），
        // 因此初值应为源语言——这正是既有中文断言能通过的原因。
        // 注意：**不要**在这里 set_lang，否则会与并行运行的 UI 测试产生竞态。
        assert_eq!(lang(), Lang::ZhCn, "全局初值必须是源语言");
    }

    #[test]
    fn no_language_uses_glyphs_missing_from_the_font_chain() {
        // 字体实测（segoeui.ttf + msyh.ttc）缺少这些字形，写进文案会渲染成**方框**。
        // `home.rs` 里原有注释就警告过 "字体里没有 ▾ 字形"；v0.4.0 引入多语言时
        // 翻译文案一度误加 ▾，导致英文/日文首页出现 tofu——本测试防止再次发生。
        const MISSING_IN_FONTS: &[char] = &['\u{25BE}' /* ▾ */, '\u{2630}' /* ☰ */];
        for l in Lang::ALL {
            for k in ALL_KEYS {
                let s = t_in(l, k);
                for bad in MISSING_IN_FONTS {
                    assert!(
                        !s.contains(*bad),
                        "{:?} 的 {} 含字体缺字形字符 U+{:04X}（会渲染成方框）：{s}",
                        l,
                        key_name(k),
                        *bad as u32
                    );
                }
            }
        }
    }
}
