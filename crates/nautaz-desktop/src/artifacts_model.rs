//! Spec 019: pure model of the «Grabaciones y capturas» preferences section (no egui, no
//! engine; TDD).
//!
//! It turns the `artifacts dirs` view into folder rows (effective path, where it comes
//! from in human words, a saved folder overridden by a flag or a variable), lists the
//! default recording formats with the ones that cannot be used disabled and why, checks
//! the folder typed by the person before anything is sent and builds the exact
//! `artifacts` command the window runs. The window never touches the folders itself: it
//! sends these commands through the engine (`source:"ui"`).

use crate::i18n::{Key, Locale, tr, tr_n};
use nautaz_protocol::{
    ArtifactKind, ArtifactsAction, ArtifactsQuery, CommandError, DirVia, RecordCodec,
    RecordDefaults, RecordFormat, validate_dir_syntax,
};
use serde_json::Value;

/// Captures and recordings: the first rows, followed by the default recording format.
pub const MEDIA_KINDS: [ArtifactKind; 2] = [ArtifactKind::Screenshots, ArtifactKind::Recordings];
/// Spec 039 (R3): state files, HAR files and traces, under «Otros datos».
pub const DATA_KINDS: [ArtifactKind; 3] =
    [ArtifactKind::State, ArtifactKind::Har, ArtifactKind::Traces];
/// Folder kinds shown in the section, in order.
pub const UI_KINDS: [ArtifactKind; 5] = [
    MEDIA_KINDS[0],
    MEDIA_KINDS[1],
    DATA_KINDS[0],
    DATA_KINDS[1],
    DATA_KINDS[2],
];

/// Spec 039 (R3): a line under a row's name that matters for its folder (the state folder
/// holds sessions and retention never prunes it).
pub fn kind_note(locale: Locale, kind: ArtifactKind) -> Option<&'static str> {
    (kind == ArtifactKind::State).then(|| tr(locale, Key::ArtifactsStateNote))
}

/// Longest path shown in a row before it is shortened in the middle (Manrope 12 px in
/// the 336 px wide panel).
pub const PATH_CHARS: usize = 46;

/// Name of a folder row.
pub fn kind_label(locale: Locale, kind: ArtifactKind) -> &'static str {
    tr(
        locale,
        match kind {
            ArtifactKind::Screenshots => Key::ArtifactsScreenshots,
            ArtifactKind::Recordings => Key::ArtifactsRecordings,
            ArtifactKind::Pdf => Key::ArtifactsPdf,
            ArtifactKind::Evidence => Key::ArtifactsEvidence,
            ArtifactKind::Baselines => Key::ArtifactsBaselines,
            ArtifactKind::Har => Key::ArtifactsHar,
            ArtifactKind::Traces => Key::ArtifactsTraces,
            ArtifactKind::State => Key::ArtifactsState,
            ArtifactKind::Heap => Key::ArtifactsHeap,
        },
    )
}

/// One folder of the `artifacts dirs` view.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirRow {
    pub kind: ArtifactKind,
    /// Effective folder.
    pub path: String,
    pub via: DirVia,
    /// Folder saved in the preferences (`artifacts.json`), even when overridden.
    pub saved: Option<String>,
    /// Flag or variable that wins over the saved folder.
    pub overridden_by: Option<DirVia>,
    /// Folder used without flag, variable or saved folder.
    pub default: String,
}

/// The parts of the `artifacts dirs` view the section shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirsView {
    pub rows: Vec<DirRow>,
    pub defaults: RecordDefaults,
    /// `config` when a default format is saved, else `default`.
    pub defaults_via: DirVia,
}

fn via(value: &Value) -> Option<DirVia> {
    serde_json::from_value(value.clone()).ok()
}

