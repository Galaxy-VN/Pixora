use std::fs::{self, File};
use std::io::{BufReader, BufWriter, Write};
use std::path::{Path, PathBuf};

use anyhow::Result;
use image::codecs::gif::{GifDecoder, GifEncoder, Repeat};
use image::codecs::ico::{IcoEncoder, IcoFrame};
use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::PngEncoder;
use image::imageops::{self, FilterType};
use image::{AnimationDecoder, DynamicImage, ExtendedColorType, Frame, RgbImage, RgbaImage};

use crate::scan::{create_unique, is_gif};
use crate::thumbs::decode_oriented;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Target {
    Png,
    Jpg,
    Webp,
    Gif,
    GifLow,
    Ico,
    Pdf,
}

impl Target {
    pub fn label(self) -> &'static str {
        match self {
            Self::Png => "PNG",
            Self::Jpg => "JPG",
            Self::Webp => "WebP",
            Self::Gif => "GIF",
            Self::GifLow => "GIF (low quality)",
            Self::Ico => "ICO",
            Self::Pdf => "PDF",
        }
    }

    /// Parses the Explorer menu argument: png, jpg, webp, gif, ico or pdf.
    pub fn from_ext(ext: &str) -> Option<Self> {
        [
            Self::Png,
            Self::Jpg,
            Self::Webp,
            Self::Gif,
            Self::Ico,
            Self::Pdf,
        ]
        .into_iter()
        .find(|t| t.ext() == ext)
    }

    pub fn ext(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpg => "jpg",
            Self::Webp => "webp",
            Self::Gif | Self::GifLow => "gif",
            Self::Ico => "ico",
            Self::Pdf => "pdf",
        }
    }
}

/// Scale choices (percent) offered for PNG, JPG and WebP.
pub const SCALES: [u32; 3] = [100, 75, 25];

/// True when the result would be a pointless copy (same format, 100%).
pub fn is_noop(source: &Path, target: Target, scale: u32) -> bool {
    if scale != 100 || target == Target::GifLow {
        return false;
    }
    let ext = source
        .extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_lowercase();
    ext == target.ext() || (target == Target::Jpg && matches!(ext.as_str(), "jpeg" | "jfif"))
}

/// Converts `source` and returns the new file's path (same folder, never overwrites).
pub fn convert(source: &Path, target: Target, scale: u32) -> Result<PathBuf> {
    let parent = source.parent().unwrap_or_else(|| Path::new("."));
    let stem = source.file_stem().unwrap_or_default().to_string_lossy();
    let stem = match (target, scale) {
        (Target::GifLow, _) => format!("{stem}_low"),
        (_, 100) => stem.into_owned(),
        _ => format!("{stem}_{scale}"),
    };
    let (path, file) = create_unique(parent, &stem, target.ext())?;
    let mut writer = BufWriter::new(file);
    let result = encode(source, target, scale, &mut writer).and_then(|()| Ok(writer.flush()?));
    drop(writer);
    match result {
        Ok(()) => Ok(path),
        Err(error) => {
            let _ = fs::remove_file(&path);
            Err(error)
        }
    }
}

fn encode(source: &Path, target: Target, scale: u32, w: &mut impl Write) -> Result<()> {
    let scale = if target == Target::GifLow { 50 } else { scale };
    let speed = if target == Target::GifLow { 30 } else { 10 };
    if matches!(target, Target::Gif | Target::GifLow) && is_gif(source) {
        return encode_gif_animation(source, scale, speed, w);
    }
    let mut image = decode_oriented(source)?;
    if scale != 100 {
        let (width, height) = scaled(image.width(), image.height(), scale);
        image = image.resize_exact(width, height, FilterType::Lanczos3);
    }
    match target {
        Target::Png => image.write_with_encoder(PngEncoder::new(w))?,
        Target::Jpg => {
            JpegEncoder::new_with_quality(w, 92).encode_image(&flatten_white(&image))?;
        }
        Target::Webp => {
            let rgba = image.to_rgba8();
            let data = webp::Encoder::from_rgba(rgba.as_raw(), rgba.width(), rgba.height())
                .encode_simple(false, 80.0)
                .map_err(|e| anyhow::anyhow!("WebP encoding failed: {e:?}"))?;
            w.write_all(&data)?;
        }
        Target::Gif | Target::GifLow => {
            GifEncoder::new_with_speed(w, speed).encode_frame(Frame::new(image.to_rgba8()))?;
        }
        Target::Ico => IcoEncoder::new(w).encode_images(&ico_frames(&image)?)?,
        Target::Pdf => {
            let rgb = flatten_white(&image);
            let mut jpeg = Vec::new();
            JpegEncoder::new_with_quality(&mut jpeg, 92).encode_image(&rgb)?;
            w.write_all(&pdf_with_jpeg(&jpeg, rgb.width(), rgb.height()))?;
        }
    }
    Ok(())
}

