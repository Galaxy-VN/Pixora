use serde::{Deserialize, Serialize};
use std::fs;
use std::io;
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Channel {
    Stable,
    PreRelease,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct Settings {
    pub auto_update: bool,
    pub update_channel: Channel,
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
        }
    }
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
    fn unknown_keys_are_ignored() {
        let parsed: Settings = serde_json::from_str(r#"{"future-setting":1,"auto-update":false}"#)
            .expect("parse with unknown key");
        assert!(!parsed.auto_update);
    }
}
