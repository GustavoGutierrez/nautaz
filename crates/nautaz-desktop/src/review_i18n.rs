//! Spec 043: strings of the inspector's «Accesibilidad» and «Comparar» tabs and of the
//! review simulations. Same rule as `i18n::Key`: an exhaustive `match` per locale, so a
//! missing translation does not compile.

use crate::i18n::Locale;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ReviewKey {
    TabAccessibility,
    TabCompare,
    AuditRun,
    AuditRunTooltip,
    AuditRunning,
    AuditEmpty,
    AuditError,
    Disclaimer,
    StatusAll,
    StatusFail,
    StatusReview,
    StatusUnsupported,
    StatusPass,
    RuleAll,
    FilterHint,
    ColRule,
    ColStatus,
    ColSeverity,
    ColLocator,
    ColSummary,
    SeveritySerious,
    SeverityModerate,
    NoRows,
    ViewportOf,
    Scanned,
    Uncovered,
    PartialCoverage,
    Truncated,
    DetailReason,
    DetailObserved,
    DetailExpected,
    Highlight,
    HighlightTooltip,
    HighlightNone,
    OpenEvidence,
    OpenEvidenceTooltip,
    EvidenceNone,
    EvidenceOpened,
    Propose,
    ProposeTooltip,
    ProposeNone,
    RunCheck,
    CopyCheck,
    CheckPasses,
    CheckFails,
    CheckRunning,
    SimHeading,
    SimIntro,
    SimSitePreference,
    SimRendering,
    SimOff,
    SimRemove,
    SimColorScheme,
    SimReducedMotion,
    SimForcedColors,
    SimContrast,
    SimReducedTransparency,
    SimVision,
    CompareIntro,
    CompareStyle,
    CompareAlign,
    CompareSelector,
    CompareProperties,
    CompareFrom,
    CompareTo,
    CompareAxis,
    CompareMode,
    CompareTolerance,
    CompareRun,
    CompareRunTooltip,
    CompareNeedSpaces,
    CompareSpaces,
    CompareEmpty,
    CompareField,
    CompareSame,
    CompareNoDifferences,
    StateOk,
    StateNotFound,
    StateAmbiguous,
    StateError,
    CompareMatches,
    ComparePropose,
    CompareInvalid,
}

impl ReviewKey {
    pub const ALL: [ReviewKey; 83] = [
        ReviewKey::TabAccessibility,
        ReviewKey::TabCompare,
        ReviewKey::AuditRun,
        ReviewKey::AuditRunTooltip,
        ReviewKey::AuditRunning,
        ReviewKey::AuditEmpty,
        ReviewKey::AuditError,
        ReviewKey::Disclaimer,
        ReviewKey::StatusAll,
        ReviewKey::StatusFail,
        ReviewKey::StatusReview,
        ReviewKey::StatusUnsupported,
        ReviewKey::StatusPass,
        ReviewKey::RuleAll,
        ReviewKey::FilterHint,
        ReviewKey::ColRule,
        ReviewKey::ColStatus,
        ReviewKey::ColSeverity,
        ReviewKey::ColLocator,
        ReviewKey::ColSummary,
        ReviewKey::SeveritySerious,
        ReviewKey::SeverityModerate,
        ReviewKey::NoRows,
        ReviewKey::ViewportOf,
        ReviewKey::Scanned,
        ReviewKey::Uncovered,
        ReviewKey::PartialCoverage,
        ReviewKey::Truncated,
        ReviewKey::DetailReason,
        ReviewKey::DetailObserved,
        ReviewKey::DetailExpected,
        ReviewKey::Highlight,
        ReviewKey::HighlightTooltip,
        ReviewKey::HighlightNone,
        ReviewKey::OpenEvidence,
        ReviewKey::OpenEvidenceTooltip,
        ReviewKey::EvidenceNone,
        ReviewKey::EvidenceOpened,
        ReviewKey::Propose,
        ReviewKey::ProposeTooltip,
        ReviewKey::ProposeNone,
        ReviewKey::RunCheck,
        ReviewKey::CopyCheck,
        ReviewKey::CheckPasses,
        ReviewKey::CheckFails,
        ReviewKey::CheckRunning,
        ReviewKey::SimHeading,
        ReviewKey::SimIntro,
        ReviewKey::SimSitePreference,
        ReviewKey::SimRendering,
        ReviewKey::SimOff,
        ReviewKey::SimRemove,
        ReviewKey::SimColorScheme,
        ReviewKey::SimReducedMotion,
        ReviewKey::SimForcedColors,
        ReviewKey::SimContrast,
        ReviewKey::SimReducedTransparency,
        ReviewKey::SimVision,
        ReviewKey::CompareIntro,
        ReviewKey::CompareStyle,
        ReviewKey::CompareAlign,
        ReviewKey::CompareSelector,
        ReviewKey::CompareProperties,
        ReviewKey::CompareFrom,
        ReviewKey::CompareTo,
        ReviewKey::CompareAxis,
        ReviewKey::CompareMode,
        ReviewKey::CompareTolerance,
        ReviewKey::CompareRun,
        ReviewKey::CompareRunTooltip,
        ReviewKey::CompareNeedSpaces,
        ReviewKey::CompareSpaces,
        ReviewKey::CompareEmpty,
        ReviewKey::CompareField,
        ReviewKey::CompareSame,
        ReviewKey::CompareNoDifferences,
        ReviewKey::StateOk,
        ReviewKey::StateNotFound,
        ReviewKey::StateAmbiguous,
        ReviewKey::StateError,
        ReviewKey::CompareMatches,
        ReviewKey::ComparePropose,
        ReviewKey::CompareInvalid,
    ];
}

