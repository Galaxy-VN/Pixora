use std::io;
use std::path::PathBuf;

use anyhow::Result;
use winreg::RegKey;
use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_WRITE};

use crate::conversion::{Target, is_noop};
use crate::metadata::can_strip;
use crate::scan::{EXTS, VIDEO_EXTS};

/// Per-user registration writes HKCU; `system` (all users, needs admin) writes HKLM.
fn root(system: bool) -> RegKey {
    RegKey::predef(if system {
        HKEY_LOCAL_MACHINE
    } else {
        HKEY_CURRENT_USER
    })
}

pub fn register(system: bool) -> Result<()> {
    let executable = std::env::current_exe()?.to_string_lossy().into_owned();
    let (classes, _) = root(system).create_subkey("Software\\Classes")?;

    let (application, _) = classes.create_subkey("Pixora.Image")?;
    application.set_value("", &"Pixora Image")?;
    let (icon, _) = application.create_subkey("DefaultIcon")?;
    icon.set_value("", &format!("{executable},-2"))?;
    let (open, _) = application.create_subkey("shell\\open")?;
    let (command, _) = open.create_subkey("command")?;
    command.set_value("", &format!("\"{executable}\" \"%1\""))?;

    let (video, _) = classes.create_subkey("Pixora.Video")?;
    video.set_value("", &"Pixora Video")?;
    let (video_icon, _) = video.create_subkey("DefaultIcon")?;
    video_icon.set_value("", &format!("{executable},-3"))?;
    let (video_open, _) = video.create_subkey("shell\\open")?;
    let (video_command, _) = video_open.create_subkey("command")?;
    video_command.set_value("", &format!("\"{executable}\" \"%1\""))?;

    for extension in EXTS {
        let (progids, _) = classes.create_subkey(format!(".{extension}\\OpenWithProgids"))?;
        progids.set_value("Pixora.Image", &"")?;
    }
    for extension in VIDEO_EXTS {
        let (progids, _) = classes.create_subkey(format!(".{extension}\\OpenWithProgids"))?;
        progids.set_value("Pixora.Video", &"")?;
    }
    register_shell_menu(&classes, &executable)?;

    let (pixora, _) = root(system).create_subkey("Software\\Pixora")?;
    let (capabilities, _) = pixora.create_subkey("Capabilities")?;
    capabilities.set_value("ApplicationName", &"Pixora")?;
    capabilities.set_value("ApplicationDescription", &"Fast photo and video viewer")?;
    let (associations, _) = capabilities.create_subkey("FileAssociations")?;
    for extension in EXTS {
        associations.set_value(format!(".{extension}"), &"Pixora.Image")?;
    }
    for extension in VIDEO_EXTS {
        associations.set_value(format!(".{extension}"), &"Pixora.Video")?;
    }
    let (registered, _) = root(system).create_subkey("Software\\RegisteredApplications")?;
    registered.set_value("Pixora", &"Software\\Pixora\\Capabilities")?;

    notify_shell();
    Ok(())
}

/// True when this exact exe is the per-user (or, with `system`, all-users) "Pixora Image"
/// handler, so an update re-registers only a copy the user already associated, never another
/// copy's registration.
pub fn registered_here(system: bool) -> bool {
    let Ok(executable) = std::env::current_exe() else {
        return false;
    };
    root(system)
        .open_subkey("Software\\Classes\\Pixora.Image\\shell\\open\\command")
        .and_then(|key| key.get_value::<String, _>(""))
        .is_ok_and(|command| command == format!("\"{}\" \"%1\"", executable.to_string_lossy()))
}