/// Parses the view every `artifacts` action answers with (`None` if it is not one).
pub fn parse_view(value: &Value) -> Option<DirsView> {
    let dirs = value.get("dirs")?;
    let mut rows = Vec::new();
    for kind in UI_KINDS {
        // The media rows are required; a view without the data kinds (an older daemon)
        // still shows the rest.
        let Some(dir) = dirs.get(kind.as_str()) else {
            if MEDIA_KINDS.contains(&kind) {
                return None;
            }
            continue;
        };
        rows.push(DirRow {
            kind,
            path: dir.get("path")?.as_str()?.to_owned(),
            via: via(dir.get("via")?)?,
            saved: dir.get("saved").and_then(Value::as_str).map(str::to_owned),
            overridden_by: dir.get("overriddenBy").and_then(via),
            default: dir
                .get("default")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
        });
    }
    let recording = value.get("recordingDefaults")?;
    let defaults = RecordDefaults::from_parts(
        recording.get("format").and_then(Value::as_str),
        recording.get("codec").and_then(Value::as_str),
    )
    .ok()?;
    let defaults_via = recording
        .get("via")
        .and_then(via)
        .unwrap_or(DirVia::Default);
    Some(DirsView {
        rows,
        defaults,
        defaults_via,
    })
}

impl DirsView {
    pub fn row(&self, kind: ArtifactKind) -> Option<&DirRow> {
        self.rows.iter().find(|row| row.kind == kind)
    }
}

/// Where the effective folder comes from, in words («Guardada en ajustes»,
/// «Variable NAUTAZ_RECORDINGS_DIR»…).
pub fn via_text(locale: Locale, kind: ArtifactKind, via: DirVia) -> String {
    match via {
        DirVia::Flag => tr_n(locale, Key::ArtifactsViaFlag, kind.flag()),
        DirVia::Env => tr_n(locale, Key::ArtifactsViaEnv, kind.env()),
        DirVia::Config => tr(locale, Key::ArtifactsViaConfig).to_owned(),
        DirVia::Artifacts => tr(locale, Key::ArtifactsViaArtifacts).to_owned(),
        DirVia::Default => tr(locale, Key::ArtifactsViaDefault).to_owned(),
    }
}

/// The warning of a saved folder that a flag or a variable overrides.
pub fn override_text(locale: Locale, row: &DirRow) -> Option<String> {
    let by = match row.overridden_by? {
        DirVia::Flag => row.kind.flag(),
        DirVia::Env => row.kind.env(),
        _ => return None,
    };
    Some(tr_n(locale, Key::ArtifactsOverridden, by))
}

/// Shortens a long path in the middle, keeping its start and its last part
/// (`/home/u/…/Vídeos/nautaz`). Counts characters, never splits one.
pub fn ellipsize_middle(path: &str, max_chars: usize) -> String {
    let chars: Vec<char> = path.chars().collect();
    if chars.len() <= max_chars || max_chars < 5 {
        return path.to_owned();
    }
    let keep = max_chars - 1;
    // The end (the folder's own name) keeps the extra character.
    let head = keep / 2;
    let tail = keep - head;
    let mut out: String = chars[..head].iter().collect();
    out.push('…');
    out.extend(&chars[chars.len() - tail..]);
    out
}

/// What the folder field asks for when «Aplicar» is pressed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApplyInput {
    /// Empty field: nothing to do.
    Empty,
    /// Not a folder the protocol accepts: the message is shown and nothing is sent.
    Invalid(String),
    /// The `setDirs` command to run.
    Ready(Box<ArtifactsQuery>),
}

