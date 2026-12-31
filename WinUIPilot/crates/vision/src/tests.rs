use std::sync::atomic::{AtomicU64, Ordering};

use win_ui_pilot_protocol::{DiffOptions, FilmstripOptions, FreezeWindow};

use crate::*;

fn solid(w: u32, h: u32, color: [u8; 4]) -> RgbaFrame {
    RgbaFrame::new(w, h, color.repeat(w as usize * h as usize)).unwrap()
}

fn paint(frame: &mut RgbaFrame, x: u32, y: u32, w: u32, h: u32, color: [u8; 4]) {
    for py in y..y + h {
        for px in x..x + w {
            let offset = (py as usize * frame.width as usize + px as usize) * 4;
            frame.data[offset..offset + 4].copy_from_slice(&color);
        }
    }
}

fn approx(actual: f64, expected: f64) {
    assert!((actual - expected).abs() < 1e-10, "{actual} != {expected}");
}

struct TempDir(std::path::PathBuf);

impl TempDir {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "win-ui-pilot-vision-{}-{nonce}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn png_round_trip_creates_parents_and_preserves_alpha() {
    let temp = TempDir::new();
    let path = temp.0.join("nested").join("frame.png");
    let frame = RgbaFrame::new(
        3,
        2,
        vec![
            0, 12, 240, 255, 255, 128, 4, 0, 12, 23, 34, 128, 45, 56, 67, 89, 98, 87, 76, 65, 1, 2, 3, 4,
        ],
    )
    .unwrap();
    save_png(&path, &frame).unwrap();
    let decoded = load_png(&path).unwrap();
    assert_eq!((decoded.width, decoded.height), (3, 2));
    assert_eq!(decoded.data, frame.data);
}

#[test]
fn png_decodes_grayscale_and_rgb_and_rejects_invalid_input() {
    let temp = TempDir::new();
    let gray = temp.0.join("gray.png");
    image::save_buffer_with_format(&gray, &[20, 200], 2, 1, image::ColorType::L8, image::ImageFormat::Png).unwrap();
    assert_eq!(load_png(&gray).unwrap().data, [20, 20, 20, 255, 200, 200, 200, 255]);
    let rgb = temp.0.join("rgb.png");
    image::save_buffer_with_format(&rgb, &[3, 5, 7], 1, 1, image::ColorType::Rgb8, image::ImageFormat::Png).unwrap();
    assert_eq!(load_png(&rgb).unwrap().data, [3, 5, 7, 255]);
    let bad = temp.0.join("bad.png");
    std::fs::write(&bad, b"not a PNG").unwrap();
    assert!(matches!(load_png(&bad), Err(VisionError::Io(_))));
    assert!(matches!(load_png(&temp.0.join("missing.png")), Err(VisionError::Io(_))));
    assert!(matches!(save_png(&temp.0, &solid(1, 1, [0; 4])), Err(VisionError::Io(_))));
}

#[test]
fn validates_public_buffers_before_writing() {
    assert!(matches!(RgbaFrame::new(2, 2, vec![0; 15]), Err(VisionError::InvalidBuffer(_))));
    assert!(matches!(RgbaFrame::new(u32::MAX, u32::MAX, vec![]), Err(VisionError::InvalidBuffer(_))));
    let malformed = RgbaFrame { width: 2, height: 2, data: vec![] };
    let temp = TempDir::new();
    assert!(matches!(save_png(&temp.0.join("bad.png"), &malformed), Err(VisionError::InvalidBuffer(_))));
}

