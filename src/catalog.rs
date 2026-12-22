//! Photo metadata for the structured filters, and perceptual fingerprints for finding duplicates.
//! Pure functions only, so it is testable without GPUI.
use std::collections::{BTreeMap, HashMap};
use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};

use exif::{DateTime, In, Reader, Tag, Value};

#[derive(Clone, Default, Debug, PartialEq)]
pub struct PhotoMeta {
    pub camera: Option<String>,
    pub lens: Option<String>,
    pub year: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Criterion {
    Format,
    Camera,
    Lens,
    Year,
}

impl Criterion {
    pub const ALL: [Criterion; 4] = [Self::Format, Self::Camera, Self::Lens, Self::Year];

    pub fn label(self) -> &'static str {
        match self {
            Self::Format => "Format",
            Self::Camera => "Camera",
            Self::Lens => "Lens",
            Self::Year => "Year",
        }
    }
}

/// The chosen value per criterion, indexed by `criterion as usize`.
#[derive(Clone, Default, PartialEq)]
pub struct MetaFilter {
    values: [Option<String>; 4],
}

impl MetaFilter {
    pub fn get(&self, c: Criterion) -> Option<&str> {
        self.values[c as usize].as_deref()
    }

    pub fn set(&mut self, c: Criterion, value: Option<String>) {
        self.values[c as usize] = value;
    }

    pub fn active_count(&self) -> usize {
        self.values.iter().flatten().count()
    }

    /// A photo whose metadata has not loaded yet does not match a Camera, Lens or Year criterion.
    pub fn matches(&self, path: &Path, meta: Option<&PhotoMeta>) -> bool {
        Criterion::ALL.into_iter().all(|c| {
            self.get(c)
                .is_none_or(|v| value_of(c, path, meta).as_deref() == Some(v))
        })
    }
}

pub fn format_label(path: &Path) -> String {
    let ext = path
        .extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_lowercase();
    match ext.as_str() {
        "jpg" | "jpeg" | "jfif" => "JPEG".into(),
        "tif" | "tiff" => "TIFF".into(),
        "heic" | "heif" | "hif" => "HEIC".into(),
        _ => ext.to_uppercase(),
    }
}

fn ascii(exif: &exif::Exif, tag: Tag) -> Option<String> {
    let field = exif.get_field(tag, In::PRIMARY)?;
    let Value::Ascii(values) = &field.value else {
        return None;
    };
    let text = String::from_utf8_lossy(values.first()?);
    let text = text.trim_matches(|c: char| c.is_whitespace() || c == '\0');
    (!text.is_empty()).then(|| text.to_owned())
}

fn camera_label(make: Option<String>, model: Option<String>) -> Option<String> {
    match (make, model) {
        (Some(make), Some(model)) => {
            let first = make.to_lowercase();
            let first = first.split_whitespace().next().unwrap_or_default();
            if model.to_lowercase().starts_with(first) {
                Some(model)
            } else {
                Some(format!("{make} {model}"))
            }
        }
        (make, model) => make.or(model),
    }
}

/// Photos without EXIF are normal, so any read or parse failure gives empty metadata.
pub fn read_meta(path: &Path) -> PhotoMeta {
    let Ok(file) = File::open(path) else {
        return PhotoMeta::default();
    };
    let Ok(exif) = Reader::new().read_from_container(&mut BufReader::new(file)) else {
        return raw_meta(path);
    };
    let year = exif
        .get_field(Tag::DateTimeOriginal, In::PRIMARY)
        .and_then(|field| match &field.value {
            Value::Ascii(values) => values.first(),
            _ => None,
        })
        .and_then(|bytes| DateTime::from_ascii(bytes).ok())
        .map(|d| d.year.to_string());
    PhotoMeta {
        camera: camera_label(ascii(&exif, Tag::Make), ascii(&exif, Tag::Model)),
        lens: ascii(&exif, Tag::LensModel),
        year,
    }
}

fn raw_meta(path: &Path) -> PhotoMeta {
    if !crate::scan::is_raw(path) {
        return PhotoMeta::default();
    }
    crate::raw::metadata(path).map_or_else(PhotoMeta::default, |raw| PhotoMeta {
        camera: camera_label(raw.make, raw.model),
        lens: raw.lens,
        year: raw.taken.and_then(|t| {
            t.get(..4)
                .filter(|y| y.parse::<u16>().is_ok())
                .map(str::to_owned)
        }),
    })
}