pub fn unregister(system: bool) -> Result<()> {
    let hive = root(system);
    ignore_not_found(hive.delete_subkey_all("Software\\Classes\\Pixora.Image"))?;
    ignore_not_found(hive.delete_subkey_all("Software\\Classes\\Pixora.Video"))?;
    ignore_not_found(hive.delete_subkey_all("Software\\Pixora"))?;

    if let Some(registered) =
        open_if_exists(hive.open_subkey_with_flags("Software\\RegisteredApplications", KEY_WRITE))?
    {
        ignore_not_found(registered.delete_value("Pixora"))?;
    }
    if let Some(classes) =
        open_if_exists(hive.open_subkey_with_flags("Software\\Classes", KEY_WRITE))?
    {
        for extension in EXTS {
            let path = format!(".{extension}\\OpenWithProgids");
            if let Some(progids) = open_if_exists(classes.open_subkey_with_flags(path, KEY_WRITE))?
            {
                ignore_not_found(progids.delete_value("Pixora.Image"))?;
            }
        }
        for extension in VIDEO_EXTS {
            let path = format!(".{extension}\\OpenWithProgids");
            if let Some(progids) = open_if_exists(classes.open_subkey_with_flags(path, KEY_WRITE))?
            {
                ignore_not_found(progids.delete_value("Pixora.Video"))?;
            }
        }
    }
    for extension in EXTS {
        ignore_not_found(hive.delete_subkey_all(format!(
            "Software\\Classes\\SystemFileAssociations\\.{extension}\\shell\\Pixora"
        )))?;
    }

    notify_shell();
    Ok(())
}

fn ignore_not_found(result: io::Result<()>) -> io::Result<()> {
    match result {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}
fn open_if_exists(result: io::Result<RegKey>) -> io::Result<Option<RegKey>> {
    match result {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        result => result.map(Some),
    }
}

fn notify_shell() {
    // SAFETY: SHChangeNotify only reads the two null item pointers passed here.
    unsafe {
        windows_sys::Win32::UI::Shell::SHChangeNotify(
            windows_sys::Win32::UI::Shell::SHCNE_ASSOCCHANGED.cast_signed(),
            windows_sys::Win32::UI::Shell::SHCNF_IDLIST,
            std::ptr::null(),
            std::ptr::null(),
        );
    }
}

/// Explorer "Pixora ▸" entries; subkey names sort into menu order.
const SHELL_CONVERT: [(&str, Target); 6] = [
    ("1png", Target::Png),
    ("2jpg", Target::Jpg),
    ("3webp", Target::Webp),
    ("4gif", Target::Gif),
    ("5ico", Target::Ico),
    ("6pdf", Target::Pdf),
];

/// Registers a cascading "Pixora" verb on every supported extension. `SystemFileAssociations`
/// applies whichever app is the default for the type, like 7-Zip's menu.
fn register_shell_menu(classes: &RegKey, executable: &str) -> Result<()> {
    for extension in EXTS {
        let base = format!("SystemFileAssociations\\.{extension}\\shell\\Pixora");
        let (verb, _) = classes.create_subkey(&base)?;
        verb.set_value("MUIVerb", &"Pixora")?;
        verb.set_value("Icon", &format!("{executable},0"))?;
        // An empty SubCommands makes Explorer read the nested `shell` key as a cascade.
        verb.set_value("SubCommands", &"")?;
        // Static verbs vanish above 15 selected files unless they opt in to a larger multi-select.
        verb.set_value("MultiSelectModel", &"Player")?;

        let sample = PathBuf::from(format!("x.{extension}"));
        for (key, target) in SHELL_CONVERT {
            if is_noop(&sample, target, 100) {
                continue;
            }
            let (item, _) = classes.create_subkey(format!("{base}\\shell\\{key}"))?;
            item.set_value("MUIVerb", &format!("Convert to {}", target.label()))?;
            item.set_value("MultiSelectModel", &"Player")?;
            let (command, _) = item.create_subkey("command")?;
            command.set_value(
                "",
                &format!("\"{executable}\" --convert {} \"%1\"", target.ext()),
            )?;
        }
        if can_strip(&sample) {
            let (item, _) = classes.create_subkey(format!("{base}\\shell\\7strip"))?;
            item.set_value("MUIVerb", &"Remove metadata")?;
            item.set_value("MultiSelectModel", &"Player")?;
            // ECF_SEPARATORBEFORE
            item.set_value("CommandFlags", &0x20u32)?;
            let (command, _) = item.create_subkey("command")?;
            command.set_value("", &format!("\"{executable}\" --strip-metadata \"%1\""))?;
        }
    }
    Ok(())
}
