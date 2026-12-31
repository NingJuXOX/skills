use std::collections::BTreeSet;

use image::imageops::FilterType;
use win_ui_pilot_protocol::{DiffOptions, DiffReport, FilmstripReport};

use crate::{diff::pixel_delta, RgbaFrame, VisionError};

const SLATE: [u8; 4] = [24, 26, 32, 255];
const PADDING: [u8; 4] = [20, 23, 31, 255];
const AMBER: [u8; 4] = [245, 158, 11, 255];
const CYAN: [u8; 4] = [34, 211, 238, 255];

fn canvas(width: u32, height: u32, color: [u8; 4]) -> Result<RgbaFrame, VisionError> {
    let len = (width as usize)
        .checked_mul(height as usize)
        .and_then(|n| n.checked_mul(4))
        .ok_or_else(|| VisionError::InvalidBuffer("canvas dimensions overflow".into()))?;
    let mut data = Vec::new();
    data.try_reserve_exact(len)
        .map_err(|e| VisionError::InvalidBuffer(e.to_string()))?;
    data.resize(len, 0);
    for pixel in data.as_chunks_mut::<4>().0 {
        pixel.copy_from_slice(&color);
    }
    Ok(RgbaFrame { width, height, data })
}

fn put(frame: &mut RgbaFrame, x: u32, y: u32, color: [u8; 4]) {
    if x < frame.width && y < frame.height {
        let offset = (y as usize * frame.width as usize + x as usize) * 4;
        frame.data[offset..offset + 4].copy_from_slice(&color);
    }
}

fn blit(target: &mut RgbaFrame, source: &RgbaFrame, left: u32, top: u32) {
    for y in 0..source.height.min(target.height.saturating_sub(top)) {
        for x in 0..source.width.min(target.width.saturating_sub(left)) {
            if let Some(pixel) = source.pixel(x, y) {
                put(target, left + x, top + y, pixel);
            }
        }
    }
}

fn border(frame: &mut RgbaFrame, x: u32, y: u32, w: u32, h: u32, color: [u8; 4]) {
    let right = x.saturating_add(w);
    let bottom = y.saturating_add(h);
    for py in y..bottom.min(frame.height) {
        // Draw strips rather than scanning the interior of large regions.
        if py.saturating_sub(y) < 2 || bottom.saturating_sub(py) <= 2 {
            for px in x..right.min(frame.width) {
                put(frame, px, py, color);
            }
        } else {
            for px in x..x.saturating_add(2).min(right).min(frame.width) {
                put(frame, px, py, color);
            }
            for px in right.saturating_sub(2).max(x)..right.min(frame.width) {
                put(frame, px, py, color);
            }
        }
    }
}

pub fn render_diff_overlay(baseline: &RgbaFrame, current: &RgbaFrame, report: &DiffReport, opts: &DiffOptions) -> RgbaFrame {
    let width = baseline.width.max(current.width);
    let height = baseline.height.max(current.height);
    let mut output = canvas(width, height, SLATE).expect("diff canvas allocation");
    for y in 0..height {
        for x in 0..width {
            let background = if let Some(pixel) = current.pixel(x, y) {
                let luma = (u32::from(pixel[0]) * 54 + u32::from(pixel[1]) * 183 + u32::from(pixel[2]) * 19) / 256;
                let gray = (luma * 45 / 100) as u8;
                [gray, gray, gray, 255]
            } else {
                let gray = if (x / 8 + y / 8) % 2 == 0 { 24 } else { 38 };
                [gray, gray, gray, 255]
            };
            let (delta, missing) = pixel_delta(baseline, current, x, y);
            let changed = missing || delta.iter().any(|&d| d > opts.channel_tolerance);
            put(&mut output, x, y, if changed { [255, 45, 110, 255] } else { background });
        }
    }
    for (index, region) in report.changed_regions.iter().enumerate() {
        border(&mut output, region.x, region.y, region.w, region.h, if index % 2 == 0 { AMBER } else { CYAN });
    }
    output
}

pub fn render_triptych(baseline: &RgbaFrame, current: &RgbaFrame, diff_overlay: &RgbaFrame) -> RgbaFrame {
    let width = baseline
        .width
        .checked_add(current.width)
        .and_then(|w| w.checked_add(diff_overlay.width))
        .and_then(|w| w.checked_add(4))
        .expect("triptych width overflow");
    let height = baseline.height.max(current.height).max(diff_overlay.height);
    let mut output = canvas(width, height, SLATE).expect("triptych canvas allocation");
    let current_x = baseline.width + 2;
    let overlay_x = current_x + current.width + 2;
    blit(&mut output, baseline, 0, 0);
    blit(&mut output, current, current_x, 0);
    blit(&mut output, diff_overlay, overlay_x, 0);
    for x in [
        baseline.width,
        baseline.width + 1,
        current_x + current.width,
        current_x + current.width + 1,
    ] {
        for y in 0..height {
            put(&mut output, x, y, [58, 64, 80, 255]);
        }
    }
    output
}

