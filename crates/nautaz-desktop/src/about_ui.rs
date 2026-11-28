//! Spec 015: "Acerca de" / "About" modal of the desktop window.
//!
//! Opened from the preferences footer and from the header brand. Shows Nautaz Browser
//! (icon, name, descriptor, version) and the bundled Canopy Ruler credits (icon, name,
//! tagline, author, licence and a link to the Chrome Web Store). Canopy's own version is
//! deliberately not shown. The link opens the person's default system browser with a
//! fixed URL (never a Nautaz space, never a shell, never page-provided text).
//!
//! Modal UX: flat surface tokens with the panel radius over a flat veil, close button
//! with accessible name, Esc and click outside close, and the focus stays inside the
//! modal while it is open (egui modal layer: Tab cycles through its controls only).

use crate::i18n::{Key, Locale, tr, tr_n};
use crate::shell::{Icon, icon_button};
use crate::{FAMILY_BOLD, FAMILY_REGULAR, FAMILY_SEMIBOLD, Viewer, family, fill};
use eframe::egui::{self, Color32, CornerRadius, RichText, Sense, Stroke, Ui, vec2};
use nautaz_theme as theme;

/// Embedded Canopy Ruler icon (copied from the extension's `images/icon128.png`).
pub(crate) const CANOPY_ICON_128: &[u8] = include_bytes!("../assets/canopy-ruler-128.png");

/// Chrome Web Store listing of Canopy Ruler. Fixed: the opener receives nothing else.
pub const CANOPY_STORE_URL: &str =
    "https://chromewebstore.google.com/detail/dgohjbfgfkocmjkmmjjbahgfphflidnn";
pub const CANOPY_NAME: &str = "Canopy Ruler";
pub const CANOPY_AUTHOR: &str = "Gustavo Gutiérrez";
pub const PRODUCT_NAME: &str = "Nautaz Browser";

const MODAL_WIDTH: f32 = 400.0;

/// Text of the modal in one language (pure; the window only lays it out).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AboutContent {
    pub title: String,
    pub product: String,
    pub descriptor: String,
    pub version: String,
    pub canopy_heading: String,
    pub canopy_name: String,
    pub canopy_tagline: String,
    pub canopy_author: String,
    pub canopy_license: String,
    pub install_label: String,
    pub install_tooltip: String,
    pub install_url: &'static str,
}

impl AboutContent {
    /// Every Canopy line of the modal (none of them carries a version).
    pub fn canopy_lines(&self) -> [&str; 6] {
        [
            &self.canopy_heading,
            &self.canopy_name,
            &self.canopy_tagline,
            &self.canopy_author,
            &self.canopy_license,
            &self.install_label,
        ]
    }
}

pub fn about_content(locale: Locale, version: &str) -> AboutContent {
    AboutContent {
        title: tr(locale, Key::AboutTitle).to_owned(),
        product: PRODUCT_NAME.to_owned(),
        descriptor: tr(locale, Key::Descriptor).to_owned(),
        version: tr_n(locale, Key::AboutVersion, version),
        canopy_heading: tr(locale, Key::AboutIncludes).to_owned(),
        canopy_name: CANOPY_NAME.to_owned(),
        canopy_tagline: tr(locale, Key::CanopyTagline).to_owned(),
        canopy_author: tr_n(locale, Key::AboutAuthor, CANOPY_AUTHOR),
        canopy_license: tr(locale, Key::MitLicense).to_owned(),
        install_label: tr(locale, Key::InstallInChrome).to_owned(),
        install_tooltip: tr(locale, Key::InstallInChromeTooltip).to_owned(),
        install_url: CANOPY_STORE_URL,
    }
}

/// Opens [`CANOPY_STORE_URL`] with the platform opener, detached (no shell, null stdio).
/// Linux/BSD: `xdg-open`, then `gio open` when `xdg-open` is missing.
pub fn open_store_link() -> Result<(), String> {
    open_fixed_url(CANOPY_STORE_URL)
}

pub(crate) fn spawn_detached(program: &str, args: &[&str]) -> std::io::Result<()> {
    use std::process::{Command, Stdio};
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    // Reap the opener when it exits (it hands the URL over and returns quickly).
    let _ = std::thread::Builder::new()
        .name("nautaz-open-link".into())
        .spawn(move || {
            let _ = child.wait();
        });
    Ok(())
}

