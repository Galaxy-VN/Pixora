use std::fs::File;
use std::io::BufReader;
use std::path::Path;
use std::sync::Arc;

use anyhow::Result;
use gpui_kit::RenderImage;
use image::codecs::gif::GifDecoder;
use image::metadata::Orientation;
use image::{AnimationDecoder, Delay, DynamicImage, Frame, ImageDecoder, ImageReader};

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

/// Decoded animation memory ceiling (RGBA bytes for all frames).
pub const MAX_ANIMATION_BYTES: u64 = 512 * 1024 * 1024;

/// Browsers play 0–10 ms GIF frames at 100 ms; without this, broken GIFs repaint every vsync.
pub fn clamp_delay(delay: Delay) -> Delay {
    let (numer, denom) = delay.numer_denom_ms();
    if u64::from(numer) <= 10 * u64::from(denom.max(1)) {
        Delay::from_numer_denom_ms(100, 1)
    } else {
        delay
    }
}

/// All frames of a GIF as one BGRA `RenderImage` (GPUI animates it when the `img` has an id).
pub fn decode_gif(path: &Path) -> Result<Arc<RenderImage>> {
    decode_gif_with_budget(path, MAX_ANIMATION_BYTES)
}

fn decode_gif_with_budget(path: &Path, budget: u64) -> Result<Arc<RenderImage>> {
    let decoder = GifDecoder::new(BufReader::new(File::open(path)?))?;
    let (width, height) = decoder.dimensions();
    let max_frames = (budget / (u64::from(width) * u64::from(height) * 4).max(1)).max(1);
    let mut frames = Vec::new();
    for frame in decoder.into_frames() {
        let frame = match frame {
            Ok(frame) => frame,
            // A truncated GIF still plays the frames that decoded.
            Err(_) if !frames.is_empty() => break,
            Err(error) => return Err(error.into()),
        };
        if frames.len() as u64 == max_frames {
            // Over budget: show the first frame still rather than use unbounded RAM.
            frames.truncate(1);
            break;
        }
        let (left, top, delay) = (frame.left(), frame.top(), clamp_delay(frame.delay()));
        let mut buffer = frame.into_buffer();
        for pixel in buffer.as_chunks_mut::<4>().0 {
            pixel.swap(0, 2);
        }
        frames.push(Frame::from_parts(buffer, left, top, delay));
    }
    anyhow::ensure!(!frames.is_empty(), "GIF has no frames");
    Ok(Arc::new(RenderImage::new(frames)))
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::Duration;

    use image::codecs::gif::GifEncoder;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(label: &str) -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let path = std::env::temp_dir().join(format!(
                "pixora-thumbs-{label}-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir_all(&path).expect("create test directory");
            Self(path)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn write_two_frame_gif(path: &Path) {
        let frames = [
            Frame::from_parts(
                image::RgbaImage::from_pixel(4, 4, image::Rgba([255, 0, 0, 255])),
                0,
                0,
                Delay::from_numer_denom_ms(0, 1),
            ),
            Frame::from_parts(
                image::RgbaImage::from_pixel(4, 4, image::Rgba([0, 0, 255, 255])),
                0,
                0,
                Delay::from_numer_denom_ms(50, 1),
            ),
        ];
        let mut encoder = GifEncoder::new(File::create(path).expect("create gif"));
        encoder.encode_frames(frames).expect("encode gif");
    }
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

    #[test]
    fn clamp_delay_matches_browsers() {
        for (input, expected) in [(0, 100), (10, 100), (20, 20), (100, 100)] {
            let (numer, denom) = clamp_delay(Delay::from_numer_denom_ms(input, 1)).numer_denom_ms();
            assert_eq!(numer / denom, expected, "input {input} ms");
        }
    }

    #[test]
    fn decode_gif_keeps_frames_and_clamps() {
        let temp = TempDir::new("decode");
        let path = temp.0.join("two.gif");
        write_two_frame_gif(&path);

        let image = decode_gif(&path).expect("decode gif");
        assert_eq!(image.frame_count(), 2);
        assert_eq!(Duration::from(image.delay(0)), Duration::from_millis(100));
        assert_eq!(Duration::from(image.delay(1)), Duration::from_millis(50));
        assert_eq!(
            image.as_bytes(0).expect("first frame")[..4],
            [0, 0, 255, 255]
        );
    }

    #[test]
    fn decode_gif_over_budget_keeps_first_frame() {
        let temp = TempDir::new("budget");
        let path = temp.0.join("two.gif");
        write_two_frame_gif(&path);

        let image = decode_gif_with_budget(&path, 4 * 4 * 4).expect("decode gif");
        assert_eq!(image.frame_count(), 1);
    }
}