pub fn value_of(c: Criterion, path: &Path, meta: Option<&PhotoMeta>) -> Option<String> {
    match c {
        Criterion::Format => Some(format_label(path)),
        Criterion::Camera => meta?.camera.clone(),
        Criterion::Lens => meta?.lens.clone(),
        Criterion::Year => meta?.year.clone(),
    }
}

/// Distinct values of `c` with their photo counts. Year is newest first; the rest sort by name.
pub fn criterion_values(
    c: Criterion,
    images: &[PathBuf],
    meta: &HashMap<PathBuf, PhotoMeta>,
) -> Vec<(String, usize)> {
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for path in images {
        if let Some(value) = value_of(c, path, meta.get(path)) {
            *counts.entry(value).or_default() += 1;
        }
    }
    let mut values: Vec<_> = counts.into_iter().collect();
    if c == Criterion::Year {
        values.reverse();
    } else {
        values.sort_by_cached_key(|(value, _)| value.to_lowercase());
    }
    values
}

/// 64-bit difference hash plus mean brightness. dHash alone gives every flat image the hash 0,
/// so the brightness check keeps a flat red and a flat blue picture apart.
#[derive(Clone, Copy, Debug)]
pub struct Fingerprint {
    pub dhash: u64,
    pub luma: u8,
    pub pixels: u64,
    pub bytes: u64,
}

/// Hamming distance at or below which two dHashes count as the same picture.
pub const MAX_DISTANCE: u32 = 5;
/// Mean-brightness gap (0–255) above which two pictures never match. Resizing or re-encoding moves
/// the mean by 1–2; a larger gap chains a gradual series of similar shots into one group.
pub const MAX_LUMA_GAP: u8 = 3;

pub fn fingerprint(path: &Path) -> anyhow::Result<Fingerprint> {
    let bytes = std::fs::metadata(path)?.len();
    let image = crate::thumbs::decode_oriented(path)?;
    let pixels = u64::from(image.width()) * u64::from(image.height());
    let small = image.thumbnail(64, 64).to_luma8();
    let tiny = image::imageops::resize(&small, 9, 8, image::imageops::FilterType::Triangle);
    let mut dhash = 0u64;
    for y in 0..8 {
        for x in 0..8 {
            dhash = (dhash << 1) | u64::from(tiny.get_pixel(x, y)[0] > tiny.get_pixel(x + 1, y)[0]);
        }
    }
    let sum: u32 = tiny.pixels().map(|p| u32::from(p[0])).sum();
    Ok(Fingerprint {
        dhash,
        luma: (sum / 72) as u8,
        pixels,
        bytes,
    })
}

pub fn similar(a: &Fingerprint, b: &Fingerprint) -> bool {
    (a.dhash ^ b.dhash).count_ones() <= MAX_DISTANCE && a.luma.abs_diff(b.luma) <= MAX_LUMA_GAP
}

fn find(parent: &mut [usize], mut i: usize) -> usize {
    while parent[i] != i {
        parent[i] = parent[parent[i]];
        i = parent[i];
    }
    i
}

