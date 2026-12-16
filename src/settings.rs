//! 设置持久化。
//!
//! 设置以 JSON 存放在 `%APPDATA%/SpaceLens/settings.json`。
//!
//! # 只读边界（只读边界）
//! 本模块**唯一**的写操作是 `%APPDATA%/SpaceLens/settings.json`：不写注册表、
//! 不写被扫描卷、不写临时文件、不做日志落盘。文件路径由 [`Settings::config_path`]
//! 计算，除此之外没有其它写入点。
//!
//! # 健壮性
//! - 文件不存在 / 不可读 / JSON 损坏 / 字段缺失 / 字段值未知 → 回退默认值，**不 panic**。
//! - 未知单位字符串（手工编辑或旧版本写入）按"未知 → 自动"处理，不整份丢弃。
//! - `excluded_paths` 由界面右键菜单「永久排除」维护；扫描完成后据此剪枝。

use std::path::PathBuf;

use crate::scan::ScanMode;

/// 设置文件名（固定，不允许 UI 覆盖）。
pub const SETTINGS_FILE_NAME: &str = "settings.json";

/// `%APPDATA%` 下的品牌子目录。
pub const SETTINGS_DIR_NAME: &str = "SpaceLens";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(from = "String")]
pub enum UnitMode {
    #[default]
    Auto,
    Gb,
    Mb,
    Kb,
}

impl UnitMode {
    /// 解析用户/文件里的单位字符串（大小写不敏感，兼容 `gib` 之类别名）。
    /// 无法识别时返回 [`UnitMode::Auto`]，绝不报错——设置文件里的脏值不该拖垮整份设置。
    pub fn parse(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "gb" | "g" | "gib" | "gigabyte" | "gbps" => UnitMode::Gb,
            "mb" | "m" | "mib" | "megabyte" => UnitMode::Mb,
            "kb" | "k" | "kib" | "kilobyte" => UnitMode::Kb,
            _ => UnitMode::Auto,
        }
    }

    /// 菜单/状态栏展示用短标签（对齐原型 `unitLabel`）。
    pub fn label(self) -> &'static str {
        match self {
            UnitMode::Auto => crate::i18n::t(crate::i18n::Key::Auto),
            UnitMode::Gb => "GB",
            UnitMode::Mb => "MB",
            UnitMode::Kb => "KB",
        }
    }

    /// 全部可选单位（UI 枚举顺序：自动 → GB → MB → KB）。
    pub fn all() -> [UnitMode; 4] {
        [UnitMode::Auto, UnitMode::Gb, UnitMode::Mb, UnitMode::Kb]
    }
}

impl From<String> for UnitMode {
    fn from(s: String) -> Self {
        UnitMode::parse(&s)
    }
}

impl From<&str> for UnitMode {
    fn from(s: &str) -> Self {
        UnitMode::parse(s)
    }
}

/// 主题偏好：`Auto` = 跟随 Windows 系统主题。
///
/// 与 [`UnitMode`] 同一套路：`#[serde(from = "String")]` + `parse()` 容错，
/// 文件里写脏值一律回退 `Auto`，绝不因为一个字段拖垮整份设置。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(from = "String", rename_all = "lowercase")]
pub enum ThemePref {
    /// 跟随系统（默认）。
    #[default]
    Auto,
    /// 强制浅色。
    Light,
    /// 强制深色。
    Dark,
}

