//! 品牌与产品标识的**唯一来源**。
//!
//! 产品名（`SpaceLens` → `Disk GX` → **`Disk Geek X`**）变更时，窗口标题、EXE 属性、导出默认文件名、
//! 对话框标题都从这里取，避免"改了一处漏一处"。
//!
//! **改名范围约定**（v0.3.1 决策）：
//! - 会变的：窗口标题、EXE 文件名与属性、对话框标题、导出默认文件名前缀（改这一个文件即可）。
//! - 不变的：crate/lib 名（`spacelens`）、设置目录 `%APPDATA%\SpaceLens\`、
//!   环境变量 `SPACELENS_*`、egui 内部 `Id`、线程名 —— 这些是内部标识或数据位置，
//!   改名会破坏既有数据与脚本，且对用户不可见。

/// 产品显示名（带空格，用于标题栏、EXE 属性、对话框）。
pub const PRODUCT_NAME: &str = "Disk Geek X";

/// 版权年份与持有者（关于页与 EXE 属性同源）。
pub const COPYRIGHT_YEAR: &str = "2026";
pub const COPYRIGHT_HOLDER: &str = "DiskGeek";

/// 对外联系邮箱。
pub const CONTACT_EMAIL: &str = "diskgeekx@gmail.com";

/// 授权名称（关于页展示；完整条款见 `LICENSE` / `COMMERCIAL.md`）。
pub const LICENSE_NAME: &str = "PolyForm Noncommercial 1.0.0";

/// EXE 文件名（不带扩展名），须与 `Cargo.toml` 的 `[[bin]] name` 一致。
///
/// 不含空格：避免命令行、快捷方式与脚本的转义问题。
pub const EXE_STEM: &str = "DiskGeekX";

/// 导出文件名的前缀（`<前缀>_<根>_<时间戳>.<ext>`）。
///
/// 与 [`PRODUCT_NAME`] 不同：文件名里不放空格，避免命令行与脚本转义问题。
pub const EXPORT_PREFIX: &str = EXE_STEM;

/// 窗口标题：`Disk Geek X (0.3.2)`。
///
/// 版本取自 `CARGO_PKG_VERSION`，因此**标题会随版本变化**——所有"按标题找窗口"的
/// 代码（`winhook` / `folderpick`）都必须调用本函数，不能写死字面量。
pub fn app_title() -> String {
    format!("{PRODUCT_NAME} ({})", env!("CARGO_PKG_VERSION"))
}

/// 开发演示模式的窗口标题（比正式标题多一个后缀，便于脚本唯一命中）。
pub fn demo_title() -> String {
    format!("{} · 演示", app_title())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_title_has_product_name_and_version() {
        let t = app_title();
        assert!(t.starts_with(PRODUCT_NAME), "实际：{t}");
        assert!(
            t.contains(env!("CARGO_PKG_VERSION")),
            "标题必须带版本号，实际：{t}"
        );
        assert_eq!(
            t,
            format!("{PRODUCT_NAME} ({})", env!("CARGO_PKG_VERSION"))
        );
    }

    #[test]
    fn demo_title_extends_app_title() {
        let d = demo_title();
        assert!(d.starts_with(&app_title()), "实际：{d}");
        assert!(d.ends_with("演示"), "实际：{d}");
        assert_ne!(d, app_title(), "演示标题必须与正式标题不同，便于脚本唯一命中");
    }

    #[test]
    fn exe_stem_matches_expected_binary_name() {
        // 与 Cargo.toml 的 [[bin]] name 对齐；不一致会导致按进程名找窗口失败。
        assert_eq!(EXE_STEM, "DiskGeekX");
        assert!(!EXE_STEM.contains(' '), "EXE 名不能含空格");
        assert_eq!(EXPORT_PREFIX, EXE_STEM);
        assert_eq!(PRODUCT_NAME, "Disk Geek X");
        assert!(!PRODUCT_NAME.is_empty() && !PRODUCT_NAME.contains('_'));
    }

    /// build 脚本无法 `use` 本模块，只能各写一份字面量。
    /// 这条测试用源码文本守住两处不漂移（改名时漏改 build.rs 会立刻失败）。
    #[test]
    fn build_script_literals_match_brand() {
        let build_rs = include_str!("../build.rs");
        assert!(
            build_rs.contains(&format!("let product_name = \"{PRODUCT_NAME}\"")),
            "build.rs 的 product_name 与 brand::PRODUCT_NAME 不一致：应为 \"{PRODUCT_NAME}\""
        );
        assert!(
            build_rs.contains(&format!("\"{EXE_STEM}.exe\"")),
            "build.rs 的 original_filename 与 brand::EXE_STEM 不一致：应为 \"{EXE_STEM}.exe\""
        );
        assert!(
            build_rs.contains(PRODUCT_NAME),
            "build.rs 的 FileDescription 应包含产品名 {PRODUCT_NAME}"
        );
        assert!(
            build_rs.contains(&format!(
                "Copyright (c) {COPYRIGHT_YEAR} {COPYRIGHT_HOLDER}"
            )),
            "build.rs 的 LegalCopyright 年份/持有者与 brand 不一致"
        );
        assert!(
            build_rs.contains(LICENSE_NAME),
            "build.rs 的 LegalCopyright 授权名与 brand 不一致"
        );
    }

    /// Cargo.toml 的 `[[bin]] name` 必须与 `EXE_STEM` 一致，否则产物名与预期不符。
    #[test]
    fn cargo_manifest_bin_name_matches_exe_stem() {
        let manifest = include_str!("../Cargo.toml");
        assert!(
            manifest.contains(&format!("name = \"{EXE_STEM}\"")),
            "Cargo.toml 的 [[bin]] name 应为 {EXE_STEM}"
        );
    }
}
