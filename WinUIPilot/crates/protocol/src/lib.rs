use serde::{Deserialize, Serialize};

/// Coordinate system for mouse/window actions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum CoordUnit {
    /// Logical DIP pixels (scaled by target window DPI / 96.0).
    #[default]
    Logical,
    /// Native physical client pixels.
    Physical,
    /// Normalized [0.0, 1.0] fraction of client width/height.
    Relative,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum MouseButton {
    #[default]
    Left,
    Right,
    Middle,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Rect {
    pub fn width(&self) -> i32 {
        (self.right - self.left).max(0)
    }
    pub fn height(&self) -> i32 {
        (self.bottom - self.top).max(0)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WindowInfo {
    pub hwnd: isize,
    pub pid: u32,
    pub title: String,
    pub class_name: String,
    pub window_rect: Rect,
    pub client_width: u32,
    pub client_height: u32,
    pub dpi: u32,
    pub scale_factor: f64,
    pub offscreen: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct UiaSelector {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name_contains: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub automation_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub control_type: Option<String>,
    #[serde(default)]
    pub index: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UiaNode {
    pub name: String,
    pub automation_id: String,
    pub control_type: String,
    pub bounding_rect: Rect,
    /// Center relative to target window client area (physical pixels).
    pub client_center_x: i32,
    pub client_center_y: i32,
    pub is_enabled: bool,
    pub depth: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FilmstripConfig {
    #[serde(default = "default_filmstrip_duration_ms")]
    pub duration_ms: u64,
    #[serde(default = "default_filmstrip_interval_ms")]
    pub interval_ms: u64,
    #[serde(default = "default_hitch_threshold_ms")]
    pub hitch_threshold_ms: u64,
    #[serde(default = "default_max_tiles")]
    pub max_tiles: usize,
    #[serde(default = "default_tile_max_width")]
    pub tile_max_width: u32,
}

fn default_filmstrip_duration_ms() -> u64 {
    450
}
fn default_filmstrip_interval_ms() -> u64 {
    20
}
fn default_hitch_threshold_ms() -> u64 {
    50
}
fn default_max_tiles() -> usize {
    8
}
fn default_tile_max_width() -> u32 {
    320
}

impl Default for FilmstripConfig {
    fn default() -> Self {
        Self {
            duration_ms: default_filmstrip_duration_ms(),
            interval_ms: default_filmstrip_interval_ms(),
            hitch_threshold_ms: default_hitch_threshold_ms(),
            max_tiles: default_max_tiles(),
            tile_max_width: default_tile_max_width(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LaunchConfig {
    pub exe: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    #[serde(default)]
    pub env: Vec<(String, String)>,
    #[serde(default = "default_true")]
    pub offscreen: bool,
    #[serde(default = "default_timeout_ms")]
    pub timeout_ms: u64,
    #[serde(default = "default_initial_wait_ms")]
    pub initial_wait_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub initial_size: Option<(u32, u32)>,
}

fn default_true() -> bool {
    true
}
fn default_timeout_ms() -> u64 {
    10_000
}
fn default_initial_wait_ms() -> u64 {
    600
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum ScenarioStep {
    Wait {
        ms: u64,
    },
    Snap {
        id: String,
        #[serde(default)]
        diff_baseline: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        diff_threshold: Option<f64>,
    },
    Click {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        x: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        y: Option<f64>,
        #[serde(default)]
        unit: CoordUnit,
        #[serde(default)]
        button: MouseButton,
        #[serde(default)]
        double: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        uia: Option<UiaSelector>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        filmstrip: Option<FilmstripConfig>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
    },
    Move {
        x: f64,
        y: f64,
        #[serde(default)]
        unit: CoordUnit,
    },
    Wheel {
        x: f64,
        y: f64,
        delta: i32,
        #[serde(default)]
        unit: CoordUnit,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        filmstrip: Option<FilmstripConfig>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
    },
    Key {
        key: String,
        #[serde(default)]
        modifiers: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        filmstrip: Option<FilmstripConfig>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
    },
    Text {
        text: String,
    },
    Resize {
        w: u32,
        h: u32,
        #[serde(default)]
        unit: CoordUnit,
    },
    UiaTree {
        #[serde(default = "default_uia_depth")]
        max_depth: usize,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
    },
}

fn default_uia_depth() -> usize {
    5
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Scenario {
    pub name: String,
    pub exe: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    #[serde(default)]
    pub env: Vec<(String, String)>,
    #[serde(default = "default_true")]
    pub offscreen: bool,
    #[serde(default = "default_timeout_ms")]
    pub timeout_ms: u64,
    #[serde(default = "default_initial_wait_ms")]
    pub initial_wait_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<(u32, u32)>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub variant: Option<String>,
    pub steps: Vec<ScenarioStep>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BlankReport {
    pub is_blank: bool,
    pub dominant_rgba: [u8; 4],
    pub stddev: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChangedRegion {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
    pub diff_pixels: u64,
    pub ratio_in_box: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiffOptions {
    /// Per-channel absolute tolerance (0..=255) below which pixels are treated as identical.
    #[serde(default = "default_channel_tolerance")]
    pub channel_tolerance: u8,
    /// Grid cell size (px) for clustering nearby changed pixels into UI bounding boxes.
    #[serde(default = "default_cluster_cell")]
    pub cluster_cell_size: u32,
    /// Max number of changed regions to return (sorted by diff_pixels descending).
    #[serde(default = "default_max_regions")]
    pub max_regions: usize,
}

fn default_channel_tolerance() -> u8 {
    4
}
fn default_cluster_cell() -> u32 {
    12
}
fn default_max_regions() -> usize {
    32
}

impl Default for DiffOptions {
    fn default() -> Self {
        Self {
            channel_tolerance: default_channel_tolerance(),
            cluster_cell_size: default_cluster_cell(),
            max_regions: default_max_regions(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiffReport {
    pub baseline_size: (u32, u32),
    pub current_size: (u32, u32),
    pub size_mismatch: bool,
    pub total_pixels: u64,
    pub diff_pixels: u64,
    pub diff_ratio: f64,
    pub mean_abs_diff: f64,
    pub max_channel_diff: u8,
    pub changed_regions: Vec<ChangedRegion>,
    pub edge_clip_warning: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FrameDelta {
    pub frame_index: usize,
    pub t_ms: u64,
    pub diff_ratio: f64,
    pub mean_abs_diff: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FreezeWindow {
    pub start_ms: u64,
    pub end_ms: u64,
    pub duration_ms: u64,
    pub start_frame: usize,
    pub end_frame: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FilmstripOptions {
    /// Minimum frame diff_ratio to consider a frame visually changed from the previous frame.
    #[serde(default = "default_motion_threshold")]
    pub motion_diff_ratio: f64,
    /// Minimum contiguous frozen duration (ms) during an active animation to report as a hitch.
    #[serde(default = "default_hitch_threshold_ms")]
    pub hitch_threshold_ms: u64,
    #[serde(default = "default_channel_tolerance")]
    pub channel_tolerance: u8,
}

fn default_motion_threshold() -> f64 {
    0.0005
}

impl Default for FilmstripOptions {
    fn default() -> Self {
        Self {
            motion_diff_ratio: default_motion_threshold(),
            hitch_threshold_ms: default_hitch_threshold_ms(),
            channel_tolerance: default_channel_tolerance(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FilmstripReport {
    pub frame_count: usize,
    pub duration_ms: u64,
    pub is_static: bool,
    pub first_change_ms: Option<u64>,
    pub settle_ms: Option<u64>,
    pub max_freeze_ms: u64,
    pub has_hitch: bool,
    pub freeze_windows: Vec<FreezeWindow>,
    pub frame_deltas: Vec<FrameDelta>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StepResult {
    pub index: usize,
    pub id: String,
    pub action: String,
    pub status: String, // "pass" | "diff" | "hitch" | "blank" | "missing_baseline" | "error"
    pub elapsed_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub screenshot_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub baseline_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diff_overlay_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub triptych_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contact_sheet_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blank: Option<BlankReport>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diff: Option<DiffReport>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filmstrip: Option<FilmstripReport>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uia_nodes: Option<Vec<UiaNode>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScenarioReport {
    pub run_id: String,
    pub scenario_name: String,
    pub variant: String,
    pub started_at: String,
    pub elapsed_ms: u64,
    pub overall_status: String, // "pass" | "diff" | "hitch" | "blank" | "error"
    pub focus_stolen: bool,
    pub window: WindowInfo,
    pub artifacts_dir: String,
    pub steps: Vec<StepResult>,
}
