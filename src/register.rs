use std::io;

use anyhow::Result;
use winreg::RegKey;
use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_WRITE};

use crate::scan::EXTS;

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
    icon.set_value("", &format!("{executable},0"))?;
    let (open, _) = application.create_subkey("shell\\open")?;
    let (command, _) = open.create_subkey("command")?;
    command.set_value("", &format!("\"{executable}\" \"%1\""))?;

    for extension in EXTS {
        let (progids, _) = classes.create_subkey(format!(".{extension}\\OpenWithProgids"))?;
        progids.set_value("Pixora.Image", &"")?;
    }

    let (pixora, _) = root(system).create_subkey("Software\\Pixora")?;
    let (capabilities, _) = pixora.create_subkey("Capabilities")?;
    capabilities.set_value("ApplicationName", &"Pixora")?;
    capabilities.set_value("ApplicationDescription", &"Fast photo viewer")?;
    let (associations, _) = capabilities.create_subkey("FileAssociations")?;
    for extension in EXTS {
        associations.set_value(format!(".{extension}"), &"Pixora.Image")?;
    }
    let (registered, _) = root(system).create_subkey("Software\\RegisteredApplications")?;
    registered.set_value("Pixora", &"Software\\Pixora\\Capabilities")?;

    notify_shell();
    Ok(())
}

pub fn unregister(system: bool) -> Result<()> {
    let hive = root(system);
    ignore_not_found(hive.delete_subkey_all("Software\\Classes\\Pixora.Image"))?;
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
