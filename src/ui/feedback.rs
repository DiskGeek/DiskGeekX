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
        egui::ScrollArea::vertical()
            .id_salt("feedback-page")
            .max_height(375.0)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(t(Key::FeedbackKind));
                    egui::ComboBox::from_id_salt("feedback-kind")
                        .width(225.0)
                        .selected_text(t(KINDS[self.kind].0))
                        .show_ui(ui, |ui| {
                            for (i, (key, _, _)) in KINDS.iter().enumerate() {
                                if ui.selectable_value(&mut self.kind, i, t(*key)).changed() {
                                    self.copied = false;
                                }
                            }
                        });
                });
                ui.add_space(6.0);
                egui::ScrollArea::vertical()
                    .id_salt("feedback-editor")
                    .max_height(126.0)
                    .show(ui, |ui| {
                        if ui
                            .add(
                                egui::TextEdit::multiline(&mut self.text)
                                    .id(egui::Id::new(EDIT))
                                    .desired_width(f32::INFINITY)
                                    .desired_rows(6)
                                    .hint_text(t(Key::FeedbackHint)),
                            )
                            .changed()
                        {
                            self.copied = false;
                        }
                    });
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .checkbox(&mut self.include, t(Key::FeedbackInclude))
                        .changed()
                    {
                        self.copied = false;
                    }
                    ui.toggle_value(&mut self.preview, t(Key::FeedbackPreview));
                });
                let info = if self.preview || self.include {
                    system_info(
                        ui.ctx(),
                        state.is_admin,
                        state.runtime.started_mode,
                        self.uses_dx12,
                    )
                } else {
                    String::new()
                };
                if self.preview {
                    ui.group(|ui| {
                        ui.label(&info);
                    });
                }
                ui.add_space(4.0);
                ui.colored_label(theme::amber_text(), t(Key::FeedbackPrivacy));
                let body = self.body(&info);
                let links = self.links(&body);
                if links.manual {
                    ui.label(t(Key::FeedbackLong));
                }
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.add_enabled_ui(!self.text.trim().is_empty(), |ui| {
                        for (key, url) in [
                            (Key::FeedbackOpen, links.github),
                            (Key::FeedbackEmail, links.mail),
                        ] {
                            if ui.button(t(key)).clicked() {
                                #[cfg(windows)]
                                {
                                    self.open_failed = !open_draft(&url, _modal);
                                }
                                #[cfg(not(windows))]
                                ui.ctx().open_url(egui::OpenUrl::new_tab(url));
                            }
                        }
                    });
                    ui.hyperlink_to(t(Key::FeedbackBrowse), ISSUES);
                });
                if self.open_failed {
                    ui.colored_label(theme::amber_text(), t(Key::FeedbackFailed));
                }
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .add_enabled(
                            !self.text.trim().is_empty(),
                            egui::Button::new(t(if self.copied {
                                Key::FeedbackCopied
                            } else {
                                Key::FeedbackCopy
                            })),
                        )
                        .clicked()
                    {
                        ui.ctx().copy_text(body);
                        self.copied = true;
                    }
                    if ui
                        .add_enabled(
                            !self.text.is_empty(),
                            egui::Button::new(t(Key::FeedbackClear)),
                        )
                        .clicked()
                    {
                        *self = Self {
                            uses_dx12: self.uses_dx12,
                            ..Self::default()
                        };
                        egui::text_edit::TextEditState::default()
                            .store(ui.ctx(), egui::Id::new(EDIT));
                    }
                    ui.label(brand::CONTACT_EMAIL);
                });
            });
    }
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