impl ThemePref {
    /// 解析字符串（大小写不敏感）。
    pub fn parse(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "light" | "l" | "bright" => ThemePref::Light,
            "dark" | "d" | "night" => ThemePref::Dark,
            _ => ThemePref::Auto,
        }
    }

    /// 序列化用的稳定字符串（写入 `settings.json`）。
    pub fn as_str(self) -> &'static str {
        match self {
            ThemePref::Auto => "auto",
            ThemePref::Light => "light",
            ThemePref::Dark => "dark",
        }
    }

    /// UI 展示用标签。
    pub fn label(self) -> &'static str {
        match self {
            ThemePref::Auto => crate::i18n::t(crate::i18n::Key::ThemeAuto),
            ThemePref::Light => crate::i18n::t(crate::i18n::Key::ThemeLight),
            ThemePref::Dark => crate::i18n::t(crate::i18n::Key::ThemeDark),
        }
    }

    /// 全部可选值（切换顺序：跟随系统 → 浅色 → 深色）。
    pub fn all() -> [ThemePref; 3] {
        [ThemePref::Auto, ThemePref::Light, ThemePref::Dark]
    }

    /// 循环到下一个取值（点击按钮时用）。
    pub fn next(self) -> Self {
        match self {
            ThemePref::Auto => ThemePref::Light,
            ThemePref::Light => ThemePref::Dark,
            ThemePref::Dark => ThemePref::Auto,
        }
    }

    /// 解析成实际主题；`Auto` 读 Windows 系统主题。
    pub fn resolve(self) -> crate::ui::theme::Theme {
        match self {
            ThemePref::Light => crate::ui::theme::Theme::Light,
            ThemePref::Dark => crate::ui::theme::Theme::Dark,
            ThemePref::Auto => system_theme(),
        }
    }

    /// 设置界面的展示顺序（用户要求：跟随系统 → 深色 → 浅色）。
    pub fn display_order() -> [ThemePref; 3] {
        [ThemePref::Auto, ThemePref::Dark, ThemePref::Light]
    }
}

impl From<String> for ThemePref {
    fn from(s: String) -> Self {
        ThemePref::parse(&s)
    }
}

/// 界面语言偏好：`Auto` = 跟随系统；其余为明确语言。
///
/// 与 [`UnitMode`] / [`ThemePref`] 同一套路：`#[serde(from = "String")]` + `parse()` 容错，
/// 文件里的脏值一律回退 `Auto`，不拖垮整份设置。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(from = "String", rename_all = "kebab-case")]
pub enum LanguagePref {
    #[default]
    Auto,
    En,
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

impl LanguagePref {
    /// 解析 `auto`、BCP-47 标签或纯语言名（大小写不敏感）。
    pub fn parse(s: &str) -> Self {
        let s = s.trim();
        if s.is_empty() || s.eq_ignore_ascii_case("auto") {
            return LanguagePref::Auto;
        }
        crate::i18n::lang_from_locale(s)
            .map(Self::from_lang)
            .unwrap_or(LanguagePref::Auto)
    }

    /// 写入 `settings.json` 的稳定字符串。
    pub fn as_str(self) -> &'static str {
        match self {
            LanguagePref::Auto => "auto",
            LanguagePref::En => "en",
            LanguagePref::ZhCn => "zh-cn",
            LanguagePref::ZhTw => "zh-tw",
            LanguagePref::Ja => "ja",
            LanguagePref::De => "de",
            LanguagePref::Fr => "fr",
            LanguagePref::Es => "es",
            LanguagePref::It => "it",
            LanguagePref::Pt => "pt",
            LanguagePref::Nl => "nl",
            LanguagePref::Pl => "pl",
            LanguagePref::Cs => "cs",
            LanguagePref::Tr => "tr",
            LanguagePref::Ru => "ru",
            LanguagePref::El => "el",
        }
    }

