//! PNG captures and the visual assertion of `expect` (specs 023, 029), the same for every
//! engine: which baseline applies, when it is refused, the retry loop and the files a failure
//! leaves. The engine only supplies pixels ([`VisualPage`]).

use crate::artifact_dirs;
use crate::retention::{DIFFS_SUBDIR, create_private_dir};
use nautaz_protocol::{
    ArtifactKind, Assertion, BaselineMeta, CaptureImage, CommandError, DiffOptions,
    EXPECT_DEFAULT_THRESHOLD, EngineIdentity, EngineName, ExpectOutcome, ExpectQuery, MaskArea,
    PixelRect, VisualCheck, check_baseline_engine, compare_images_with, environment_mismatch,
    expect_failure, expect_success, render_diff_image_with, screenshot_mode, unix_time_ms,
    visual_outcome,
};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Spec 016: the encoding runs off the UI thread when the command is a desktop task.
pub fn write_png(image: &CaptureImage, path: &Path) -> Result<(), CommandError> {
    crate::cooperative::offload(|| {
        let file = std::fs::File::create(path).map_err(|error| error.to_string())?;
        let mut encoder = png::Encoder::new(file, image.width, image.height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder
            .write_header()
            .map_err(|error| error.to_string())?
            .write_image_data(&image.rgba)
            .map_err(|error| error.to_string())?;
        Ok(())
    })
}

/// A capture in the effective screenshots folder (spec 019: flag > env > saved > base).
pub fn write_capture_png(image: &CaptureImage) -> Result<PathBuf, CommandError> {
    let dir = artifact_dirs::dir(ArtifactKind::Screenshots);
    create_private_dir(&dir).map_err(|error| error.to_string())?;
    let path = dir.join(format!("{}.png", uuid::Uuid::new_v4()));
    write_png(image, &path)?;
    Ok(path)
}

fn private_file(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
    }
    #[cfg(not(unix))]
    let _ = path;
}

pub fn read_png(path: &Path) -> Result<CaptureImage, CommandError> {
    crate::cooperative::offload(|| {
        let failed = |error: &dyn std::fmt::Display| {
            CommandError::new(
                "EXPECT_BASELINE_INVALID",
                format!("baseline {} is not a readable PNG: {error}", path.display()),
            )
        };
        let file = std::fs::File::open(path).map_err(|error| failed(&error))?;
        let mut decoder = png::Decoder::new(std::io::BufReader::new(file));
        decoder.set_transformations(png::Transformations::normalize_to_color8());
        let mut reader = decoder.read_info().map_err(|error| failed(&error))?;
        let mut buffer = vec![
            0;
            reader
                .output_buffer_size()
                .ok_or_else(|| failed(&"image too large"))?
        ];
        let info = reader
            .next_frame(&mut buffer)
            .map_err(|error| failed(&error))?;
        buffer.truncate(info.buffer_size());
        let rgba: Vec<u8> = match info.color_type {
            png::ColorType::Rgba => buffer,
            png::ColorType::Rgb => buffer
                .as_chunks::<3>()
                .0
                .iter()
                .flat_map(|p| [p[0], p[1], p[2], 255])
                .collect(),
            png::ColorType::GrayscaleAlpha => buffer
                .as_chunks::<2>()
                .0
                .iter()
                .flat_map(|p| [p[0], p[0], p[0], p[1]])
                .collect(),
            png::ColorType::Grayscale => buffer.iter().flat_map(|&g| [g, g, g, 255]).collect(),
            other => return Err(failed(&format!("unsupported colour type {other:?}"))),
        };
        CaptureImage::new(info.width, info.height, rgba)
    })
}

pub fn write_private_png(image: &CaptureImage, path: &Path) -> Result<(), CommandError> {
    write_png(image, path)?;
    private_file(path);
    Ok(())
}

/// Spec 029 (P7): the configurable baselines folder (default `<screenshots>/baselines`).
fn baselines_dir() -> PathBuf {
    artifact_dirs::dir(ArtifactKind::Baselines)
}

