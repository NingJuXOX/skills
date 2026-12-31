use std::path::Path;

use image::{ColorType, ImageFormat, ImageReader};

use crate::{RgbaFrame, VisionError};

/// Decode a PNG of any supported color type or bit depth into packed RGBA8.
pub fn load_png(path: &Path) -> Result<RgbaFrame, VisionError> {
    let mut reader = ImageReader::open(path).map_err(|e| VisionError::Io(e.to_string()))?;
    reader.set_format(ImageFormat::Png);
    let rgba = reader.decode().map_err(|e| VisionError::Io(e.to_string()))?.into_rgba8();
    RgbaFrame::new(rgba.width(), rgba.height(), rgba.into_raw())
}

/// Save packed RGBA8 as PNG, creating missing parent directories.
pub fn save_png(path: &Path, frame: &RgbaFrame) -> Result<(), VisionError> {
    frame.validate()?;
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent).map_err(|e| VisionError::Io(e.to_string()))?;
    }
    image::save_buffer_with_format(path, &frame.data, frame.width, frame.height, ColorType::Rgba8, ImageFormat::Png)
        .map_err(|e| VisionError::Io(e.to_string()))
}
