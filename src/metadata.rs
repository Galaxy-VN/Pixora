//! Removes EXIF, GPS, XMP, IPTC and comments from JPEG, PNG and WebP without re-encoding.
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use anyhow::{Result, bail, ensure};
use image::ImageDecoder;
use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::PngEncoder;
use image::metadata::Orientation;

use crate::scan::create_unique;
use crate::thumbs::decode_oriented;

#[derive(Clone, Copy)]
enum Kind {
    Jpeg,
    Png,
    Webp,
}

/// The format comes from the extension, compared case-insensitively.
fn kind(path: &Path) -> Option<Kind> {
    let ext = path.extension()?.to_string_lossy().to_lowercase();
    match ext.as_str() {
        "jpg" | "jpeg" | "jfif" => Some(Kind::Jpeg),
        "png" => Some(Kind::Png),
        "webp" => Some(Kind::Webp),
        _ => None,
    }
}

pub fn can_strip(path: &Path) -> bool {
    kind(path).is_some()
}

/// Writes `name_clean.ext` next to `source` without metadata and returns its path.
pub fn strip_metadata(source: &Path) -> Result<PathBuf> {
    let Some(kind) = kind(source) else {
        bail!("Remove metadata supports JPEG, PNG and WebP");
    };
    let data = fs::read(source)?;
    let rotated = image::ImageReader::open(source)?
        .with_guessed_format()?
        .into_decoder()?
        .orientation()?
        != Orientation::NoTransforms;
    let out = if rotated {
        // Dropping EXIF would lose the rotation, so bake it into the pixels instead (re-encodes).
        reencode(kind, source)?
    } else {
        match kind {
            Kind::Jpeg => strip_jpeg(&data)?,
            Kind::Png => strip_png(&data)?,
            Kind::Webp => strip_webp(&data)?,
        }
    };

    let parent = source.parent().unwrap_or_else(|| Path::new("."));
    let stem = source.file_stem().unwrap_or_default().to_string_lossy();
    let ext = source.extension().unwrap_or_default().to_string_lossy();
    let (path, mut file) = create_unique(parent, &format!("{stem}_clean"), &ext)?;
    if let Err(error) = file.write_all(&out).and_then(|()| file.flush()) {
        drop(file);
        let _ = fs::remove_file(&path);
        return Err(error.into());
    }
    Ok(path)
}

fn reencode(kind: Kind, source: &Path) -> Result<Vec<u8>> {
    let image = decode_oriented(source)?;
    let mut v = Vec::new();
    match kind {
        Kind::Jpeg => JpegEncoder::new_with_quality(&mut v, 92).encode_image(&image.to_rgb8())?,
        Kind::Png => image.write_with_encoder(PngEncoder::new(&mut v))?,
        Kind::Webp => {
            let rgba = image.to_rgba8();
            v = webp::Encoder::from_rgba(rgba.as_raw(), rgba.width(), rgba.height())
                .encode_lossless()
                .to_vec();
        }
    }
    Ok(v)
}

/// APP1 (EXIF, XMP), APP3–APP13 (IPTC is APP13), APP15 and COM.
/// APP0 (JFIF), APP2 (ICC profile) and APP14 (Adobe colour transform) stay: they change colours.
fn is_metadata_segment(m: u8) -> bool {
    m == 0xE1 || (0xE3..=0xED).contains(&m) || m == 0xEF || m == 0xFE
}

fn strip_jpeg(data: &[u8]) -> Result<Vec<u8>> {
    ensure!(data.starts_with(&[0xFF, 0xD8]), "Not a JPEG file");
    let mut out = data[..2].to_vec();
    let mut pos = 2;
    loop {
        ensure!(pos + 1 < data.len(), "Truncated JPEG");
        ensure!(data[pos] == 0xFF, "Corrupt JPEG marker");
        let m = data[pos + 1];
        match m {
            0xFF => pos += 1,
            0xDA => {
                out.extend_from_slice(&data[pos..]);
                return Ok(out);
            }
            0xD9 => bail!("JPEG has no image data"),
            0x01 | 0xD0..=0xD7 => {
                out.extend_from_slice(&data[pos..pos + 2]);
                pos += 2;
            }
            _ => {
                ensure!(pos + 4 <= data.len(), "Truncated JPEG");
                let len = usize::from(u16::from_be_bytes([data[pos + 2], data[pos + 3]]));
                ensure!(len >= 2, "Corrupt JPEG segment");
                let end = pos + 2 + len;
                ensure!(end <= data.len(), "Truncated JPEG");
                if !is_metadata_segment(m) {
                    out.extend_from_slice(&data[pos..end]);
                }
                pos = end;
            }
        }
    }
}

