use std::fs;
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};

pub const EXTS: &[&str] = &[
    "jpg", "jpeg", "png", "gif", "webp", "bmp", "tif", "tiff", "ico", "tga", "qoi",
];

pub const EDITABLE: &[&str] = &["jpg", "jpeg", "png", "webp", "bmp", "tif", "tiff"];

pub fn is_image(path: &Path) -> bool {
    path.extension().is_some_and(|ext| {
        EXTS.iter().any(|allowed| {
            ext.as_encoded_bytes()
                .eq_ignore_ascii_case(allowed.as_bytes())
        })
    })
}

pub fn is_editable(path: &Path) -> bool {
    path.extension().is_some_and(|ext| {
        EDITABLE.iter().any(|allowed| {
            ext.as_encoded_bytes()
                .eq_ignore_ascii_case(allowed.as_bytes())
        })
    })
}

pub fn is_gif(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.as_encoded_bytes().eq_ignore_ascii_case(b"gif"))
}

pub fn scan_folder(dir: &Path) -> io::Result<(Vec<PathBuf>, Vec<PathBuf>)> {
    let mut subdirs = Vec::new();
    let mut images = Vec::new();

    for entry in fs::read_dir(dir)? {
        let Ok(entry) = entry else {
            continue;
        };
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        let name = entry.file_name();
        if name.as_encoded_bytes().starts_with(b".") {
            continue;
        }

        let path = entry.path();
        if file_type.is_dir() {
            subdirs.push(path);
        } else if file_type.is_file() && is_image(&path) {
            images.push(path);
        }
    }

    let by_name = |path: &PathBuf| {
        path.file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_lowercase()
    };
    subdirs.sort_by_cached_key(by_name);
    images.sort_by_cached_key(by_name);
    Ok((subdirs, images))
}

pub fn unique_path(dir: &Path, stem: &str, ext: &str) -> PathBuf {
    if ext.is_empty() {
        let candidate = dir.join(stem);
        if !candidate.exists() {
            return candidate;
        }
    } else {
        let candidate = dir.join(format!("{stem}.{ext}"));
        if !candidate.exists() {
            return candidate;
        }
    }

    for suffix in 2.. {
        let name = if ext.is_empty() {
            format!("{stem} ({suffix})")
        } else {
            format!("{stem} ({suffix}).{ext}")
        };
        let candidate = dir.join(name);
        if !candidate.exists() {
            return candidate;
        }
    }
    unreachable!("an unused numeric suffix always exists")
}

pub fn move_files(files: &[PathBuf], dest_dir: &Path) -> Vec<(PathBuf, io::Result<PathBuf>)> {
    let _ = fs::create_dir_all(dest_dir);
    files
        .iter()
        .map(|file| {
            let stem = file.file_stem().unwrap_or_default().to_string_lossy();
            let ext = file.extension().unwrap_or_default().to_string_lossy();
            let mut dest = unique_path(dest_dir, &stem, &ext);
            let result = loop {
                match move_no_replace(file, &dest) {
                    Ok(()) => break Ok(dest),
                    Err(error)
                        if error
                            .raw_os_error()
                            .is_some_and(|code| code == 80 || code == 183) =>
                    {
                        dest = unique_path(dest_dir, &stem, &ext);
                    }
                    Err(error) => break Err(error),
                }
            };
            (file.clone(), result)
        })
        .collect()
}

pub(crate) fn move_no_replace(from: &Path, to: &Path) -> io::Result<()> {
    let from = from
        .as_os_str()
        .encode_wide()
        .chain(Some(0))
        .collect::<Vec<_>>();
    let to = to
        .as_os_str()
        .encode_wide()
        .chain(Some(0))
        .collect::<Vec<_>>();
    // SAFETY: both UTF-16 buffers are null-terminated and remain alive for the call.
    let moved = unsafe {
        windows_sys::Win32::Storage::FileSystem::MoveFileExW(from.as_ptr(), to.as_ptr(), 0)
    };
    if moved == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(label: &str) -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let path = std::env::temp_dir().join(format!(
                "pixora-scan-{label}-{}-{}",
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
    fn scan_filters_and_sorts() {
        let temp = TempDir::new("scan");
        for name in ["b.JPG", "a.png", "notes.txt", ".hidden.jpg"] {
            fs::write(temp.0.join(name), b"test").expect("write test file");
        }
        fs::create_dir(temp.0.join("sub")).expect("create test subdirectory");

        let (subdirs, images) = scan_folder(&temp.0).expect("scan folder");
        assert_eq!(
            images,
            vec![temp.0.join("a.png"), temp.0.join("b.JPG")],
            "image filtering and lowercase sort"
        );
        assert_eq!(subdirs, vec![temp.0.join("sub")]);
    }

    #[test]
    fn unique_path_uses_next_numeric_suffix() {
        let temp = TempDir::new("unique");
        fs::write(temp.0.join("x.jpg"), b"existing").expect("write existing file");

        assert_eq!(unique_path(&temp.0, "x", "jpg"), temp.0.join("x (2).jpg"));
    }

    #[test]
    fn move_files_renames_conflicts_without_aborting() {
        let temp = TempDir::new("move");
        let source = temp.0.join("source");
        let dest = temp.0.join("dest");
        fs::create_dir(&source).expect("create source directory");
        fs::create_dir(&dest).expect("create destination directory");
        fs::write(source.join("x.jpg"), b"new x").expect("write x");
        fs::write(source.join("y.jpg"), b"y").expect("write y");
        fs::write(dest.join("x.jpg"), b"old x").expect("write conflicting x");

        let files = vec![source.join("x.jpg"), source.join("y.jpg")];
        let results = move_files(&files, &dest);
        assert!(results[0].1.is_ok(), "first move should succeed");
        assert!(results[1].1.is_ok(), "second move should succeed");
        assert_eq!(results[0].1.as_ref().unwrap(), &dest.join("x (2).jpg"));
        assert_eq!(results[1].1.as_ref().unwrap(), &dest.join("y.jpg"));
        assert_eq!(fs::read(dest.join("x (2).jpg")).unwrap(), b"new x");
        assert_eq!(fs::read(dest.join("x.jpg")).unwrap(), b"old x");
        assert!(!source.join("x.jpg").exists());
        assert!(!source.join("y.jpg").exists());
    }

    #[test]
    fn move_files_reports_missing_source_and_continues() {
        let temp = TempDir::new("missing");
        let source = temp.0.join("source");
        let dest = temp.0.join("dest");
        fs::create_dir(&source).expect("create source directory");
        fs::write(source.join("ok.jpg"), b"ok").expect("write photo");
        let files = vec![source.join("missing.jpg"), source.join("ok.jpg")];

        let results = move_files(&files, &dest);
        assert!(results[0].1.is_err());
        assert!(results[1].1.is_ok());
        assert_eq!(fs::read(dest.join("ok.jpg")).unwrap(), b"ok");
    }

    #[test]
    fn supported_extension_allows_non_utf8_filename() {
        use std::os::windows::ffi::OsStringExt;

        let temp = TempDir::new("non-utf8");
        let name = std::ffi::OsString::from_wide(&[
            0xd800,
            b'x' as u16,
            b'.' as u16,
            b'j' as u16,
            b'p' as u16,
            b'g' as u16,
        ]);
        let path = temp.0.join(name);
        fs::write(&path, b"photo").expect("write non-UTF8 filename");

        assert!(is_image(&path));
        let (_, images) = scan_folder(&temp.0).expect("scan folder");
        assert_eq!(images, vec![path]);
    }
}