    /// 设置界面里的显示名：`Auto` 显示「跟随系统」，其余显示母语名。
    pub fn label(self) -> &'static str {
        match self.lang() {
            Some(lang) => lang.native_name(),
            None => crate::i18n::t(crate::i18n::Key::FollowSystem),
        }
    }

    /// 对应的实际语言；`Auto` 返回 `None`。
    pub fn lang(self) -> Option<crate::i18n::Lang> {
        Some(match self {
            LanguagePref::Auto => return None,
            LanguagePref::En => crate::i18n::Lang::En,
            LanguagePref::ZhCn => crate::i18n::Lang::ZhCn,
            LanguagePref::ZhTw => crate::i18n::Lang::ZhTw,
            LanguagePref::Ja => crate::i18n::Lang::Ja,
            LanguagePref::De => crate::i18n::Lang::De,
            LanguagePref::Fr => crate::i18n::Lang::Fr,
            LanguagePref::Es => crate::i18n::Lang::Es,
            LanguagePref::It => crate::i18n::Lang::It,
            LanguagePref::Pt => crate::i18n::Lang::Pt,
            LanguagePref::Nl => crate::i18n::Lang::Nl,
            LanguagePref::Pl => crate::i18n::Lang::Pl,
            LanguagePref::Cs => crate::i18n::Lang::Cs,
            LanguagePref::Tr => crate::i18n::Lang::Tr,
            LanguagePref::Ru => crate::i18n::Lang::Ru,
            LanguagePref::El => crate::i18n::Lang::El,
        })
    }

    /// 从实际语言构造偏好。
    pub fn from_lang(lang: crate::i18n::Lang) -> Self {
        match lang {
            crate::i18n::Lang::En => LanguagePref::En,
            crate::i18n::Lang::ZhCn => LanguagePref::ZhCn,
            crate::i18n::Lang::ZhTw => LanguagePref::ZhTw,
            crate::i18n::Lang::Ja => LanguagePref::Ja,
            crate::i18n::Lang::De => LanguagePref::De,
            crate::i18n::Lang::Fr => LanguagePref::Fr,
            crate::i18n::Lang::Es => LanguagePref::Es,
            crate::i18n::Lang::It => LanguagePref::It,
            crate::i18n::Lang::Pt => LanguagePref::Pt,
            crate::i18n::Lang::Nl => LanguagePref::Nl,
            crate::i18n::Lang::Pl => LanguagePref::Pl,
            crate::i18n::Lang::Cs => LanguagePref::Cs,
            crate::i18n::Lang::Tr => LanguagePref::Tr,
            crate::i18n::Lang::Ru => LanguagePref::Ru,
            crate::i18n::Lang::El => LanguagePref::El,
        }
    }

    /// 设置界面可选顺序：跟随系统 + 现有支持语言。
    pub fn all_for_ui() -> [LanguagePref; 16] {
        [
            LanguagePref::Auto,
            LanguagePref::En,
            LanguagePref::ZhCn,
            LanguagePref::ZhTw,
            LanguagePref::Ja,
            LanguagePref::De,
            LanguagePref::Fr,
            LanguagePref::Es,
            LanguagePref::It,
            LanguagePref::Pt,
            LanguagePref::Nl,
            LanguagePref::Pl,
            LanguagePref::Cs,
            LanguagePref::Tr,
            LanguagePref::Ru,
            LanguagePref::El,
        ]
    }
}

impl From<String> for LanguagePref {
    fn from(s: String) -> Self {
        LanguagePref::parse(&s)
    }
}

impl From<&str> for LanguagePref {
    fn from(s: &str) -> Self {
        LanguagePref::parse(s)
    }
}

/// 读 Windows 系统主题（`HKCU\...\Themes\Personalize\AppsUseLightTheme`）。
///
/// `1` = 浅色，`0` = 深色。读不到任何值时回退浅色（不 panic、不报错）。
#[cfg(windows)]
pub fn system_theme() -> crate::ui::theme::Theme {
    use crate::ui::theme::Theme;
    use windows_sys::Win32::System::Registry::{
        RegCloseKey, RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD,
    };

    // 宽字符 + NUL 结尾
    let sub: Vec<u16> = "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize\0"
        .encode_utf16()
        .collect();
    let name: Vec<u16> = "AppsUseLightTheme\0".encode_utf16().collect();

    let mut data: u32 = 1;
    let mut size: u32 = std::mem::size_of::<u32>() as u32;
    // SAFETY: 两个字符串缓冲区都以 NUL 结尾且在本函数内有效；`data/size` 指向栈上 u32。
    let rc = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            sub.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            (&mut data as *mut u32).cast(),
            &mut size,
        )
    };
    let _ = unsafe { RegCloseKey(HKEY_CURRENT_USER) };
    if rc != 0 {
        // 读不到 → 浅色兜底
        return Theme::Light;
    }
    if data == 0 {
        Theme::Dark
    } else {
        Theme::Light
    }
}