#[cfg(all(unix, not(target_os = "macos")))]
fn open_fixed_url(url: &'static str) -> Result<(), String> {
    match spawn_detached("xdg-open", &[url]) {
        Ok(()) => Ok(()),
        Err(first) if first.kind() == std::io::ErrorKind::NotFound => {
            spawn_detached("gio", &["open", url])
                .map_err(|e| format!("xdg-open: {first}; gio: {e}"))
        }
        Err(e) => Err(format!("xdg-open: {e}")),
    }
}

#[cfg(target_os = "macos")]
fn open_fixed_url(url: &'static str) -> Result<(), String> {
    spawn_detached("open", &[url]).map_err(|e| format!("open: {e}"))
}

#[cfg(windows)]
fn open_fixed_url(url: &'static str) -> Result<(), String> {
    spawn_detached("explorer.exe", &[url]).map_err(|e| format!("explorer: {e}"))
}

#[cfg(not(any(unix, windows)))]
fn open_fixed_url(_: &'static str) -> Result<(), String> {
    Err("no system opener on this platform".into())
}

impl Viewer {
    /// Draws the modal while `view.about_open`. Call once per frame after the panels.
    pub(crate) fn about_modal(&mut self, ctx: &egui::Context, locale: Locale) {
        if !self.view.about_open {
            self.view.about_rect = None;
            return;
        }
        let palette = crate::active_palette(ctx);
        let content = about_content(locale, crate::prefs_ui::version());
        let veil = palette.background;
        let take_focus = std::mem::take(&mut self.view.about_take_focus);
        let modal = egui::Modal::new(egui::Id::new("nautaz-about"))
            .backdrop_color(Color32::from_rgba_unmultiplied(veil.r, veil.g, veil.b, 210))
            .frame(
                egui::Frame::new()
                    .fill(fill(palette.surface))
                    .stroke(Stroke::new(1.0_f32, fill(palette.border)))
                    .corner_radius(CornerRadius::same(theme::RADIUS_PANEL))
                    .inner_margin(egui::Margin::same(24)),
            )
            .show(ctx, |ui| {
                ui.set_width(MODAL_WIDTH - 48.0);
                ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                self.about_body(ui, &content, &palette, take_focus)
            });
        self.view.about_rect = Some(modal.response.rect);
        if modal.inner || modal.should_close() {
            self.view.about_open = false;
            self.view.prefs_focus_gear = true;
        }
    }

    /// Returns `true` when the close button was pressed.
    fn about_body(
        &mut self,
        ui: &mut Ui,
        content: &AboutContent,
        palette: &theme::Theme,
        take_focus: bool,
    ) -> bool {
        let text = fill(palette.text);
        let muted = fill(palette.text_muted);
        let mut close = false;
        ui.horizontal(|ui| {
            ui.set_height(32.0);
            ui.label(
                RichText::new(&content.title)
                    .size(16.0)
                    .family(family(FAMILY_BOLD))
                    .color(text),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let (rect, _) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::hover());
                let response = icon_button(
                    ui,
                    rect,
                    ui.id().with("about-close"),
                    Icon::Close,
                    tr(self.prefs.locale(), Key::AboutClose),
                    text,
                    fill(palette.surface_muted),
                    fill(palette.focus),
                );
                if take_focus {
                    response.request_focus();
                }
                close = response.clicked();
            });
        });
        divider(ui, palette);
        // Nautaz Browser.
        ui.horizontal(|ui| {
            ui.add(egui::Image::new((self.logo_large.id(), vec2(56.0, 56.0))));
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.label(
                    RichText::new(&content.product)
                        .size(20.0)
                        .family(family(FAMILY_BOLD))
                        .color(text),
                );
                ui.label(
                    RichText::new(&content.descriptor)
                        .size(14.0)
                        .family(family(FAMILY_REGULAR))
                        .color(text),
                );
                ui.label(
                    RichText::new(&content.version)
                        .size(12.0)
                        .family(egui::FontFamily::Monospace)
                        .color(muted),
                );
            });
        });
        ui.add_space(8.0);
        divider(ui, palette);
        ui.label(
            RichText::new(content.canopy_heading.to_uppercase())
                .size(11.0)
                .family(family(FAMILY_SEMIBOLD))
                .color(muted),
        );
        // Canopy Ruler (no version, on purpose).
        ui.horizontal(|ui| {
            ui.add(egui::Image::new((self.canopy_logo.id(), vec2(48.0, 48.0))));
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.label(
                    RichText::new(&content.canopy_name)
                        .size(16.0)
                        .family(family(FAMILY_BOLD))
                        .color(text),
                );
                ui.add(
                    egui::Label::new(
                        RichText::new(&content.canopy_tagline)
                            .size(14.0)
                            .family(family(FAMILY_REGULAR))
                            .color(text),
                    )
                    .wrap(),
                );
                ui.label(
                    RichText::new(format!(
                        "{} · {}",
                        content.canopy_author, content.canopy_license
                    ))
                    .size(12.0)
                    .color(muted),
                );
            });
        });
        ui.add_space(4.0);
        let locale = self.prefs.locale();
        let button = crate::shell::tool_button(
            ui,
            None,
            &content.install_label,
            true,
            true,
            &content.install_tooltip,
            palette,
            true,
        );
        if button.clicked() {
            self.view.about_link_error = open_store_link()
                .err()
                .map(|e| tr_n(locale, Key::OpenLinkFailed, e));
        }
        if let Some(error) = &self.view.about_link_error {
            ui.add(
                egui::Label::new(RichText::new(error).size(12.0).color(fill(palette.danger)))
                    .wrap(),
            );
        }
        close
    }

    /// Small "Acerca de" button of the preferences footer.
    pub(crate) fn about_button(&mut self, ui: &mut Ui, locale: Locale, palette: &theme::Theme) {
        let response = crate::shell::tool_button(
            ui,
            None,
            tr(locale, Key::AboutTitle),
            false,
            true,
            tr(locale, Key::AboutOpen),
            palette,
            false,
        );
        if response.clicked() {
            self.open_about(response.has_focus());
        }
    }

    /// Opens the modal (the preferences panel closes under it).
    pub(crate) fn open_about(&mut self, by_keyboard: bool) {
        self.view.about_open = true;
        self.view.about_take_focus = by_keyboard;
        self.view.about_link_error = None;
        self.view.prefs_open = false;
    }
}

