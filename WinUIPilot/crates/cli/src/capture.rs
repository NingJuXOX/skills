use std::{
    fs,
    path::{Path, PathBuf},
};

use win_ui_pilot_protocol::{DiffOptions, DiffReport, FilmstripConfig, FilmstripOptions, StepResult};
use win_ui_pilot_vision::{self as vision, RgbaFrame};
use win_ui_pilot_win32::{OffScreenHost, RawFrame};

use crate::{args::check_threshold, artifacts::safe_id, Result};

fn rgba(raw: RawFrame) -> Result<RgbaFrame> {
    Ok(RgbaFrame::new(raw.width, raw.height, raw.rgba)?)
}

fn load(path: &Path) -> Result<RgbaFrame> {
    vision::load_png(path).map_err(|e| format!("loading {}: {e}", path.display()).into())
}

fn save(path: &Path, frame: &RgbaFrame) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    vision::save_png(path, frame).map_err(|e| format!("saving {}: {e}", path.display()).into())
}

pub fn diff(
    baseline: &Path,
    current: &Path,
    overlay: Option<&Path>,
    triptych: Option<&Path>,
    opts: &DiffOptions,
) -> Result<DiffReport> {
    let baseline = load(baseline)?;
    let current = load(current)?;
    let report = vision::diff_frames(&baseline, &current, opts);
    render_diff(&baseline, &current, &report, opts, overlay, triptych)?;
    Ok(report)
}

fn render_diff(
    baseline: &RgbaFrame,
    current: &RgbaFrame,
    report: &DiffReport,
    opts: &DiffOptions,
    overlay: Option<&Path>,
    triptych: Option<&Path>,
) -> Result<()> {
    if overlay.is_some() || triptych.is_some() {
        let image = vision::render_diff_overlay(baseline, current, report, opts);
        if let Some(path) = overlay {
            save(path, &image)?;
        }
        if let Some(path) = triptych {
            save(path, &vision::render_triptych(baseline, current, &image))?;
        }
    }
    Ok(())
}

fn snap_status(blank: bool, missing: bool, ratio: f64, threshold: f64) -> &'static str {
    if blank {
        "blank"
    } else if missing {
        "missing_baseline"
    } else if ratio > threshold {
        "diff"
    } else {
        "pass"
    }
}

pub fn snap(
    host: &OffScreenHost,
    out: &Path,
    baseline: Option<&Path>,
    threshold: Option<f64>,
    opts: &DiffOptions,
    result: &mut StepResult,
) -> Result<(u32, u32)> {
    let threshold = check_threshold(threshold.unwrap_or(0.001))?;
    let frame = rgba(host.capture_frame()?)?;
    save(out, &frame)?;
    result.screenshot_path = Some(out.display().to_string());
    let blank = vision::check_blank(&frame);
    let is_blank = blank.is_blank;
    result.blank = Some(blank);

    let mut missing = false;
    let mut ratio = 0.0;
    if let Some(path) = baseline {
        result.baseline_path = Some(path.display().to_string());
        if path.try_exists()? {
            let reference = load(path)?;
            let diff = vision::diff_frames(&reference, &frame, opts);
            ratio = diff.diff_ratio;
            if diff.diff_pixels > 0 {
                let overlay = out.with_extension("diff.png");
                let triptych = out.with_extension("triptych.png");
                render_diff(&reference, &frame, &diff, opts, Some(&overlay), Some(&triptych))?;
                result.diff_overlay_path = Some(overlay.display().to_string());
                result.triptych_path = Some(triptych.display().to_string());
            }
            result.diff = Some(diff);
        } else {
            missing = true;
        }
    }
    result.status = snap_status(is_blank, missing, ratio, threshold).into();
    Ok((frame.width, frame.height))
}

pub fn filmstrip_path(config: &FilmstripConfig, dir: &Path, id: &str, out: Option<PathBuf>) -> Result<PathBuf> {
    if config.interval_ms == 0 {
        return Err("filmstrip interval_ms must be positive".into());
    }
    let path = out.unwrap_or_else(|| format!("{}.filmstrip.png", safe_id(id)).into());
    Ok(dir.join(path))
}

pub fn filmstrip(
    host: &OffScreenHost,
    config: &FilmstripConfig,
    out: &Path,
    hitch_ms: Option<u64>,
    tolerance: u8,
    result: &mut StepResult,
) -> Result<()> {
    let frames = host
        .capture_filmstrip(config.duration_ms, config.interval_ms)?
        .into_iter()
        .map(|(time, raw)| Ok((time, rgba(raw)?)))
        .collect::<Result<Vec<_>>>()?;
    let opts = FilmstripOptions {
        hitch_threshold_ms: hitch_ms.unwrap_or(config.hitch_threshold_ms),
        channel_tolerance: tolerance,
        ..FilmstripOptions::default()
    };
    let report = vision::analyze_filmstrip(&frames, &opts);
    let sheet = vision::render_contact_sheet(&frames, &report, config.max_tiles, config.tile_max_width)?;
    save(out, &sheet)?;
    result.status = if report.has_hitch { "hitch" } else { "pass" }.into();
    result.filmstrip = Some(report);
    result.contact_sheet_path = Some(out.display().to_string());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filmstrip_preparation_checks_interval_and_sanitizes_id() {
        let dir = Path::new("run");
        let mut config = FilmstripConfig::default();
        assert_eq!(filmstrip_path(&config, dir, "../click", None).unwrap(), dir.join("___click.filmstrip.png"));
        config.interval_ms = 0;
        assert!(filmstrip_path(&config, dir, "a", None).is_err());
    }

    #[test]
    fn blank_precedes_missing_and_diff_and_threshold_is_strict() {
        assert_eq!(snap_status(true, true, 0.0, 0.001), "blank");
        assert_eq!(snap_status(true, false, 1.0, 0.001), "blank");
        assert_eq!(snap_status(false, true, 0.0, 0.001), "missing_baseline");
        assert_eq!(snap_status(false, false, 0.001, 0.001), "pass");
        assert_eq!(snap_status(false, false, 0.002, 0.001), "diff");
    }

    #[test]
    fn raw_frames_are_checked_without_changing_channels() {
        let raw = |rgba| RawFrame { width: 1, height: 1, rgba };
        assert_eq!(rgba(raw(vec![1, 2, 3, 4])).unwrap().data, [1, 2, 3, 4]);
        assert!(rgba(raw(vec![1, 2, 3])).is_err());
    }
}
