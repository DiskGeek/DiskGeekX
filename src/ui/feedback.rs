//! Local, session-only drafts. No upload, credentials, or scanned paths.
use super::theme;
use crate::{
    app::AppState,
    brand,
    i18n::{self, t, Key},
    scan::ScanMode,
};
use percent_encoding::{utf8_percent_encode, NON_ALPHANUMERIC};
use std::sync::OnceLock;

const ISSUES: &str = "https://github.com/DiskGeek/DiskGeekX/issues";
const EDIT: &str = "dgx-feedback-text";
const MAX_LINK: usize = 1900;
const KINDS: [(Key, &str, &str); 4] = [
    (Key::FeedbackBug, "bug_report", "Bug"),
    (Key::FeedbackFeature, "feature_request", "Feature"),
    (Key::FeedbackUx, "user_experience", "UX"),
    (Key::FeedbackTranslation, "translation", "Translation"),
];

pub(super) fn editing(ctx: &egui::Context) -> bool {
    ctx.memory(|m| m.has_focus(egui::Id::new(EDIT)))
}

#[derive(Default)]
pub(super) struct Draft {
    kind: usize,
    text: String,
    include: bool,
    preview: bool,
    pub(super) uses_dx12: bool,
    copied: bool,
    open_failed: bool,
}

// egui's default Windows URL handler looks up the HTTP browser even for mailto:.
// Route each fixed destination through its own Windows protocol association.
#[cfg(windows)]
fn open_draft(url: &str, modal: &mut bool) -> bool {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL};
    let wide: Vec<_> = url.encode_utf16().chain([0]).collect();
    *modal = true;
    // SAFETY: the URL is NUL terminated and alive for the call. No command or arguments.
    let result = unsafe {
        ShellExecuteW(
            null_mut(),
            null(),
            wide.as_ptr(),
            null(),
            null(),
            SW_SHOWNORMAL,
        )
    };
    *modal = false;
    result as isize > 32
}

#[cfg(windows)]
fn os_version() -> String {
    use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ};
    let key: Vec<_> = "SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion\0"
        .encode_utf16()
        .collect();
    let name: Vec<_> = "CurrentBuildNumber\0".encode_utf16().collect();
    let mut buf = [0u16; 16];
    let mut bytes = std::mem::size_of_val(&buf) as u32;
    // SAFETY: NUL-terminated keys and a writable buffer sized in bytes.
    let status = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            key.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            buf.as_mut_ptr().cast(),
            &mut bytes,
        )
    };
    if status == 0 {
        if let Ok(build) = String::from_utf16_lossy(&buf)
            .trim_end_matches('\0')
            .parse::<u32>()
        {
            return format!(
                "Windows {} (build {build})",
                if build >= 22000 { 11 } else { 10 }
            );
        }
    }
    "Windows".into()
}

#[cfg(not(windows))]
fn os_version() -> String {
    std::env::consts::OS.into()
}

fn system_info(ctx: &egui::Context, admin: bool, mode: Option<ScanMode>, dx12: bool) -> String {
    static OS: OnceLock<String> = OnceLock::new();
    let scale = ctx
        .native_pixels_per_point()
        .unwrap_or_else(|| ctx.pixels_per_point())
        * 100.0;
    let scan = match mode {
        Some(ScanMode::Mft) => "MFT",
        Some(ScanMode::Directory) => "Directory",
        _ => "—",
    };
    format!(
        "{} {} · {} {}\n{}: {} · {}: {} · DPI: {scale:.0}%\n{} · {}: {scan} · {}",
        brand::PRODUCT_NAME,
        env!("CARGO_PKG_VERSION"),
        OS.get_or_init(os_version),
        std::env::consts::ARCH,
        t(Key::Language),
        i18n::lang().tag(),
        t(Key::Theme),
        t(match theme::theme() {
            theme::Theme::Dark => Key::ThemeDark,
            theme::Theme::Light => Key::ThemeLight,
        }),
        t(if admin {
            Key::Administrator
        } else {
            Key::StandardUser
        }),
        t(Key::Scan),
        if dx12 { "DirectX 12" } else { "OpenGL" }
    )
}