pub fn tr_review(locale: Locale, key: ReviewKey) -> &'static str {
    match locale {
        Locale::Es => es(key),
        Locale::En => en(key),
    }
}

/// [`tr_review`] with `{n}` substituted.
pub fn tr_review_n(locale: Locale, key: ReviewKey, n: impl std::fmt::Display) -> String {
    tr_review(locale, key).replace("{n}", &n.to_string())
}

fn es(key: ReviewKey) -> &'static str {
    use ReviewKey::*;
    match key {
        TabAccessibility => "Accesibilidad",
        TabCompare => "Comparar",
        AuditRun => "Auditar",
        AuditRunTooltip => {
            "Audita el espacio seleccionado en su viewport: nombres accesibles, texto alternativo, etiquetas, desbordamiento y contraste"
        }
        AuditRunning => "Auditando…",
        AuditEmpty => {
            "Aún no se ha auditado este espacio. «Auditar» revisa la página tal como se ve en su viewport; no cambia nada."
        }
        AuditError => "No se pudo auditar: {n}",
        Disclaimer => {
            "Comprobaciones automáticas parciales: no prueban la conformidad con WCAG. La conformidad completa exige una revisión manual (WCAG-EM)."
        }
        StatusAll => "Todos",
        StatusFail => "Falla",
        StatusReview => "Revisar",
        StatusUnsupported => "Sin soporte",
        StatusPass => "Correcto",
        RuleAll => "Todas las reglas",
        FilterHint => "Filtrar por texto o ubicación",
        ColRule => "Regla",
        ColStatus => "Estado",
        ColSeverity => "Gravedad",
        ColLocator => "Ubicación",
        ColSummary => "Resumen",
        SeveritySerious => "grave",
        SeverityModerate => "moderada",
        NoRows => "Ningún hallazgo coincide con estos filtros.",
        ViewportOf => "Viewport {n}",
        Scanned => "{n} elementos revisados",
        Uncovered => "{n} iframe(s) de otro origen sin auditar",
        PartialCoverage => "Cobertura parcial",
        Truncated => "Lista recortada: hay {n} hallazgos más (el resumen los cuenta todos)",
        DetailReason => "Motivo",
        DetailObserved => "Observado",
        DetailExpected => "Esperado",
        Highlight => "Resaltar",
        HighlightTooltip => "Marca el elemento en la página con Canopy (no cambia la página)",
        HighlightNone => "Sin elemento que resaltar en esta navegación",
        OpenEvidence => "Abrir evidencia",
        OpenEvidenceTooltip => {
            "Exporta la evidencia del espacio (con esta auditoría) y abre el informe"
        }
        EvidenceNone => {
            "Este espacio no graba evidencia: inicia una sesión con «evidence start» para guardar la auditoría con su contexto"
        }
        EvidenceOpened => "Evidencia exportada: {n}",
        Propose => "Proponer comprobación",
        ProposeTooltip => {
            "Muestra el paso de plan tipado que repite esta comprobación: falla mientras el defecto exista"
        }
        ProposeNone => {
            "Sin comprobación: la ubicación no es persistente (una ref, o dentro de un iframe o shadow root)"
        }
        RunCheck => "Ejecutar comprobación",
        CopyCheck => "Copiar",
        CheckPasses => "La comprobación pasa",
        CheckFails => "La comprobación falla: {n}",
        CheckRunning => "Comprobando…",
        SimHeading => "Simulaciones",
        SimIntro => {
            "Solo en este espacio y en memoria: quitar una simulación no toca el perfil ni las demás."
        }
        SimSitePreference => {
            "Preferencia del sitio: solo cambia lo que la página declara con @media"
        }
        SimRendering => "Cambia también cómo Chromium pinta la página",
        SimOff => "Sin simular",
        SimRemove => "Quitar",
        SimColorScheme => "Esquema de color",
        SimReducedMotion => "Movimiento reducido",
        SimForcedColors => "Colores forzados",
        SimContrast => "Contraste",
        SimReducedTransparency => "Transparencia reducida",
        SimVision => "Visión",
        CompareIntro => {
            "Lee el mismo componente en 2–4 espacios (el grupo del espacio seleccionado, o los abiertos) y muestra el valor de cada uno."
        }
        CompareStyle => "Estilo",
        CompareAlign => "Alineación",
        CompareSelector => "Selector",
        CompareProperties => "Propiedades",
        CompareFrom => "Desde",
        CompareTo => "Hasta",
        CompareAxis => "Eje",
        CompareMode => "Modo",
        CompareTolerance => "Tolerancia (px)",
        CompareRun => "Comparar",
        CompareRunTooltip => "Ejecuta la lectura en cada espacio; no cambia ninguna página",
        CompareNeedSpaces => "Hacen falta al menos dos espacios abiertos.",
        CompareSpaces => "{n} espacios",
        CompareEmpty => "Aún no hay comparación.",
        CompareField => "Campo",
        CompareSame => "Igual en todos: {n}",
        CompareNoDifferences => "Sin diferencias entre los espacios.",
        StateOk => "Encontrado",
        StateNotFound => "No encontrado",
        StateAmbiguous => "Varias coincidencias ({n})",
        StateError => "Error",
        CompareMatches => "Coincidencias",
        ComparePropose => "Proponer comprobación (espacio base)",
        CompareInvalid => "Revisa los campos: {n}",
    }
}