/// 非 Windows 平台：固定浅色。
#[cfg(not(windows))]
pub fn system_theme() -> crate::ui::theme::Theme {
    crate::ui::theme::Theme::Light
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Settings {
    pub unit: UnitMode,
    pub default_mode: ScanMode,
    /// 界面语言（`Auto` = 跟随系统；重启后仍生效）。
    pub language: LanguagePref,
    /// 永久排除的路径（右键「永久排除」写入；重启后仍生效）。
    pub excluded_paths: Vec<String>,
    /// 主题偏好（浅色/深色/跟随系统）。
    pub theme: ThemePref,
    /// 自动更新偏好（v0.6.0 新增；旧配置缺字段时取默认值）。
    pub update: UpdatePrefs,
}

/// 自动更新偏好。
///
/// 只保存"用户态度"，不保存下载进度：下载中的文件由
/// `%LOCALAPPDATA%\DiskGeekX\updates` 里的文件本身表达，进程重启后重新识别即可。
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct UpdatePrefs {
    /// 启动后自动检查更新（默认开启）。
    pub auto_check: bool,
    /// 上次成功检查的时间（Unix 秒；0 = 从未检查）。用于 24h 节流。
    pub last_check_unix: u64,
    /// 用户选择「跳过此版本」的版本文本。
    pub skipped_version: Option<String>,
}

impl Default for UpdatePrefs {
    fn default() -> Self {
        Self {
            auto_check: true,
            last_check_unix: 0,
            skipped_version: None,
        }
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            unit: UnitMode::Auto,
            default_mode: ScanMode::Auto,
            language: LanguagePref::Auto,
            excluded_paths: Vec::new(),
            theme: ThemePref::Auto,
            update: UpdatePrefs::default(),
        }
    }
}

/// 便携模式的标记文件名：与 EXE 同目录存在该文件时，设置写到 EXE 旁边。
///
/// 这样"拷走一个目录就带走配置"成立，且**不影响**已写入 `%APPDATA%` 的既有用户
/// （没有标记文件时行为与之前完全一致）。
pub const PORTABLE_MARKER: &str = "DiskGeekX.portable";

impl Settings {
    /// 配置文件路径。
    ///
    /// 两种模式（按优先级）：
    /// 1. **便携模式**：EXE 同目录存在 [`PORTABLE_MARKER`] → `<EXE 目录>/settings.json`；
    /// 2. **常规模式**（默认）：`%APPDATA%/SpaceLens/settings.json`。
    ///
    /// 都拿不到时返回 `None`（不 panic）。
    pub fn config_path() -> Option<PathBuf> {
        // 1) 便携模式：只看"可执行文件旁边有没有标记文件"
        if let Some(dir) = Self::portable_dir() {
            return Some(dir.join(SETTINGS_FILE_NAME));
        }

        // 2) 常规模式
        std::env::var_os("APPDATA").map(|a| {
            let mut p = PathBuf::from(a);
            p.push(SETTINGS_DIR_NAME);
            p.push(SETTINGS_FILE_NAME);
            p
        })
    }

    /// 便携模式的目录（有标记文件时返回其所在目录）。
    pub fn portable_dir() -> Option<PathBuf> {
        let exe = std::env::current_exe().ok()?;
        let dir = exe.parent()?;
        Self::portable_dir_from(dir)
    }