struct Links {
    github: String,
    mail: String,
    manual: bool,
}

impl Draft {
    fn body(&self, info: &str) -> String {
        let mut body = format!(
            "{}\n\n[{} Desktop / {}]",
            self.text.trim(),
            brand::PRODUCT_NAME,
            KINDS[self.kind].2
        );
        if self.include {
            body.push('\n');
            body.push_str(info);
        }
        body
    }

    fn links(&self, body: &str) -> Links {
        let (_, template, category) = KINDS[self.kind];
        let base = format!("{ISSUES}/new?template={template}.yml");
        let email = format!(
            "mailto:{}?subject=Disk%20Geek%20X%20{category}",
            brand::CONTACT_EMAIL
        );
        let summary: String = self
            .text
            .trim()
            .lines()
            .next()
            .unwrap_or_default()
            .chars()
            .filter(|c| !c.is_control())
            .take(72)
            .collect();
        let title = format!("[{category}] {summary}");
        // A URL longer than the limit cannot fit even before percent encoding.
        if body.len() > MAX_LINK {
            return Links {
                github: base,
                mail: email,
                manual: true,
            };
        }
        let github = format!(
            "{base}&title={}&details={}",
            utf8_percent_encode(&title, NON_ALPHANUMERIC),
            utf8_percent_encode(body, NON_ALPHANUMERIC)
        );
        let mail = format!(
            "{email}&body={}",
            utf8_percent_encode(&body.replace('\n', "\r\n"), NON_ALPHANUMERIC)
        );
        if github.len().max(mail.len()) > MAX_LINK {
            Links {
                github: base,
                mail: email,
                manual: true,
            }
        } else {
            Links {
                github,
                mail,
                manual: false,
            }
        }
    }

