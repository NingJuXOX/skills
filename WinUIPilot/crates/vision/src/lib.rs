//! Platform-independent screenshot comparison and animation analysis.

use thiserror::Error;

mod diff;
mod filmstrip;
mod io;
mod render;

pub use diff::{check_blank, diff_frames};
pub use filmstrip::analyze_filmstrip;
pub use io::{load_png, save_png};
pub use render::{render_contact_sheet, render_diff_overlay, render_triptych};

#[derive(Debug, Error)]
pub enum VisionError {
    #[error("not implemented yet")]
    NotImplemented,
    #[error("invalid image buffer: {0}")]
    InvalidBuffer(String),
    #[error("io/image error: {0}")]
    Io(String),
}

#[derive(Debug, Clone)]
pub struct RgbaFrame {
    pub width: u32,
    pub height: u32,
    /// Tightly packed RGBA8 pixel buffer (`width * height * 4`).
    pub data: Vec<u8>,
}

impl RgbaFrame {
    pub fn new(width: u32, height: u32, data: Vec<u8>) -> Result<Self, VisionError> {
        let frame = Self { width, height, data };
        frame.validate()?;
        Ok(frame)
    }

    pub(crate) fn validate(&self) -> Result<(), VisionError> {
        let expected = (self.width as usize)
            .checked_mul(self.height as usize)
            .and_then(|p| p.checked_mul(4))
            .ok_or_else(|| VisionError::InvalidBuffer("dimensions overflow".into()))?;
        if self.data.len() != expected {
            return Err(VisionError::InvalidBuffer(format!(
                "expected {} bytes for {}x{}, got {}",
                expected,
                self.width,
                self.height,
                self.data.len()
            )));
        }
        Ok(())
    }

    pub(crate) fn pixel(&self, x: u32, y: u32) -> Option<[u8; 4]> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let offset = (y as usize)
            .checked_mul(self.width as usize)?
            .checked_add(x as usize)?
            .checked_mul(4)?;
        self.data.get(offset..offset.checked_add(4)?)?.try_into().ok()
    }
}

#[cfg(test)]
mod tests;