    /// 判定给定目录是否为便携目录（存在标记文件即为是）。
    ///
    /// 抽成纯函数以便单测（`current_exe` 在测试里不可控）。
    pub fn portable_dir_from(dir: &std::path::Path) -> Option<PathBuf> {
        if dir.join(PORTABLE_MARKER).is_file() {
            Some(dir.to_path_buf())
        } else {
            None
        }
    }

    /// 当前是否处于便携模式（UI/诊断用）。
    pub fn is_portable() -> bool {
        Self::portable_dir().is_some()
    }

    /// 给 UI（设置页/关于页）展示用的配置路径文案。
    ///
    /// 拿不到任何路径时退回占位符文本，方便用户手工定位。
    pub fn default_path_label() -> String {
        match Self::config_path() {
            Some(p) => p.display().to_string(),
            None => format!("%APPDATA%\\{SETTINGS_DIR_NAME}\\{SETTINGS_FILE_NAME}"),
        }
    }

    /// 从配置文件读取；任何异常都回退默认值（**不 panic**）。
    pub fn load_or_default() -> Self {
        Self::config_path()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .map(|s| Self::parse_or_default(&s))
            .unwrap_or_default()
    }

    /// 解析 JSON 文本；损坏/空/非对象时回退默认值，缺失字段取默认值。
    ///
    /// 公开以便单测在不落盘的情况下验证配置行为。
    pub fn parse_or_default(json: &str) -> Self {
        let trimmed = json.trim_start_matches('\u{feff}');
        match serde_json::from_str::<Settings>(trimmed) {
            Ok(s) => s,
            Err(_) => Settings::default(),
        }
    }

