//! Spec 054: «Actividad del agente» / «Agent activity» section of the settings modal.
//!
//! Every key of `agent_activity_glow` has a row here (switches, sliders within the model's
//! ranges, `#RRGGBB` fields). A change is saved at once through `Prefs` (background writer)
//! and the next frame draws with it: nothing is rebuilt or recompiled.

use crate::agent_glow::Gpu;
use crate::agent_glow_model::{self as model, GlowConfig};
use crate::i18n::{Key, Locale, tr, tr_n};
use crate::prefs_ui::{note, row_divider, setting_row, subheading, switch};
use crate::{Viewer, fill};
use eframe::egui::{self, CornerRadius, Sense, Stroke, Ui, vec2};
use nautaz_theme::{self as theme, Rgb};

const SLIDER: egui::Vec2 = egui::vec2(240.0, 32.0);

/// The six color fields, in the order of the JSON object.
pub(crate) const COLOR_KEYS: [(&str, Key); 6] = [
    ("primary", Key::GlowColorPrimary),
    ("secondary", Key::GlowColorSecondary),
    ("ambient", Key::GlowColorAmbient),
    ("dots", Key::GlowColorDots),
    ("dots_on_light", Key::GlowColorDotsOnLight),
    ("highlight", Key::GlowColorHighlight),
];

fn color_mut(config: &mut GlowConfig, index: usize) -> &mut Rgb {
    match index {
        0 => &mut config.colors.primary,
        1 => &mut config.colors.secondary,
        2 => &mut config.colors.ambient,
        3 => &mut config.colors.dots,
        4 => &mut config.colors.dots_on_light,
        _ => &mut config.colors.highlight,
    }
}

fn swatch(ui: &mut Ui, color: Rgb, palette: &theme::Theme) {
    let (rect, _) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::hover());
    ui.painter().rect(
        rect,
        CornerRadius::same(theme::RADIUS_CONTROL),
        fill(color),
        Stroke::new(1.0_f32, fill(palette.border)),
        egui::StrokeKind::Inside,
    );
}

impl Viewer {
    pub(crate) fn glow_switch(
        ui: &mut Ui,
        label: &str,
        hint: Option<&str>,
        id: &str,
        value: &mut bool,
        palette: &theme::Theme,
    ) {
        let mut toggled = false;
        setting_row(ui, label, hint, vec2(44.0, 32.0), palette, |ui| {
            toggled = switch(ui, egui::Id::new(id), label, *value, palette).clicked();
        });
        if toggled {
            *value = !*value;
        }
        row_divider(ui, palette);
    }

    fn glow_slider<N: egui::emath::Numeric>(
        ui: &mut Ui,
        label: &str,
        value: &mut N,
        range: (f64, f64),
        suffix: &str,
        palette: &theme::Theme,
    ) {
        setting_row(ui, label, None, SLIDER, palette, |ui| {
            ui.add(
                egui::Slider::from_get_set(range.0..=range.1, |set| {
                    if let Some(v) = set {
                        *value = N::from_f64(v);
                    }
                    value.to_f64()
                })
                .suffix(suffix),
            );
        });
        row_divider(ui, palette);
    }