fn scaled(width: u32, height: u32, scale: u32) -> (u32, u32) {
    let side = |side: u32| ((u64::from(side) * u64::from(scale) + 50) / 100).max(1) as u32;
    (side(width), side(height))
}

/// Blends transparency onto white so JPG and PDF do not turn transparent areas black.
fn flatten_white(image: &DynamicImage) -> RgbImage {
    if !image.color().has_alpha() {
        return image.to_rgb8();
    }
    let rgba = image.to_rgba8();
    RgbImage::from_fn(rgba.width(), rgba.height(), |x, y| {
        let [r, g, b, a] = rgba.get_pixel(x, y).0;
        let a = u32::from(a);
        let blend = |c: u8| ((u32::from(c) * a + 255 * (255 - a) + 127) / 255) as u8;
        image::Rgb([blend(r), blend(g), blend(b)])
    })
}

fn ico_frames(image: &DynamicImage) -> Result<Vec<IcoFrame<'static>>> {
    [256u32, 48, 32, 16]
        .into_iter()
        .map(|size| {
            let fitted = image.resize(size, size, FilterType::Lanczos3).to_rgba8();
            let mut canvas = RgbaImage::new(size, size);
            imageops::overlay(
                &mut canvas,
                &fitted,
                i64::from((size - fitted.width()) / 2),
                i64::from((size - fitted.height()) / 2),
            );
            Ok(IcoFrame::as_png(
                canvas.as_raw(),
                size,
                size,
                ExtendedColorType::Rgba8,
            )?)
        })
        .collect()
}

fn encode_gif_animation(source: &Path, scale: u32, speed: i32, w: &mut impl Write) -> Result<()> {
    let frames = GifDecoder::new(BufReader::new(File::open(source)?))?.into_frames();
    let mut encoder = GifEncoder::new_with_speed(w, speed);
    encoder.set_repeat(Repeat::Infinite)?;
    for frame in frames {
        let frame = frame?;
        let delay = frame.delay();
        let mut buffer = frame.into_buffer();
        if scale != 100 {
            let (width, height) = scaled(buffer.width(), buffer.height(), scale);
            buffer = imageops::resize(&buffer, width, height, FilterType::Lanczos3);
        }
        encoder.encode_frame(Frame::from_parts(buffer, 0, 0, delay))?;
    }
    Ok(())
}