fn divider(ui: &mut Ui, palette: &theme::Theme) {
    let (line, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter()
        .rect_filled(line, CornerRadius::ZERO, fill(palette.border));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn s015_about_shows_the_nautaz_version_in_both_languages() {
        let es = about_content(Locale::Es, "0.1.3");
        assert_eq!(es.version, "Versión 0.1.3");
        assert_eq!(es.product, "Nautaz Browser");
        assert_eq!(
            es.descriptor,
            "El navegador que tus agentes pueden controlar"
        );
        let en = about_content(Locale::En, "0.1.3");
        assert_eq!(en.version, "Version 0.1.3");
        assert_eq!(en.descriptor, "The browser your agents can control");
    }

    #[test]
    fn s015_about_credits_canopy_without_its_version() {
        for locale in Locale::ALL {
            let content = about_content(locale, "9.9.9");
            for line in content.canopy_lines() {
                assert!(!line.contains("9.9.9"), "{line:?}");
                assert!(
                    !line.chars().any(|c| c.is_ascii_digit()),
                    "Canopy line carries a number: {line:?}"
                );
                let lower = line.to_lowercase();
                assert!(!lower.contains("version") && !lower.contains("versión"));
            }
        }
        let es = about_content(Locale::Es, "0.1.3");
        assert_eq!(es.canopy_name, "Canopy Ruler");
        assert_eq!(
            es.canopy_tagline,
            "Inspector web para diseñadores y desarrolladores."
        );
        assert_eq!(es.canopy_author, "Autor: Gustavo Gutiérrez");
        assert_eq!(es.canopy_license, "Licencia MIT");
        assert_eq!(es.install_label, "Instalar en Chrome");
        let en = about_content(Locale::En, "0.1.3");
        assert_eq!(
            en.canopy_tagline,
            "Web inspector for designers and developers."
        );
        assert_eq!(en.canopy_author, "Author: Gustavo Gutiérrez");
        assert_eq!(en.canopy_license, "MIT License");
        assert_eq!(en.install_label, "Install in Chrome");
    }

    #[test]
    fn s015_store_url_is_the_exact_fixed_listing() {
        assert_eq!(
            CANOPY_STORE_URL,
            "https://chromewebstore.google.com/detail/dgohjbfgfkocmjkmmjjbahgfphflidnn"
        );
        assert_eq!(about_content(Locale::En, "1").install_url, CANOPY_STORE_URL);
    }

    #[test]
    fn s015_canopy_icon_is_an_embedded_rgba_png() {
        let image = crate::decode_png(CANOPY_ICON_128);
        assert_eq!(image.size, [128, 128]);
    }
}