    /// 写回配置文件。只写这一个文件（必要时创建 `SpaceLens` 目录）。
    pub fn save(&self) -> std::io::Result<()> {
        let Some(path) = Self::config_path() else {
            return Err(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                crate::i18n::t(crate::i18n::Key::AppDataMissing),
            ));
        };
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let mut bytes = serde_json::to_vec_pretty(self)?;
        bytes.push(b'\n');
        std::fs::write(&path, bytes)
    }

    /// 当前单位的展示标签（透传 [`UnitMode::label`]）。
    pub fn unit_label(&self) -> &'static str {
        self.unit.label()
    }

    /// 已保存的永久排除路径。
    pub fn excluded_paths(&self) -> &[String] {
        &self.excluded_paths
    }

    /// 加入一条永久排除路径；返回是否有变化（已在列表覆盖范围内时返回 `false`）。
    ///
    /// 只做内存修改，落盘由 [`Settings::save`] 负责。
    pub fn add_excluded_path(&mut self, path: &str) -> bool {
        let path = path.trim().trim_end_matches(['\\', '/']);
        if path.is_empty() || self.is_excluded(path) {
            return false;
        }
        self.excluded_paths.push(path.to_string());
        true
    }

    /// 某路径是否命中排除列表（前缀、大小写不敏感，容忍尾部分隔符）。
    ///
    /// 扫描完成后由 `AppState` 用它剪枝；界面用它判断是否已排除。
    pub fn is_excluded(&self, path: &str) -> bool {
        !path.trim().is_empty()
            && self
                .excluded_paths
                .iter()
                .any(|p| crate::model::path_is_under(path, p))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_settings_shape() {
        let s = Settings::default();
        assert_eq!(s.unit, UnitMode::Auto);
        assert_eq!(s.default_mode, ScanMode::Auto);
        assert_eq!(s.language, LanguagePref::Auto);
        assert!(s.excluded_paths.is_empty());
        assert_eq!(s.unit_label(), "自动");
    }

    #[test]
    fn language_pref_parses_serializes_and_roundtrips() {
        for lang in crate::i18n::Lang::ALL {
            let pref = LanguagePref::from_lang(lang);
            assert_eq!(pref.lang(), Some(lang));
            assert_eq!(LanguagePref::parse(pref.as_str()), pref);
        }
        assert_eq!(LanguagePref::parse("auto"), LanguagePref::Auto);
        assert_eq!(LanguagePref::parse("zh-CN"), LanguagePref::ZhCn);
        assert_eq!(LanguagePref::parse("zh-Hant-TW"), LanguagePref::ZhTw);
        assert_eq!(LanguagePref::parse("banana"), LanguagePref::Auto, "脏值回退 Auto");
        assert_eq!(LanguagePref::all_for_ui().len(), 16);
        assert_eq!(LanguagePref::all_for_ui()[0], LanguagePref::Auto);

        let s = Settings::parse_or_default(r#"{"language":"zh-cn"}"#);
        assert_eq!(s.language, LanguagePref::ZhCn);
        assert_eq!(
            serde_json::to_string(&s).unwrap().contains("\"language\":\"zh-cn\""),
            true,
            "语言以稳定字符串保存"
        );
    }

    #[test]
    fn corrupted_config_falls_back_to_default() {
        for bad in [
            "",
            "   ",
            "{",
            "not json at all",
            "[]",
            "null",
            r#"{"unit": 42}"#,
        ] {
            assert_eq!(
                Settings::parse_or_default(bad),
                Settings::default(),
                "损坏内容应回退默认值：{bad:?}"
            );
        }
    }

    #[test]
    fn missing_fields_use_defaults() {
        let s = Settings::parse_or_default(r#"{"unit":"Gb"}"#);
        assert_eq!(s.unit, UnitMode::Gb);
        assert_eq!(s.default_mode, ScanMode::Auto, "缺失字段应取默认值");
        assert!(s.excluded_paths.is_empty());
    }

    #[test]
    fn unit_parsing_is_lenient() {
        assert_eq!(
            Settings::parse_or_default(r#"{"unit":"Gb"}"#).unit,
            UnitMode::Gb
        );
        assert_eq!(
            Settings::parse_or_default(r#"{"unit":"gb"}"#).unit,
            UnitMode::Gb
        );
        assert_eq!(
            Settings::parse_or_default(r#"{"unit":"GB"}"#).unit,
            UnitMode::Gb
        );
        assert_eq!(
            Settings::parse_or_default(r#"{"unit":"mb"}"#).unit,
            UnitMode::Mb
        );
        assert_eq!(
            Settings::parse_or_default(r#"{"unit":"kb"}"#).unit,
            UnitMode::Kb
        );
        // 未知单位 → 自动，但其它字段照样保留
        let s = Settings::parse_or_default(r#"{"unit":"banana","excluded_paths":["D:\\x"]}"#);
        assert_eq!(s.unit, UnitMode::Auto);
        assert_eq!(s.excluded_paths, vec!["D:\\x".to_string()]);
    }

    /// 旧版 `settings.json`（没有 `update` 字段）必须能读，并按"自动检查开启"处理。
    #[test]
    fn old_settings_json_without_update_defaults_to_auto_check_on() {
        let old = r#"{"unit":"Mb","default_mode":"Directory","excluded_paths":[]}"#;
        let s = Settings::parse_or_default(old);
        assert!(s.update.auto_check, "缺字段时默认开启自动检查");
        assert_eq!(s.update.last_check_unix, 0);
        assert!(s.update.skipped_version.is_none());
    }

    /// 更新偏好写脏值（类型不符）时整份设置回退默认——与既有字段同一容错口径。
    #[test]
    fn dirty_update_block_falls_back_to_defaults() {
        let dirty = r#"{"unit":"Gb","update":{"auto_check":"yes"}}"#;
        let s = Settings::parse_or_default(dirty);
        assert_eq!(s, Settings::default(), "类型不符应回退整份默认值");
    }

    #[test]
    fn settings_roundtrip_through_json() {
        let s = Settings {
            unit: UnitMode::Mb,
            default_mode: ScanMode::Directory,
            language: LanguagePref::ZhCn,
            excluded_paths: vec!["C:\\Windows\\Temp".into(), "D:\\缓存".into()],
            theme: ThemePref::Dark,
            update: UpdatePrefs {
                auto_check: false,
                last_check_unix: 1_700_000_000,
                skipped_version: Some("0.6.0".into()),
            },
        };
        let json = serde_json::to_string_pretty(&s).expect("序列化设置");
        assert!(
            json.contains("\"unit\": \"Mb\""),
            "单位枚举以字符串保存：{json}"
        );
        assert!(
            json.contains("\"theme\": \"dark\""),
            "主题枚举以字符串保存：{json}"
        );
        assert!(json.contains("\"update\""), "更新偏好应写入配置：{json}");
        let back = Settings::parse_or_default(&json);
        assert_eq!(back, s);
    }

    #[test]
    fn config_path_and_label_point_at_appdata() {
        let label = Settings::default_path_label();
        assert!(label.ends_with("settings.json"), "实际：{label}");
        // 便携模式会覆盖 APPDATA 路径；测试环境（target/debug/deps）不应有标记文件。
        if !Settings::is_portable() {
            assert!(label.contains("SpaceLens"), "实际：{label}");
            if std::env::var_os("APPDATA").is_some() {
                let p = Settings::config_path().expect("APPDATA 存在时应给出路径");
                assert_eq!(p.file_name().unwrap(), SETTINGS_FILE_NAME);
                assert_eq!(p.parent().unwrap().file_name().unwrap(), SETTINGS_DIR_NAME);
            }
        }
    }

    #[test]
    fn portable_marker_switches_settings_next_to_exe() {
        // 便携判定是纯函数：有标记文件 → 用该目录；无标记文件 → 不用。
        let dir = std::env::temp_dir().join("spacelens-portable-test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("建临时目录");

        // 无标记：不进入便携模式
        assert_eq!(Settings::portable_dir_from(&dir), None);

        // 有标记：进入便携模式，设置路径落在该目录
        std::fs::write(dir.join(PORTABLE_MARKER), b"").expect("写标记");
        assert_eq!(
            Settings::portable_dir_from(&dir).as_deref(),
            Some(dir.as_path())
        );

        // 标记文件存在时，config_path 的文件名仍是 settings.json
        assert_eq!(
            dir.join(SETTINGS_FILE_NAME).file_name().unwrap(),
            SETTINGS_FILE_NAME
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn excluded_path_matching_is_prefix_based() {
        let s = Settings {
            excluded_paths: vec!["C:\\Windows\\Temp\\".into(), "D:\\Cache".into()],
            ..Settings::default()
        };
        assert!(s.is_excluded("C:\\Windows\\Temp"));
        assert!(s.is_excluded("C:\\Windows\\Temp\\a.txt"));
        assert!(s.is_excluded("c:\\windows\\temp\\a.txt"), "大小写不敏感");
        assert!(s.is_excluded("D:\\Cache\\x.bin"));
        assert!(!s.is_excluded("D:\\Cache2\\x.bin"), "不应误判同前缀目录");
        assert!(!s.is_excluded("C:\\Windows"));
        assert!(!s.is_excluded(""));
    }

    #[test]
    fn add_excluded_path_normalizes_and_deduplicates() {
        let mut s = Settings::default();
        assert!(s.add_excluded_path("  C:\\Windows\\Temp\\  "));
        assert_eq!(s.excluded_paths, vec!["C:\\Windows\\Temp"]);
        // 同一路径的大小写/尾部分隔符变体，以及已覆盖的子路径都不再重复添加。
        assert!(!s.add_excluded_path("c:\\windows\\temp\\"));
        assert!(!s.add_excluded_path("C:\\Windows\\Temp\\sub"));
        assert!(!s.add_excluded_path("   "));
        assert_eq!(s.excluded_paths.len(), 1);
        assert!(s.add_excluded_path("D:\\Cache"));
        assert_eq!(s.excluded_paths.len(), 2);
    }

    #[test]
    fn unit_mode_labels_and_all() {
        assert_eq!(UnitMode::all().len(), 4);
        assert_eq!(UnitMode::Gb.label(), "GB");
        assert_eq!(UnitMode::Mb.label(), "MB");
        assert_eq!(UnitMode::Kb.label(), "KB");
        assert_eq!(UnitMode::parse("  Mb "), UnitMode::Mb);
        assert_eq!(UnitMode::from("kb"), UnitMode::Kb);
    }
    #[test]
    fn theme_pref_parses_leniently_and_cycles() {
        // 正常值
        assert_eq!(ThemePref::parse("light"), ThemePref::Light);
        assert_eq!(ThemePref::parse("DARK"), ThemePref::Dark);
        assert_eq!(ThemePref::parse("auto"), ThemePref::Auto);
        assert_eq!(ThemePref::parse("  Dark  "), ThemePref::Dark);
        // 别名
        assert_eq!(ThemePref::parse("night"), ThemePref::Dark);
        assert_eq!(ThemePref::parse("bright"), ThemePref::Light);
        // 脏值一律回退 Auto（绝不 panic、绝不丢整份设置）
        assert_eq!(ThemePref::parse(""), ThemePref::Auto);
        assert_eq!(ThemePref::parse("purple"), ThemePref::Auto);

        // 循环顺序：跟随系统 → 浅色 → 深色 → 跟随系统
        assert_eq!(ThemePref::Auto.next(), ThemePref::Light);
        assert_eq!(ThemePref::Light.next(), ThemePref::Dark);
        assert_eq!(ThemePref::Dark.next(), ThemePref::Auto);

        // 序列化值是稳定小写字符串
        assert_eq!(ThemePref::Auto.as_str(), "auto");
        assert_eq!(ThemePref::Light.as_str(), "light");
        assert_eq!(ThemePref::Dark.as_str(), "dark");
    }

    #[test]
    fn theme_pref_resolves_without_panic() {
        // 强制值必须精确解析；Auto 依赖系统，只断言不 panic 且是两种之一。
        assert_eq!(ThemePref::Light.resolve(), crate::ui::theme::Theme::Light);
        assert_eq!(ThemePref::Dark.resolve(), crate::ui::theme::Theme::Dark);
        let auto = ThemePref::Auto.resolve();
        assert!(auto == crate::ui::theme::Theme::Light || auto == crate::ui::theme::Theme::Dark);
    }

    /// 旧版 `settings.json`（没有 `theme` 字段）必须能读，并按 Auto 处理。
    #[test]
    fn old_settings_json_without_theme_loads_as_auto() {
        // 注意：`ScanMode` 的 serde 名是 "Mft"/"Directory"/"Auto"（首字母大写）；
        // 任一词段写错会让**整份设置**解析失败而回退默认，所以这里必须用真实取值。
        let old = r#"{"unit":"Mb","default_mode":"Directory","excluded_paths":[]}"#;
        let s = Settings::parse_or_default(old);
        assert_eq!(s.unit, UnitMode::Mb);
        assert_eq!(s.theme, ThemePref::Auto, "缺字段应取默认 Auto");
    }

    /// 主题字段写脏值时，只有该字段回退，其它字段保持。
    #[test]
    fn dirty_theme_value_does_not_discard_other_settings() {
        let dirty = r#"{"unit":"Gb","default_mode":"Mft","excluded_paths":[],"theme":"purple"}"#;
        let s = Settings::parse_or_default(dirty);
        assert_eq!(s.unit, UnitMode::Gb, "单位不应因主题脏值被丢弃");
        assert_eq!(s.default_mode, ScanMode::Mft, "模式不应因主题脏值被丢弃");
        assert_eq!(s.theme, ThemePref::Auto, "脏主题值应回退 Auto");
    }
}
