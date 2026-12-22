use std::fs::{self, OpenOptions};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};

use anyhow::{Result, bail};
use image::codecs::jpeg::JpegEncoder;
use image::{DynamicImage, ImageFormat};

use crate::scan::{is_editable, move_no_replace, unique_path};
use crate::thumbs::decode_oriented;

#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Transform {
    pub quarter_turns: u8,
    pub flip_h: bool,
    pub flip_v: bool,
    pub crop: Option<[f32; 4]>,
}

pub fn apply(mut image: DynamicImage, transform: &Transform) -> DynamicImage {
    match transform.quarter_turns % 4 {
        1 => image = image.rotate90(),
        2 => image = image.rotate180(),
        3 => image = image.rotate270(),
        _ => {}
    }
    if transform.flip_h {
        image = image.fliph();
    }
    if transform.flip_v {
        image = image.flipv();
    }
    if let Some([x, y, width, height]) = transform.crop {
        let image_width = image.width() as f32;
        let image_height = image.height() as f32;
        let left = (x.clamp(0.0, 1.0) * image_width).round() as u32;
        let top = (y.clamp(0.0, 1.0) * image_height).round() as u32;
        let left = left.min(image.width().saturating_sub(1));
        let top = top.min(image.height().saturating_sub(1));
        let width = (width.clamp(0.0, 1.0) * image_width)
            .round()
            .clamp(1.0, (image.width() - left) as f32) as u32;
        let height = (height.clamp(0.0, 1.0) * image_height)
            .round()
            .clamp(1.0, (image.height() - top) as f32) as u32;
        image = image.crop_imm(left, top, width, height);
    }
    image
}

pub fn save_edited(source: &Path, transform: &Transform) -> Result<PathBuf> {
    if !is_editable(source) {
        bail!("Unsupported editable format: {}", source.display());
    }
    let image = apply(decode_oriented(source)?, transform);
    let parent = source.parent().unwrap_or_else(|| Path::new("."));
    let stem = source.file_stem().unwrap_or_default().to_string_lossy();
    let extension = source.extension().unwrap_or_default().to_string_lossy();
    let jpeg = ["jpg", "jpeg", "jfif"]
        .iter()
        .any(|e| extension.eq_ignore_ascii_case(e));
    let format = if jpeg {
        None
    } else {
        Some(
            ImageFormat::from_extension(extension.as_ref())
                .ok_or_else(|| anyhow::anyhow!("Unsupported editable format: {extension}"))?,
        )
    };

    let (temporary, file) = loop {
        let candidate = unique_path(parent, &format!(".{stem}_edited.tmp"), "");
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(file) => break (candidate, file),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error.into()),
        }
    };
    let encoded = (|| -> Result<()> {
        let mut writer = BufWriter::new(file);
        if jpeg {
            let rgb = image.to_rgb8();
            JpegEncoder::new_with_quality(&mut writer, 92).encode_image(&rgb)?;
        } else {
            let format = format.ok_or_else(|| anyhow::anyhow!("Missing image format"))?;
            // shortcut: edited copy drops EXIF; copy it with a metadata crate if users ask
            image.write_to(&mut writer, format)?;
        }
        writer.flush()?;
        Ok(())
    })();
    if let Err(error) = encoded {
        let _ = fs::remove_file(&temporary);
        return Err(error);
    }

    let mut destination = unique_path(parent, &format!("{stem}_edited"), &extension);
    loop {
        match move_no_replace(&temporary, &destination) {
            Ok(()) => return Ok(destination),
            Err(error)
                if error
                    .raw_os_error()
                    .is_some_and(|code| code == 80 || code == 183) =>
            {
                destination = unique_path(parent, &format!("{stem}_edited"), &extension);
            }
            Err(error) => {
                let _ = fs::remove_file(&temporary);
                return Err(error.into());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{GenericImageView, Rgb, RgbImage};
    use std::sync::atomic::{AtomicU64, Ordering};

    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let path = std::env::temp_dir().join(format!(
                "pixora-edit-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            std::fs::create_dir_all(&path).expect("create test directory");
            Self(path)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn sample() -> DynamicImage {
        DynamicImage::ImageRgb8(RgbImage::from_fn(4, 2, |x, y| {
            Rgb([x as u8 * 50, y as u8 * 100, 20])
        }))
    }

    #[test]
    fn rotate_and_flip_pixels() {
        let rotated = apply(
            sample(),
            &Transform {
                quarter_turns: 1,
                ..Default::default()
            },
        );
        assert_eq!(rotated.dimensions(), (2, 4));

        let original = sample();
        let flipped = apply(
            original.clone(),
            &Transform {
                flip_h: true,
                ..Default::default()
            },
        );
        assert_eq!(flipped.get_pixel(3, 0), original.get_pixel(0, 0));
    }

    #[test]
    fn crop_uses_right_half() {
        let cropped = apply(
            sample(),
            &Transform {
                crop: Some([0.5, 0.0, 0.5, 1.0]),
                ..Default::default()
            },
        );
        assert_eq!(cropped.dimensions(), (2, 2));
        assert_eq!(cropped.get_pixel(0, 0), sample().get_pixel(2, 0));
        assert_eq!(cropped.get_pixel(1, 1), sample().get_pixel(3, 1));
    }

    #[test]
    fn save_copy_uses_unique_names() {
        let temp = TempDir::new();
        let source = temp.0.join("x.png");
        sample().save(&source).expect("write source image");
        let original = std::fs::read(&source).expect("read source bytes");

        let first = save_edited(&source, &Transform::default()).expect("save first copy");
        let second = save_edited(&source, &Transform::default()).expect("save second copy");
        assert_eq!(first, temp.0.join("x_edited.png"));
        assert_eq!(second, temp.0.join("x_edited (2).png"));
        assert_eq!(std::fs::read(&source).unwrap(), original);
    }

    #[test]
    fn jpeg_copy_is_decodable_and_source_bytes_are_unchanged() {
        let temp = TempDir::new();
        for (source_name, edited_name) in [("x.jpg", "x_edited.jpg"), ("y.jfif", "y_edited.jfif")] {
            let source = temp.0.join(source_name);
            sample().save(&source).expect("write source JPEG");
            let original = std::fs::read(&source).expect("read source bytes");

            let edited = save_edited(&source, &Transform::default()).expect("save edited JPEG");
            assert_eq!(edited, temp.0.join(edited_name));
            assert_eq!(std::fs::read(&source).unwrap(), original);
            assert_eq!(image::open(edited).unwrap().dimensions(), (4, 2));
        }
    }
}
