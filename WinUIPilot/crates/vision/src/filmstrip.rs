use win_ui_pilot_protocol::{DiffOptions, FilmstripOptions, FilmstripReport, FrameDelta, FreezeWindow};

use crate::{diff_frames, RgbaFrame};

pub fn analyze_filmstrip(frames: &[(u64, RgbaFrame)], opts: &FilmstripOptions) -> FilmstripReport {
    let diff_opts = DiffOptions {
        channel_tolerance: opts.channel_tolerance,
        // Animation only needs statistics; skip spatial clustering.
        max_regions: 0,
        ..DiffOptions::default()
    };
    let frame_deltas: Vec<_> = frames
        .windows(2)
        .enumerate()
        .map(|(index, pair)| {
            let delta = diff_frames(&pair[0].1, &pair[1].1, &diff_opts);
            FrameDelta {
                frame_index: index + 1,
                t_ms: pair[1].0,
                diff_ratio: delta.diff_ratio,
                mean_abs_diff: delta.mean_abs_diff,
            }
        })
        .collect();
    let moving = |delta: &FrameDelta| delta.diff_ratio >= opts.motion_diff_ratio;
    let first = frame_deltas.iter().position(moving);
    let last = frame_deltas.iter().rposition(moving);
    let mut freeze_windows = Vec::new();
    if let (Some(first), Some(last)) = (first, last) {
        let mut cursor = first + 1;
        while cursor < last {
            if moving(&frame_deltas[cursor]) {
                cursor += 1;
                continue;
            }
            // Transition i spans frames i-1 and i; include its whole interval.
            let start_frame = frame_deltas[cursor].frame_index - 1;
            while cursor < last && !moving(&frame_deltas[cursor]) {
                cursor += 1;
            }
            let end_frame = frame_deltas[cursor - 1].frame_index;
            let start_ms = frames[start_frame].0;
            let end_ms = frames[end_frame].0;
            let duration_ms = end_ms.saturating_sub(start_ms);
            if duration_ms >= opts.hitch_threshold_ms {
                freeze_windows.push(FreezeWindow { start_ms, end_ms, duration_ms, start_frame, end_frame });
            }
        }
    }
    FilmstripReport {
        frame_count: frames.len(),
        duration_ms: frames.first().zip(frames.last()).map_or(0, |(a, b)| b.0.saturating_sub(a.0)),
        is_static: first.is_none(),
        first_change_ms: first.map(|i| frame_deltas[i].t_ms),
        settle_ms: last.map(|i| frame_deltas[i].t_ms),
        max_freeze_ms: freeze_windows.iter().map(|w| w.duration_ms).max().unwrap_or(0),
        has_hitch: !freeze_windows.is_empty(),
        freeze_windows,
        frame_deltas,
    }
}