    pub(super) fn show(&mut self, ui: &mut egui::Ui, state: &AppState, _modal: &mut bool) {
        let mut email_clicked = false;
        egui::ScrollArea::vertical()
            .id_salt("feedback-page")
            .max_height(315.0)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.allocate_ui_with_layout(
                    egui::vec2(ui.available_width(), 18.0),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        ui.label(
                            egui::RichText::new(t(Key::FeedbackIntro))
                                .small()
                                .color(theme::text_2()),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            email_clicked = ui
                                .add_enabled(
                                    !self.text.trim().is_empty(),
                                    egui::Link::new(t(Key::FeedbackEmail)),
                                )
                                .on_hover_text(brand::CONTACT_EMAIL)
                                .clicked();
                        });
                    },
                );
                ui.add_space(6.0);
                ui.label(
                    egui::RichText::new(t(Key::FeedbackType))
                        .size(theme::FS_SMALL)
                        .color(theme::text_2()),
                );
                ui.add_space(5.0);
                let card_width = ((ui.available_width() - 24.0) / 4.0).max(82.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    for (i, (key, _, _)) in KINDS.iter().enumerate() {
                        if feedback_type_card(ui, card_width, i, self.kind, *key) {
                            self.kind = i;
                            self.copied = false;
                        }
                    }
                });
                ui.add_space(12.0);
                ui.label(
                    egui::RichText::new(t(Key::FeedbackContent))
                        .size(theme::FS_SMALL)
                        .color(theme::text_2()),
                );
                ui.add_space(4.0);
                if ui
                    .add(
                        egui::TextEdit::multiline(&mut self.text)
                            .id(egui::Id::new(EDIT))
                            .desired_width(f32::INFINITY)
                            .desired_rows(5)
                            .char_limit(2000)
                            .margin(egui::Margin::same(12.0))
                            .hint_text(t(Key::FeedbackHint)),
                    )
                    .changed()
                {
                    self.copied = false;
                }
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    let switched = feedback_toggle(ui, &mut self.include);
                    if ui
                        .selectable_label(self.include, t(Key::FeedbackInclude))
                        .clicked()
                    {
                        self.include = !self.include;
                        self.preview = false;
                        self.copied = false;
                    }
                    if switched {
                        self.copied = false;
                        if !self.include {
                            self.preview = false;
                        }
                    }
                    if ui.link(t(Key::FeedbackPreview)).clicked() {
                        self.preview = !self.preview;
                    }
                });
                if self.preview {
                    let info = system_info(
                        ui.ctx(),
                        state.is_admin,
                        state.runtime.started_mode,
                        self.uses_dx12,
                    );
                    ui.group(|ui| {
                        ui.label(&info);
                    });
                }
            });

        // The draft can scroll when metadata preview is expanded, while actions stay visible.
        let info = if self.include {
            system_info(
                ui.ctx(),
                state.is_admin,
                state.runtime.started_mode,
                self.uses_dx12,
            )
        } else {
            String::new()
        };
        let body = self.body(&info);
        let links = self.links(&body);
        ui.add_space(4.0);
        egui::Frame::none()
            .fill(theme::with_alpha(theme::amber(), 0.09))
            .rounding(6.0)
            .inner_margin(egui::Margin::symmetric(10.0, 6.0))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.label(
                    egui::RichText::new(t(Key::FeedbackNotice))
                        .small()
                        .color(theme::amber_text()),
                );
            })
            .response
            .on_hover_text(t(Key::FeedbackPrivacy));
        if links.manual {
            ui.colored_label(theme::amber_text(), t(Key::FeedbackLong));
        }
        ui.add_space(8.0);
        let ready = !self.text.trim().is_empty();
        let mut destination = email_clicked.then_some(links.mail.as_str());
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().interact_size.y = 36.0;
            ui.spacing_mut().item_spacing.x = 10.0;
            let copy = t(if self.copied {
                Key::FeedbackCopied
            } else {
                Key::FeedbackCopy
            });
            let submit = format!("{}  ↗", t(Key::FeedbackOpen));
            let browse = t(Key::FeedbackBrowse);
            let clear = t(Key::FeedbackClear);
            // Keep the actions in order, reducing padding before wrapping long translations.
            let labels: f32 = [submit.as_str(), copy, clear, browse]
                .iter()
                .map(|label| theme::measure(ui.painter(), label, &theme::body(theme::FS_BODY)))
                .sum();
            ui.spacing_mut().button_padding.x =
                ((ui.available_width() - labels - 36.0) / 6.0).clamp(6.0, 16.0);
            let primary = egui::Button::new(egui::RichText::new(submit).color(theme::accent_fg()))
                .fill(theme::accent())
                .stroke(egui::Stroke::NONE)
                .rounding(6.0);
            if ui
                .add_enabled(ready, primary)
                .on_hover_text(t(Key::FeedbackPrivacy))
                .clicked()
            {
                destination = Some(&links.github);
            }
            if ui
                .add_enabled(ready, egui::Button::new(copy).rounding(6.0))
                .clicked()
            {
                ui.ctx().copy_text(body);
                self.copied = true;
            }
            if ui
                .add_enabled(
                    !self.text.is_empty(),
                    egui::Button::new(clear).rounding(6.0),
                )
                .clicked()
            {
                *self = Self {
                    uses_dx12: self.uses_dx12,
                    ..Self::default()
                };
                egui::text_edit::TextEditState::default().store(ui.ctx(), egui::Id::new(EDIT));
            }
            if ui.link(browse).clicked() {
                destination = Some(ISSUES);
            }
        });
        if let Some(url) = destination {
            #[cfg(windows)]
            {
                self.open_failed = !open_draft(url, _modal);
            }
            #[cfg(not(windows))]
            ui.ctx().open_url(egui::OpenUrl::new_tab(url));
        }
        if self.open_failed {
            ui.colored_label(theme::amber_text(), t(Key::FeedbackFailed));
        }
    }
}