fn en(key: ReviewKey) -> &'static str {
    use ReviewKey::*;
    match key {
        TabAccessibility => "Accessibility",
        TabCompare => "Compare",
        AuditRun => "Run audit",
        AuditRunTooltip => {
            "Audits the selected space in its viewport: accessible names, text alternatives, labels, overflow and contrast"
        }
        AuditRunning => "Auditing…",
        AuditEmpty => {
            "This space has not been audited yet. «Run audit» checks the page as it shows in its viewport; it changes nothing."
        }
        AuditError => "Could not audit: {n}",
        Disclaimer => {
            "Partial automated checks: they do not prove WCAG conformance. Full conformance needs a manual review (WCAG-EM)."
        }
        StatusAll => "All",
        StatusFail => "Fail",
        StatusReview => "Review",
        StatusUnsupported => "Unsupported",
        StatusPass => "Pass",
        RuleAll => "All rules",
        FilterHint => "Filter by text or location",
        ColRule => "Rule",
        ColStatus => "Status",
        ColSeverity => "Severity",
        ColLocator => "Location",
        ColSummary => "Summary",
        SeveritySerious => "serious",
        SeverityModerate => "moderate",
        NoRows => "No finding matches these filters.",
        ViewportOf => "Viewport {n}",
        Scanned => "{n} elements checked",
        Uncovered => "{n} cross-origin iframe(s) not audited",
        PartialCoverage => "Partial coverage",
        Truncated => "List cut: {n} more findings (the summary counts them all)",
        DetailReason => "Reason",
        DetailObserved => "Observed",
        DetailExpected => "Expected",
        Highlight => "Highlight",
        HighlightTooltip => "Marks the element on the page with Canopy (the page is not changed)",
        HighlightNone => "No element to highlight in this navigation",
        OpenEvidence => "Open evidence",
        OpenEvidenceTooltip => {
            "Exports the space's evidence (with this audit) and opens the report"
        }
        EvidenceNone => {
            "This space records no evidence: start a session with «evidence start» to keep the audit with its context"
        }
        EvidenceOpened => "Evidence exported: {n}",
        Propose => "Propose a check",
        ProposeTooltip => {
            "Shows the typed plan step that repeats this check: it fails while the defect is there"
        }
        ProposeNone => {
            "No check: the location is not persistent (a ref, or inside an iframe or a shadow root)"
        }
        RunCheck => "Run the check",
        CopyCheck => "Copy",
        CheckPasses => "The check passes",
        CheckFails => "The check fails: {n}",
        CheckRunning => "Checking…",
        SimHeading => "Simulations",
        SimIntro => {
            "This space only, in memory: removing a simulation leaves the profile and the others untouched."
        }
        SimSitePreference => "Site preference: only changes what the page declares with @media",
        SimRendering => "Also changes how Chromium paints the page",
        SimOff => "Not simulated",
        SimRemove => "Remove",
        SimColorScheme => "Color scheme",
        SimReducedMotion => "Reduced motion",
        SimForcedColors => "Forced colors",
        SimContrast => "Contrast",
        SimReducedTransparency => "Reduced transparency",
        SimVision => "Vision",
        CompareIntro => {
            "Reads the same component in 2–4 spaces (the selected space's group, or the open ones) and shows each one's value."
        }
        CompareStyle => "Style",
        CompareAlign => "Alignment",
        CompareSelector => "Selector",
        CompareProperties => "Properties",
        CompareFrom => "From",
        CompareTo => "To",
        CompareAxis => "Axis",
        CompareMode => "Mode",
        CompareTolerance => "Tolerance (px)",
        CompareRun => "Compare",
        CompareRunTooltip => "Runs the read in each space; no page is changed",
        CompareNeedSpaces => "At least two open spaces are needed.",
        CompareSpaces => "{n} spaces",
        CompareEmpty => "No comparison yet.",
        CompareField => "Field",
        CompareSame => "Same in all: {n}",
        CompareNoDifferences => "No differences between the spaces.",
        StateOk => "Found",
        StateNotFound => "Not found",
        StateAmbiguous => "Several matches ({n})",
        StateError => "Error",
        CompareMatches => "Matches",
        ComparePropose => "Propose a check (base space)",
        CompareInvalid => "Check the fields: {n}",
    }
}

