use serde::{Deserialize, Serialize};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

pub const SIDEBAR_MIN: f32 = 180.0;
pub const SIDEBAR_MAX: f32 = 420.0;
pub const RECENT_LIMIT: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Channel {
    Stable,
    PreRelease,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct Settings {
    pub auto_update: bool,
    pub update_channel: Channel,
    pub pinned_folders: Vec<PathBuf>,
    pub recent_folders: Vec<PathBuf>,
    pub sidebar: bool,
    pub sidebar_width: f32,
}

impl Default for Settings {
    fn default() -> Self {
        // A pre-release build starts on the pre-release channel so its tester sees the next build.
        let update_channel = if crate::update::Version::current().is_pre() {
            Channel::PreRelease
        } else {
            Channel::Stable
        };
        Self {
            auto_update: true,
            update_channel,
            pinned_folders: Vec::new(),
            recent_folders: Vec::new(),
            sidebar: true,
            sidebar_width: 240.0,
        }
    }
}

pub fn remember(list: &mut Vec<PathBuf>, dir: &Path) {
    list.retain(|entry| entry != dir);
    list.insert(0, dir.to_path_buf());
    list.truncate(RECENT_LIMIT);
}

pub fn path() -> PathBuf {
    crate::marks::store_path().with_file_name("settings.json")
}

pub fn load() -> Settings {
    fs::read_to_string(path())
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

impl Settings {
    pub fn save(&self) -> io::Result<()> {
        let path = path();
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let tmp = path.with_extension("json.tmp");
        fs::write(&tmp, serde_json::to_vec(self)?)?;
        fs::rename(&tmp, &path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_object_gives_defaults() {
        let parsed: Settings = serde_json::from_str("{}").expect("parse empty object");
        assert_eq!(parsed, Settings::default());
    }

    #[test]
    fn stored_values_are_read() {
        let parsed: Settings =
            serde_json::from_str(r#"{"auto-update":false,"update-channel":"pre-release"}"#)
                .expect("parse stored values");
        assert!(!parsed.auto_update);
        assert_eq!(parsed.update_channel, Channel::PreRelease);
    }

    #[test]
    fn stored_sidebar_values_are_read() {
        let parsed: Settings = serde_json::from_str(
            r#"{"pinned-folders":["C:\\a"],"recent-folders":["C:\\b","C:\\c"],"sidebar":false,"sidebar-width":300.0}"#,
        )
        .expect("parse sidebar settings");
        assert_eq!(parsed.pinned_folders, vec![PathBuf::from(r"C:\a")]);
        assert_eq!(
            parsed.recent_folders,
            vec![PathBuf::from(r"C:\b"), PathBuf::from(r"C:\c")]
        );
        assert!(!parsed.sidebar);
        assert_eq!(parsed.sidebar_width, 300.0);
    }

    #[test]
    fn remember_moves_to_front_dedupes_and_caps() {
        let mut list = Vec::new();
        let dirs: Vec<PathBuf> = (0..10).map(|i| PathBuf::from(format!("d{i}"))).collect();
        for dir in &dirs {
            remember(&mut list, dir);
        }
        assert_eq!(list.len(), RECENT_LIMIT);
        assert_eq!(list[0], dirs[9]);
        remember(&mut list, &dirs[5]);
        assert_eq!(list[0], dirs[5]);
        assert_eq!(list.len(), RECENT_LIMIT);
        assert_eq!(list.iter().filter(|dir| *dir == &dirs[5]).count(), 1);
    }

    #[test]
    fn unknown_keys_are_ignored() {
        let parsed: Settings = serde_json::from_str(r#"{"future-setting":1,"auto-update":false}"#)
            .expect("parse with unknown key");
        assert!(!parsed.auto_update);
    }
}