fn feedback_type_card(
    ui: &mut egui::Ui,
    width: f32,
    index: usize,
    selected: usize,
    key: Key,
) -> bool {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, 64.0), egui::Sense::click());
    let active = index == selected;
    let fill = if active {
        theme::with_alpha(theme::accent(), 0.12)
    } else if response.hovered() {
        theme::hover()
    } else {
        theme::surface()
    };
    let stroke = if active {
        egui::Stroke::new(1.5_f32, theme::accent())
    } else {
        egui::Stroke::new(1.0_f32, theme::border())
    };
    ui.painter()
        .rect(rect, egui::Rounding::same(8.0), fill, stroke);
    let center = egui::pos2(rect.center().x, rect.top() + 21.0);
    ui.painter().circle_filled(
        center,
        13.0,
        if active {
            theme::accent()
        } else {
            theme::sel()
        },
    );
    ui.painter().text(
        center,
        egui::Align2::CENTER_CENTER,
        ["!", "+", "♡", "文"][index],
        egui::FontId::proportional(14.0),
        if active {
            theme::accent_fg()
        } else {
            theme::text_2()
        },
    );
    ui.painter().text(
        egui::pos2(rect.center().x, rect.bottom() - 13.0),
        egui::Align2::CENTER_CENTER,
        t(key),
        theme::body(theme::FS_SMALL),
        if active {
            theme::accent()
        } else {
            theme::text()
        },
    );
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}

fn feedback_toggle(ui: &mut egui::Ui, value: &mut bool) -> bool {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(38.0, 21.0), egui::Sense::click());
    if response.clicked() {
        *value = !*value;
    }
    let fill = if *value {
        theme::accent()
    } else {
        theme::border()
    };
    ui.painter()
        .rect_filled(rect, egui::Rounding::same(12.0), fill);
    ui.painter().circle_filled(
        egui::pos2(
            if *value {
                rect.right() - 11.0
            } else {
                rect.left() + 11.0
            },
            rect.center().y,
        ),
        7.0,
        theme::surface(),
    );
    response.clicked()
}

#[cfg(test)]
mod tests {
    use super::*;
    use percent_encoding::percent_decode_str;

    #[test]
    fn templates_have_the_prefilled_field() {
        for (_, template, _) in KINDS {
            let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join(".github/ISSUE_TEMPLATE")
                .join(format!("{template}.yml"));
            let form = std::fs::read_to_string(path).unwrap();
            assert!(form.lines().any(|line| line.trim() == "id: details"));
            assert!(form.contains("needs-triage"));
        }
    }

    #[test]
    fn draft_is_opt_in_and_query_values_round_trip() {
        for kind in 0..KINDS.len() {
            let mut d = Draft {
                kind,
                text: "中文 &labels=other #?%+\n次の行".into(),
                ..Default::default()
            };
            assert!(!d.body("private").contains("private"));
            d.include = true;
            let body = d.body("Windows test");
            let l = d.links(&body);
            assert!(!l.manual);
            assert!(l.github.starts_with(&format!(
                "{ISSUES}/new?template={}.yml&title=",
                KINDS[kind].1
            )));
            assert!(!l.github.contains("&labels="));
            assert!(body.ends_with("Windows test"));
            assert_eq!(
                percent_decode_str(l.github.split_once("&details=").unwrap().1)
                    .decode_utf8()
                    .unwrap(),
                body
            );
            assert_eq!(
                percent_decode_str(l.mail.split_once("&body=").unwrap().1)
                    .decode_utf8()
                    .unwrap(),
                body.replace('\n', "\r\n")
            );
        }
    }
    #[test]
    fn long_feedback_is_not_silently_truncated() {
        let d = Draft {
            text: "日本語".repeat(200),
            ..Default::default()
        };
        let body = d.body("");
        let links = d.links(&body);
        assert!(
            links.manual && !links.github.contains("&details=") && !links.mail.contains("&body=")
        );
        assert!(body.starts_with(&d.text));
    }
}