/// Checks the folder typed for `kind` (trimmed) with the protocol's own syntax rules.
pub fn apply_input(locale: Locale, kind: ArtifactKind, text: &str) -> ApplyInput {
    let dir = text.trim();
    if dir.is_empty() {
        return ApplyInput::Empty;
    }
    if let Err(error) = validate_dir_syntax(kind, dir) {
        let reason = error
            .details
            .as_ref()
            .and_then(|d| d.get("reason"))
            .and_then(Value::as_str)
            .unwrap_or_default();
        let message = match reason {
            "must be an absolute path" => tr(locale, Key::ArtifactsErrorRelative).to_owned(),
            "must not contain `..`" => tr(locale, Key::ArtifactsErrorParent).to_owned(),
            _ => tr_n(locale, Key::ArtifactsErrorInvalid, &error.message),
        };
        return ApplyInput::Invalid(message);
    }
    let mut query = ArtifactsQuery::new(ArtifactsAction::SetDirs);
    let dir = Some(dir.to_owned());
    match kind {
        ArtifactKind::Screenshots => query.screenshots = dir,
        ArtifactKind::Recordings => query.recordings = dir,
        ArtifactKind::Pdf => query.pdf = dir,
        ArtifactKind::Evidence => query.evidence = dir,
        ArtifactKind::Baselines => query.baselines = dir,
        ArtifactKind::Har => query.har = dir,
        ArtifactKind::Traces => query.traces = dir,
        ArtifactKind::State => query.state = dir,
        ArtifactKind::Heap => query.heap = dir,
    }
    ApplyInput::Ready(Box::new(query))
}

/// «Restablecer» of one folder.
pub fn reset_query(kind: ArtifactKind) -> ArtifactsQuery {
    ArtifactsQuery {
        kinds: Some(vec![kind]),
        ..ArtifactsQuery::new(ArtifactsAction::Reset)
    }
}

/// `artifacts dirs` (the section's state).
pub fn dirs_query() -> ArtifactsQuery {
    ArtifactsQuery::new(ArtifactsAction::Dirs)
}

/// Choosing a default format: the built-in default forgets the saved one.
pub fn defaults_query(choice: RecordDefaults) -> ArtifactsQuery {
    let mut query = ArtifactsQuery::new(ArtifactsAction::SetDefaults);
    if choice == RecordDefaults::default() {
        query.reset = Some(true);
    } else {
        query.format = Some(choice.format.as_str().to_owned());
        query.codec = Some(choice.codec.as_str().to_owned());
    }
    query
}

/// What the window knows about the system ffmpeg (`capabilities.recording.ffmpeg`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ffmpeg {
    /// Capabilities not read yet.
    Unknown,
    Available,
    Unavailable(String),
}

/// Reads `capabilities.recording.ffmpeg`.
pub fn ffmpeg_from_capabilities(capabilities: &Value) -> Ffmpeg {
    let ffmpeg = &capabilities["recording"]["ffmpeg"];
    if ffmpeg["available"].as_bool() == Some(true) {
        Ffmpeg::Available
    } else {
        Ffmpeg::Unavailable(
            ffmpeg["reason"]
                .as_str()
                .unwrap_or("ffmpeg not found")
                .to_owned(),
        )
    }
}

/// One default format choice.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormatOption {
    pub defaults: RecordDefaults,
    /// `webm-vp8`, `mp4-h264`… (the hook's id).
    pub id: String,
    pub label: String,
    pub subtitle: String,
    pub enabled: bool,
    /// Why it is disabled.
    pub reason: Option<String>,
    pub builtin: bool,
}

/// The four default format choices: WebM VP8 (built-in default), WebM VP9, MP4 VP9 and
/// MP4 H.264 (disabled while ffmpeg is unknown or unavailable, with the reason).
pub fn format_options(locale: Locale, ffmpeg: &Ffmpeg) -> Vec<FormatOption> {
    let pairs = [
        (RecordFormat::Webm, RecordCodec::Vp8),
        (RecordFormat::Webm, RecordCodec::Vp9),
        (RecordFormat::Mp4, RecordCodec::Vp9),
        (RecordFormat::Mp4, RecordCodec::H264),
    ];
    pairs
        .into_iter()
        .map(|(format, codec)| {
            let defaults = RecordDefaults { format, codec };
            let builtin = defaults == RecordDefaults::default();
            let reason = match (codec.is_native(), ffmpeg) {
                (true, _) | (false, Ffmpeg::Available) => None,
                (false, Ffmpeg::Unknown) => Some(tr(locale, Key::ArtifactsFfmpegChecking).into()),
                (false, Ffmpeg::Unavailable(why)) => {
                    Some(tr_n(locale, Key::ArtifactsFfmpegMissing, why))
                }
            };
            let subtitle = match (&reason, builtin, codec.is_native()) {
                (Some(reason), _, _) => reason.clone(),
                (None, true, _) => tr(locale, Key::ArtifactsFormatBuiltin).to_owned(),
                (None, false, true) => tr(locale, Key::ArtifactsFormatNative).to_owned(),
                (None, false, false) => tr(locale, Key::ArtifactsFormatFfmpeg).to_owned(),
            };
            let container = match format {
                RecordFormat::Webm => "WebM",
                RecordFormat::Mp4 => "MP4",
            };
            let codec_name = match codec {
                RecordCodec::Vp8 => "VP8",
                RecordCodec::Vp9 => "VP9",
                RecordCodec::H264 => "H.264",
            };
            FormatOption {
                defaults,
                id: format!("{}-{}", format.as_str(), codec.as_str()),
                label: format!("{container} {codec_name}"),
                subtitle,
                enabled: reason.is_none(),
                reason,
                builtin,
            }
        })
        .collect()
}

