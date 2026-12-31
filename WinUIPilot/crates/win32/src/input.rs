use crate::{
    helpers::{coordinate, key_vk, pack_point},
    host::{api_error, OffScreenHost},
    Win32Error,
};
use std::{thread, time::Duration};
use win_ui_pilot_protocol::{CoordUnit, MouseButton};
use windows::Win32::{
    Foundation::{HWND, LPARAM, POINT, WPARAM},
    Graphics::Gdi::ClientToScreen,
    System::SystemServices::{MK_LBUTTON, MK_MBUTTON, MK_RBUTTON},
    UI::{
        Input::KeyboardAndMouse::{MapVirtualKeyW, VkKeyScanW, MAPVK_VK_TO_VSC},
        WindowsAndMessaging::*,
    },
};

fn key_parameter(vk: u16, up: bool) -> LPARAM {
    let scan = unsafe { MapVirtualKeyW(u32::from(vk), MAPVK_VK_TO_VSC) } & 0xff;
    let extended = matches!(vk, 0x21..=0x28 | 0x2d | 0x2e | 0x6f);
    LPARAM((1u32 | (scan << 16) | ((extended as u32) << 24) | if up { 0xc000_0000 } else { 0 }) as isize)
}

struct PressedKeys {
    window: HWND,
    keys: Vec<u16>,
}
impl Drop for PressedKeys {
    fn drop(&mut self) {
        // Release already-posted modifiers even if a later post failed.
        for &vk in self.keys.iter().rev() {
            unsafe {
                let _ = PostMessageW(self.window, WM_KEYUP, WPARAM(vk as usize), key_parameter(vk, true));
            }
        }
    }
}

impl OffScreenHost {
    fn client_point(&self, x: f64, y: f64, unit: CoordUnit) -> Result<(i32, i32), Win32Error> {
        let (width, height, dpi) = self.client_metrics()?;
        Ok((coordinate(x, unit, width, dpi)?, coordinate(y, unit, height, dpi)?))
    }

    fn post(&self, message: u32, wparam: usize, lparam: isize) -> Result<(), Win32Error> {
        self.validate()?;
        unsafe {
            PostMessageW(self.hwnd, message, WPARAM(wparam), LPARAM(lparam))?;
        }
        Ok(())
    }

    pub fn send_mouse_move(&self, x: f64, y: f64, unit: CoordUnit) -> Result<(), Win32Error> {
        let (cx, cy) = self.client_point(x, y, unit)?;
        self.post(WM_MOUSEMOVE, 0, pack_point(cx, cy))
    }

    pub fn send_click(&self, x: f64, y: f64, unit: CoordUnit, button: MouseButton, double: bool) -> Result<(), Win32Error> {
        let (cx, cy) = self.client_point(x, y, unit)?;
        let position = pack_point(cx, cy);
        let (down, up, double_click, flags) = match button {
            MouseButton::Left => (WM_LBUTTONDOWN, WM_LBUTTONUP, WM_LBUTTONDBLCLK, MK_LBUTTON.0),
            MouseButton::Right => (WM_RBUTTONDOWN, WM_RBUTTONUP, WM_RBUTTONDBLCLK, MK_RBUTTON.0),
            MouseButton::Middle => (WM_MBUTTONDOWN, WM_MBUTTONUP, WM_MBUTTONDBLCLK, MK_MBUTTON.0),
        };
        self.post(WM_MOUSEMOVE, 0, position)?;
        thread::sleep(Duration::from_millis(12));
        self.post(down, flags as usize, position)?;
        thread::sleep(Duration::from_millis(25));
        self.post(up, 0, position)?;
        if double {
            thread::sleep(Duration::from_millis(25));
            self.post(double_click, flags as usize, position)?;
            thread::sleep(Duration::from_millis(20));
            self.post(up, 0, position)?;
        }
        Ok(())
    }