#[test]
fn blank_solid_near_uniform_empty_and_rich_frames() {
    let red = solid(16, 16, [255, 0, 0, 255]);
    let report = check_blank(&red);
    assert!(report.is_blank);
    assert_eq!(report.dominant_rgba, [255, 0, 0, 255]);
    approx(report.stddev, 0.0);
    assert!(check_blank(&solid(0, 0, [0; 4])).is_blank);
    let mut nearly = solid(16, 16, [100, 100, 100, 255]);
    paint(&mut nearly, 1, 1, 1, 1, [102, 99, 101, 255]);
    assert!(check_blank(&nearly).is_blank);
    // A single high-contrast pixel must fail the maximum-deviation guard.
    paint(&mut nearly, 1, 1, 1, 1, [103, 100, 100, 255]);
    assert!(!check_blank(&nearly).is_blank);
    let mut rich = red.clone();
    paint(&mut rich, 8, 0, 8, 16, [0, 255, 128, 0]);
    assert!(!check_blank(&rich).is_blank);
    assert!(check_blank(&rich).stddev > 50.0);
    // Alpha-only variation is visible to both blank detection and diffing.
    let mut alpha = red.clone();
    paint(&mut alpha, 0, 0, 8, 16, [255, 0, 0, 0]);
    assert!(!check_blank(&alpha).is_blank);
}

#[test]
fn identical_and_empty_frames_have_zero_diff() {
    for frame in [solid(9, 7, [22, 44, 66, 255]), solid(0, 0, [0; 4])] {
        let report = diff_frames(&frame, &frame, &DiffOptions::default());
        assert_eq!(report.total_pixels, u64::from(frame.width) * u64::from(frame.height));
        assert_eq!(report.diff_pixels, 0);
        approx(report.diff_ratio, 0.0);
        approx(report.mean_abs_diff, 0.0);
        assert_eq!(report.max_channel_diff, 0);
        assert!(!report.size_mismatch);
        assert!(!report.edge_clip_warning);
        assert!(report.changed_regions.is_empty());
    }
}

#[test]
fn diff_clusters_two_tight_regions_sorted_by_changed_count() {
    let baseline = solid(64, 48, [0, 0, 0, 255]);
    let mut current = baseline.clone();
    paint(&mut current, 5, 6, 3, 2, [255; 4]);
    paint(&mut current, 40, 30, 2, 2, [255; 4]);
    let opts = DiffOptions { cluster_cell_size: 4, ..DiffOptions::default() };
    let report = diff_frames(&baseline, &current, &opts);
    assert_eq!(report.diff_pixels, 10);
    approx(report.diff_ratio, 10.0 / (64.0 * 48.0));
    approx(report.mean_abs_diff, 10.0 * 3.0 * 255.0 / (64.0 * 48.0 * 4.0));
    assert_eq!(report.max_channel_diff, 255);
    assert_eq!(report.changed_regions.len(), 2);
    for (region, expected) in report.changed_regions.iter().zip([(5, 6, 3, 2, 6), (40, 30, 2, 2, 4)]) {
        assert_eq!((region.x, region.y, region.w, region.h, region.diff_pixels), expected);
        approx(region.ratio_in_box, 1.0);
    }
    assert!(!report.edge_clip_warning);
    let capped = diff_frames(&baseline, &current, &DiffOptions { max_regions: 1, ..opts });
    assert_eq!(capped.changed_regions.len(), 1);
    assert_eq!(capped.changed_regions[0].diff_pixels, 6);
    assert_eq!(capped.diff_pixels, 10);
}

#[test]
fn diagonal_cells_are_connected_and_bounds_count_only_changed_pixels() {
    let baseline = solid(20, 20, [0; 4]);
    let mut current = baseline.clone();
    paint(&mut current, 3, 3, 1, 1, [255; 4]);
    paint(&mut current, 4, 4, 1, 1, [255; 4]);
    let report = diff_frames(&baseline, &current, &DiffOptions { cluster_cell_size: 4, ..DiffOptions::default() });
    assert_eq!(report.changed_regions.len(), 1);
    let region = &report.changed_regions[0];
    assert_eq!((region.x, region.y, region.w, region.h, region.diff_pixels), (3, 3, 2, 2, 2));
    approx(region.ratio_in_box, 0.5);
    let zero_cell = diff_frames(&baseline, &current, &DiffOptions { cluster_cell_size: 0, ..DiffOptions::default() });
    assert_eq!(zero_cell.changed_regions.len(), 1);
}