/// One-page PDF at 96 DPI holding `jpeg` as a DCT image.
fn pdf_with_jpeg(jpeg: &[u8], width: u32, height: u32) -> Vec<u8> {
    let pw = width as f32 * 0.75;
    let ph = height as f32 * 0.75;
    let content = format!("q {pw:.2} 0 0 {ph:.2} 0 0 cm /Im0 Do Q");
    let mut buf = b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n".to_vec();
    let mut offsets = [0usize; 6];
    let mut object = |buf: &mut Vec<u8>, n: usize, body: &[u8]| {
        offsets[n] = buf.len();
        buf.extend_from_slice(format!("{n} 0 obj\n").as_bytes());
        buf.extend_from_slice(body);
        buf.extend_from_slice(b"endobj\n");
    };
    object(&mut buf, 1, b"<< /Type /Catalog /Pages 2 0 R >>\n");
    object(&mut buf, 2, b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>\n");
    object(
        &mut buf,
        3,
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {pw:.2} {ph:.2}] /Resources << /XObject << /Im0 4 0 R >> >> /Contents 5 0 R >>\n"
        )
        .as_bytes(),
    );
    let mut image = format!(
        "<< /Type /XObject /Subtype /Image /Width {width} /Height {height} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode /Length {} >>\nstream\n",
        jpeg.len()
    )
    .into_bytes();
    image.extend_from_slice(jpeg);
    image.extend_from_slice(b"\nendstream\n");
    object(&mut buf, 4, &image);
    object(
        &mut buf,
        5,
        format!(
            "<< /Length {} >>\nstream\n{content}\nendstream\n",
            content.len()
        )
        .as_bytes(),
    );
    let xref = buf.len();
    buf.extend_from_slice(b"xref\n0 6\n0000000000 65535 f \n");
    for offset in &offsets[1..] {
        buf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    buf.extend_from_slice(
        format!("trailer\n<< /Size 6 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").as_bytes(),
    );
    buf
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Delay, GenericImageView};
    use std::sync::atomic::{AtomicU64, Ordering};

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(label: &str) -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let path = std::env::temp_dir().join(format!(
                "pixora-convert-{label}-{}-{}",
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

    fn write_png(path: &Path, width: u32, height: u32, alpha: u8) {
        RgbaImage::from_pixel(width, height, image::Rgba([200, 30, 30, alpha]))
            .save(path)
            .expect("write png");
    }

    #[test]
    fn pdf_xref_offsets_point_at_objects() {
        let pdf = pdf_with_jpeg(b"\xFF\xD8test\xFF\xD9", 4, 3);
        assert!(pdf.starts_with(b"%PDF-1.4"));
        assert!(pdf.ends_with(b"%%EOF\n"));
        let text = String::from_utf8_lossy(&pdf);
        assert!(text.contains("/Width 4 /Height 3"));
        assert!(text.contains("/MediaBox [0 0 3.00 2.25]"));

        let xref = pdf
            .windows(6)
            .position(|w| w == b"\nxref\n")
            .expect("xref table")
            + 1;
        let table = String::from_utf8_lossy(&pdf[xref..]).into_owned();
        let entries: Vec<&str> = table.lines().skip(3).take(5).collect();
        for (i, entry) in entries.iter().enumerate() {
            let offset: usize = entry[..10].parse().expect("offset");
            assert!(
                pdf[offset..].starts_with(format!("{} 0 obj", i + 1).as_bytes()),
                "object {} offset",
                i + 1
            );
        }
        let tail = String::from_utf8_lossy(&pdf[xref..]);
        let start = tail.rfind("startxref\n").expect("startxref") + "startxref\n".len();
        let pointed: usize = tail[start..].lines().next().unwrap().parse().unwrap();
        assert_eq!(pointed, xref);
    }

    #[test]
    fn convert_writes_each_format_next_to_source() {
        let temp = TempDir::new("formats");
        let source = temp.0.join("a.png");
        write_png(&source, 40, 20, 255);

        for (target, scale, name, size) in [
            (Target::Png, 75, "a_75.png", (30, 15)),
            (Target::Jpg, 100, "a.jpg", (40, 20)),
            (Target::Webp, 25, "a_25.webp", (10, 5)),
            (Target::Gif, 100, "a.gif", (40, 20)),
            (Target::GifLow, 100, "a_low.gif", (20, 10)),
            (Target::Ico, 100, "a.ico", (256, 256)),
        ] {
            let out = convert(&source, target, scale).expect("convert");
            assert_eq!(out, temp.0.join(name));
            let image = image::open(&out).expect("decode output");
            assert_eq!(image.dimensions(), size, "{name}");
        }
        let pdf = convert(&source, Target::Pdf, 100).expect("convert pdf");
        assert_eq!(pdf, temp.0.join("a.pdf"));
        assert!(fs::read(pdf).unwrap().starts_with(b"%PDF-"));
    }

    #[test]
    fn convert_never_overwrites() {
        let temp = TempDir::new("overwrite");
        let source = temp.0.join("a.png");
        write_png(&source, 4, 4, 255);

        assert_eq!(
            convert(&source, Target::Jpg, 100).unwrap(),
            temp.0.join("a.jpg")
        );
        assert_eq!(
            convert(&source, Target::Jpg, 100).unwrap(),
            temp.0.join("a (2).jpg")
        );
    }

    #[test]
    fn jpg_flattens_transparency_to_white() {
        let temp = TempDir::new("alpha");
        let source = temp.0.join("a.png");
        write_png(&source, 2, 2, 0);

        let out = convert(&source, Target::Jpg, 100).unwrap();
        let rgb = image::open(out).unwrap().to_rgb8();
        assert!(rgb.pixels().all(|p| p.0.iter().all(|c| *c >= 250)));
    }

    #[test]
    fn gif_animation_keeps_frames_at_low_quality() {
        let temp = TempDir::new("anim");
        let source = temp.0.join("a.gif");
        let frames = [
            Frame::from_parts(
                RgbaImage::from_pixel(8, 8, image::Rgba([255, 0, 0, 255])),
                0,
                0,
                Delay::from_numer_denom_ms(50, 1),
            ),
            Frame::from_parts(
                RgbaImage::from_pixel(8, 8, image::Rgba([0, 0, 255, 255])),
                0,
                0,
                Delay::from_numer_denom_ms(50, 1),
            ),
        ];
        GifEncoder::new(File::create(&source).unwrap())
            .encode_frames(frames)
            .unwrap();

        let out = convert(&source, Target::GifLow, 100).unwrap();
        assert_eq!(out, temp.0.join("a_low.gif"));
        let frames = GifDecoder::new(BufReader::new(File::open(out).unwrap()))
            .unwrap()
            .into_frames()
            .collect_frames()
            .unwrap();
        assert_eq!(frames.len(), 2);
        assert!(frames.iter().all(|f| f.buffer().dimensions() == (4, 4)));
    }

    #[test]
    fn is_noop_matches_same_format_at_full_size() {
        assert!(is_noop(Path::new("x.jpeg"), Target::Jpg, 100));
        assert!(is_noop(Path::new("x.jfif"), Target::Jpg, 100));
        assert!(!is_noop(Path::new("x.jpg"), Target::Jpg, 75));
        assert!(!is_noop(Path::new("x.gif"), Target::GifLow, 100));
        assert!(!is_noop(Path::new("x.png"), Target::Pdf, 100));
    }
}