/// Failed comparisons; pruned by F47 retention (spec 029 R6), unlike the baselines.
pub fn diffs_dir() -> PathBuf {
    artifact_dirs::dir(ArtifactKind::Screenshots).join(DIFFS_SUBDIR)
}

/// What a baseline records of the page it was captured from.
pub struct VisualEnvironment {
    pub dpr: f64,
    pub user_agent: Option<String>,
    /// Already redacted for display.
    pub url: String,
    pub engine: EngineIdentity,
}

/// The page a visual assertion looks at.
pub trait VisualPage {
    fn environment(&self) -> VisualEnvironment;
    fn navigation_id(&self) -> u64;
    /// The area of the assertion and its top-left corner in viewport CSS px.
    fn capture(&mut self) -> Result<(CaptureImage, (i32, i32)), CommandError>;
    fn masks(
        &mut self,
        masks: &[MaskArea],
        origin: (i32, i32),
        size: (u32, u32),
    ) -> Result<Vec<PixelRect>, CommandError>;
    /// Cancelled, or the page is gone.
    fn check(&self) -> Result<(), CommandError>;
    fn pause(&self, duration: Duration);
}

fn elapsed_ms(started: Instant) -> u64 {
    started.elapsed().as_millis() as u64
}

/// Visual assertion: compare a capture with `<screenshots>/baselines/<name>.png`, retrying
/// until it matches or the deadline expires; on failure write the actual and diff PNGs.
pub fn expect_visual(
    page: &mut dyn VisualPage,
    query: &ExpectQuery,
) -> Result<Value, CommandError> {
    let Assertion::Screenshot {
        baseline,
        mode,
        reference,
        clip,
        threshold,
        mask,
        update_baseline,
        ..
    } = &query.assertion
    else {
        unreachable!("visual assertion")
    };
    let started = Instant::now();
    let mode = screenshot_mode(*mode, reference.as_deref(), clip.as_ref());
    let options = DiffOptions {
        threshold: threshold.unwrap_or(EXPECT_DEFAULT_THRESHOLD),
        ignore_antialiasing: query.ignore_antialiasing(),
    };
    let dir = baselines_dir();
    let png_path = dir.join(format!("{baseline}.png"));
    let meta_path = dir.join(format!("{baseline}.json"));
    let environment = page.environment();
    let (dpr, engine) = (environment.dpr, environment.engine);
    if *update_baseline {
        page.check()?;
        let existed = png_path.exists();
        let (image, _) = page.capture()?;
        create_private_dir(&dir).map_err(|error| error.to_string())?;
        write_private_png(&image, &png_path)?;
        let meta = BaselineMeta {
            width: image.width,
            height: image.height,
            dpr,
            mode: mode.as_str().to_string(),
            user_agent: environment.user_agent,
            url: environment.url,
            created_at_ms: unix_time_ms(),
            engine: Some(engine.name.as_str().to_owned()),
            engine_version: Some(engine.version),
        };
        let bytes = serde_json::to_vec_pretty(&meta).map_err(|error| error.to_string())?;
        std::fs::write(&meta_path, bytes).map_err(|error| error.to_string())?;
        private_file(&meta_path);
        return Ok(json!({
            "passed": true,
            "kind": "screenshot",
            "not": false,
            "expected": query.expected_json(false),
            "actual": {"width": image.width, "height": image.height},
            "attempts": 1,
            "elapsedMs": elapsed_ms(started),
            "navigationId": page.navigation_id(),
            "baselineCreated": !existed,
            "baselineUpdated": existed,
            "baselinePath": png_path,
        }));
    }
    if !png_path.exists() {
        return Err(CommandError::new(
            "EXPECT_BASELINE_MISSING",
            format!("baseline {baseline:?} does not exist; create it with updateBaseline:true"),
        )
        .with_details(json!({"baseline": baseline, "path": png_path})));
    }
    let meta: Option<BaselineMeta> = std::fs::read(&meta_path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok());
    let with_path = |mut error: CommandError| {
        if let Some(details) = error.details.as_mut() {
            details["baselinePath"] = json!(png_path);
        }
        error
    };
    match &meta {
        Some(meta) => check_baseline_engine(baseline, meta, engine.name).map_err(with_path)?,
        // Without its sidecar nothing says which engine painted it: only Chromium existed.
        None if engine.name != EngineName::Chromium => {
            return Err(CommandError::new(
                "EXPECT_BASELINE_ENGINE_MISMATCH",
                format!("baseline {baseline:?} does not say which engine captured it"),
            )
            .with_details(json!({"baseline": baseline, "baselinePath": png_path})));
        }
        None => {}
    }
    let expected = read_png(&png_path)?;
    if let Some(meta) = meta.as_ref()
        && environment_mismatch(meta, dpr)
    {
        let outcome = visual_outcome(
            query,
            &VisualCheck::Environment {
                baseline_dpr: meta.dpr,
                current_dpr: dpr,
            },
        );
        return Err(with_path(expect_failure(
            query,
            &outcome,
            1,
            elapsed_ms(started),
            page.navigation_id(),
            None,
        )));
    }
    let timeout = Duration::from_millis(query.timeout_ms());
    let poll = Duration::from_millis(query.effective_poll_ms());
    let mut attempts = 0u32;
    let mut last: Option<(ExpectOutcome, CaptureImage, Vec<PixelRect>)> = None;
    let mut last_probe: Option<String> = None;
    loop {
        page.check()?;
        attempts += 1;
        let captured = page.capture().and_then(|(image, origin)| {
            let size = (image.width, image.height);
            page.masks(mask, origin, size).map(|masks| (image, masks))
        });
        match captured {
            Ok((image, masks)) => {
                let compared = crate::cooperative::offload(|| {
                    compare_images_with(&image, &expected, &options, &masks)
                });
                let outcome = visual_outcome(query, &VisualCheck::Compared(compared));
                if outcome.passed {
                    let mut value = expect_success(
                        query,
                        &outcome,
                        attempts,
                        elapsed_ms(started),
                        page.navigation_id(),
                    );
                    value["baselinePath"] = json!(png_path);
                    return Ok(value);
                }
                last = Some((outcome, image, masks));
            }
            Err(error) if matches!(error.code.as_str(), "PROBE_FAILED" | "NO_FRAME") => {
                last_probe = Some(error.message);
            }
            Err(error) => return Err(error),
        }
        page.check()?;
        let elapsed = started.elapsed();
        if elapsed >= timeout {
            let Some((mut outcome, image, masks)) = last else {
                return Err(CommandError::new(
                    "PROBE_FAILED",
                    format!(
                        "expect could not capture the page in {attempts} attempts: {}",
                        last_probe.unwrap_or_default()
                    ),
                ));
            };
            let diffs = diffs_dir();
            create_private_dir(&diffs).map_err(|error| error.to_string())?;
            let id = uuid::Uuid::new_v4();
            let actual_path = diffs.join(format!("{id}-actual.png"));
            write_private_png(&image, &actual_path)?;
            outcome.actual["actualPath"] = json!(actual_path);
            if (image.width, image.height) == (expected.width, expected.height) {
                let diff = crate::cooperative::offload(|| {
                    render_diff_image_with(&image, &expected, &options, &masks)
                })?;
                let diff_path = diffs.join(format!("{id}-diff.png"));
                write_private_png(&diff, &diff_path)?;
                outcome.actual["diffPath"] = json!(diff_path);
            }
            return Err(with_path(expect_failure(
                query,
                &outcome,
                attempts,
                elapsed_ms(started),
                page.navigation_id(),
                last_probe.as_deref(),
            )));
        }
        page.pause(poll.min(timeout.saturating_sub(elapsed)));
    }
}