#[test]
fn tolerance_is_strict_and_statistics_include_subthreshold_deltas() {
    let baseline = solid(2, 1, [10; 4]);
    let current = RgbaFrame::new(2, 1, vec![14, 10, 10, 10, 10, 10, 10, 15]).unwrap();
    let report = diff_frames(&baseline, &current, &DiffOptions::default());
    assert_eq!(report.diff_pixels, 1);
    assert_eq!(report.max_channel_diff, 5);
    approx(report.mean_abs_diff, 9.0 / 8.0);
    approx(report.diff_ratio, 0.5);
}

#[test]
fn mismatched_sizes_compare_the_entire_union_even_when_both_pixels_are_missing() {
    let baseline = solid(3, 1, [7; 4]);
    let current = solid(1, 3, [7; 4]);
    let report = diff_frames(&baseline, &current, &DiffOptions { channel_tolerance: 255, ..DiffOptions::default() });
    assert_eq!(report.baseline_size, (3, 1));
    assert_eq!(report.current_size, (1, 3));
    assert!(report.size_mismatch);
    assert!(report.edge_clip_warning);
    assert_eq!(report.total_pixels, 9);
    assert_eq!(report.diff_pixels, 8);
    approx(report.diff_ratio, 8.0 / 9.0);
    approx(report.mean_abs_diff, 8.0 * 255.0 / 9.0);
    assert_eq!(report.max_channel_diff, 255);
    let empty = diff_frames(&solid(0, 0, [0; 4]), &solid(1, 1, [0; 4]), &DiffOptions::default());
    assert_eq!(empty.diff_pixels, 1);
    approx(empty.mean_abs_diff, 255.0);
}

#[test]
fn edge_clip_threshold_uses_current_two_pixel_border_even_without_regions() {
    let baseline = solid(40, 40, [0; 4]);
    let opts = DiffOptions { max_regions: 0, ..DiffOptions::default() };
    let mut current = baseline.clone();
    paint(&mut current, 10, 10, 17, 1, [255; 4]);
    paint(&mut current, 0, 10, 2, 1, [255; 4]);
    paint(&mut current, 1, 11, 1, 1, [255; 4]);
    let report = diff_frames(&baseline, &current, &opts);
    assert_eq!(report.diff_pixels, 20);
    assert!(report.edge_clip_warning); // exactly 3/20 = 15%
    assert!(report.changed_regions.is_empty());
    paint(&mut current, 1, 11, 1, 1, [0; 4]);
    assert!(!diff_frames(&baseline, &current, &opts).edge_clip_warning);
    let small = solid(32, 32, [0; 4]);
    let mut small_changed = small.clone();
    paint(&mut small_changed, 0, 0, 1, 1, [255; 4]);
    assert!(!diff_frames(&small, &small_changed, &opts).edge_clip_warning);
}

#[test]
fn diff_overlay_has_vivid_changes_dim_background_and_crisp_borders() {
    let baseline = solid(20, 16, [200, 100, 50, 255]);
    let mut current = baseline.clone();
    paint(&mut current, 5, 4, 8, 8, [255; 4]);
    let opts = DiffOptions::default();
    let report = diff_frames(&baseline, &current, &opts);
    let overlay = render_diff_overlay(&baseline, &current, &report, &opts);
    assert_eq!((overlay.width, overlay.height), (20, 16));
    assert!(!check_blank(&overlay).is_blank);
    assert_eq!(overlay.pixel(8, 7), Some([255, 45, 110, 255]));
    assert_eq!(overlay.pixel(5, 4), Some([245, 158, 11, 255]));
    assert_eq!(overlay.pixel(6, 7), Some([245, 158, 11, 255]));
    let gray = overlay.pixel(0, 0).unwrap();
    assert_eq!(gray[0], gray[1]);
    assert_eq!(gray[1], gray[2]);
    assert!(gray[0] < 100);
    let triptych = render_triptych(&baseline, &current, &overlay);
    assert_eq!((triptych.width, triptych.height), (64, 16));
    assert!(!check_blank(&triptych).is_blank);
}

