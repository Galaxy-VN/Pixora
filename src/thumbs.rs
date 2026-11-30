use std::path::Path;
use std::sync::Arc;

use anyhow::Result;
use gpui_kit::RenderImage;
use image::metadata::Orientation;
use image::{DynamicImage, Frame, ImageDecoder, ImageReader};

pub const THUMB: u32 = 192;

pub fn to_render_image(image: DynamicImage) -> Arc<RenderImage> {
    let mut rgba = image.into_rgba8();
    for pixel in rgba.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    Arc::new(RenderImage::new(vec![Frame::new(rgba)]))
}

pub fn decode_oriented(path: &Path) -> Result<DynamicImage> {
    let mut decoder = ImageReader::open(path)?
        .with_guessed_format()?
        .into_decoder()?;
    let orientation = decoder.orientation()?;
    let mut limits = image::Limits::default();
    limits.reserve(decoder.total_bytes())?;
    let mut image = DynamicImage::from_decoder(decoder)?;
    image.apply_orientation(orientation);
    Ok(image)
}

/// Size as displayed: EXIF quarter turns swap the axes (GPUI applies the orientation when drawing).
pub fn read_dimensions(path: &Path) -> Result<(u32, u32)> {
    let mut decoder = ImageReader::open(path)?
        .with_guessed_format()?
        .into_decoder()?;
    let (width, height) = decoder.dimensions();
    Ok(match decoder.orientation()? {
        Orientation::Rotate90
        | Orientation::Rotate270
        | Orientation::Rotate90FlipH
        | Orientation::Rotate270FlipH => (height, width),
        _ => (width, height),
    })
}

pub fn decode_thumbnail(path: &Path) -> Result<Arc<RenderImage>> {
    let image = decode_oriented(path)?;
    let image = if image.width() > THUMB || image.height() > THUMB {
        image.thumbnail(THUMB, THUMB)
    } else {
        image
    };
    Ok(to_render_image(image))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn render_image_uses_bgra_channel_order() {
        let image = DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
            1,
            1,
            image::Rgba([10, 20, 30, 40]),
        ));
        let rendered = to_render_image(image);
        assert_eq!(rendered.as_bytes(0), Some([30, 20, 10, 40].as_slice()));
    }
}