    pub fn send_wheel(&self, x: f64, y: f64, unit: CoordUnit, delta: i32) -> Result<(), Win32Error> {
        let (cx, cy) = self.client_point(x, y, unit)?;
        let mut screen = POINT { x: cx, y: cy };
        unsafe {
            ClientToScreen(self.hwnd, &mut screen).ok()?;
        }
        self.post(WM_MOUSEWHEEL, (delta as i16 as u16 as usize) << 16, pack_point(screen.x, screen.y))
    }

    pub fn send_key(&self, key: &str, modifiers: &[String]) -> Result<(), Win32Error> {
        self.validate()?;
        let mut modifier_keys = Vec::new();
        for modifier in modifiers {
            let vk = match modifier.to_ascii_lowercase().as_str() {
                "ctrl" | "control" => 0x11,
                "shift" => 0x10,
                "alt" => 0x12,
                _ => return Err(api_error(format!("unsupported modifier: {modifier}"))),
            };
            if !modifier_keys.contains(&vk) {
                modifier_keys.push(vk);
            }
        }
        let mut chars = key.chars();
        let single = chars.next().filter(|_| chars.next().is_none()).filter(|c| !c.is_control());
        let vk = key_vk(key)
            .or_else(|| {
                let ch = single?;
                if ch as u32 > u32::from(u16::MAX) {
                    return None;
                }
                let mapping = unsafe { VkKeyScanW(ch as u16) };
                (mapping != -1).then_some((mapping as u16) & 0xff)
            })
            .ok_or_else(|| api_error(format!("unsupported key: {key}")))?;
        let mut pressed = PressedKeys { window: self.hwnd, keys: Vec::new() };
        for &modifier in &modifier_keys {
            self.post(WM_KEYDOWN, modifier as usize, key_parameter(modifier, false).0)?;
            pressed.keys.push(modifier);
        }
        self.post(WM_KEYDOWN, vk as usize, key_parameter(vk, false).0)?;
        pressed.keys.push(vk);
        if !modifier_keys.contains(&0x11) && !modifier_keys.contains(&0x12) {
            if let Some(ch) = single.or_else(|| key.eq_ignore_ascii_case("Space").then_some(' ')) {
                let text = if modifier_keys.contains(&0x10) {
                    ch.to_uppercase().collect::<String>()
                } else {
                    ch.to_string()
                };
                for code in text.encode_utf16() {
                    self.post(WM_CHAR, code as usize, key_parameter(vk, false).0)?;
                }
            }
        }
        self.post(WM_KEYUP, vk as usize, key_parameter(vk, true).0)?;
        pressed.keys.pop();
        while let Some(&modifier) = pressed.keys.last() {
            self.post(WM_KEYUP, modifier as usize, key_parameter(modifier, true).0)?;
            pressed.keys.pop();
        }
        Ok(())
    }

    pub fn send_text(&self, text: &str) -> Result<(), Win32Error> {
        self.validate()?;
        for ch in text.chars() {
            let mut units = [0; 2];
            for &mut code in ch.encode_utf16(&mut units) {
                self.post(WM_CHAR, code as usize, 1)?;
            }
        }
        Ok(())
    }

    pub fn resize_window(&self, w: u32, h: u32, unit: CoordUnit) -> Result<(), Win32Error> {
        let (_, _, dpi) = self.client_metrics()?;
        if unit == CoordUnit::Relative {
            return Err(api_error("relative window dimensions are unsupported"));
        }
        let width = coordinate(f64::from(w), unit, 0, dpi)?;
        let height = coordinate(f64::from(h), unit, 0, dpi)?;
        if width <= 0 || height <= 0 {
            return Err(api_error("window dimensions must be positive"));
        }
        unsafe {
            SetWindowPos(
                self.hwnd,
                HWND::default(),
                0,
                0,
                width,
                height,
                SWP_NOMOVE | SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOOWNERZORDER,
            )?;
        }
        Ok(())
    }
}