#[test]
fn mismatched_rendering_uses_union_dimensions_and_top_left_slate_padding() {
    let baseline = solid(4, 2, [10, 20, 30, 255]);
    let current = solid(2, 4, [40, 50, 60, 255]);
    let opts = DiffOptions { max_regions: 0, ..DiffOptions::default() };
    let report = diff_frames(&baseline, &current, &opts);
    let overlay = render_diff_overlay(&baseline, &current, &report, &opts);
    assert_eq!((overlay.width, overlay.height), (4, 4));
    assert_eq!(overlay.pixel(3, 3), Some([255, 45, 110, 255]));
    let triptych = render_triptych(&baseline, &current, &overlay);
    assert_eq!((triptych.width, triptych.height), (14, 4));
    assert_eq!(triptych.pixel(0, 0), baseline.pixel(0, 0));
    assert_eq!(triptych.pixel(0, 3), Some([24, 26, 32, 255]));
    for x in [4, 5, 8, 9] {
        assert_eq!(triptych.pixel(x, 3), Some([58, 64, 80, 255]));
    }
    assert_eq!(triptych.pixel(6, 0), current.pixel(0, 0));
    assert_eq!(triptych.pixel(10, 0), overlay.pixel(0, 0));
}

fn animation(samples: &[(u64, u8)]) -> Vec<(u64, RgbaFrame)> {
    samples
        .iter()
        .map(|&(t, value)| (t, solid(8, 8, [value, value, value, 255])))
        .collect()
}

#[test]
fn empty_single_and_static_filmstrips() {
    for frames in [vec![], animation(&[(200, 0)]), animation(&[(200, 0), (240, 0), (400, 0)])] {
        let report = analyze_filmstrip(&frames, &FilmstripOptions::default());
        assert!(report.is_static);
        assert_eq!(report.frame_count, frames.len());
        assert_eq!(report.frame_deltas.len(), frames.len().saturating_sub(1));
        assert_eq!(report.first_change_ms, None);
        assert_eq!(report.settle_ms, None);
        assert!(!report.has_hitch);
        assert_eq!(report.max_freeze_ms, 0);
        assert!(report.freeze_windows.is_empty());
        assert!(report.frame_deltas.iter().all(|d| d.diff_ratio == 0.0));
    }
    let frames = animation(&[(200, 0), (240, 0), (400, 0)]);
    assert_eq!(analyze_filmstrip(&frames, &FilmstripOptions::default()).duration_ms, 200);
}

#[test]
fn smooth_animation_has_exact_deltas_and_no_hitch() {
    let frames = animation(&[(100, 0), (120, 20), (140, 40), (160, 60), (180, 80)]);
    let report = analyze_filmstrip(&frames, &FilmstripOptions::default());
    assert!(!report.is_static);
    assert!(!report.has_hitch);
    assert_eq!(report.duration_ms, 80);
    assert_eq!(report.first_change_ms, Some(120));
    assert_eq!(report.settle_ms, Some(180));
    assert_eq!(report.max_freeze_ms, 0);
    for (i, delta) in report.frame_deltas.iter().enumerate() {
        assert_eq!(delta.frame_index, i + 1);
        assert_eq!(delta.t_ms, 120 + i as u64 * 20);
        approx(delta.diff_ratio, 1.0);
        approx(delta.mean_abs_diff, 15.0);
    }
}

fn hitch_frames() -> Vec<(u64, RgbaFrame)> {
    animation(&[
        (0, 0),
        (20, 0),
        (40, 20),
        (60, 40),
        (80, 40),
        (100, 40),
        (120, 40),
        (140, 40),
        (160, 40),
        (180, 40),
        (200, 60),
        (220, 80),
        (240, 80),
        (400, 80),
        (500, 80),
    ])
}

