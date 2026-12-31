use crate::{RawFrame, Win32Error};
use win_ui_pilot_protocol::{CoordUnit, LaunchConfig, MouseButton, UiaNode, UiaSelector, WindowInfo};

pub struct OffScreenHost;

impl OffScreenHost {
    pub fn launch(_cfg: &LaunchConfig) -> Result<Self, Win32Error> {
        Err(Win32Error::NotImplemented)
    }
    pub fn attach(_pid: u32) -> Result<Self, Win32Error> {
        Err(Win32Error::NotImplemented)
    }
    pub fn window_info(&self) -> Result<WindowInfo, Win32Error> {
        Err(Win32Error::NotImplemented)
    }
    pub fn focus_stolen(&self) -> bool {
        false
    }
    pub fn capture_frame(&self) -> Result<RawFrame, Win32Error> {
        Err(Win32Error::NotImplemented)
    }
    pub fn capture_filmstrip(&self, _duration_ms: u64, _interval_ms: u64) -> Result<Vec<(u64, RawFrame)>, Win32Error> {
        Err(Win32Error::NotImplemented)
    }
    pub fn send_mouse_move(&self, _x: f64, _y: f64, _unit: CoordUnit) -> Result<(), Win32Error> {
        Err(Win32Error::NotImplemented)
    }
    pub fn send_click(&self, _x: f64, _y: f64, _unit: CoordUnit, _button: MouseButton, _double: bool) -> Result<(), Win32Error> {
        Err(Win32Error::NotImplemented)
    }
    pub fn send_wheel(&self, _x: f64, _y: f64, _unit: CoordUnit, _delta: i32) -> Result<(), Win32Error> {
        Err(Win32Error::NotImplemented)
    }
    pub fn send_key(&self, _key: &str, _modifiers: &[String]) -> Result<(), Win32Error> {
        Err(Win32Error::NotImplemented)
    }
    pub fn send_text(&self, _text: &str) -> Result<(), Win32Error> {
        Err(Win32Error::NotImplemented)
    }
    pub fn resize_window(&self, _w: u32, _h: u32, _unit: CoordUnit) -> Result<(), Win32Error> {
        Err(Win32Error::NotImplemented)
    }
    pub fn query_uia_tree(&self, _max_depth: usize) -> Result<Vec<UiaNode>, Win32Error> {
        Err(Win32Error::NotImplemented)
    }
    pub fn find_uia_element(&self, _selector: &UiaSelector) -> Result<Option<UiaNode>, Win32Error> {
        Err(Win32Error::NotImplemented)
    }
}