/// A refused change in words (the protocol message keeps the technical detail).
pub fn error_text(locale: Locale, error: &CommandError) -> String {
    let key = match error.code.as_str() {
        "ARTIFACT_DIR_REFUSED" => Key::ArtifactsErrorRefused,
        "ARTIFACT_DIR_UNWRITABLE" => Key::ArtifactsErrorUnwritable,
        "CONFIG_UNAVAILABLE" => Key::ArtifactsErrorConfig,
        "INVALID_ARGUMENT" => Key::ArtifactsErrorInvalid,
        _ => Key::ArtifactsErrorGeneric,
    };
    tr_n(locale, key, &error.message)
}

/// argv of «Abrir carpeta»: the opener and the folder as one argument (never a shell).
pub fn open_folder_argv(path: &str) -> Vec<String> {
    vec!["xdg-open".to_owned(), path.to_owned()]
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn view() -> Value {
        json!({
            "dirs": {
                "screenshots": {"path": "/w/artifacts", "via": "artifacts", "saved": null,
                    "overriddenBy": null, "flag": "--screenshots-dir", "env": "NAUTAZ_SCREENSHOTS_DIR",
                    "default": "/w/artifacts"},
                "recordings": {"path": "/env/rec", "via": "env", "saved": "/home/u/Vídeos/nautaz",
                    "overriddenBy": "env", "flag": "--recordings-dir", "env": "NAUTAZ_RECORDINGS_DIR",
                    "default": "/w/artifacts/recordings"},
                "pdf": {"path": "/w/artifacts/pdf", "via": "artifacts", "saved": null, "overriddenBy": null},
                "evidence": {"path": "/w/artifacts/evidence", "via": "artifacts", "saved": null, "overriddenBy": null},
                "state": {"path": "/home/u/.auth", "via": "config", "saved": "/home/u/.auth",
                    "overriddenBy": null, "default": "/w/artifacts/state"},
                "har": {"path": "/w/artifacts/har", "via": "artifacts", "saved": null,
                    "overriddenBy": null, "default": "/w/artifacts/har"},
                "traces": {"path": "/f/traces", "via": "flag", "saved": "/home/u/traces",
                    "overriddenBy": "flag", "default": "/w/artifacts/traces"},
            },
            "base": "/w/artifacts",
            "config": "/c/artifacts.json",
            "recordingDefaults": {"format": "mp4", "codec": "vp9", "via": "config"},
            "perCommandPaths": false,
            "changed": ["recordings"],
        })
    }

    #[test]
    fn s019_view_becomes_two_rows_and_the_saved_default() {
        let view = parse_view(&view()).unwrap();
        assert_eq!(
            view.rows.iter().map(|r| r.kind).collect::<Vec<_>>(),
            UI_KINDS.to_vec()
        );
        let shots = view.row(ArtifactKind::Screenshots).unwrap();
        assert_eq!(shots.path, "/w/artifacts");
        assert_eq!(shots.via, DirVia::Artifacts);
        assert_eq!(shots.saved, None);
        assert_eq!(shots.overridden_by, None);
        let rec = view.row(ArtifactKind::Recordings).unwrap();
        assert_eq!(rec.via, DirVia::Env);
        assert_eq!(rec.saved.as_deref(), Some("/home/u/Vídeos/nautaz"));
        assert_eq!(rec.overridden_by, Some(DirVia::Env));
        assert_eq!(rec.default, "/w/artifacts/recordings");
        assert_eq!(
            view.defaults,
            RecordDefaults {
                format: RecordFormat::Mp4,
                codec: RecordCodec::Vp9
            }
        );
        assert_eq!(view.defaults_via, DirVia::Config);
    }

    #[test]
    fn s039_r3_state_har_and_traces_rows_after_the_media_rows() {
        assert_eq!(
            UI_KINDS.to_vec(),
            [MEDIA_KINDS.to_vec(), DATA_KINDS.to_vec()].concat()
        );
        assert_eq!(
            DATA_KINDS,
            [ArtifactKind::State, ArtifactKind::Har, ArtifactKind::Traces]
        );
        let parsed = parse_view(&view()).unwrap();
        assert_eq!(
            parsed.rows.iter().map(|r| r.kind).collect::<Vec<_>>(),
            UI_KINDS.to_vec()
        );
        let state = parsed.row(ArtifactKind::State).unwrap();
        assert_eq!(state.path, "/home/u/.auth");
        assert_eq!(state.via, DirVia::Config);
        assert_eq!(state.default, "/w/artifacts/state");
        let traces = parsed.row(ArtifactKind::Traces).unwrap();
        assert_eq!(
            override_text(Locale::Es, traces).unwrap(),
            "--traces-dir sustituye a la carpeta guardada mientras esté definida."
        );
        assert_eq!(
            kind_label(Locale::Es, ArtifactKind::State),
            "Archivos de estado"
        );
        assert_eq!(kind_label(Locale::En, ArtifactKind::Har), "HAR files");
        assert_eq!(kind_label(Locale::En, ArtifactKind::Traces), "Traces");
        // The state folder holds sessions and is never pruned: the row says so.
        assert!(
            kind_note(Locale::Es, ArtifactKind::State)
                .unwrap()
                .contains("nunca")
        );
        assert!(
            kind_note(Locale::En, ArtifactKind::State)
                .unwrap()
                .contains("never")
        );
        assert_eq!(kind_note(Locale::Es, ArtifactKind::Recordings), None);
        // «Aplicar» and «Restablecer» build valid protocol commands for the new rows.
        for kind in DATA_KINDS {
            let ApplyInput::Ready(query) = apply_input(Locale::Es, kind, " /home/u/datos ") else {
                panic!("{kind:?}")
            };
            assert_eq!(query.dirs(), vec![(kind, "/home/u/datos")]);
            assert!(query.validate().is_ok());
            assert!(reset_query(kind).validate().is_ok());
        }
        // A daemon view without these kinds still shows the media rows.
        let mut older = view();
        for kind in ["state", "har", "traces"] {
            older["dirs"].as_object_mut().unwrap().remove(kind);
        }
        assert_eq!(
            parse_view(&older)
                .unwrap()
                .rows
                .iter()
                .map(|r| r.kind)
                .collect::<Vec<_>>(),
            MEDIA_KINDS.to_vec()
        );
    }

    #[test]
    fn s019_not_a_view_is_none() {
        assert_eq!(parse_view(&json!({"deleted": 1})), None);
        let mut broken = view();
        broken["dirs"]["recordings"]["via"] = json!("somewhere");
        assert_eq!(parse_view(&broken), None);
        let mut bad_pair = view();
        bad_pair["recordingDefaults"] = json!({"format": "mp4", "codec": "vp8"});
        assert_eq!(parse_view(&bad_pair), None);
    }

    #[test]
    fn s019_via_in_words_per_locale() {
        let rec = ArtifactKind::Recordings;
        assert_eq!(
            via_text(Locale::Es, rec, DirVia::Config),
            "Guardada en ajustes"
        );
        assert_eq!(
            via_text(Locale::En, rec, DirVia::Config),
            "Saved in settings"
        );
        assert_eq!(via_text(Locale::Es, rec, DirVia::Default), "Por defecto");
        assert_eq!(
            via_text(Locale::Es, rec, DirVia::Artifacts),
            "Dentro de NAUTAZ_ARTIFACTS"
        );
        assert_eq!(
            via_text(Locale::Es, rec, DirVia::Env),
            "Variable NAUTAZ_RECORDINGS_DIR"
        );
        assert_eq!(
            via_text(Locale::Es, rec, DirVia::Flag),
            "Opción --recordings-dir"
        );
        assert_eq!(
            via_text(Locale::En, ArtifactKind::Screenshots, DirVia::Flag),
            "Option --screenshots-dir"
        );
    }

    #[test]
    fn s019_overridden_saved_folder_names_what_wins() {
        let view = parse_view(&view()).unwrap();
        let rec = view.row(ArtifactKind::Recordings).unwrap();
        let text = override_text(Locale::Es, rec).unwrap();
        assert!(text.contains("NAUTAZ_RECORDINGS_DIR"), "{text}");
        assert_eq!(
            override_text(Locale::Es, view.row(ArtifactKind::Screenshots).unwrap()),
            None
        );
        let mut flag = rec.clone();
        flag.overridden_by = Some(DirVia::Flag);
        assert!(
            override_text(Locale::En, &flag)
                .unwrap()
                .contains("--recordings-dir")
        );
    }

    #[test]
    fn s019_apply_input_trims_and_checks_before_sending() {
        let rec = ArtifactKind::Recordings;
        assert_eq!(apply_input(Locale::Es, rec, "   "), ApplyInput::Empty);
        assert_eq!(
            apply_input(Locale::Es, rec, "Vídeos/nautaz"),
            ApplyInput::Invalid("Escribe una ruta absoluta (empieza por /).".into())
        );
        assert!(matches!(
            apply_input(Locale::Es, rec, "/home/u/../etc"),
            ApplyInput::Invalid(text) if text.contains("..")
        ));
        assert!(matches!(
            apply_input(Locale::En, rec, "/a\u{7}b"),
            ApplyInput::Invalid(text) if text.starts_with("Invalid folder")
        ));
        let ApplyInput::Ready(query) = apply_input(Locale::Es, rec, "  /home/u/Vídeos/nautaz \n")
        else {
            panic!("ready")
        };
        assert_eq!(query.action, ArtifactsAction::SetDirs);
        assert_eq!(query.dirs(), vec![(rec, "/home/u/Vídeos/nautaz")]);
        assert!(query.validate().is_ok());
        let ApplyInput::Ready(query) =
            apply_input(Locale::Es, ArtifactKind::Screenshots, "/home/u/Imágenes")
        else {
            panic!("ready")
        };
        assert_eq!(query.screenshots.as_deref(), Some("/home/u/Imágenes"));
        assert_eq!(query.recordings, None);
    }

    #[test]
    fn s019_reset_and_defaults_queries_are_valid_protocol() {
        let reset = reset_query(ArtifactKind::Recordings);
        assert_eq!(reset.action, ArtifactsAction::Reset);
        assert_eq!(reset.reset_kinds(), vec![ArtifactKind::Recordings]);
        assert!(reset.validate().is_ok());
        assert!(dirs_query().validate().is_ok());
        let builtin = defaults_query(RecordDefaults::default());
        assert_eq!(builtin.reset, Some(true));
        assert_eq!(
            (builtin.format.clone(), builtin.codec.clone()),
            (None, None)
        );
        assert!(builtin.validate().is_ok());
        let mp4 = defaults_query(RecordDefaults {
            format: RecordFormat::Mp4,
            codec: RecordCodec::Vp9,
        });
        assert_eq!(
            serde_json::to_value(&mp4).unwrap(),
            json!({"action": "setDefaults", "format": "mp4", "codec": "vp9"})
        );
        assert!(mp4.validate().is_ok());
    }

    #[test]
    fn s019_format_options_disable_h264_without_ffmpeg() {
        let ids = |options: &[FormatOption]| {
            options
                .iter()
                .map(|o| (o.id.clone(), o.enabled))
                .collect::<Vec<_>>()
        };
        let missing = format_options(
            Locale::Es,
            &Ffmpeg::Unavailable("ffmpeg not found in PATH".into()),
        );
        assert_eq!(
            ids(&missing),
            vec![
                ("webm-vp8".into(), true),
                ("webm-vp9".into(), true),
                ("mp4-vp9".into(), true),
                ("mp4-h264".into(), false),
            ]
        );
        assert_eq!(
            missing.iter().map(|o| o.label.as_str()).collect::<Vec<_>>(),
            ["WebM VP8", "WebM VP9", "MP4 VP9", "MP4 H.264"]
        );
        assert!(missing[0].builtin && !missing[1].builtin);
        assert_eq!(
            missing[0].subtitle,
            "Predeterminado · codificado por Nautaz"
        );
        let reason = missing[3].reason.as_deref().unwrap();
        assert!(reason.contains("ffmpeg not found in PATH"), "{reason}");
        assert_eq!(missing[3].subtitle, reason);
        let checking = format_options(Locale::En, &Ffmpeg::Unknown);
        assert!(!checking[3].enabled);
        assert_eq!(checking[3].reason.as_deref(), Some("Checking ffmpeg…"));
        let ready = format_options(Locale::Es, &Ffmpeg::Available);
        assert!(ready.iter().all(|o| o.enabled && o.reason.is_none()));
        assert_eq!(ready[3].subtitle, "Usa el ffmpeg del sistema");
    }

    #[test]
    fn s019_ffmpeg_from_capabilities() {
        assert_eq!(
            ffmpeg_from_capabilities(
                &json!({"recording": {"ffmpeg": {"available": true, "reason": null}}})
            ),
            Ffmpeg::Available
        );
        assert_eq!(
            ffmpeg_from_capabilities(
                &json!({"recording": {"ffmpeg": {"available": false, "reason": "no libx264"}}})
            ),
            Ffmpeg::Unavailable("no libx264".into())
        );
        assert!(matches!(
            ffmpeg_from_capabilities(&json!({})),
            Ffmpeg::Unavailable(_)
        ));
    }

    #[test]
    fn s019_long_paths_keep_start_and_end() {
        assert_eq!(ellipsize_middle("/home/u/Vídeos", 46), "/home/u/Vídeos");
        let long = "/home/usuario/Documentos/Proyectos/Personal/grabaciones/nautaz/2026";
        let short = ellipsize_middle(long, 30);
        assert_eq!(short.chars().count(), 30);
        assert!(short.starts_with("/home/usuario"), "{short}");
        assert!(short.ends_with("nautaz/2026"), "{short}");
        assert_eq!(short.matches('…').count(), 1);
        // Multibyte characters are never split.
        let accents = "/ñññññññññññññññññññññññññññññññññññññ/Vídeos";
        assert_eq!(ellipsize_middle(accents, 20).chars().count(), 20);
    }

    #[test]
    fn s019_errors_in_words_and_open_argv() {
        let refused = CommandError::new(
            "ARTIFACT_DIR_REFUSED",
            "recordings folder /etc/x is a system folder",
        );
        let text = error_text(Locale::Es, &refused);
        assert!(
            text.starts_with("Nautaz no guarda en esa carpeta"),
            "{text}"
        );
        assert!(text.contains("/etc/x"), "{text}");
        let unwritable = CommandError::new("ARTIFACT_DIR_UNWRITABLE", "x");
        assert!(error_text(Locale::En, &unwritable).starts_with("Cannot write"));
        assert_eq!(
            open_folder_argv("/home/u/Vídeos; rm -rf ~"),
            vec!["xdg-open".to_owned(), "/home/u/Vídeos; rm -rf ~".to_owned()]
        );
        assert_eq!(
            kind_label(Locale::Es, ArtifactKind::Recordings),
            "Grabaciones"
        );
        assert_eq!(
            kind_label(Locale::En, ArtifactKind::Screenshots),
            "Screenshots"
        );
    }
}
