//! Offline visual fixture for the real update window. Not included in the release.
#![cfg_attr(windows, windows_subsystem = "windows")]
use spacelens::{
    app::{AppState, RealScanner},
    i18n::{self, Lang},
    ui::{theme, update, SpaceLensApp},
    update::{Release, Version},
};
use std::sync::Arc;

struct Preview(SpaceLensApp);
impl eframe::App for Preview {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        egui::CentralPanel::default().show(ctx, |_| {});
        update::dialog(&mut self.0, ctx);
    }
}

fn main() -> eframe::Result<()> {
    let narrow = std::env::args().any(|s| s == "narrow");
    let options = eframe::NativeOptions {
        renderer: eframe::Renderer::Wgpu,
        wgpu_options: eframe::egui_wgpu::WgpuConfiguration {
            supported_backends: wgpu::Backends::DX12,
            ..Default::default()
        },
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([if narrow { 366.0 } else { 760.0 }, 420.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Disk Geek X",
        options,
        Box::new(move |cc| {
            let mut app = SpaceLensApp {
                state: AppState::new(Arc::new(RealScanner)),
                ui: Default::default(),
            };
            i18n::set_lang(if narrow { Lang::En } else { Lang::ZhCn });
            theme::set_theme(if narrow {
                theme::Theme::Dark
            } else {
                theme::Theme::Light
            });
            theme::install(&cc.egui_ctx);
            theme::apply(&cc.egui_ctx);
            if narrow {
                cc.egui_ctx.set_zoom_factor(1.25);
            }
            app.ui.update.open = true;
            app.ui.update.phase=update::Phase::Available(Release{
            version:Version::parse("1.1.3").unwrap(), version_text:"1.1.3".into(),
            url:String::new(),size:0,sha256:String::new(),notes_url:None,published_at:None,mandatory:false,
            notes:[("en".into(),"- Resize the update window to read longer notes.\n- Scroll without losing access to the download button.\n".repeat(8)),
            ("zh-CN".into(),"- 更新窗口支持缩放。\n- 长说明可独立滚动，底部操作始终可见。\n- 窄窗口下，底部控件自动换行。".into())].into()
        });
            Ok(Box::new(Preview(app)))
        }),
    )
}
