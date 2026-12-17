use serde::{Deserialize, Serialize};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::marks::{StoreLock, backup_corrupt};

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Album {
    pub name: String,
    pub paths: Vec<PathBuf>,
}

pub struct Albums {
    path: PathBuf,
    list: Vec<Album>,
    save_blocked: bool,
}

pub fn store_path() -> PathBuf {
    crate::marks::store_path().with_file_name("albums.json")
}

fn not_found(name: &str) -> io::Error {
    io::Error::new(
        io::ErrorKind::NotFound,
        format!("Album \"{name}\" not found"),
    )
}

fn validated_name(list: &[Album], name: &str, skip: Option<&str>) -> io::Result<String> {
    let name = name.trim();
    if name.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Album name cannot be empty",
        ));
    }
    let lower = name.to_lowercase();
    if list
        .iter()
        .any(|album| skip != Some(album.name.as_str()) && album.name.to_lowercase() == lower)
    {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            format!("An album named \"{name}\" already exists"),
        ));
    }
    Ok(name.to_owned())
}

impl Albums {
    pub fn load(file: PathBuf) -> Self {
        let mut save_blocked = false;
        let list = match fs::read_to_string(&file) {
            Ok(text) => match serde_json::from_str::<Vec<Album>>(&text) {
                Ok(list) => list,
                Err(error) => {
                    match backup_corrupt(&file) {
                        Ok(backup) => {
                            eprintln!(
                                "Backed up corrupt albums file {} to {}",
                                file.display(),
                                backup.display()
                            );
                        }
                        Err(backup_error) => {
                            save_blocked = true;
                            eprintln!(
                                "Could not back up corrupt albums file {}: {backup_error}",
                                file.display()
                            );
                        }
                    }
                    eprintln!("Could not parse albums file {}: {error}", file.display());
                    Vec::new()
                }
            },
            Err(error) if error.kind() == io::ErrorKind::NotFound => Vec::new(),
            Err(error) => {
                save_blocked = true;
                eprintln!("Could not read albums file {}: {error}", file.display());
                Vec::new()
            }
        };
        Self {
            path: file,
            list,
            save_blocked,
        }
    }

    pub fn list(&self) -> &[Album] {
        &self.list
    }

    pub fn get(&self, name: &str) -> Option<&Album> {
        self.list.iter().find(|album| album.name == name)
    }

    pub fn create(&mut self, name: &str) -> io::Result<()> {
        self.mutate(|list| {
            let name = validated_name(list, name, None)?;
            list.push(Album {
                name,
                paths: Vec::new(),
            });
            Ok(((), true))
        })
    }

    pub fn rename(&mut self, from: &str, to: &str) -> io::Result<()> {
        self.mutate(|list| {
            let index = list
                .iter()
                .position(|album| album.name == from)
                .ok_or_else(|| not_found(from))?;
            let name = validated_name(list, to, Some(from))?;
            list[index].name = name;
            Ok(((), true))
        })
    }

    pub fn delete(&mut self, name: &str) -> io::Result<()> {
        self.mutate(|list| {
            let index = list
                .iter()
                .position(|album| album.name == name)
                .ok_or_else(|| not_found(name))?;
            list.remove(index);
            Ok(((), true))
        })
    }

    pub fn add(&mut self, name: &str, paths: &[PathBuf]) -> io::Result<usize> {
        self.mutate(|list| {
            let album = list
                .iter_mut()
                .find(|album| album.name == name)
                .ok_or_else(|| not_found(name))?;
            let mut added = 0;
            for path in paths {
                if !album.paths.contains(path) {
                    album.paths.push(path.clone());
                    added += 1;
                }
            }
            Ok((added, added > 0))
        })
    }

    pub fn remove(&mut self, name: &str, paths: &[PathBuf]) -> io::Result<()> {
        self.mutate(|list| {
            let album = list
                .iter_mut()
                .find(|album| album.name == name)
                .ok_or_else(|| not_found(name))?;
            let before = album.paths.len();
            album.paths.retain(|path| !paths.contains(path));
            Ok(((), album.paths.len() != before))
        })
    }

    pub fn move_path(&mut self, from: &Path, to: &Path) -> io::Result<()> {
        self.mutate(|list| {
            let mut changed = false;
            for album in list.iter_mut() {
                for path in album.paths.iter_mut() {
                    if path == from {
                        *path = to.to_path_buf();
                        changed = true;
                    }
                }
            }
            Ok(((), changed))
        })
    }