#[test]
fn mid_animation_freeze_is_exactly_120ms_and_excludes_leading_trailing_stillness() {
    let report = analyze_filmstrip(&hitch_frames(), &FilmstripOptions::default());
    assert!(!report.is_static);
    assert!(report.has_hitch);
    assert_eq!(report.first_change_ms, Some(40));
    assert_eq!(report.settle_ms, Some(220));
    assert_eq!(report.duration_ms, 500);
    assert_eq!(report.max_freeze_ms, 120);
    assert_eq!(report.freeze_windows.len(), 1);
    let freeze = &report.freeze_windows[0];
    assert_eq!((freeze.start_ms, freeze.end_ms, freeze.duration_ms, freeze.start_frame, freeze.end_frame), (60, 180, 120, 3, 9));
    let threshold = FilmstripOptions { hitch_threshold_ms: 120, ..FilmstripOptions::default() };
    assert!(analyze_filmstrip(&hitch_frames(), &threshold).has_hitch);
    assert!(!analyze_filmstrip(&hitch_frames(), &FilmstripOptions { hitch_threshold_ms: 121, ..threshold }).has_hitch);
}

#[test]
fn irregular_timestamps_multiple_freezes_and_motion_threshold() {
    let frames = animation(&[(0, 0), (10, 10), (70, 10), (90, 20), (190, 20), (200, 30)]);
    let report = analyze_filmstrip(&frames, &FilmstripOptions::default());
    assert_eq!(report.freeze_windows.len(), 2);
    assert_eq!(report.freeze_windows.iter().map(|w| w.duration_ms).collect::<Vec<_>>(), [60, 100]);
    assert_eq!(report.max_freeze_ms, 100);
    let baseline = solid(10, 10, [0; 4]);
    let mut changed = baseline.clone();
    paint(&mut changed, 5, 5, 1, 1, [255; 4]);
    let frames = [(0, baseline), (20, changed)];
    let opts = FilmstripOptions { motion_diff_ratio: 0.01, ..FilmstripOptions::default() };
    assert!(!analyze_filmstrip(&frames, &opts).is_static);
    assert!(analyze_filmstrip(&frames, &FilmstripOptions { motion_diff_ratio: 0.02, ..opts }).is_static);
}

#[test]
fn contact_sheet_one_frame_has_exact_padding_border_and_thumbnail_dimensions() {
    let frames = vec![(0, solid(80, 40, [220, 120, 20, 255]))];
    let report = analyze_filmstrip(&frames, &FilmstripOptions::default());
    let sheet = render_contact_sheet(&frames, &report, 0, 0).unwrap();
    assert_eq!((sheet.width, sheet.height), (48, 32)); // 32x16 tile + 4 border + 12 padding
    assert_eq!(sheet.pixel(0, 0), Some([20, 23, 31, 255]));
    assert_eq!(sheet.pixel(6, 6), Some([51, 65, 85, 255]));
    assert_eq!(sheet.pixel(7, 10), Some([51, 65, 85, 255]));
    assert_eq!(sheet.pixel(8, 8), Some([220, 120, 20, 255]));
    assert!(!check_blank(&sheet).is_blank);
    sheet.validate().unwrap();
}

#[test]
fn contact_sheet_fifteen_frames_covers_events_and_uses_two_rows() {
    let frames = hitch_frames();
    assert_eq!(frames.len(), 15);
    let report = analyze_filmstrip(&frames, &FilmstripOptions::default());
    let indices = render::representative_indices(&frames, &report, 8);
    assert_eq!(indices.len(), 8);
    assert!(indices.windows(2).all(|w| w[0] < w[1]));
    for event in [0, 14, 2, 3, 9, 11] {
        assert!(indices.contains(&event), "missing event {event}: {indices:?}");
    }
    let sheet = render_contact_sheet(&frames, &report, 8, 32).unwrap();
    assert_eq!((sheet.width, sheet.height), (78, 42));
    for (slot, index) in indices.iter().enumerate() {
        let expected = if (3..=9).contains(index) {
            [245, 158, 11, 255]
        } else {
            [51, 65, 85, 255]
        };
        assert_eq!(sheet.pixel(6 + (slot as u32 % 4) * 18, 6 + (slot as u32 / 4) * 18), Some(expected));
    }
    let all = render_contact_sheet(&frames, &report, 100, 32).unwrap();
    assert_eq!((all.width, all.height), (150, 42));
    assert!(!check_blank(&sheet).is_blank);
    sheet.validate().unwrap();
    all.validate().unwrap();
}

