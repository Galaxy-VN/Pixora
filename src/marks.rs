use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io;
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};

#[derive(Serialize, Deserialize, Clone, Copy, Default, PartialEq, Eq, Debug)]
pub enum Flag {
    #[default]
    None,
    Pick,
    Reject,
}

#[derive(Serialize, Deserialize, Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Mark {
    pub stars: u8,
    pub flag: Flag,
}

pub struct Marks {
    path: PathBuf,
    map: HashMap<String, Mark>,
    save_blocked: bool,
}

fn path_key(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

pub(crate) fn backup_corrupt(file: &Path) -> io::Result<PathBuf> {
    let backup = file.with_extension("json.bak");
    if !backup.exists() {
        return fs::rename(file, &backup).map(|()| backup);
    }
    for suffix in 2.. {
        let candidate = file.with_extension(format!("json.bak.{suffix}"));
        if !candidate.exists() {
            return fs::rename(file, &candidate).map(|()| candidate);
        }
    }
    unreachable!("an unused backup suffix always exists")
}
pub(crate) struct StoreLock {
    file: File,
}

impl StoreLock {
    pub(crate) fn acquire(path: &Path) -> io::Result<Self> {
        if let Some(parent) = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
        {
            fs::create_dir_all(parent)?;
        }
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)?;
        let mut overlapped = windows_sys::Win32::System::IO::OVERLAPPED::default();
        // SAFETY: the handle remains open and the overlapped structure lives for the call.
        let locked = unsafe {
            windows_sys::Win32::Storage::FileSystem::LockFileEx(
                file.as_raw_handle(),
                windows_sys::Win32::Storage::FileSystem::LOCKFILE_EXCLUSIVE_LOCK,
                0,
                1,
                0,
                &raw mut overlapped,
            )
        };
        if locked == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self { file })
    }
}

impl Drop for StoreLock {
    fn drop(&mut self) {
        let mut overlapped = windows_sys::Win32::System::IO::OVERLAPPED::default();
        // SAFETY: this releases the same one-byte lock acquired from the live handle.
        unsafe {
            windows_sys::Win32::Storage::FileSystem::UnlockFileEx(
                self.file.as_raw_handle(),
                0,
                1,
                0,
                &raw mut overlapped,
            );
        }
    }
}

impl Marks {
    pub fn load(file: PathBuf) -> Self {
        let mut save_blocked = false;
        let map = match fs::read_to_string(&file) {
            Ok(text) => match serde_json::from_str::<HashMap<String, Mark>>(&text) {
                Ok(map) => map,
                Err(error) => {
                    match backup_corrupt(&file) {
                        Ok(backup) => {
                            eprintln!(
                                "Backed up corrupt marks file {} to {}",
                                file.display(),
                                backup.display()
                            );
                        }
                        Err(backup_error) => {
                            save_blocked = true;
                            eprintln!(
                                "Could not back up corrupt marks file {}: {backup_error}",
                                file.display()
                            );
                        }
                    }
                    eprintln!("Could not parse marks file {}: {error}", file.display());
                    HashMap::new()
                }
            },
            Err(error) if error.kind() == io::ErrorKind::NotFound => HashMap::new(),
            Err(error) => {
                save_blocked = true;
                eprintln!("Could not read marks file {}: {error}", file.display());
                HashMap::new()
            }
        };
        Self {
            path: file,
            map,
            save_blocked,
        }
    }

    pub fn get(&self, path: &Path) -> Mark {
        self.map.get(&path_key(path)).copied().unwrap_or_default()
    }

    pub fn matching(&self, keep: impl Fn(Mark) -> bool) -> Vec<PathBuf> {
        self.map
            .iter()
            .filter(|(_, mark)| keep(**mark))
            .map(|(key, _)| PathBuf::from(key))
            .collect()
    }

    pub fn set(&mut self, path: &Path, mark: Mark) -> io::Result<()> {
        let _lock = StoreLock::acquire(&self.path.with_extension("json.lock"))?;
        self.reload_latest()?;
        let committed = self.map.clone();
        let key = path_key(path);
        if mark == Mark::default() {
            self.map.remove(&key);
        } else {
            self.map.insert(key, mark);
        }
        if let Err(error) = self.save() {
            self.map = committed;
            return Err(error);
        }
        Ok(())
    }

    pub fn rename(&mut self, from: &Path, to: &Path) -> io::Result<()> {
        let _lock = StoreLock::acquire(&self.path.with_extension("json.lock"))?;
        self.reload_latest()?;
        let committed = self.map.clone();
        let Some(mark) = self.map.remove(&path_key(from)) else {
            return Ok(());
        };
        self.map.insert(path_key(to), mark);
        if let Err(error) = self.save() {
            self.map = committed;
            return Err(error);
        }
        Ok(())
    }

