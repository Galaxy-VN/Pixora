//! "Set as desktop background": renders the photo (EXIF-oriented, any supported format) to a PNG
//! in Pixora's data folder and hands it to Windows.
use anyhow::{Context as _, Result, bail};
use std::path::Path;

use crate::{marks, thumbs};

pub fn set(source: &Path) -> Result<()> {
    let image = thumbs::decode_oriented(source)?;
    let dir = marks::store_path()
        .parent()
        .map(Path::to_path_buf)
        .context("no data folder")?;
    std::fs::create_dir_all(&dir)?;
    // A fresh name each time: Windows caches the file behind the current wallpaper.
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    let target = dir.join(format!("wallpaper-{stamp}.png"));
    image
        .save(&target)
        .context("could not save the wallpaper image")?;
    let wide: Vec<u16> = target
        .as_os_str()
        .to_string_lossy()
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SPI_SETDESKWALLPAPER, SPIF_SENDCHANGE, SPIF_UPDATEINIFILE, SystemParametersInfoW,
    };
    // SAFETY: `wide` is NUL-terminated UTF-16 that outlives the call; Windows copies the path.
    let ok = unsafe {
        SystemParametersInfoW(
            SPI_SETDESKWALLPAPER,
            0,
            wide.as_ptr().cast_mut().cast(),
            SPIF_UPDATEINIFILE | SPIF_SENDCHANGE,
        )
    };
    if ok == 0 {
        let error = std::io::Error::last_os_error();
        let _ = std::fs::remove_file(&target);
        bail!("Windows refused the wallpaper: {error}");
    }
    // Keep only the current one (and the previous, which Windows may still be fading from).
    let mut old: Vec<_> = std::fs::read_dir(&dir)?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("wallpaper-") && n.ends_with(".png"))
        })
        .collect();
    old.sort();
    let keep = old.len().saturating_sub(2);
    for path in &old[..keep] {
        let _ = std::fs::remove_file(path);
    }
    Ok(())
}
