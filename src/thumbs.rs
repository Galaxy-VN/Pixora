use std::fs::File;
use std::io::BufReader;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use gpui_kit::RenderImage;
use image::codecs::gif::GifDecoder;
use image::codecs::webp::WebPDecoder;
use image::metadata::Orientation;
use image::{AnimationDecoder, Delay, DynamicImage, Frame, ImageDecoder, ImageReader};

use crate::scan::{is_avif, is_gif, is_heif, is_raw, is_webp};

pub const THUMB: u32 = 192;

pub fn to_render_image(image: DynamicImage) -> Arc<RenderImage> {
    let mut rgba = image.into_rgba8();
    for pixel in rgba.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    Arc::new(RenderImage::new(vec![Frame::new(rgba)]))
}

pub fn decode_oriented(path: &Path) -> Result<DynamicImage> {
    if is_avif(path) {
        return decode_avif(path);
    }
    if is_heif(path) {
        return decode_heif(path);
    }
    if is_raw(path) {
        return crate::raw::decode(path, false);
    }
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

/// heif-oxide already applies irot/imir/clap; EXIF orientation inside HEIF is informational and ignored.
fn decode_heif(path: &Path) -> Result<DynamicImage> {
    use heif_oxide::Pixels;
    use image::ImageBuffer;
    let image = heif_oxide::decode_file(path)
        .map_err(|error| anyhow::anyhow!("HEIF decode failed: {error}"))?;
    let (w, h) = (image.width, image.height);
    let mismatch = || anyhow::anyhow!("HEIF buffer size mismatch");
    Ok(match image.pixels {
        Pixels::Rgb8(v) => {
            DynamicImage::ImageRgb8(ImageBuffer::from_raw(w, h, v).ok_or_else(mismatch)?)
        }
        Pixels::Rgba8(v) => {
            DynamicImage::ImageRgba8(ImageBuffer::from_raw(w, h, v).ok_or_else(mismatch)?)
        }
        Pixels::Rgb16(v) => {
            DynamicImage::ImageRgb16(ImageBuffer::from_raw(w, h, v).ok_or_else(mismatch)?)
        }
        Pixels::Rgba16(v) => {
            DynamicImage::ImageRgba16(ImageBuffer::from_raw(w, h, v).ok_or_else(mismatch)?)
        }
    })
}

fn decode_avif(path: &Path) -> Result<DynamicImage> {
    use avif_decode::Image;
    use image::{GrayImage, ImageBuffer};

    let data = std::fs::read(path)?;
    let image = avif_decode::Decoder::from_avif(&data)
        .and_then(|decoder| decoder.to_image())
        .map_err(|error| anyhow::anyhow!("AVIF decode failed: {error}"))?;
    let mismatch = || anyhow::anyhow!("AVIF buffer size mismatch");
    Ok(match image {
        Image::Rgb8(img) => {
            let (buf, w, h) = img.into_contiguous_buf();
            let raw = buf.iter().flat_map(|p| [p.r, p.g, p.b]).collect();
            DynamicImage::ImageRgb8(
                ImageBuffer::from_raw(w as u32, h as u32, raw).ok_or_else(mismatch)?,
            )
        }
        Image::Rgba8(img) => {
            let (buf, w, h) = img.into_contiguous_buf();
            let raw = buf.iter().flat_map(|p| [p.r, p.g, p.b, p.a]).collect();
            DynamicImage::ImageRgba8(
                ImageBuffer::from_raw(w as u32, h as u32, raw).ok_or_else(mismatch)?,
            )
        }
        Image::Rgb16(img) => {
            let (buf, w, h) = img.into_contiguous_buf();
            let raw = buf.iter().flat_map(|p| [p.r, p.g, p.b]).collect();
            DynamicImage::ImageRgb16(
                ImageBuffer::from_raw(w as u32, h as u32, raw).ok_or_else(mismatch)?,
            )
        }
        Image::Rgba16(img) => {
            let (buf, w, h) = img.into_contiguous_buf();
            let raw = buf.iter().flat_map(|p| [p.r, p.g, p.b, p.a]).collect();
            DynamicImage::ImageRgba16(
                ImageBuffer::from_raw(w as u32, h as u32, raw).ok_or_else(mismatch)?,
            )
        }
        Image::Gray8(img) => {
            let (buf, w, h) = img.into_contiguous_buf();
            let raw = buf.iter().map(|p| p.value()).collect();
            DynamicImage::ImageLuma8(
                GrayImage::from_raw(w as u32, h as u32, raw).ok_or_else(mismatch)?,
            )
        }
        Image::Gray16(img) => {
            let (buf, w, h) = img.into_contiguous_buf();
            let raw = buf.iter().map(|p| p.value()).collect();
            DynamicImage::ImageLuma16(
                ImageBuffer::from_raw(w as u32, h as u32, raw).ok_or_else(mismatch)?,
            )
        }
    })
}

/// Size as displayed: EXIF quarter turns swap the axes (GPUI applies the orientation when drawing).
pub fn read_dimensions(path: &Path) -> Result<(u32, u32)> {
    if crate::scan::is_video(path) {
        return crate::video::dimensions(path);
    }
    if is_avif(path) {
        let meta = avif_parse::read_avif(&mut BufReader::new(File::open(path)?))
            .and_then(|avif| avif.primary_item_metadata())
            .map_err(|error| anyhow::anyhow!("AVIF parse failed: {error:?}"))?;
        return Ok((meta.max_frame_width.get(), meta.max_frame_height.get()));
    }
    if is_heif(path) {
        let meta = heif_oxide::read_metadata(&std::fs::read(path)?)
            .map_err(|error| anyhow::anyhow!("HEIF parse failed: {error}"))?;
        return Ok((meta.width, meta.height));
    }
    if is_raw(path) {
        return crate::raw::dimensions(path);
    }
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

// shortcut: HEIC thumbnails fully decode the primary image (~0.3–1 s each), read the embedded thmb item if large HEIC folders feel slow; gallery RAW thumbnails likewise full-decode the preview (raw::decode's thumbnail path may still be a full preview)
pub fn decode_thumbnail(path: &Path) -> Result<Arc<RenderImage>> {
    if crate::scan::is_video(path) {
        return Ok(to_render_image(crate::video::thumbnail(path, THUMB)?));
    }
    let image = if is_raw(path) {
        crate::raw::decode(path, true)?
    } else {
        decode_oriented(path)?
    };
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

/// A picture the viewer draws itself: one still frame, or an animation with per-frame delays.
pub struct Frames {
    pub images: Vec<Arc<RenderImage>>,
    pub delays: Vec<Duration>,
}

pub fn decode_frames(path: &Path) -> Result<Frames> {
    decode_frames_with_budget(path, MAX_ANIMATION_BYTES)
}

fn decode_frames_with_budget(path: &Path, budget: u64) -> Result<Frames> {
    if is_gif(path) {
        return collect_frames(GifDecoder::new(BufReader::new(File::open(path)?))?, budget);
    }
    if is_webp(path) {
        let decoder = WebPDecoder::new(BufReader::new(File::open(path)?))?;
        if decoder.has_animation() {
            return collect_frames(decoder, budget);
        }
    }
    Ok(still(decode_oriented(path)?))
}

fn still(image: DynamicImage) -> Frames {
    Frames {
        images: vec![to_render_image(image)],
        delays: vec![Duration::ZERO],
    }
}

fn collect_frames<'a>(
    decoder: impl AnimationDecoder<'a> + ImageDecoder,
    budget: u64,
) -> Result<Frames> {
    let (width, height) = decoder.dimensions();
    let max_frames = (budget / (u64::from(width) * u64::from(height) * 4).max(1)).max(1);
    let mut images = Vec::new();
    let mut delays = Vec::new();
    for frame in decoder.into_frames() {
        let frame = match frame {
            Ok(frame) => frame,
            // A truncated file still plays the frames that decoded.
            Err(_) if !images.is_empty() => break,
            Err(error) => return Err(error.into()),
        };
        if images.len() as u64 == max_frames {
            // Over budget: show the first frame still rather than use unbounded RAM.
            images.truncate(1);
            delays.truncate(1);
            break;
        }
        delays.push(Duration::from(clamp_delay(frame.delay())));
        images.push(to_render_image(DynamicImage::ImageRgba8(
            frame.into_buffer(),
        )));
    }
    anyhow::ensure!(!images.is_empty(), "animation has no frames");
    Ok(Frames { images, delays })
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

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
    fn decode_frames_keeps_gif_frames_and_clamps() {
        let temp = TempDir::new("decode");
        let path = temp.0.join("two.gif");
        write_two_frame_gif(&path);

        let frames = decode_frames(&path).expect("decode gif");
        assert_eq!(frames.images.len(), 2);
        assert_eq!(
            frames.delays,
            [Duration::from_millis(100), Duration::from_millis(50)]
        );
        assert_eq!(
            frames.images[0].as_bytes(0).expect("first frame")[..4],
            [0, 0, 255, 255]
        );
    }

    #[test]
    fn decode_gif_over_budget_keeps_first_frame() {
        let temp = TempDir::new("budget");
        let path = temp.0.join("two.gif");
        write_two_frame_gif(&path);

        let frames = decode_frames_with_budget(&path, 4 * 4 * 4).expect("decode gif");
        assert_eq!(frames.images.len(), 1);
    }

    fn fixture(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join(name)
    }

    #[test]
    fn decode_frames_plays_animated_webp() {
        let frames = decode_frames(&fixture("anim.webp")).expect("decode webp");
        assert_eq!(frames.images.len(), 3);
        assert!(
            frames
                .delays
                .iter()
                .all(|d| *d == Duration::from_millis(100))
        );
        assert_eq!(frames.images[0].size(0).width.0, 16);
    }

    #[test]
    fn avif_decodes_and_reports_dimensions() {
        let path = fixture("red.avif");
        assert_eq!(read_dimensions(&path).expect("dimensions"), (64, 32));
        let image = decode_oriented(&path).expect("decode avif");
        assert_eq!((image.width(), image.height()), (64, 32));
        let pixel = image.to_rgb8().get_pixel(32, 16).0;
        assert!(
            pixel[0] > 200 && pixel[1] < 60 && pixel[2] < 60,
            "{pixel:?}"
        );
    }

    #[test]
    fn decode_frames_keeps_still_avif_as_one_frame() {
        let frames = decode_frames(&fixture("red.avif")).expect("decode avif");
        assert_eq!(frames.images.len(), 1);
    }

    #[test]
    fn heic_decodes_and_reports_dimensions() {
        let path = fixture("red.heic");
        assert_eq!(read_dimensions(&path).expect("dimensions"), (64, 64));
        let image = decode_oriented(&path).expect("decode heic");
        assert_eq!((image.width(), image.height()), (64, 64));
        let pixel = image.to_rgb8().get_pixel(32, 32).0;
        assert!(
            pixel[0] > 200 && pixel[1] < 60 && pixel[2] < 60,
            "{pixel:?}"
        );
        let frames = decode_frames(&path).expect("decode heic frames");
        assert_eq!(frames.images.len(), 1);
    }

    #[test]
    fn corrupt_raw_is_an_error() {
        let temp = TempDir::new("raw");
        let path = temp.0.join("x.nef");
        std::fs::write(&path, b"not a raw file").expect("write corrupt raw");
        assert!(decode_oriented(&path).is_err());
        assert!(decode_thumbnail(&path).is_err());
        assert!(read_dimensions(&path).is_err());
    }
}
