use crate::{
    helpers::bgra_to_rgba,
    host::{api_error, OffScreenHost},
    RawFrame, Win32Error,
};
use std::{
    thread,
    time::{Duration, Instant},
};
use windows::Win32::{
    Foundation::RECT,
    Graphics::Gdi::*,
    Storage::Xps::{PrintWindow, PRINT_WINDOW_FLAGS},
    UI::WindowsAndMessaging::GetWindowRect,
};

// The 0.58 metadata omits this documented PrintWindow flag.
const PW_RENDERFULLCONTENT: PRINT_WINDOW_FLAGS = PRINT_WINDOW_FLAGS(2);

struct Dib {
    dc: HDC,
    bitmap: HBITMAP,
    previous: HGDIOBJ,
}
impl Drop for Dib {
    fn drop(&mut self) {
        unsafe {
            if !self.previous.0.is_null() {
                SelectObject(self.dc, self.previous);
            }
            if !self.bitmap.0.is_null() {
                let _ = DeleteObject(self.bitmap);
            }
            let _ = DeleteDC(self.dc);
        }
    }
}

impl OffScreenHost {
    pub fn capture_frame(&self) -> Result<RawFrame, Win32Error> {
        self.prepare_capture()?;
        unsafe {
            let mut rect = RECT::default();
            GetWindowRect(self.hwnd, &mut rect)?;
            let width = i64::from(rect.right) - i64::from(rect.left);
            let height = i64::from(rect.bottom) - i64::from(rect.top);
            if width <= 0 || height <= 0 || width > i64::from(i32::MAX) || height > i64::from(i32::MAX) {
                return Err(api_error("invalid window dimensions for capture"));
            }
            let length = (width as usize)
                .checked_mul(height as usize)
                .and_then(|n| n.checked_mul(4))
                .filter(|&n| n <= isize::MAX as usize)
                .ok_or_else(|| api_error("capture buffer too large"))?;
            let dc = CreateCompatibleDC(HDC::default());
            if dc.0.is_null() {
                return Err(windows::core::Error::from_win32().into());
            }
            let mut dib = Dib { dc, bitmap: HBITMAP::default(), previous: HGDIOBJ::default() };
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: width as i32,
                    biHeight: -(height as i32),
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits = std::ptr::null_mut();
            dib.bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, None, 0)?;
            if bits.is_null() {
                return Err(api_error("DIBSection returned a null pixel buffer"));
            }
            let previous = SelectObject(dc, dib.bitmap);
            if previous.0.is_null() || previous.0 as isize == -1 {
                return Err(api_error("SelectObject failed for capture DIB"));
            }
            dib.previous = previous;
            // Some providers leave portions unpainted. Never return uninitialized memory.
            std::ptr::write_bytes(bits.cast::<u8>(), 0, length);
            if !PrintWindow(self.hwnd, dc, PW_RENDERFULLCONTENT).as_bool()
                && !PrintWindow(self.hwnd, dc, PRINT_WINDOW_FLAGS(0)).as_bool()
            {
                return Err(api_error("PrintWindow failed with both full-content and default flags"));
            }
            let _ = GdiFlush();
            let mut rgba = std::slice::from_raw_parts(bits.cast::<u8>(), length).to_vec();
            bgra_to_rgba(&mut rgba);
            Ok(RawFrame { width: width as u32, height: height as u32, rgba })
        }
    }

    pub fn capture_filmstrip(&self, duration_ms: u64, interval_ms: u64) -> Result<Vec<(u64, RawFrame)>, Win32Error> {
        if interval_ms == 0 {
            return Err(api_error("filmstrip interval must be greater than zero"));
        }
        let start = Instant::now();
        let mut frames = vec![(0, self.capture_frame()?)];
        if duration_ms == 0 {
            return Ok(frames);
        }
        let mut target = interval_ms.min(duration_ms);
        loop {
            let deadline = Duration::from_millis(target);
            if let Some(wait) = deadline.checked_sub(start.elapsed()) {
                thread::sleep(wait);
            }
            // Timestamps are elapsed time at capture start, so slow PrintWindow calls remain visible.
            let timestamp = start.elapsed().as_millis().min(u128::from(u64::MAX)) as u64;
            frames.push((timestamp, self.capture_frame()?));
            if target == duration_ms || timestamp >= duration_ms {
                break;
            }
            // Skip missed slots instead of bursting captures to catch up.
            target = target
                .saturating_add(interval_ms)
                .max(
                    timestamp
                        .saturating_div(interval_ms)
                        .saturating_add(1)
                        .saturating_mul(interval_ms),
                )
                .min(duration_ms);
        }
        Ok(frames)
    }
}