#[test]
fn representative_selection_respects_all_budgets_and_even_fill() {
    let frames = hitch_frames();
    let report = analyze_filmstrip(&frames, &FilmstripOptions::default());
    for budget in 0..=20 {
        let selected = render::representative_indices(&frames, &report, budget);
        assert_eq!(selected.len(), budget.clamp(1, 15));
        assert_eq!(selected[0], 0);
        if budget > 1 {
            assert_eq!(*selected.last().unwrap(), 14);
        }
        assert!(selected.windows(2).all(|w| w[0] < w[1]));
    }
    let frames = animation(&(0..15).map(|i| (i * 20, 0)).collect::<Vec<_>>());
    let report = analyze_filmstrip(&frames, &FilmstripOptions::default());
    assert_eq!(render::representative_indices(&frames, &report, 4), [0, 4, 9, 14]);
    let sheet = render_contact_sheet(&frames, &report, 4, 32).unwrap();
    assert_eq!((sheet.width, sheet.height), (78, 24));
}

#[test]
fn thumbnails_average_high_frequency_content_instead_of_point_sampling() {
    let mut checker = solid(64, 64, [0, 0, 0, 255]);
    for y in 0..64 {
        for x in 0..64 {
            if (x + y) % 2 == 0 {
                paint(&mut checker, x, y, 1, 1, [255; 4]);
            }
        }
    }
    let frames = vec![(0, checker)];
    let report = analyze_filmstrip(&frames, &FilmstripOptions::default());
    let sheet = render_contact_sheet(&frames, &report, 1, 32).unwrap();
    let pixel = sheet.pixel(24, 24).unwrap();
    assert!((120..=135).contains(&pixel[0]), "{pixel:?}");
    assert_eq!(pixel[0], pixel[1]);
    assert_eq!((sheet.width, sheet.height), (48, 48));
}

#[test]
fn contact_sheet_handles_empty_and_malformed_inputs_and_empty_frame_placeholder() {
    let report = analyze_filmstrip(&[], &FilmstripOptions::default());
    assert!(matches!(render_contact_sheet(&[], &report, 8, 320), Err(VisionError::InvalidBuffer(s)) if s == "empty filmstrip"));
    let malformed = [(0, RgbaFrame { width: 1, height: 1, data: vec![] })];
    assert!(matches!(render_contact_sheet(&malformed, &report, 8, 320), Err(VisionError::InvalidBuffer(_))));
    let empty = [(0, solid(0, 0, [0; 4]))];
    let sheet = render_contact_sheet(&empty, &report, 8, 320).unwrap();
    assert_eq!((sheet.width, sheet.height), (17, 17));
}

#[test]
fn freeze_tiles_highlight_even_when_manual_report_has_no_deltas() {
    let frames = animation(&[(0, 0), (20, 20), (40, 20)]);
    let mut report = analyze_filmstrip(&frames, &FilmstripOptions::default());
    report.frame_deltas.clear();
    report.freeze_windows = vec![FreezeWindow { start_ms: 20, end_ms: 40, duration_ms: 20, start_frame: 1, end_frame: 2 }];
    let selected = render::representative_indices(&frames, &report, 3);
    assert_eq!(selected, [0, 1, 2]);
    let sheet = render_contact_sheet(&frames, &report, 3, 32).unwrap();
    assert_eq!(sheet.pixel(24, 6), Some([245, 158, 11, 255]));
}