/// Hard budgets prefer endpoints, then semantic events, then local motion peaks.
pub(crate) fn representative_indices(frames: &[(u64, RgbaFrame)], report: &FilmstripReport, max_tiles: usize) -> Vec<usize> {
    if frames.is_empty() {
        return Vec::new();
    }
    let budget = max_tiles.max(1).min(frames.len());
    let mut selected = BTreeSet::new();
    let mut add = |index: usize| {
        if selected.len() < budget && index < frames.len() {
            selected.insert(index);
        }
    };
    add(0);
    add(frames.len() - 1);
    if let Some(t) = report.first_change_ms {
        // The report stores timestamps; deltas disambiguate duplicate timestamps.
        if let Some(delta) = report.frame_deltas.iter().find(|d| d.t_ms == t) {
            add(delta.frame_index);
        } else if let Some(index) = frames.iter().position(|f| f.0 == t) {
            add(index);
        }
    }
    for window in &report.freeze_windows {
        add(window.start_frame);
        add(window.end_frame);
    }
    if let Some(t) = report.settle_ms {
        if let Some(delta) = report.frame_deltas.iter().rfind(|d| d.t_ms == t) {
            add(delta.frame_index);
        }
    }
    let mut peaks: Vec<_> = report
        .frame_deltas
        .iter()
        .enumerate()
        .filter_map(|(i, delta)| {
            let before = i.checked_sub(1).map_or(0.0, |j| report.frame_deltas[j].diff_ratio);
            let after = report.frame_deltas.get(i + 1).map_or(0.0, |d| d.diff_ratio);
            (delta.diff_ratio > 0.0
                && delta.diff_ratio >= before
                && delta.diff_ratio >= after
                && (delta.diff_ratio > before || delta.diff_ratio > after))
                .then_some(delta)
        })
        .collect();
    peaks.sort_by(|a, b| {
        b.diff_ratio
            .total_cmp(&a.diff_ratio)
            .then(b.mean_abs_diff.total_cmp(&a.mean_abs_diff))
            .then(a.frame_index.cmp(&b.frame_index))
    });
    for peak in peaks {
        add(peak.frame_index);
    }
    // Prefer evenly distributed fill before subdividing remaining gaps.
    for slot in 0..budget {
        let index = ((slot as u128 * (frames.len() - 1) as u128) / budget.saturating_sub(1).max(1) as u128) as usize;
        if selected.len() < budget {
            selected.insert(index);
        }
    }
    while selected.len() < budget {
        let sorted: Vec<_> = selected.iter().copied().collect();
        let gap = sorted
            .windows(2)
            .max_by_key(|pair| pair[1] - pair[0])
            .expect("endpoints selected");
        selected.insert(gap[0] + (gap[1] - gap[0]) / 2);
    }
    selected.into_iter().collect()
}

fn thumbnail(frame: &RgbaFrame, max_width: u32) -> Result<RgbaFrame, VisionError> {
    frame.validate()?;
    if frame.width == 0 || frame.height == 0 {
        return canvas(1, 1, SLATE);
    }
    if frame.width <= max_width {
        return Ok(frame.clone());
    }
    let height =
        ((u64::from(frame.height) * u64::from(max_width) + u64::from(frame.width) / 2) / u64::from(frame.width)).max(1) as u32;
    let source = image::RgbaImage::from_raw(frame.width, frame.height, frame.data.clone())
        .ok_or_else(|| VisionError::InvalidBuffer("invalid thumbnail source".into()))?;
    let scaled = image::imageops::resize(&source, max_width, height, FilterType::Triangle);
    RgbaFrame::new(scaled.width(), scaled.height(), scaled.into_raw())
}

pub fn render_contact_sheet(
    frames: &[(u64, RgbaFrame)],
    report: &FilmstripReport,
    max_tiles: usize,
    tile_max_width: u32,
) -> Result<RgbaFrame, VisionError> {
    if frames.is_empty() {
        return Err(VisionError::InvalidBuffer("empty filmstrip".into()));
    }
    let indices = representative_indices(frames, report, max_tiles);
    let tiles: Vec<_> = indices
        .iter()
        .map(|&i| thumbnail(&frames[i].1, tile_max_width.max(32)))
        .collect::<Result<_, _>>()?;
    let rows = if tiles.len() <= 4 { 1 } else { 2 };
    let columns = u32::try_from(tiles.len().div_ceil(rows as usize))
        .map_err(|_| VisionError::InvalidBuffer("too many contact sheet tiles".into()))?;
    let invalid_size = || VisionError::InvalidBuffer("contact sheet dimensions overflow".into());
    let tile_width = tiles
        .iter()
        .map(|t| t.width)
        .max()
        .unwrap_or(1)
        .checked_add(4)
        .ok_or_else(invalid_size)?;
    let tile_height = tiles
        .iter()
        .map(|t| t.height)
        .max()
        .unwrap_or(1)
        .checked_add(4)
        .ok_or_else(invalid_size)?;
    let width = tile_width
        .checked_add(6)
        .and_then(|w| w.checked_mul(columns))
        .and_then(|w| w.checked_add(6))
        .ok_or_else(invalid_size)?;
    let height = tile_height
        .checked_add(6)
        .and_then(|h| h.checked_mul(rows))
        .and_then(|h| h.checked_add(6))
        .ok_or_else(invalid_size)?;
    let mut output = canvas(width, height, PADDING)?;
    for (slot, (&index, tile)) in indices.iter().zip(&tiles).enumerate() {
        let x = 6 + (slot as u32 % columns) * (tile_width + 6);
        let y = 6 + (slot as u32 / columns) * (tile_height + 6);
        let frozen = report
            .freeze_windows
            .iter()
            .any(|w| (w.start_frame..=w.end_frame).contains(&index));
        border(&mut output, x, y, tile.width + 4, tile.height + 4, if frozen { AMBER } else { [51, 65, 85, 255] });
        blit(&mut output, tile, x + 2, y + 2);
    }
    Ok(output)
}