    pub(crate) fn agent_glow_section(
        &mut self,
        ui: &mut Ui,
        locale: Locale,
        palette: &theme::Theme,
    ) {
        note(ui, tr(locale, Key::GlowIntro), palette);
        if let Gpu::Unavailable(reason) = &self.glow.gpu {
            note(ui, &tr_n(locale, Key::GlowUnavailable, reason), palette);
        }
        ui.add_space(8.0);
        let before = self.prefs.settings().agent_glow;
        let mut c = before;
        Self::glow_switch(
            ui,
            tr(locale, Key::GlowEnabled),
            Some(tr(locale, Key::GlowEnabledHint)),
            "nautaz-glow-enabled",
            &mut c.enabled,
            palette,
        );

        subheading(ui, tr(locale, Key::GlowComponentsHeading), palette);
        Self::glow_switch(
            ui,
            tr(locale, Key::GlowHalo),
            None,
            "nautaz-glow-halo",
            &mut c.glow.enabled,
            palette,
        );
        Self::glow_slider(
            ui,
            tr(locale, Key::GlowIntensity),
            &mut c.glow.intensity,
            model::INTENSITY,
            "",
            palette,
        );
        Self::glow_slider(
            ui,
            tr(locale, Key::GlowBlur),
            &mut c.glow.blur_radius,
            model::BLUR_RADIUS,
            " px",
            palette,
        );
        Self::glow_slider(
            ui,
            tr(locale, Key::GlowSpread),
            &mut c.glow.spread,
            model::SPREAD,
            " px",
            palette,
        );
        Self::glow_switch(
            ui,
            tr(locale, Key::GlowDots),
            None,
            "nautaz-glow-dots",
            &mut c.dot_matrix.enabled,
            palette,
        );
        Self::glow_slider(
            ui,
            tr(locale, Key::GlowDotSize),
            &mut c.dot_matrix.size,
            model::DOT_SIZE,
            " px",
            palette,
        );
        Self::glow_slider(
            ui,
            tr(locale, Key::GlowDotSpacing),
            &mut c.dot_matrix.spacing,
            model::DOT_SPACING,
            " px",
            palette,
        );
        Self::glow_slider(
            ui,
            tr(locale, Key::GlowDotOpacity),
            &mut c.dot_matrix.opacity,
            model::OPACITY,
            "",
            palette,
        );
        Self::glow_slider(
            ui,
            tr(locale, Key::GlowDotOpacityOnLight),
            &mut c.dot_matrix.opacity_on_light,
            model::OPACITY,
            "",
            palette,
        );
        Self::glow_switch(
            ui,
            tr(locale, Key::GlowAdaptive),
            Some(tr(locale, Key::GlowAdaptiveHint)),
            "nautaz-glow-adaptive",
            &mut c.dot_matrix.adaptive_contrast,
            palette,
        );
        Self::glow_slider(
            ui,
            tr(locale, Key::GlowLightThreshold),
            &mut c.dot_matrix.light_threshold,
            model::LIGHT_THRESHOLD,
            "",
            palette,
        );

        subheading(ui, tr(locale, Key::GlowMotionHeading), palette);
        Self::glow_switch(
            ui,
            tr(locale, Key::GlowOrganic),
            Some(tr(locale, Key::GlowOrganicHint)),
            "nautaz-glow-organic",
            &mut c.animation.organic_motion,
            palette,
        );
        Self::glow_slider(
            ui,
            tr(locale, Key::GlowFlow),
            &mut c.animation.flow_duration_ms,
            model::FLOW_MS,
            " ms",
            palette,
        );
        Self::glow_slider(
            ui,
            tr(locale, Key::GlowBreathing),
            &mut c.animation.breathing_duration_ms,
            model::BREATHING_MS,
            " ms",
            palette,
        );
        Self::glow_slider(
            ui,
            tr(locale, Key::GlowFadeIn),
            &mut c.animation.fade_in_ms,
            model::FADE_MS,
            " ms",
            palette,
        );
        Self::glow_slider(
            ui,
            tr(locale, Key::GlowFadeOut),
            &mut c.animation.fade_out_ms,
            model::FADE_MS,
            " ms",
            palette,
        );
        let reduced = self.glow.reduced_motion();
        Self::glow_switch(
            ui,
            tr(locale, Key::GlowReducedMotion),
            (reduced && c.respect_reduced_motion).then(|| tr(locale, Key::GlowReducedActive)),
            "nautaz-glow-reduced",
            &mut c.respect_reduced_motion,
            palette,
        );

        subheading(ui, tr(locale, Key::GlowColorsHeading), palette);
        for (index, (name, key)) in COLOR_KEYS.iter().enumerate() {
            let id = egui::Id::new(("nautaz-glow-color", *name));
            let focused = ui.memory(|m| m.has_focus(id));
            if !focused {
                self.glow.hex[index] = model::hex(*color_mut(&mut c, index));
            }
            let color = *color_mut(&mut c, index);
            let mut parsed = None;
            let invalid = model::parse_color(&self.glow.hex[index]).is_none();
            let label = tr(locale, *key);
            setting_row(
                ui,
                label,
                (focused && invalid).then(|| tr(locale, Key::GlowColorInvalid)),
                vec2(140.0, 32.0),
                palette,
                |ui| {
                    swatch(ui, color, palette);
                    let response = ui.add(
                        egui::TextEdit::singleline(&mut self.glow.hex[index])
                            .id(id)
                            .desired_width(96.0)
                            .char_limit(7)
                            .font(egui::TextStyle::Monospace),
                    );
                    response.widget_info(|| {
                        egui::WidgetInfo::text_edit(true, "", &self.glow.hex[index], label)
                    });
                    if response.changed() {
                        parsed = model::parse_color(&self.glow.hex[index]);
                    }
                },
            );
            if let Some(color) = parsed {
                *color_mut(&mut c, index) = color;
            }
            row_divider(ui, palette);
        }
        ui.add_space(12.0);
        if ui
            .add_enabled(
                c != GlowConfig::default(),
                egui::Button::new(tr(locale, Key::GlowReset)),
            )
            .clicked()
        {
            c = GlowConfig::default();
        }
        ui.add_space(8.0);
        let path = self
            .prefs
            .path()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "desktop.json".into());
        note(ui, &tr_n(locale, Key::GlowFileHint, path), palette);
        if c != before {
            // Same validation as the file (e.g. dots that would touch fall back).
            let mut warnings = Vec::new();
            let checked = GlowConfig::parse(&c.to_json(), &mut warnings);
            self.glow.warnings = warnings;
            self.set_agent_glow(checked);
        }
    }
}
