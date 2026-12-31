use std::collections::{HashMap, VecDeque};

use win_ui_pilot_protocol::{BlankReport, ChangedRegion, DiffOptions, DiffReport};

use crate::RgbaFrame;

/// Scan all channels; channel-wise variance keeps a solid saturated color blank.
pub fn check_blank(frame: &RgbaFrame) -> BlankReport {
    let dominant_rgba = frame.pixel(0, 0).unwrap_or([0, 0, 0, 255]);
    let mut mean = [0.0; 4];
    let mut m2 = [0.0; 4];
    let mut count = 0_u64;
    let mut max_deviation = 0;
    for pixel in frame.data.as_chunks::<4>().0 {
        count += 1;
        for channel in 0..4 {
            let value = f64::from(pixel[channel]);
            let delta = value - mean[channel];
            mean[channel] += delta / count as f64;
            m2[channel] += delta * (value - mean[channel]);
            max_deviation = max_deviation.max(pixel[channel].abs_diff(dominant_rgba[channel]));
        }
    }
    let stddev = if count == 0 {
        0.0
    } else {
        (m2.iter().sum::<f64>() / (count as f64 * 4.0)).max(0.0).sqrt()
    };
    BlankReport {
        is_blank: frame.width == 0 || frame.height == 0 || count == 0 || (stddev < 1.0 && max_deviation <= 2),
        dominant_rgba,
        stddev,
    }
}

/// Missing pixels differ in all four channels, even at tolerance 255.
pub(crate) fn pixel_delta(baseline: &RgbaFrame, current: &RgbaFrame, x: u32, y: u32) -> ([u8; 4], bool) {
    match (baseline.pixel(x, y), current.pixel(x, y)) {
        (Some(a), Some(b)) => (std::array::from_fn(|c| a[c].abs_diff(b[c])), false),
        _ => ([255; 4], true),
    }
}

#[derive(Clone, Copy)]
struct Bounds {
    left: u32,
    top: u32,
    right: u32,
    bottom: u32,
    count: u64,
}

impl Bounds {
    fn pixel(x: u32, y: u32) -> Self {
        Self { left: x, top: y, right: x, bottom: y, count: 1 }
    }

    fn merge(&mut self, other: Self) {
        self.left = self.left.min(other.left);
        self.top = self.top.min(other.top);
        self.right = self.right.max(other.right);
        self.bottom = self.bottom.max(other.bottom);
        self.count += other.count;
    }

    fn region(self) -> ChangedRegion {
        let w = self.right - self.left + 1;
        let h = self.bottom - self.top + 1;
        ChangedRegion {
            x: self.left,
            y: self.top,
            w,
            h,
            diff_pixels: self.count,
            ratio_in_box: self.count as f64 / (u64::from(w) * u64::from(h)).max(1) as f64,
        }
    }
}

fn cluster(mut cells: HashMap<(u32, u32), Bounds>, max_regions: usize) -> Vec<ChangedRegion> {
    let mut regions = Vec::new();
    while let Some(&key) = cells.keys().next() {
        let mut bounds = cells.remove(&key).expect("seed cell exists");
        let mut queue = VecDeque::from([key]);
        while let Some((x, y)) = queue.pop_front() {
            for dy in -1..=1 {
                for dx in -1..=1 {
                    if dx == 0 && dy == 0 {
                        continue;
                    }
                    let (Some(nx), Some(ny)) = (x.checked_add_signed(dx), y.checked_add_signed(dy)) else {
                        continue;
                    };
                    if let Some(neighbor) = cells.remove(&(nx, ny)) {
                        bounds.merge(neighbor);
                        queue.push_back((nx, ny));
                    }
                }
            }
        }
        regions.push(bounds.region());
    }
    // Deterministic tie-breaking despite hash-table traversal order.
    regions.sort_unstable_by(|a, b| b.diff_pixels.cmp(&a.diff_pixels).then(a.y.cmp(&b.y)).then(a.x.cmp(&b.x)));
    regions.truncate(max_regions);
    regions
}

pub fn diff_frames(baseline: &RgbaFrame, current: &RgbaFrame, opts: &DiffOptions) -> DiffReport {
    let width = baseline.width.max(current.width);
    let height = baseline.height.max(current.height);
    let total_pixels = u64::from(width) * u64::from(height);
    let cell = opts.cluster_cell_size.max(1);
    let mut cells = HashMap::<(u32, u32), Bounds>::new();
    let mut diff_pixels = 0_u64;
    let mut edge_pixels = 0_u64;
    let mut sum = 0_u128;
    let mut max_channel_diff = 0;
    for y in 0..height {
        for x in 0..width {
            let (delta, missing) = pixel_delta(baseline, current, x, y);
            let max = *delta.iter().max().expect("four channels");
            sum += delta.iter().map(|&d| u128::from(d)).sum::<u128>();
            max_channel_diff = max_channel_diff.max(max);
            if !missing && max <= opts.channel_tolerance {
                continue;
            }
            diff_pixels += 1;
            if x < current.width
                && y < current.height
                && (x < 2 || y < 2 || x >= current.width.saturating_sub(2) || y >= current.height.saturating_sub(2))
            {
                edge_pixels += 1;
            }
            if opts.max_regions > 0 {
                cells
                    .entry((x / cell, y / cell))
                    .and_modify(|b| b.merge(Bounds::pixel(x, y)))
                    .or_insert_with(|| Bounds::pixel(x, y));
            }
        }
    }
    let size_mismatch = (baseline.width, baseline.height) != (current.width, current.height);
    DiffReport {
        baseline_size: (baseline.width, baseline.height),
        current_size: (current.width, current.height),
        size_mismatch,
        total_pixels,
        diff_pixels,
        diff_ratio: if total_pixels == 0 {
            0.0
        } else {
            diff_pixels as f64 / total_pixels as f64
        },
        mean_abs_diff: if total_pixels == 0 {
            0.0
        } else {
            sum as f64 / (total_pixels as f64 * 4.0)
        },
        max_channel_diff,
        changed_regions: cluster(cells, opts.max_regions),
        edge_clip_warning: size_mismatch
            || (current.width > 32 && current.height > 32 && diff_pixels > 0 && edge_pixels as f64 / diff_pixels as f64 >= 0.15),
    }
}