/// Groups of two or more similar photos, best copy first in each group.
pub fn group_duplicates(prints: &[(PathBuf, Fingerprint)]) -> Vec<Vec<PathBuf>> {
    let mut parent: Vec<usize> = (0..prints.len()).collect();
    // shortcut: pairwise O(n²) compare, switch to a BK-tree if folders reach ~20k photos
    for i in 0..prints.len() {
        for j in i + 1..prints.len() {
            if similar(&prints[i].1, &prints[j].1) {
                let (a, b) = (find(&mut parent, i), find(&mut parent, j));
                // The smaller index becomes the root, so roots appear in input order.
                parent[a.max(b)] = a.min(b);
            }
        }
    }
    let mut groups: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for i in 0..prints.len() {
        let root = find(&mut parent, i);
        groups.entry(root).or_default().push(i);
    }
    groups
        .into_values()
        .filter(|members| members.len() >= 2)
        .map(|mut members| {
            members.sort_by_key(|&i| {
                (
                    std::cmp::Reverse(prints[i].1.pixels),
                    std::cmp::Reverse(prints[i].1.bytes),
                    i,
                )
            });
            members.into_iter().map(|i| prints[i].0.clone()).collect()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{GrayImage, Luma};
    use std::fs;
    use std::sync::atomic::{AtomicU64, Ordering};

    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let path = std::env::temp_dir().join(format!(
                "pixora-catalog-{}-{}",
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
    fn format_label_normalizes_aliases() {
        assert_eq!(format_label(Path::new("a.jpg")), "JPEG");
        assert_eq!(format_label(Path::new("b.JPEG")), "JPEG");
        assert_eq!(format_label(Path::new("c.tif")), "TIFF");
        assert_eq!(format_label(Path::new("d.png")), "PNG");
        assert_eq!(format_label(Path::new("e.avif")), "AVIF");
        assert_eq!(format_label(Path::new("f.HEIC")), "HEIC");
        assert_eq!(format_label(Path::new("g.hif")), "HEIC");
        assert_eq!(format_label(Path::new("h.cr3")), "CR3");
        assert_eq!(format_label(Path::new("i.JFIF")), "JPEG");
    }

    #[test]
    fn camera_label_avoids_repeating_make() {
        let s = |v: &str| Some(v.to_owned());
        assert_eq!(
            camera_label(s("Canon"), s("Canon EOS R6")),
            s("Canon EOS R6")
        );
        assert_eq!(
            camera_label(s("NIKON CORPORATION"), s("NIKON D850")),
            s("NIKON D850")
        );
        assert_eq!(camera_label(s("SONY"), s("ILCE-7M3")), s("SONY ILCE-7M3"));
        assert_eq!(camera_label(None, s("X")), s("X"));
        assert_eq!(camera_label(None, None), None);
    }

    #[test]
    fn read_meta_without_exif_is_empty() {
        let temp = TempDir::new();
        let path = temp.0.join("plain.png");
        image::RgbImage::new(4, 4).save(&path).unwrap();
        assert_eq!(read_meta(&path), PhotoMeta::default());
    }

    #[test]
    fn meta_filter_and_values() {
        let paths: Vec<PathBuf> = ["a.jpg", "b.jpg", "c.png"].map(PathBuf::from).into();
        let meta_of = |camera: &str, year: &str| PhotoMeta {
            camera: Some(camera.into()),
            lens: None,
            year: Some(year.into()),
        };
        let meta = HashMap::from([
            (paths[0].clone(), meta_of("X", "2024")),
            (paths[1].clone(), meta_of("Y", "2023")),
            (paths[2].clone(), meta_of("X", "2024")),
        ]);
        assert_eq!(
            criterion_values(Criterion::Year, &paths, &meta),
            [("2024".to_owned(), 2), ("2023".to_owned(), 1)]
        );

        let mut filter = MetaFilter::default();
        filter.set(Criterion::Format, Some("JPEG".into()));
        filter.set(Criterion::Camera, Some("X".into()));
        assert_eq!(filter.active_count(), 2);
        let matching: Vec<_> = paths
            .iter()
            .filter(|p| filter.matches(p, meta.get(*p)))
            .collect();
        assert_eq!(matching, [&paths[0]]);
        assert!(!filter.matches(Path::new("d.jpg"), None));
    }

    #[test]
    fn group_duplicates_finds_resized_copy_only() {
        let temp = TempDir::new();
        let dir = &temp.0;
        let gradient = |w, h, mirrored: bool| {
            GrayImage::from_fn(w, h, |x, _| {
                let v = (x * 256 / w) as u8;
                Luma([if mirrored { 255 - v } else { v }])
            })
        };
        let a = gradient(64, 48, false);
        a.save(dir.join("a.png")).unwrap();
        image::imageops::resize(&a, 32, 24, image::imageops::FilterType::Lanczos3)
            .save(dir.join("b.jpg"))
            .unwrap();
        gradient(64, 48, true).save(dir.join("c.png")).unwrap();
        image::RgbImage::from_pixel(32, 32, image::Rgb([255, 0, 0]))
            .save(dir.join("red.png"))
            .unwrap();
        image::RgbImage::from_pixel(32, 32, image::Rgb([0, 0, 255]))
            .save(dir.join("blue.png"))
            .unwrap();

        let prints: Vec<_> = ["a.png", "b.jpg", "c.png", "red.png", "blue.png"]
            .into_iter()
            .map(|name| {
                let path = dir.join(name);
                let print = fingerprint(&path).unwrap();
                (path, print)
            })
            .collect();
        assert_eq!(
            group_duplicates(&prints),
            [[dir.join("a.png"), dir.join("b.jpg")]]
        );
    }
}