fn strip_png(data: &[u8]) -> Result<Vec<u8>> {
    ensure!(data.starts_with(b"\x89PNG\r\n\x1a\n"), "Not a PNG file");
    let mut out = data[..8].to_vec();
    let mut pos = 8;
    loop {
        ensure!(pos + 12 <= data.len(), "Truncated PNG");
        let len =
            u32::from_be_bytes([data[pos], data[pos + 1], data[pos + 2], data[pos + 3]]) as usize;
        let end = pos + 12 + len;
        ensure!(end <= data.len(), "Truncated PNG");
        let kind = &data[pos + 4..pos + 8];
        if !matches!(kind, b"eXIf" | b"tEXt" | b"zTXt" | b"iTXt" | b"tIME") {
            out.extend_from_slice(&data[pos..end]);
        }
        pos = end;
        if kind == b"IEND" {
            return Ok(out);
        }
    }
}

fn strip_webp(data: &[u8]) -> Result<Vec<u8>> {
    ensure!(
        data.len() >= 12 && &data[0..4] == b"RIFF" && &data[8..12] == b"WEBP",
        "Not a WebP file"
    );
    let riff_end = 8 + u32::from_le_bytes([data[4], data[5], data[6], data[7]]) as usize;
    ensure!(riff_end <= data.len(), "Truncated WebP");
    let mut out = data[..12].to_vec();
    let mut pos = 12;
    while pos + 8 <= riff_end {
        let fourcc = &data[pos..pos + 4];
        let size = u32::from_le_bytes([data[pos + 4], data[pos + 5], data[pos + 6], data[pos + 7]])
            as usize;
        ensure!(pos + 8 + size <= riff_end, "Truncated WebP");
        // Chunks are padded to an even size.
        let end = (pos + 8 + size + (size & 1)).min(riff_end);
        match fourcc {
            b"EXIF" | b"XMP " => {}
            b"VP8X" => {
                let start = out.len();
                out.extend_from_slice(&data[pos..end]);
                if size >= 1 {
                    out[start + 8] &= !0x0C;
                }
            }
            _ => out.extend_from_slice(&data[pos..end]),
        }
        pos = end;
    }
    let size = u32::try_from(out.len() - 8)?;
    out[4..8].copy_from_slice(&size.to_le_bytes());
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::codecs::webp::WebPEncoder;
    use image::{ExtendedColorType, ImageEncoder};
    use std::fs::File;
    use std::io::BufReader;
    use std::sync::atomic::{AtomicU64, Ordering};

    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let path = std::env::temp_dir().join(format!(
                "pixora-metadata-{}-{}",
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

    /// Little-endian TIFF/EXIF block holding only Orientation = `o`.
    fn exif_orientation(o: u16) -> Vec<u8> {
        let mut v = b"II*\0".to_vec();
        v.extend(8u32.to_le_bytes());
        v.extend(1u16.to_le_bytes());
        v.extend(0x0112u16.to_le_bytes());
        v.extend(3u16.to_le_bytes());
        v.extend(1u32.to_le_bytes());
        v.extend(o.to_le_bytes());
        v.extend(0u16.to_le_bytes());
        v.extend(0u32.to_le_bytes());
        v
    }

    fn rgb_pixels() -> Vec<u8> {
        (0..4u8)
            .flat_map(|y| (0..8u8).flat_map(move |x| [x * 30, y * 60, 100]))
            .collect()
    }

    fn has_exif(path: &Path) -> bool {
        exif::Reader::new()
            .read_from_container(&mut BufReader::new(File::open(path).unwrap()))
            .is_ok()
    }

    fn jpeg(dir: &Path, orientation: u16) -> PathBuf {
        let path = dir.join("src.jpg");
        let mut bytes = Vec::new();
        let mut encoder = JpegEncoder::new_with_quality(&mut bytes, 90);
        encoder
            .set_exif_metadata(exif_orientation(orientation))
            .unwrap();
        encoder
            .write_image(&rgb_pixels(), 8, 4, ExtendedColorType::Rgb8)
            .unwrap();
        fs::write(&path, bytes).unwrap();
        path
    }

    #[test]
    fn strip_jpeg_keeps_pixels_and_drops_exif() {
        let temp = TempDir::new();
        let src = jpeg(&temp.0, 1);
        assert!(has_exif(&src));
        let jfif = temp.0.join("copy.jfif");
        fs::copy(&src, &jfif).unwrap();
        for (input, expected) in [(&src, "src_clean.jpg"), (&jfif, "copy_clean.jfif")] {
            let out = strip_metadata(input).unwrap();
            assert_eq!(out, temp.0.join(expected));
            assert!(!has_exif(&out));
            assert_eq!(
                image::open(input).unwrap().to_rgb8(),
                image::open(&out).unwrap().to_rgb8()
            );
        }
    }

    #[test]
    fn strip_rotated_jpeg_bakes_orientation() {
        let temp = TempDir::new();
        let src = jpeg(&temp.0, 6);
        assert!(has_exif(&src));
        let out = strip_metadata(&src).unwrap();
        assert!(!has_exif(&out));
        let image = image::open(&out).unwrap();
        assert_eq!((image.width(), image.height()), (4, 8));
    }

    #[test]
    fn strip_png_drops_exif_chunk() {
        let temp = TempDir::new();
        let src = temp.0.join("src.png");
        let mut bytes = Vec::new();
        let mut encoder = PngEncoder::new(&mut bytes);
        encoder.set_exif_metadata(exif_orientation(1)).unwrap();
        encoder
            .write_image(&rgb_pixels(), 8, 4, ExtendedColorType::Rgb8)
            .unwrap();
        fs::write(&src, bytes).unwrap();
        assert!(has_exif(&src));
        let out = strip_metadata(&src).unwrap();
        let data = fs::read(&out).unwrap();
        assert!(!data.windows(4).any(|w| w == b"eXIf"));
        assert_eq!(
            image::open(&src).unwrap().to_rgb8(),
            image::open(&out).unwrap().to_rgb8()
        );
    }

    #[test]
    fn strip_webp_drops_exif_and_clears_flag() {
        let temp = TempDir::new();
        let src = temp.0.join("src.webp");
        let rgba: Vec<u8> = rgb_pixels()
            .chunks(3)
            .flat_map(|p| [p[0], p[1], p[2], 255])
            .collect();
        let mut bytes = Vec::new();
        let mut encoder = WebPEncoder::new_lossless(&mut bytes);
        encoder.set_exif_metadata(exif_orientation(1)).unwrap();
        encoder
            .write_image(&rgba, 8, 4, ExtendedColorType::Rgba8)
            .unwrap();
        fs::write(&src, bytes).unwrap();
        assert!(fs::read(&src).unwrap().windows(4).any(|w| w == b"EXIF"));
        let out = strip_metadata(&src).unwrap();
        let data = fs::read(&out).unwrap();
        assert!(!data.windows(4).any(|w| w == b"EXIF"));
        assert_eq!(&data[12..16], b"VP8X");
        assert_eq!(data[20] & 0x0C, 0);
        assert_eq!(
            image::open(&src).unwrap().to_rgba8(),
            image::open(&out).unwrap().to_rgba8()
        );
    }

    #[test]
    fn strip_rejects_truncated_jpeg() {
        assert!(strip_jpeg(&[0xFF, 0xD8, 0xFF, 0xE1, 0x00]).is_err());
    }

    #[test]
    fn can_strip_only_supported_formats() {
        for name in ["a.JPG", "b.png", "c.webp"] {
            assert!(can_strip(Path::new(name)), "{name}");
        }
        for name in ["d.gif", "e.avif", "f.tiff"] {
            assert!(!can_strip(Path::new(name)), "{name}");
        }
    }
}