/// A simulation or audit value in words (the wire value is kept for anything else).
pub fn value_label(locale: Locale, value: &str) -> &str {
    let (es, en) = match value {
        "dark" => ("oscuro", "dark"),
        "light" => ("claro", "light"),
        "reduce" => ("reducir", "reduce"),
        "no-preference" => ("sin preferencia", "no preference"),
        "active" => ("activos", "active"),
        "none" => ("ninguno", "none"),
        "more" => ("más", "more"),
        "less" => ("menos", "less"),
        "custom" => ("personalizado", "custom"),
        "blurredVision" => ("visión borrosa", "blurred vision"),
        "reducedContrast" => ("contraste reducido", "reduced contrast"),
        "achromatopsia" => ("acromatopsia", "achromatopsia"),
        "deuteranopia" => ("deuteranopía", "deuteranopia"),
        "protanopia" => ("protanopía", "protanopia"),
        "tritanopia" => ("tritanopía", "tritanopia"),
        _ => return value,
    };
    match locale {
        Locale::Es => es,
        Locale::En => en,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spec043_every_review_key_is_translated_with_the_same_placeholders() {
        for key in ReviewKey::ALL {
            for locale in Locale::ALL {
                assert!(!tr_review(locale, key).trim().is_empty(), "{key:?}");
            }
            assert_eq!(
                tr_review(Locale::Es, key).contains("{n}"),
                tr_review(Locale::En, key).contains("{n}"),
                "{key:?}"
            );
        }
        for simulation in nautaz_protocol::SIMULATIONS {
            for value in simulation.values {
                assert_ne!(value_label(Locale::Es, value), *value, "{value}");
            }
        }
    }
}