    fn reload_latest(&mut self) -> io::Result<()> {
        let latest = Self::load(self.path.clone());
        if latest.save_blocked {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "marks store could not be safely loaded",
            ));
        }
        self.map = latest.map;
        self.save_blocked = false;
        Ok(())
    }

    fn save(&self) -> io::Result<()> {
        if self.save_blocked {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "marks store could not be safely loaded",
            ));
        }
        if let Some(parent) = self
            .path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
        {
            fs::create_dir_all(parent)?;
        }
        let tmp = self.path.with_extension("json.tmp");
        fs::write(&tmp, serde_json::to_vec(&self.map)?)?;
        fs::rename(&tmp, &self.path)
    }
}

pub fn store_path() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA").map_or_else(std::env::temp_dir, PathBuf::from);
    base.join("Pixora").join("marks.json")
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
                "pixora-marks-{label}-{}-{}",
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
    fn marks_round_trip_and_replace_existing_store() {
        let temp = TempDir::new("roundtrip");
        let file = temp.0.join("marks.json");
        let photo = temp.0.join("photo.jpg");
        let mut marks = Marks::load(file.clone());

        marks
            .set(
                &photo,
                Mark {
                    stars: 4,
                    flag: Flag::Pick,
                },
            )
            .expect("save first mark");
        marks
            .set(
                &photo,
                Mark {
                    stars: 5,
                    flag: Flag::Reject,
                },
            )
            .expect("replace existing mark");

        let loaded = Marks::load(file);
        assert_eq!(
            loaded.get(&photo),
            Mark {
                stars: 5,
                flag: Flag::Reject,
            }
        );
    }

    #[test]
    fn default_mark_removes_key() {
        let temp = TempDir::new("default");
        let file = temp.0.join("marks.json");
        let photo = temp.0.join("photo.jpg");
        let mut marks = Marks::load(file.clone());
        marks
            .set(
                &photo,
                Mark {
                    stars: 3,
                    flag: Flag::Pick,
                },
            )
            .expect("save mark");
        marks.set(&photo, Mark::default()).expect("clear mark");

        let loaded = Marks::load(file);
        assert_eq!(loaded.get(&photo), Mark::default());
    }

    #[test]
    fn corrupt_json_is_backed_up_and_store_starts_empty() {
        let temp = TempDir::new("corrupt");
        let file = temp.0.join("marks.json");
        fs::write(&file, b"{not json").expect("write corrupt store");

        let marks = Marks::load(file.clone());
        assert_eq!(marks.get(&temp.0.join("photo.jpg")), Mark::default());
        assert!(file.with_extension("json.bak").exists());
        assert!(!file.exists());
    }

    #[test]
    fn corrupt_backup_never_overwrites_an_existing_backup() {
        let temp = TempDir::new("existing-backup");
        let file = temp.0.join("marks.json");
        fs::write(&file, b"{new corrupt").expect("write corrupt store");
        fs::write(file.with_extension("json.bak"), b"old backup").expect("write old backup");

        let _ = Marks::load(file.clone());
        assert_eq!(
            fs::read(file.with_extension("json.bak")).unwrap(),
            b"old backup"
        );
        assert_eq!(
            fs::read(file.with_extension("json.bak.2")).unwrap(),
            b"{new corrupt"
        );
    }

    #[test]
    fn rename_round_trip_preserves_mark() {
        let temp = TempDir::new("rename");
        let file = temp.0.join("marks.json");
        let old = temp.0.join("old.jpg");
        let new = temp.0.join("new.jpg");
        let mut marks = Marks::load(file.clone());
        marks
            .set(
                &old,
                Mark {
                    stars: 2,
                    flag: Flag::Reject,
                },
            )
            .expect("save mark");
        marks.rename(&old, &new).expect("rename mark");

        let loaded = Marks::load(file);
        assert_eq!(loaded.get(&old), Mark::default());
        assert_eq!(
            loaded.get(&new),
            Mark {
                stars: 2,
                flag: Flag::Reject,
            }
        );
    }

    #[test]
    fn matching_returns_only_matching_paths() {
        let temp = TempDir::new("matching");
        let file = temp.0.join("marks.json");
        let picked = temp.0.join("picked.jpg");
        let rejected = temp.0.join("rejected.jpg");
        let mut marks = Marks::load(file);
        marks
            .set(
                &picked,
                Mark {
                    stars: 0,
                    flag: Flag::Pick,
                },
            )
            .expect("save picked");
        marks
            .set(
                &rejected,
                Mark {
                    stars: 0,
                    flag: Flag::Reject,
                },
            )
            .expect("save rejected");
        assert_eq!(marks.matching(|m| m.flag == Flag::Pick), vec![picked]);
    }

    #[test]
    fn failed_reload_does_not_drop_in_memory_marks() {
        let temp = TempDir::new("failed-reload");
        let file = temp.0.join("marks.json");
        let photo = temp.0.join("photo.jpg");
        let mut marks = Marks::load(file.clone());
        let mark = Mark {
            stars: 4,
            flag: Flag::Pick,
        };
        marks.set(&photo, mark).expect("save mark");
        fs::remove_file(&file).expect("remove store");
        fs::create_dir(&file).expect("replace store with directory");

        assert!(marks.set(&photo, Mark::default()).is_err());
        assert_eq!(marks.get(&photo), mark);
    }
}
