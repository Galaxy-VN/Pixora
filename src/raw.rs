//! Camera RAW through rawler: the camera's embedded JPEG preview when there is one, else a raw develop.
use std::path::Path;

use anyhow::{Context as _, Result};
use image::DynamicImage;
use image::metadata::Orientation;
use rawler::decoders::RawDecodeParams;
use rawler::imgop::develop::RawDevelop;
use rawler::rawsource::RawSource;

fn orientation(raw: &rawler::RawImage) -> Orientation {
    Orientation::from_exif(raw.orientation.to_u16() as u8).unwrap_or(Orientation::NoTransforms)
}

/// Decodes `path` upright. `thumbnail` prefers the small embedded thumbnail for the gallery.
pub fn decode(path: &Path, thumbnail: bool) -> Result<DynamicImage> {
    let src = RawSource::new(path).map_err(|e| anyhow::anyhow!("RAW decode failed: {e}"))?;
    let decoder =
        rawler::get_decoder(&src).map_err(|e| anyhow::anyhow!("RAW decode failed: {e}"))?;
    let params = RawDecodeParams::default();
    let header = decoder.raw_image(&src, &params, true).ok();

    let mut image = None;
    if thumbnail {
        if let Ok(Some(img)) = decoder.thumbnail_image(&src, &params) {
            image = Some(img);
        } else if let Ok(Some(img)) = decoder.preview_image(&src, &params) {
            image = Some(img);
        } else if let Ok(Some(img)) = decoder.full_image(&src, &params) {
            image = Some(img);
        }
    } else if let Ok(Some(img)) = decoder.full_image(&src, &params) {
        image = Some(img);
    } else if let Ok(Some(img)) = decoder.preview_image(&src, &params) {
        image = Some(img);
    }
    let image = match image {
        Some(img) => img,
        None => {
            let raw = decoder
                .raw_image(&src, &params, false)
                .map_err(|e| anyhow::anyhow!("RAW decode failed: {e}"))?;
            RawDevelop::default()
                .develop_intermediate(&raw)
                .map_err(|e| anyhow::anyhow!("RAW decode failed: {e}"))?
                .to_dynamic_image()
                .context("RAW develop produced no image")?
        }
    };
    let mut image = image;
    if let Some(header) = header {
        image.apply_orientation(orientation(&header));
    }
    Ok(image)
}

/// Display size (after orientation) of the developed RAW, read without decoding pixels.
pub fn dimensions(path: &Path) -> Result<(u32, u32)> {
    let src = RawSource::new(path).map_err(|e| anyhow::anyhow!("RAW decode failed: {e}"))?;
    let decoder =
        rawler::get_decoder(&src).map_err(|e| anyhow::anyhow!("RAW decode failed: {e}"))?;
    let raw = decoder
        .raw_image(&src, &RawDecodeParams::default(), true)
        .map_err(|e| anyhow::anyhow!("RAW decode failed: {e}"))?;
    let (w, h) = raw
        .crop_area
        .as_ref()
        .map_or((raw.width, raw.height), |r| (r.d.w, r.d.h));
    Ok(if matches!(raw.orientation.to_u16(), 5..=8) {
        (h as u32, w as u32)
    } else {
        (w as u32, h as u32)
    })
}

pub struct RawInfo {
    pub make: Option<String>,
    pub model: Option<String>,
    pub lens: Option<String>,
    /// EXIF form "YYYY:MM:DD HH:MM:SS".
    pub taken: Option<String>,
}

fn nonempty(s: String) -> Option<String> {
    let s = s.trim().to_owned();
    (!s.is_empty()).then_some(s)
}

/// Camera metadata for RAW formats kamadak-exif cannot parse (CR3, RAF, ORF, RW2…).
pub fn metadata(path: &Path) -> Option<RawInfo> {
    let src = RawSource::new(path).ok()?;
    let decoder = rawler::get_decoder(&src).ok()?;
    let md = decoder
        .raw_metadata(&src, &RawDecodeParams::default())
        .ok()?;
    Some(RawInfo {
        make: nonempty(md.make),
        model: nonempty(md.model),
        lens: nonempty(
            md.exif
                .lens_model
                .or_else(|| md.lens.map(|l| l.lens_model))
                .unwrap_or_default(),
        ),
        taken: md.exif.date_time_original,
    })
}