    fn mutate<T>(
        &mut self,
        f: impl FnOnce(&mut Vec<Album>) -> io::Result<(T, bool)>,
    ) -> io::Result<T> {
        let _lock = StoreLock::acquire(&self.path.with_extension("json.lock"))?;
        self.reload_latest()?;
        let committed = self.list.clone();
        match f(&mut self.list) {
            Ok((value, changed)) => {
                if changed && let Err(error) = self.save() {
                    self.list = committed;
                    return Err(error);
                }
                Ok(value)
            }
            Err(error) => {
                self.list = committed;
                Err(error)
            }
        }
    }

    fn reload_latest(&mut self) -> io::Result<()> {
        let latest = Self::load(self.path.clone());
        if latest.save_blocked {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "albums store could not be safely loaded",
            ));
        }
        self.list = latest.list;
        self.save_blocked = false;
        Ok(())
    }

    fn save(&self) -> io::Result<()> {
        if self.save_blocked {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "albums store could not be safely loaded",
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
        fs::write(&tmp, serde_json::to_vec(&self.list)?)?;
        fs::rename(&tmp, &self.path)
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
                "pixora-albums-{label}-{}-{}",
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
    fn create_rejects_empty_and_duplicate_names() {
        let temp = TempDir::new("names");
        let mut albums = Albums::load(temp.0.join("albums.json"));
        albums.create("Trip").expect("create album");
        assert_eq!(
            albums.create("  ").unwrap_err().kind(),
            io::ErrorKind::InvalidInput
        );
        assert_eq!(
            albums.create("trip").unwrap_err().kind(),
            io::ErrorKind::AlreadyExists
        );
        assert_eq!(albums.list().len(), 1);
    }

    #[test]
    fn add_reports_only_new_paths() {
        let temp = TempDir::new("add");
        let mut albums = Albums::load(temp.0.join("albums.json"));
        albums.create("Trip").expect("create album");
        let paths = vec![temp.0.join("a.jpg"), temp.0.join("b.jpg")];
        assert_eq!(albums.add("Trip", &paths).expect("add first"), 2);
        assert_eq!(albums.add("Trip", &paths).expect("add again"), 0);
        assert_eq!(albums.get("Trip").expect("album").paths.len(), 2);
    }

    #[test]
    fn rename_onto_existing_name_fails_and_leaves_list() {
        let temp = TempDir::new("rename");
        let mut albums = Albums::load(temp.0.join("albums.json"));
        albums.create("Trip").expect("create Trip");
        albums.create("Work").expect("create Work");
        let before = albums.list().to_vec();
        assert_eq!(
            albums.rename("Trip", "work").unwrap_err().kind(),
            io::ErrorKind::AlreadyExists
        );
        assert_eq!(albums.list(), before.as_slice());
    }

    #[test]
    fn move_path_rewrites_entry() {
        let temp = TempDir::new("move");
        let mut albums = Albums::load(temp.0.join("albums.json"));
        albums.create("Trip").expect("create album");
        let old = temp.0.join("old.jpg");
        let new = temp.0.join("new.jpg");
        albums
            .add("Trip", std::slice::from_ref(&old))
            .expect("add path");
        albums.move_path(&old, &new).expect("move path");
        assert_eq!(albums.get("Trip").expect("album").paths, vec![new.clone()]);
        let loaded = Albums::load(temp.0.join("albums.json"));
        assert_eq!(loaded.get("Trip").expect("reloaded").paths, vec![new]);
    }

    #[test]
    fn two_instances_merge_writes_after_reload() {
        let temp = TempDir::new("merge");
        let file = temp.0.join("albums.json");
        let mut first = Albums::load(file.clone());
        let mut second = Albums::load(file.clone());
        first.create("First").expect("create first");
        second.create("Second").expect("create second");
        let loaded = Albums::load(file);
        let names: Vec<&str> = loaded.list().iter().map(|a| a.name.as_str()).collect();
        assert!(names.contains(&"First"));
        assert!(names.contains(&"Second"));
    }

    #[test]
    fn corrupt_json_is_backed_up_and_store_starts_empty() {
        let temp = TempDir::new("corrupt");
        let file = temp.0.join("albums.json");
        fs::write(&file, b"{not json").expect("write corrupt store");
        let albums = Albums::load(file.clone());
        assert!(albums.list().is_empty());
        assert!(file.with_extension("json.bak").exists());
        assert!(!file.exists());
    }
}
