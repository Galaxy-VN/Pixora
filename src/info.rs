use std::fs::{self, File};
use std::io::BufReader;
use std::path::Path;

use anyhow::Result;
use exif::{Exif, Field, Reader, Tag, Value};
use image::DynamicImage;

use crate::thumbs::decode_oriented;

#[derive(Debug)]
pub struct PhotoInfo {
    pub rows: Vec<(&'static str, String)>,
    pub histogram: [u32; 64],
}

pub fn read_info(path: &Path) -> Result<PhotoInfo> {
    let mut rows = Vec::new();
    let metadata = fs::metadata(path)?;
    rows.push((
        "File",
        path.file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned(),
    ));
    rows.push((
        "Size",
        format!("{:.1} MB", metadata.len() as f64 / 1_000_000.0),
    ));
    if crate::scan::is_video(path) {
        let probe = crate::video::probe(path)?;
        let (width, height) = probe.display_size();
        rows.push(("Dimensions", format!("{width} × {height}")));
        rows.push(("Duration", crate::video::format_time(probe.duration)));
        rows.push((
            "Video",
            match probe.frame_rate {
                Some(fps) => format!("{} · {fps:.2} fps", probe.video_codec),
                None => probe.video_codec.to_string(),
            },
        ));
        rows.push(("Audio", probe.audio_codec.unwrap_or("None").to_string()));
        let histogram = luma_histogram(crate::video::thumbnail(path, 512)?);
        return Ok(PhotoInfo { rows, histogram });
    }
    let (width, height) = crate::thumbs::read_dimensions(path)?;
    rows.push(("Dimensions", format!("{width} × {height}")));

    let exif = File::open(path).ok().and_then(|file| {
        Reader::new()
            .read_from_container(&mut BufReader::new(file))
            .ok()
    });
    if let Some(exif) = exif {
        push_display(&mut rows, &exif, "Taken", Tag::DateTimeOriginal);
        let camera = [Tag::Make, Tag::Model]
            .into_iter()
            .filter_map(|tag| field(&exif, tag))
            .map(|field| field.display_value().to_string())
            .collect::<Vec<_>>()
            .join(" ");
        if !camera.is_empty() {
            rows.push(("Camera", camera));
        }
        for (label, tag) in [
            ("Lens", Tag::LensModel),
            ("Exposure", Tag::ExposureTime),
            ("Aperture", Tag::FNumber),
            ("ISO", Tag::PhotographicSensitivity),
            ("Focal length", Tag::FocalLength),
        ] {
            if let Some(value) = field(&exif, tag) {
                rows.push((label, value.display_value().with_unit(&exif).to_string()));
            }
        }
        let latitude = gps_decimal(&exif, Tag::GPSLatitude, Tag::GPSLatitudeRef);
        let longitude = gps_decimal(&exif, Tag::GPSLongitude, Tag::GPSLongitudeRef);
        if let (Some(latitude), Some(longitude)) = (latitude, longitude) {
            rows.push(("GPS", format!("{latitude:.5}, {longitude:.5}")));
        }
    } else if crate::scan::is_raw(path)
        && let Some(raw) = crate::raw::metadata(path)
    {
        if let Some(taken) = raw.taken {
            rows.push(("Taken", taken.replacen(':', "-", 2)));
        }
        let camera = [raw.make, raw.model]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" ");
        if !camera.is_empty() {
            rows.push(("Camera", camera));
        }
        if let Some(lens) = raw.lens {
            rows.push(("Lens", lens));
        }
    }

    let histogram = luma_histogram(decode_oriented(path)?);

    Ok(PhotoInfo { rows, histogram })
}

fn luma_histogram(image: DynamicImage) -> [u32; 64] {
    let mut histogram = [0; 64];
    let rgb = if image.width() > 512 || image.height() > 512 {
        image.thumbnail(512, 512)
    } else {
        image
    }
    .to_rgb8();
    for pixel in rgb.as_chunks::<3>().0 {
        let luma =
            (299 * u32::from(pixel[0]) + 587 * u32::from(pixel[1]) + 114 * u32::from(pixel[2]))
                / 1000;
        histogram[(luma >> 2) as usize] += 1;
    }
    histogram
}

fn field(exif: &Exif, tag: Tag) -> Option<&Field> {
    exif.fields().find(|field| field.tag == tag)
}

fn push_display(
    rows: &mut Vec<(&'static str, String)>,
    exif: &Exif,
    label: &'static str,
    tag: Tag,
) {
    if let Some(value) = field(exif, tag) {
        rows.push((label, value.display_value().to_string()));
    }
}

fn gps_decimal(exif: &Exif, tag: Tag, reference_tag: Tag) -> Option<f64> {
    let Value::Rational(parts) = &field(exif, tag)?.value else {
        return None;
    };
    if parts.len() < 3 {
        return None;
    }
    let degrees = rational(parts[0])?;
    let minutes = rational(parts[1])?;
    let seconds = rational(parts[2])?;
    let mut decimal = degrees + minutes / 60.0 + seconds / 3600.0;
    let reference = field(exif, reference_tag)
        .map(|field| field.display_value().to_string())
        .unwrap_or_default()
        .trim()
        .to_ascii_uppercase();
    if reference == "S" || reference == "W" {
        decimal = -decimal;
    }
    Some(decimal)
}

fn rational(value: exif::Rational) -> Option<f64> {
    (value.denom != 0).then(|| f64::from(value.num) / f64::from(value.denom))
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::RgbImage;
    use std::sync::atomic::{AtomicU64, Ordering};

    struct TempDir(std::path::PathBuf);

    impl TempDir {
        fn new() -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let path = std::env::temp_dir().join(format!(
                "pixora-info-{}-{}",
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

    #[test]
    fn white_png_has_dimensions_and_full_histogram_bin() {
        let temp = TempDir::new();
        let path = temp.0.join("white.png");
        RgbImage::from_pixel(64, 64, image::Rgb([255, 255, 255]))
            .save(&path)
            .expect("write test PNG");

        let info = read_info(&path).expect("read photo info");
        assert!(
            info.rows
                .iter()
                .any(|(label, value)| *label == "Dimensions" && value == "64 × 64")
        );
        assert_eq!(info.histogram[63], 4096);
        assert!(info.histogram[..63].iter().all(|count| *count == 0));
    }
}
