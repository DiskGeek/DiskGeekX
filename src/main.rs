//! Disk Geek X — NTFS MFT 快速磁盘占用分析器（GUI 入口）。
//!

//! 真正的模块声明在 `src/lib.rs`，本文件只做启动装配：
//! 1. `<exe> --scan …` 或任意参数走 CLI（自动化脚本 / AI Agent 用），不启动 GUI；
//! 2. 零参数才装配 [`AppState`]（真实扫描器 + 真实驱动器枚举 + 启动时加载的设置）
//!    并启动 egui 窗口（1360×840 / 最小 1024×640 / 标题见 [`spacelens::brand::app_title`]）。
//!
//! 产品名与版本号的唯一来源是 [`spacelens::brand`]，本文件不写死标题字面量。

#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use std::sync::Arc;

use spacelens::app::{AppState, RealScanner};
use spacelens::brand;
use spacelens::ui;

fn main() -> eframe::Result<()> {
    // CLI 入口：有任意参数即以 CLI 模式执行（含 --print-contract / --scan / 位置参数）。
    if let Some(code) = spacelens::cli::maybe_run_cli() {
        std::process::exit(code);
    }

    // 多语言：环境变量覆盖 → 设置里保存的语言 → 系统 UI 语言 → 英文。
    // 设置需先于 AppState 读取，才能让保存的语言在首帧就生效。
    let boot_settings = spacelens::settings::Settings::load_or_default();
    let lang = spacelens::i18n::init_pref(boot_settings.language.lang());

    // 清理上一次更新留下的临时更新器副本（更新器无法删除自身；超过 1 天的才删）。
    spacelens::update::apply::cleanup_stale();

    // AppState::new 内部完成：Settings::load_or_default()（默认模式 + 单位）+
    // 逻辑驱动器枚举（首页磁盘卡片的真实数据，UI 不自己读盘）+ 管理员检测。
    let state = AppState::new(Arc::new(RealScanner));

    // 主题：按用户偏好解析（`Auto` 读 Windows 系统主题）。
    //
    // **只在这里设置**，不在 `AppState::new` 里设置——后者被单测调用，
    // 若在那里改全局主题，深色系统上跑测试会把全局改成 Dark、破坏既有颜色断言。
    let theme_pref = state.settings.theme;
    let theme = theme_pref.resolve();
    spacelens::ui::theme::set_theme(theme);

    // 诊断：GUI 子系统没有 stdout，把选中的语言/主题与会话写入临时文件，便于自动化脚本核对。
    {
        let diag = std::env::temp_dir().join("spacelens-i18n-diag.txt");
        let _ = std::fs::write(
            &diag,
            format!(
                "lang={}\ndisplay={}\nenv_override={:?}\nscan_label={}\nportable={}\nsettings_path={}\ntheme_pref={}\ntheme={:?}\n",
                lang.tag(),
                lang.display_name(),
                std::env::var("SPACELENS_LANG").ok(),
                spacelens::i18n::t(spacelens::i18n::Key::Scan),
                spacelens::settings::Settings::is_portable(),
                spacelens::settings::Settings::default_path_label(),
                theme_pref.as_str(),
                theme
            ),
        );
    }

    // 保持现有 OpenGL 路径。只在初始化失败、尚未创建应用时重试一次，
    // 避免重复加载设置、启动更新线程或丢弃用户正在操作的窗口。
    let mut state = Some(state);
    let result = run_gui(&mut state, eframe::Renderer::Glow);
    #[cfg(windows)]
    if state.is_some()
        && matches!(
            result,
            Err(eframe::Error::OpenGL(_)
                | eframe::Error::Glutin(_)
                | eframe::Error::NoGlutinConfigs(..))
        )
    {
        return run_gui(&mut state, eframe::Renderer::Wgpu);
    }
    result
}

fn run_gui(state: &mut Option<AppState>, renderer: eframe::Renderer) -> eframe::Result<()> {
    let title = brand::app_title();
    let native_options = eframe::NativeOptions {
        renderer,
        #[cfg(windows)]
        wgpu_options: eframe::egui_wgpu::WgpuConfiguration {
            supported_backends: wgpu::Backends::DX12,
            ..Default::default()
        },
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1360.0, 840.0])
            .with_min_inner_size([1024.0, 640.0])
            .with_title(title.clone())
            .with_icon(window_icon()),
        ..Default::default()
    };

    eframe::run_native(
        &title,
        native_options,
        Box::new(|cc| {
            let state = state.take().expect("GUI initialized twice");
            let mut app = ui::SpaceLensApp::new(cc, state);
            // 启动时把设置里的单位注入到 UI 视图状态（默认 Auto，与原型一致）。
            app.ui.unit = app.state.default_unit();
            Ok(Box::new(app))
        }),
    )
}

/// 窗口/标题栏/任务栏图标。
///
/// 直接用**预生成的原始 RGBA**（`assets/window-icon-128.rgba`），避免为解码 ICO/PNG
/// 引入额外依赖——项目约束是"零额外依赖、单 EXE"。该文件由
/// `scripts/gen-window-icon.py` 从 `assets/DiskGeekX.ico` 生成，与 EXE 图标同源。
///
/// 找不到/尺寸不符时返回 [`egui::IconData::default`]，不 panic（保持可启动）。
fn window_icon() -> egui::IconData {
    const SIZE: u32 = 128;
    const RGBA: &[u8] = include_bytes!("../assets/window-icon-128.rgba");
    let expected = (SIZE * SIZE * 4) as usize;

    if RGBA.len() == expected {
        egui::IconData {
            rgba: RGBA.to_vec(),
            width: SIZE,
            height: SIZE,
        }
    } else {
        egui::IconData::default()
    }
}
