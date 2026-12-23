use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

pub const SIDEBAR_MIN: f32 = 180.0;
pub const SIDEBAR_MAX: f32 = 420.0;
pub const RECENT_LIMIT: usize = 8;
/// A folder joins Recent folders once it has been opened this many times.
pub const RECENT_VISITS: u32 = 3;
const VISIT_TRACK_LIMIT: usize = 32;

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
    pub folder_visits: BTreeMap<PathBuf, u32>,
    pub sidebar: bool,
    pub sidebar_width: f32,
    /// Master volume of videos, 0..=1.
    pub video_volume: f64,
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
            folder_visits: BTreeMap::new(),
            sidebar: true,
            sidebar_width: 240.0,
            video_volume: 1.0,
        }
    }
}

/// Counts one open of `dir`. Adds it to the front of the recent list on its
/// `RECENT_VISITS`-th open; a folder already in the list keeps its position.
/// Returns whether the settings changed and need saving.
pub fn visit(list: &mut Vec<PathBuf>, visits: &mut BTreeMap<PathBuf, u32>, dir: &Path) -> bool {
    if list.iter().any(|entry| entry == dir) {
        return false;
    }
    let count = {
        let count = visits.entry(dir.to_path_buf()).or_insert(0);
        *count += 1;
        *count
    };
    if count < RECENT_VISITS {
        // Bound the tracker so one-off folders do not pile up in settings.json.
        while visits.len() > VISIT_TRACK_LIMIT {
            let Some(oldest) = visits.keys().find(|path| path.as_path() != dir).cloned() else {
                break;
            };
            visits.remove(&oldest);
        }
        return true;
    }
    visits.remove(dir);
    list.insert(0, dir.to_path_buf());
    list.truncate(RECENT_LIMIT);
    true
}

pub fn path() -> PathBuf {
    crate::marks::store_path().with_file_name("settings.json")
}

pub fn load() -> Settings {
    let mut settings: Settings = fs::read_to_string(path())
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default();
    // The player cannot start with a volume out of range, as a hand-edited file may hold.
    settings.video_volume = settings.video_volume.clamp(0.0, 1.0);
    settings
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
        let parsed: Settings = serde_json::from_str(
            r#"{"auto-update":false,"update-channel":"pre-release","video-volume":0.35}"#,
        )
        .expect("parse stored values");
        assert!(!parsed.auto_update);
        assert_eq!(parsed.update_channel, Channel::PreRelease);
        assert_eq!(parsed.video_volume, 0.35);
    }

    #[test]
    fn stored_sidebar_values_are_read() {
        let parsed: Settings = serde_json::from_str(
            r#"{"pinned-folders":["C:\\a"],"recent-folders":["C:\\b","C:\\c"],"folder-visits":{"C:\\d":2},"sidebar":false,"sidebar-width":300.0}"#,
        )
        .expect("parse sidebar settings");
        assert_eq!(parsed.pinned_folders, vec![PathBuf::from(r"C:\a")]);
        assert_eq!(
            parsed.recent_folders,
            vec![PathBuf::from(r"C:\b"), PathBuf::from(r"C:\c")]
        );
        assert_eq!(parsed.folder_visits.get(Path::new(r"C:\d")), Some(&2));
        assert!(!parsed.sidebar);
        assert_eq!(parsed.sidebar_width, 300.0);

        let encoded = serde_json::to_string(&parsed).expect("serialize settings");
        let decoded: Settings = serde_json::from_str(&encoded).expect("parse saved settings");
        assert_eq!(decoded, parsed);
    }

    #[test]
    fn visits_promote_on_third_open_and_keep_position() {
        let mut list = Vec::new();
        let mut visits = BTreeMap::new();
        let a = Path::new("a");
        let b = Path::new("b");
        let c = Path::new("c");

        assert!(visit(&mut list, &mut visits, a));
        assert!(visit(&mut list, &mut visits, a));
        assert!(list.is_empty());
        assert!(visit(&mut list, &mut visits, a));
        assert_eq!(list, vec![PathBuf::from("a")]);
        assert!(!visits.contains_key(a));

        for _ in 0..RECENT_VISITS {
            visit(&mut list, &mut visits, b);
        }
        assert_eq!(list, vec![PathBuf::from("b"), PathBuf::from("a")]);

        // Reopening a recent folder changes neither its position nor settings.
        assert!(!visit(&mut list, &mut visits, a));
        assert_eq!(list, vec![PathBuf::from("b"), PathBuf::from("a")]);

        for _ in 0..RECENT_VISITS {
            visit(&mut list, &mut visits, c);
        }
        assert_eq!(
            list,
            vec![PathBuf::from("c"), PathBuf::from("b"), PathBuf::from("a")]
        );
    }

    #[test]
    fn visit_promotion_caps_recent_and_tracks_a_bounded_number_of_folders() {
        let mut list = Vec::new();
        let mut visits = BTreeMap::new();
        for i in 0..10 {
            let dir = PathBuf::from(format!("d{i}"));
            for _ in 0..RECENT_VISITS {
                visit(&mut list, &mut visits, &dir);
            }
        }
        assert_eq!(list.len(), RECENT_LIMIT);
        assert_eq!(list[0], PathBuf::from("d9"));
        assert!(!list.contains(&PathBuf::from("d0")));

        for i in 0..VISIT_TRACK_LIMIT + 5 {
            visit(&mut list, &mut visits, Path::new(&format!("x{i}")));
        }
        assert_eq!(visits.len(), VISIT_TRACK_LIMIT);
    }

    #[test]
    fn unknown_keys_are_ignored() {
        let parsed: Settings = serde_json::from_str(r#"{"future-setting":1,"auto-update":false}"#)
            .expect("parse with unknown key");
        assert!(!parsed.auto_update);
    }
}
